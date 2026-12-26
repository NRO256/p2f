use crate::fs::SortKey;

use super::super::ffi::*;
use super::super::helpers::has_clipboard_files;
use super::super::state::with_state;
use super::defs::*;
use super::dynamic::{rebuild_bookmark_menu, rebuild_drive_menu};

struct MenuEnableSnapshot {
    has_selection: bool,
    selection: super::super::pane::ActionableSelectionInfo,
    in_archive: bool,
    in_virtual_net: bool,
    in_readonly_preview: bool,
    opp_virtual_net: bool,
    opp_readonly_preview: bool,
    has_any_selectable: bool,
    has_clipboard: bool,
    has_parent: bool,
    can_go_back: bool,
    can_go_forward: bool,
    is_filtered: bool,
    show_hidden: bool,
    sort_key: SortKey,
    sort_asc: bool,
    confirm_transfer: bool,
    completion_sound: bool,
}

fn compute_menu_enable_states(snap: &MenuEnableSnapshot) -> [(usize, bool); 24] {
    let has_actionable = snap.selection.count > 0;
    let is_single_actionable = snap.selection.count == 1;
    let can_modify_here = !snap.in_virtual_net && !snap.in_readonly_preview;
    let can_open_shell = !snap.in_virtual_net;
    let can_act_on_items = has_actionable && !snap.in_virtual_net;
    let can_modify_items = has_actionable && can_modify_here;
    let opp_writable = !snap.opp_virtual_net && !snap.opp_readonly_preview;

    [
        (IDM_FILE_OPEN, snap.has_selection),
        (
            IDM_FILE_RUN_ADMIN,
            snap.selection.is_single_file && !snap.in_archive && !snap.in_virtual_net,
        ),
        (IDM_FILE_NEW_FOLDER, can_modify_here),
        (IDM_FILE_NEW_FILE, can_modify_here),
        (IDM_FILE_RENAME, is_single_actionable && can_modify_here),
        (IDM_FILE_DELETE_TRASH, can_modify_items && !snap.in_archive),
        (IDM_FILE_DELETE_PERM, can_modify_items),
        (IDM_FILE_COPY_OPPOSITE, can_act_on_items && opp_writable),
        (IDM_FILE_MOVE_OPPOSITE, can_modify_items && opp_writable),
        (IDM_FILE_SELECTION_INFO, can_act_on_items),
        (
            IDM_FILE_PROPERTIES,
            is_single_actionable && !snap.in_archive && !snap.in_virtual_net,
        ),
        (IDM_EDIT_COPY, can_act_on_items),
        (IDM_EDIT_CUT, can_modify_items),
        (IDM_EDIT_PASTE, snap.has_clipboard && can_modify_here),
        (IDM_EDIT_COPY_PATH, true),
        (IDM_EDIT_SELECT_ALL, snap.has_any_selectable),
        (IDM_VIEW_PARENT, snap.has_parent),
        (IDM_VIEW_BACK, snap.can_go_back),
        (IDM_VIEW_FORWARD, snap.can_go_forward),
        (IDM_VIEW_CLEAR_FILTER, snap.is_filtered),
        (
            IDM_VIEW_SHOW_HASH,
            snap.selection.has_any_file && !snap.in_virtual_net,
        ),
        (IDM_TOOL_POWERSHELL, can_open_shell),
        (IDM_TOOL_CMD, can_open_shell),
        (IDM_TOOL_ZIP_COMPRESS, can_modify_items && !snap.in_archive),
    ]
}

fn compute_zip_extract_enabled(snap: &MenuEnableSnapshot) -> bool {
    snap.selection.is_single_archive && !snap.in_archive && !snap.in_virtual_net
}

pub(crate) fn update_menu_states(h_popup: HMENU) {
    let special_menu = with_state(|state| {
        (
            state.h_drive_menu == h_popup,
            state.h_bookmark_menu == h_popup,
        )
    });
    if let Some((is_drive, is_bookmark)) = special_menu {
        if is_drive {
            rebuild_drive_menu(h_popup);
            return;
        }
        if is_bookmark {
            rebuild_bookmark_menu(h_popup);
            return;
        }
    }

    let Some(snap) = with_state(|state| {
        let active = state.active_pane();
        let opp = state.opposite_pane();
        MenuEnableSnapshot {
            has_selection: active.get_selected_entry().is_some(),
            selection: active.actionable_selection_info(),
            in_archive: active.is_in_archive(),
            in_virtual_net: active.is_virtual_network(),
            in_readonly_preview: crate::fs::is_under_archive_preview_root(&active.current_path),
            opp_virtual_net: opp.is_virtual_network(),
            opp_readonly_preview: crate::fs::is_under_archive_preview_root(&opp.current_path),
            has_any_selectable: active.entries.iter().any(|e| e.name != ".."),
            has_clipboard: has_clipboard_files(),
            has_parent: crate::fs::logical_parent_path(&active.current_path).is_some(),
            can_go_back: active.can_go_back(),
            can_go_forward: active.can_go_forward(),
            is_filtered: active.is_filtered(),
            show_hidden: state.show_hidden,
            sort_key: active.sort_key,
            sort_asc: active.sort_asc,
            confirm_transfer: state.confirm_transfer,
            completion_sound: state.completion_sound,
        }
    }) else {
        return;
    };

    let set_enabled = |id: usize, enabled: bool| {
        let flag = if enabled { MF_ENABLED } else { MF_GRAYED };
        unsafe {
            EnableMenuItem(h_popup, id as UINT, MF_BYCOMMAND | flag);
        }
    };
    let set_checked = |id: usize, checked: bool| {
        let flag = if checked { MF_CHECKED } else { MF_UNCHECKED };
        unsafe {
            CheckMenuItem(h_popup, id as UINT, MF_BYCOMMAND | flag);
        }
    };

    for (id, enabled) in compute_menu_enable_states(&snap) {
        set_enabled(id, enabled);
    }
    set_enabled(IDM_TOOL_ZIP_EXTRACT, compute_zip_extract_enabled(&snap));

    set_checked(IDM_VIEW_SHOW_HIDDEN, snap.show_hidden);
    set_checked(IDM_VIEW_SORT_NAME, snap.sort_key == SortKey::Name);
    set_checked(IDM_VIEW_SORT_SIZE, snap.sort_key == SortKey::Size);
    set_checked(IDM_VIEW_SORT_MODIFIED, snap.sort_key == SortKey::Modified);
    set_checked(IDM_VIEW_SORT_EXT, snap.sort_key == SortKey::Extension);
    set_checked(IDM_VIEW_SORT_ASC, snap.sort_asc);
    set_checked(IDM_VIEW_SORT_DESC, !snap.sort_asc);
    set_checked(IDM_TOOL_CONFIRM_TRANSFER, snap.confirm_transfer);
    set_checked(IDM_TOOL_COMPLETION_SOUND, snap.completion_sound);
}

