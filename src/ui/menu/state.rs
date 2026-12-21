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
    opp_virtual_net: bool,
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
        MenuEnableSnapshot {
            has_selection: active.get_selected_entry().is_some(),
            selection: active.actionable_selection_info(),
            in_archive: active.is_in_archive(),
            in_virtual_net: active.is_virtual_network(),
            opp_virtual_net: state.opposite_pane().is_virtual_network(),
            has_any_selectable: active.entries.iter().any(|e| e.name != ".."),
            has_clipboard: !state.clipboard_paths.is_empty() || has_clipboard_files(),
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

    let has_actionable = snap.selection.count > 0;
    let is_single_actionable = snap.selection.count == 1;
    let can_modify_here = !snap.in_virtual_net;
    let can_act_on_items = has_actionable && !snap.in_virtual_net;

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

    set_enabled(IDM_FILE_OPEN, snap.has_selection);
    set_enabled(
        IDM_FILE_RUN_ADMIN,
        snap.selection.is_single_file && !snap.in_archive && !snap.in_virtual_net,
    );
    set_enabled(IDM_FILE_NEW_FOLDER, can_modify_here);
    set_enabled(IDM_FILE_NEW_FILE, can_modify_here);
    set_enabled(
        IDM_FILE_RENAME,
        is_single_actionable && !snap.in_virtual_net,
    );
    set_enabled(IDM_FILE_DELETE_TRASH, can_act_on_items);
    set_enabled(IDM_FILE_DELETE_PERM, can_act_on_items);
    set_enabled(
        IDM_FILE_COPY_OPPOSITE,
        can_act_on_items && !snap.opp_virtual_net,
    );
    set_enabled(
        IDM_FILE_MOVE_OPPOSITE,
        can_act_on_items && !snap.opp_virtual_net,
    );
    set_enabled(IDM_FILE_SELECTION_INFO, can_act_on_items);
    set_enabled(
        IDM_FILE_PROPERTIES,
        is_single_actionable && !snap.in_archive && !snap.in_virtual_net,
    );

    set_enabled(IDM_EDIT_COPY, can_act_on_items);
    set_enabled(IDM_EDIT_CUT, can_act_on_items);
    set_enabled(IDM_EDIT_PASTE, snap.has_clipboard && can_modify_here);
    set_enabled(IDM_EDIT_COPY_PATH, true);
    set_enabled(IDM_EDIT_SELECT_ALL, snap.has_any_selectable);

    set_enabled(IDM_VIEW_PARENT, snap.has_parent);
    set_enabled(IDM_VIEW_BACK, snap.can_go_back);
    set_enabled(IDM_VIEW_FORWARD, snap.can_go_forward);
    set_enabled(IDM_VIEW_CLEAR_FILTER, snap.is_filtered);
    set_enabled(
        IDM_VIEW_SHOW_HASH,
        snap.selection.has_any_file && !snap.in_virtual_net,
    );

    set_enabled(IDM_TOOL_POWERSHELL, can_modify_here);
    set_enabled(IDM_TOOL_CMD, can_modify_here);
    set_enabled(IDM_TOOL_ZIP_COMPRESS, can_act_on_items && !snap.in_archive);
    set_enabled(
        IDM_TOOL_ZIP_EXTRACT,
        snap.selection.is_single_archive && !snap.in_archive && !snap.in_virtual_net,
    );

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
