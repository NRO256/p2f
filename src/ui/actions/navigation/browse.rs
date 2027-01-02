use std::path::{Path, PathBuf};

use super::super::super::ffi::*;
use super::super::super::helpers::{
    focus_and_select_all, from_wide_ptr, play_completion_sound, show_error_dialog,
};
use super::super::super::pane::PaneSide;
use super::super::super::state::{with_state, with_state_mut};
use super::network_load::{LoadOutcome, load_directory_outside_state, network_arrival_notice};
use crate::fs;

pub(crate) fn navigate_pane_to(
    side: PaneSide,
    target: &Path,
    err_title: &str,
    select_name_after: Option<String>,
    focus_list: bool,
) -> bool {
    let Some(hwnd_main) = with_state(|state| state.hwnd_main) else {
        return false;
    };

    match load_directory_outside_state(hwnd_main, target) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.status_notice = None;
                let pane = state.pane_mut(side);
                pane.last_entered_dir_name = select_name_after;
                pane.apply_loaded_directory(target, entries, disk_space, true);
                let visible = pane.visible_actionable_count();
                if focus_list {
                    pane.set_focus();
                }
                state.update_title_and_status();
                if let Some(notice) = network_arrival_notice(target, visible) {
                    state.set_status_notice(notice);
                }
            });
            true
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| {
                state.set_status_notice(notice);
            });
            false
        }
        LoadOutcome::Failed(err) => {
            show_error_dialog(err_title, &err);
            false
        }
    }
}

pub(crate) fn action_go_parent() {
    let info = with_state(|state| {
        let cur = &state.active_pane().current_path;
        let parent = fs::logical_parent_path(cur)?;
        let entry_name = fs::logical_entry_name(cur);
        Some((state.active_side, parent, entry_name))
    })
    .flatten();
    let Some((side, parent, entry_name)) = info else {
        return;
    };
    let _ = navigate_pane_to(side, &parent, "フォルダ移動エラー", entry_name, true);
}

pub(crate) fn action_go_back() {
    let info = with_state(|state| {
        let target = state.active_pane().peek_back_target()?;
        Some((state.hwnd_main, state.active_side, target))
    })
    .flatten();
    let Some((hwnd_main, side, target)) = info else {
        return;
    };

    match load_directory_outside_state(hwnd_main, &target) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.status_notice = None;
                state
                    .pane_mut(side)
                    .commit_go_back(&target, entries, disk_space);
                state.update_title_and_status();
            });
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
        }
        LoadOutcome::Failed(e) => {
            with_state_mut(|state| {
                state.pane_mut(side).discard_back_target(&target);
                state.update_title_and_status();
            });
            show_error_dialog("履歴移動エラー", &e);
        }
    }
}

pub(crate) fn action_go_forward() {
    let info = with_state(|state| {
        let target = state.active_pane().peek_forward_target()?;
        Some((state.hwnd_main, state.active_side, target))
    })
    .flatten();
    let Some((hwnd_main, side, target)) = info else {
        return;
    };

    match load_directory_outside_state(hwnd_main, &target) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.status_notice = None;
                state
                    .pane_mut(side)
                    .commit_go_forward(&target, entries, disk_space);
                state.update_title_and_status();
            });
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
        }
        LoadOutcome::Failed(e) => {
            with_state_mut(|state| {
                state.pane_mut(side).discard_forward_target(&target);
                state.update_title_and_status();
            });
            show_error_dialog("履歴移動エラー", &e);
        }
    }
}

pub(crate) fn action_toggle_mark_item() {
    with_state_mut(|state| {
        state.status_notice = None;
        state.active_pane_mut().toggle_select_and_advance();
        state.update_status();
    });
}

pub(crate) fn action_refresh() {
    let info = with_state(|state| {
        (
            state.hwnd_main,
            state.active_side,
            state.active_pane().current_path.clone(),
        )
    });
    let Some((hwnd_main, side, current_path)) = info else {
        return;
    };

    match load_directory_outside_state(hwnd_main, &current_path) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.status_notice = None;
                state.pane_mut(side).apply_loaded_directory(
                    &current_path,
                    entries,
                    disk_space,
                    false,
                );
                state.update_title_and_status();
            });
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
        }
        LoadOutcome::Failed(e) => show_error_dialog("更新エラー", &e),
    }
}