#[cfg(test)]
mod tests {
    use super::super::super::pane::ActionableSelectionInfo;
    use super::*;
    use std::collections::HashMap;

    fn base_snapshot() -> MenuEnableSnapshot {
        MenuEnableSnapshot {
            has_selection: true,
            selection: ActionableSelectionInfo {
                count: 1,
                is_single_file: true,
                is_single_archive: false,
                has_any_file: true,
            },
            in_archive: false,
            in_virtual_net: false,
            in_readonly_preview: false,
            opp_virtual_net: false,
            opp_readonly_preview: false,
            has_any_selectable: true,
            has_clipboard: true,
            has_parent: true,
            can_go_back: false,
            can_go_forward: false,
            is_filtered: false,
            show_hidden: false,
            sort_key: SortKey::Name,
            sort_asc: true,
            confirm_transfer: true,
            completion_sound: false,
        }
    }

    fn map_states(snap: &MenuEnableSnapshot) -> HashMap<usize, bool> {
        compute_menu_enable_states(snap).into_iter().collect()
    }

    #[test]
    fn test_menu_states_normal_local() {
        let snap = base_snapshot();
        let m = map_states(&snap);
        assert!(m[&IDM_FILE_NEW_FOLDER]);
        assert!(m[&IDM_FILE_RENAME]);
        assert!(m[&IDM_FILE_DELETE_TRASH]);
        assert!(m[&IDM_FILE_DELETE_PERM]);
        assert!(m[&IDM_FILE_COPY_OPPOSITE]);
        assert!(m[&IDM_FILE_MOVE_OPPOSITE]);
        assert!(m[&IDM_EDIT_CUT]);
        assert!(m[&IDM_EDIT_PASTE]);
        assert!(m[&IDM_TOOL_ZIP_COMPRESS]);
        assert!(!compute_zip_extract_enabled(&snap));
    }

    #[test]
    fn test_menu_states_in_archive_disables_trash_and_compress() {
        let mut snap = base_snapshot();
        snap.in_archive = true;
        let m = map_states(&snap);
        assert!(!m[&IDM_FILE_DELETE_TRASH]);
        assert!(m[&IDM_FILE_DELETE_PERM]);
        assert!(m[&IDM_FILE_RENAME]);
        assert!(!m[&IDM_FILE_RUN_ADMIN]);
        assert!(!m[&IDM_FILE_PROPERTIES]);
        assert!(!m[&IDM_TOOL_ZIP_COMPRESS]);
        assert!(m[&IDM_VIEW_SHOW_HASH]);
    }

    #[test]
    fn test_menu_states_readonly_nested_archive_disables_all_writes() {
        let mut snap = base_snapshot();
        snap.in_archive = true;
        snap.in_readonly_preview = true;
        let m = map_states(&snap);
        assert!(!m[&IDM_FILE_NEW_FOLDER]);
        assert!(!m[&IDM_FILE_NEW_FILE]);
        assert!(!m[&IDM_FILE_RENAME]);
        assert!(!m[&IDM_FILE_DELETE_TRASH]);
        assert!(!m[&IDM_FILE_DELETE_PERM]);
        assert!(!m[&IDM_FILE_MOVE_OPPOSITE]);
        assert!(!m[&IDM_EDIT_CUT]);
        assert!(!m[&IDM_EDIT_PASTE]);
        assert!(!m[&IDM_TOOL_ZIP_COMPRESS]);
        // 読み取り操作は引き続き有効
        assert!(m[&IDM_FILE_OPEN]);
        assert!(m[&IDM_EDIT_COPY]);
        assert!(m[&IDM_FILE_COPY_OPPOSITE]);
        assert!(m[&IDM_VIEW_SHOW_HASH]);
    }

    #[test]
    fn test_menu_states_virtual_network_and_readonly_opposite() {
        let mut snap = base_snapshot();
        snap.in_virtual_net = true;
        let m = map_states(&snap);
        assert!(m[&IDM_FILE_OPEN]);
        assert!(!m[&IDM_FILE_NEW_FOLDER]);
        assert!(!m[&IDM_EDIT_COPY]);
        assert!(!m[&IDM_VIEW_SHOW_HASH]);
        assert!(!m[&IDM_TOOL_POWERSHELL]);

        let mut opp_ro = base_snapshot();
        opp_ro.opp_readonly_preview = true;
        let m_opp = map_states(&opp_ro);
        assert!(!m_opp[&IDM_FILE_COPY_OPPOSITE]);
        assert!(!m_opp[&IDM_FILE_MOVE_OPPOSITE]);
    }
}
