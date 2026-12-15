use crate::fs::SortKey;

use super::super::ffi::*;
use super::super::helpers::has_clipboard_files;
use super::super::state::with_state;
use super::defs::*;
use super::dynamic::{rebuild_bookmark_menu, rebuild_drive_menu};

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

    let summary = with_state(|state| {
        let active = state.active_pane();
        let has_selection = active.get_selected_entry().is_some();
        let (actionable_count, is_single_file, is_single_archive) =
            active.actionable_selection_info();
        let in_archive = active.is_in_archive();
        let in_virtual_net = active.is_virtual_network();
        let opp_virtual_net = state.opposite_pane().is_virtual_network();
        let has_any_selectable = active.entries.iter().any(|e| e.name != "..");
        let has_clipboard = !state.clipboard_paths.is_empty() || has_clipboard_files();
        let has_parent = crate::fs::logical_parent_path(&active.current_path).is_some();
        let can_go_back = active.can_go_back();
        let can_go_forward = active.can_go_forward();
        let is_filtered = active.is_filtered();
        (
            has_selection,
            actionable_count,
            is_single_file,
            is_single_archive,
            in_archive,
            in_virtual_net,
            opp_virtual_net,
            has_any_selectable,
            has_clipboard,
            has_parent,
            can_go_back,
            can_go_forward,
            is_filtered,
            state.show_hidden,
            active.sort_key,
            active.sort_asc,
            state.confirm_transfer,
            state.completion_sound,
        )
    });

    let Some((
        has_selection,
        actionable_count,
        is_single_file,
        is_single_archive,
        in_archive,
        in_virtual_net,
        opp_virtual_net,
        has_any_selectable,
        has_clipboard,
        has_parent,
        can_go_back,
        can_go_forward,
        is_filtered,
        show_hidden,
        sort_key,
        sort_asc,
        confirm_transfer,
        completion_sound,
    )) = summary
    else {
        return;
    };

    let has_actionable = actionable_count > 0;
    let is_single_actionable = actionable_count == 1;
    let can_modify_here = !in_virtual_net;
    let can_act_on_items = has_actionable && !in_virtual_net;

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

    set_enabled(IDM_FILE_OPEN, has_selection);
    set_enabled(
        IDM_FILE_RUN_ADMIN,
        is_single_file && !in_archive && !in_virtual_net,
    );
    set_enabled(IDM_FILE_NEW_FOLDER, can_modify_here);
    set_enabled(IDM_FILE_NEW_FILE, can_modify_here);
    set_enabled(IDM_FILE_RENAME, is_single_actionable && !in_virtual_net);
    set_enabled(IDM_FILE_DELETE_TRASH, can_act_on_items);
    set_enabled(IDM_FILE_DELETE_PERM, can_act_on_items);
    set_enabled(IDM_FILE_COPY_OPPOSITE, can_act_on_items && !opp_virtual_net);
    set_enabled(IDM_FILE_MOVE_OPPOSITE, can_act_on_items && !opp_virtual_net);
    set_enabled(IDM_FILE_SELECTION_INFO, can_act_on_items);
    set_enabled(
        IDM_FILE_PROPERTIES,
        is_single_actionable && !in_archive && !in_virtual_net,
    );

    set_enabled(IDM_EDIT_COPY, can_act_on_items);
    set_enabled(IDM_EDIT_CUT, can_act_on_items);
    set_enabled(IDM_EDIT_PASTE, has_clipboard && can_modify_here);
    set_enabled(IDM_EDIT_COPY_PATH, true);
    set_enabled(IDM_EDIT_SELECT_ALL, has_any_selectable);

    set_enabled(IDM_VIEW_PARENT, has_parent);
    set_enabled(IDM_VIEW_BACK, can_go_back);
    set_enabled(IDM_VIEW_FORWARD, can_go_forward);
    set_enabled(IDM_VIEW_CLEAR_FILTER, is_filtered);

    set_enabled(IDM_TOOL_POWERSHELL, can_modify_here);
    set_enabled(IDM_TOOL_CMD, can_modify_here);
    set_enabled(IDM_TOOL_ZIP_COMPRESS, can_act_on_items && !in_archive);
    set_enabled(
        IDM_TOOL_ZIP_EXTRACT,
        is_single_archive && !in_archive && !in_virtual_net,
    );

    set_checked(IDM_VIEW_SHOW_HIDDEN, show_hidden);
    set_checked(IDM_VIEW_SORT_NAME, sort_key == SortKey::Name);
    set_checked(IDM_VIEW_SORT_SIZE, sort_key == SortKey::Size);
    set_checked(IDM_VIEW_SORT_MODIFIED, sort_key == SortKey::Modified);
    set_checked(IDM_VIEW_SORT_EXT, sort_key == SortKey::Extension);
    set_checked(IDM_VIEW_SORT_ASC, sort_asc);
    set_checked(IDM_VIEW_SORT_DESC, !sort_asc);
    set_checked(IDM_TOOL_CONFIRM_TRANSFER, confirm_transfer);
    set_checked(IDM_TOOL_COMPLETION_SOUND, completion_sound);
}