pub(crate) fn action_sync_opposite_pane() {
    let info = with_state(|state| {
        (
            state.hwnd_main,
            state.active_side.opposite(),
            state.active_pane().current_path.clone(),
        )
    });
    let Some((hwnd_main, opp_side, target_path)) = info else {
        return;
    };

    match load_directory_outside_state(hwnd_main, &target_path) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => {
            with_state_mut(|state| {
                state.pane_mut(opp_side).apply_loaded_directory(
                    &target_path,
                    entries,
                    disk_space,
                    true,
                );
                state.update_title();
                state.set_status_notice("反対ペインを現在のフォルダに同期しました");
            });
            play_completion_sound();
        }
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
        }
        LoadOutcome::Failed(e) => show_error_dialog("ペイン同期エラー", &e),
    }
}

pub(crate) fn action_swap_panes() {
    let info = with_state(|state| {
        (
            state.hwnd_main,
            state.left_pane.current_path.clone(),
            state.right_pane.current_path.clone(),
        )
    });
    let Some((hwnd_main, left_path, right_path)) = info else {
        return;
    };

    let (right_entries, right_space) = match load_directory_outside_state(hwnd_main, &right_path) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => (entries, disk_space),
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
            return;
        }
        LoadOutcome::Failed(e) => {
            show_error_dialog("ペイン入れ替えエラー", &e);
            return;
        }
    };

    let (left_entries, left_space) = match load_directory_outside_state(hwnd_main, &left_path) {
        LoadOutcome::Loaded {
            entries,
            disk_space,
        } => (entries, disk_space),
        LoadOutcome::Cancelled(notice) => {
            with_state_mut(|state| state.set_status_notice(notice));
            return;
        }
        LoadOutcome::Failed(e) => {
            show_error_dialog("ペイン入れ替えエラー", &e);
            return;
        }
    };

    with_state_mut(|state| {
        state
            .left_pane
            .apply_loaded_directory(&right_path, right_entries, right_space, true);
        state
            .right_pane
            .apply_loaded_directory(&left_path, left_entries, left_space, true);
        state.active_pane().set_focus();
        state.update_title_and_status();
        state.set_status_notice("左右ペインのフォルダを入れ替えました");
    });
    play_completion_sound();
}

pub(crate) fn action_focus_address() {
    with_state(|state| {
        focus_and_select_all(state.active_pane().hwnd_edit);
    });
}

pub(super) fn navigate_to_path(target: &Path, err_title: &str) {
    let Some(side) = with_state(|state| state.active_side) else {
        return;
    };
    let _ = navigate_pane_to(side, target, err_title, None, true);
}

fn get_known_folder_path(folder_id: &GUID) -> Option<PathBuf> {
    let mut raw_path: *mut u16 = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(folder_id, 0, 0, &raw mut raw_path) };
    if raw_path.is_null() {
        return None;
    }

    let result = if hr == 0 {
        let s = unsafe { from_wide_ptr(raw_path) };
        if s.is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    } else {
        None
    };

    unsafe {
        CoTaskMemFree(raw_path.cast());
    }
    result
}

pub(crate) fn action_switch_drive(letter: char) {
    let drive_root = PathBuf::from(format!("{letter}:\\"));
    navigate_to_path(&drive_root, "ドライブ移動エラー");
}

pub(crate) fn action_go_desktop() {
    if let Some(path) = get_known_folder_path(&FOLDERID_DESKTOP) {
        navigate_to_path(&path, "デスクトップ移動エラー");
    } else {
        show_error_dialog(
            "デスクトップ移動エラー",
            "デスクトップのパスを取得できませんでした。",
        );
    }
}

pub(crate) fn action_go_user_profile() {
    let path = get_known_folder_path(&FOLDERID_PROFILE)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from));
    if let Some(path) = path {
        navigate_to_path(&path, "ユーザーフォルダ移動エラー");
    } else {
        show_error_dialog(
            "ユーザーフォルダ移動エラー",
            "ユーザーフォルダのパスを取得できませんでした。",
        );
    }
}

pub(crate) fn action_go_network() {
    let path = PathBuf::from(fs::NETWORK_ROOT_STR);
    navigate_to_path(&path, "ネットワーク移動エラー");
}
