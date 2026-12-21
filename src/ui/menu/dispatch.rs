use crate::fs::SortKey;

use super::super::actions;
use super::super::ffi::{DestroyWindow, HWND};
use super::super::pane::PaneSide;
use super::super::state::{with_state, with_state_mut};
use super::super::wndproc::handle_item_activated;
use super::defs::*;

pub(crate) fn handle_menu_command(hwnd_main: HWND, cmd_id: usize) {
    match cmd_id {
        IDM_FILE_OPEN => {
            let active_side = with_state(|state| state.active_side).unwrap_or(PaneSide::Left);
            handle_item_activated(active_side);
        }
        IDM_FILE_RUN_ADMIN => actions::action_run_as_admin(),
        IDM_FILE_NEW_FOLDER => actions::action_new_folder(),
        IDM_FILE_NEW_FILE => actions::action_new_file(),
        IDM_FILE_RENAME => actions::action_rename(),
        IDM_FILE_DELETE_TRASH => actions::action_delete(false),
        IDM_FILE_DELETE_PERM => actions::action_delete(true),
        IDM_FILE_COPY_OPPOSITE => actions::action_transfer_to_opposite(false),
        IDM_FILE_MOVE_OPPOSITE => actions::action_transfer_to_opposite(true),
        IDM_FILE_SELECTION_INFO => actions::action_show_selection_info(),
        IDM_FILE_PROPERTIES => actions::action_properties(),
        IDM_FILE_EXIT => unsafe {
            DestroyWindow(hwnd_main);
        },
        IDM_EDIT_COPY => actions::action_clipboard_copy(false),
        IDM_EDIT_CUT => actions::action_clipboard_copy(true),
        IDM_EDIT_PASTE => actions::action_paste(),
        IDM_EDIT_COPY_PATH => actions::action_copy_full_paths(),
        IDM_EDIT_SELECT_ALL => actions::action_select_all(),
        IDM_VIEW_PARENT => actions::action_go_parent(),
        IDM_VIEW_BACK => actions::action_go_back(),
        IDM_VIEW_FORWARD => actions::action_go_forward(),
        IDM_VIEW_DESKTOP => actions::action_go_desktop(),
        IDM_VIEW_USER_PROFILE => actions::action_go_user_profile(),
        IDM_VIEW_NETWORK => actions::action_go_network(),
        IDM_VIEW_FILTER => actions::action_filter_folder(),
        IDM_VIEW_CLEAR_FILTER => {
            let _ = actions::action_clear_filter_if_active();
        }
        IDM_VIEW_REFRESH => actions::action_refresh(),
        IDM_VIEW_ADDRESS => actions::action_focus_address(),
        IDM_VIEW_SYNC_OPPOSITE => actions::action_sync_opposite_pane(),
        IDM_VIEW_SWAP_PANES => actions::action_swap_panes(),
        IDM_VIEW_SORT_NAME => actions::action_set_sort(SortKey::Name),
        IDM_VIEW_SORT_SIZE => actions::action_set_sort(SortKey::Size),
        IDM_VIEW_SORT_MODIFIED => actions::action_set_sort(SortKey::Modified),
        IDM_VIEW_SORT_EXT => actions::action_set_sort(SortKey::Extension),
        IDM_VIEW_SORT_ASC => actions::action_set_sort_asc(true),
        IDM_VIEW_SORT_DESC => actions::action_set_sort_asc(false),
        IDM_VIEW_SHOW_HIDDEN => actions::action_toggle_show_hidden(),
        IDM_VIEW_SHOW_HASH => actions::action_show_file_hashes(),
        IDM_VIEW_LEFT_PANE => {
            with_state_mut(|state| {
                state.switch_to_side(PaneSide::Left);
            });
        }
        IDM_VIEW_RIGHT_PANE => {
            with_state_mut(|state| {
                state.switch_to_side(PaneSide::Right);
            });
        }
        IDM_VIEW_TOGGLE_PANE => {
            with_state_mut(|state| {
                state.toggle_active_pane();
            });
        }
        IDM_HELP_SHORTCUTS => actions::action_show_shortcuts(),
        IDM_HELP_PORTAL => actions::action_open_portal(),
        IDM_HELP_RELEASES => actions::action_open_releases(),
        IDM_HELP_ABOUT => actions::action_show_about(),
        IDM_TOOL_POWERSHELL => actions::action_open_powershell(),
        IDM_TOOL_CMD => actions::action_open_cmd(),
        IDM_TOOL_ZIP_COMPRESS => actions::action_zip_compress(),
        IDM_TOOL_ZIP_EXTRACT => actions::action_zip_extract(),
        IDM_TOOL_CONFIRM_TRANSFER => actions::action_toggle_confirm_transfer(),
        IDM_TOOL_COMPLETION_SOUND => actions::action_toggle_completion_sound(),
        IDM_POWER_SLEEP => actions::action_power_suspend(false),
        IDM_POWER_HIBERNATE => actions::action_power_suspend(true),
        IDM_POWER_LOCK => actions::action_power_lock(),
        IDM_POWER_SIGNOUT => actions::action_power_sign_out(),
        IDM_POWER_RESTART => actions::action_power_restart(),
        IDM_POWER_SHUTDOWN => actions::action_power_shutdown(),
        id @ IDM_DRIVE_BASE..=IDM_DRIVE_MAX => {
            if let Some(letter) = cmd_id_to_drive_letter(id) {
                actions::action_switch_drive(letter);
            }
        }
        IDM_BOOKMARK_ADD => actions::action_add_bookmark(),
        IDM_BOOKMARK_REMOVE_CURRENT => actions::action_remove_current_bookmark(),
        id @ IDM_BOOKMARK_JUMP_BASE..=IDM_BOOKMARK_JUMP_MAX => {
            actions::action_jump_bookmark(id - IDM_BOOKMARK_JUMP_BASE);
        }
        id @ IDM_BOOKMARK_DEL_BASE..=IDM_BOOKMARK_DEL_MAX => {
            actions::action_delete_bookmark(id - IDM_BOOKMARK_DEL_BASE);
        }
        _ => {}
    }
}
