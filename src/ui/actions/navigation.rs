use std::path::{Path, PathBuf};

use super::super::dialogs::{prompt_filter_keyword, prompt_input};
use super::super::ffi::*;
use super::super::helpers::*;
use super::super::pane::PaneSide;
use super::super::state::{AppState, with_state, with_state_mut};
use crate::config::{default_bookmark_name, remove_bookmark_by_path, upsert_bookmark};
use crate::fs::SortKey;

pub(crate) fn action_go_parent() {
    let err_msg = with_state_mut(|state| {
        state.status_notice = None;
        let res = state.active_pane_mut().go_parent();
        state.update_title_and_status();
        res.err()
    })
    .flatten();
    if let Some(e) = err_msg {
        show_error_dialog("フォルダ移動エラー", &e);
    }
}

pub(crate) fn action_go_back() {
    let outcome = with_state_mut(|state| {
        state.status_notice = None;
        let res = state.active_pane_mut().go_back();
        state.update_title_and_status();
        res
    });
    if let Some(Err(e)) = outcome {
        show_error_dialog("履歴移動エラー", &e);
    }
}

pub(crate) fn action_go_forward() {
    let outcome = with_state_mut(|state| {
        state.status_notice = None;
        let res = state.active_pane_mut().go_forward();
        state.update_title_and_status();
        res
    });
    if let Some(Err(e)) = outcome {
        show_error_dialog("履歴移動エラー", &e);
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
    with_state_mut(|state| {
        state.status_notice = None;
        let _ = state.active_pane_mut().refresh();
        state.update_title_and_status();
    });
}

pub(crate) fn action_sync_opposite_pane() {
    let result = with_state_mut(|state| {
        let target_path = state.active_pane().current_path.clone();
        let res = state.opposite_pane_mut().load_directory(&target_path);
        if res.is_ok() {
            state.update_title();
            state.set_status_notice("反対ペインを現在のフォルダに同期しました");
        }
        res
    });

    match result {
        Some(Ok(())) => play_completion_sound(),
        Some(Err(e)) => show_error_dialog("ペイン同期エラー", &e),
        None => {}
    }
}

pub(crate) fn action_swap_panes() {
    let result = with_state_mut(|state| {
        let left_path = state.left_pane.current_path.clone();
        let right_path = state.right_pane.current_path.clone();
        // 両方のパスが読み込めることを先に検証してから双方を切り替え、片側失敗を防ぐ
        crate::fs::list_directory(&right_path)?;
        crate::fs::list_directory(&left_path)?;
        state.left_pane.load_directory(&right_path)?;
        if let Err(e) = state.right_pane.load_directory(&left_path) {
            let _ = state.left_pane.load_directory(&left_path);
            return Err(e);
        }
        state.active_pane().set_focus();
        state.update_title_and_status();
        state.set_status_notice("左右ペインのフォルダを入れ替えました");
        Ok::<(), String>(())
    });

    match result {
        Some(Ok(())) => play_completion_sound(),
        Some(Err(e)) => show_error_dialog("ペイン入れ替えエラー", &e),
        None => {}
    }
}

pub(crate) fn action_filter_folder() {
    let Some((hwnd_main, prev_query, initial_matched, total_count)) = with_state(|state| {
        let pane = state.active_pane();
        let total = pane.total_actionable_count();
        let matched = if pane.is_filtered() {
            pane.visible_actionable_count()
        } else {
            total
        };
        (state.hwnd_main, pane.filter_query.clone(), matched, total)
    }) else {
        return;
    };

    let on_change = Box::new(|query: &str| {
        with_state_mut(|state| {
            state.status_notice = None;
            state
                .active_pane_mut()
                .apply_filter(Some(query.to_string()));
            state.update_status();
            state.active_pane().visible_actionable_count()
        })
        .unwrap_or(0)
    });

    match prompt_filter_keyword(
        hwnd_main,
        prev_query.as_deref(),
        initial_matched,
        total_count,
        on_change,
    ) {
        Some(final_query) => {
            let trimmed = final_query.trim();
            if trimmed.is_empty() {
                with_state_mut(|state| {
                    state.active_pane_mut().apply_filter(None);
                    let count = state.active_pane().visible_actionable_count();
                    state.set_status_notice(format!("絞り込みを解除しました ({count} 項目)"));
                });
            } else {
                with_state_mut(|state| {
                    state
                        .active_pane_mut()
                        .apply_filter(Some(trimmed.to_string()));
                    let matched = state.active_pane().visible_actionable_count();
                    let total = state.active_pane().total_actionable_count();
                    state.set_status_notice(format!(
                        "絞込 \"{trimmed}\": {matched} / {total} 件 (Escで解除)"
                    ));
                });
            }
            play_completion_sound();
        }
        None => {
            with_state_mut(|state| {
                state.status_notice = None;
                state.active_pane_mut().apply_filter(prev_query);
                state.update_status();
            });
        }
    }
}

pub(crate) fn action_clear_filter_if_active() -> bool {
    let cleared = with_state_mut(|state| {
        if state.active_pane_mut().clear_filter() {
            let count = state.active_pane().visible_actionable_count();
            state.set_status_notice(format!("絞り込みを解除しました ({count} 項目)"));
            true
        } else {
            false
        }
    })
    .unwrap_or(false);

    if cleared {
        play_completion_sound();
    }
    cleared
}

pub(crate) fn action_focus_address() {
    with_state(|state| {
        focus_and_select_all(state.active_pane().hwnd_edit);
    });
}

fn navigate_to_path(target: &Path, err_title: &str) {
    let err_msg = with_state_mut(|state| {
        state.status_notice = None;
        let res = {
            let active = state.active_pane_mut();
            let r = active.load_directory(target);
            if r.is_ok() {
                active.set_focus();
            }
            r
        };
        state.update_title_and_status();
        res.err()
    })
    .flatten();

    if let Some(e) = err_msg {
        show_error_dialog(err_title, &e);
    }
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

pub(crate) fn action_add_bookmark() {
    let info = with_state(|state| (state.hwnd_main, state.active_pane().current_path.clone()));
    let Some((hwnd_main, path)) = info else {
        return;
    };

    let default_name = default_bookmark_name(&path);
    let Some(input_name) = prompt_input(
        hwnd_main,
        "ブックマークの追加",
        "ブックマーク名を入力してください:",
        &default_name,
        false,
    ) else {
        return;
    };

    let err = with_state_mut(|state| {
        let final_name = if input_name.trim().is_empty() {
            default_name.clone()
        } else {
            input_name.trim().to_string()
        };
        upsert_bookmark(&mut state.bookmarks, final_name.clone(), path.clone())?;
        state.to_config().save();
        state.set_status_notice(format!("ブックマーク「{final_name}」を登録しました"));
        Ok::<(), String>(())
    })
    .and_then(Result::err);

    if let Some(msg) = err {
        show_error_dialog("ブックマーク登録エラー", &msg);
    } else {
        play_completion_sound();
    }
}

pub(crate) fn action_remove_current_bookmark() {
    with_state_mut(|state| {
        let path = state.active_pane().current_path.clone();
        if remove_bookmark_by_path(&mut state.bookmarks, &path) {
            state.to_config().save();
            state.set_status_notice("現在のフォルダをブックマークから削除しました");
        }
    });
}

pub(crate) fn action_delete_bookmark(index: usize) {
    with_state_mut(|state| {
        if index < state.bookmarks.len() {
            let removed = state.bookmarks.remove(index);
            state.to_config().save();
            state.set_status_notice(format!("ブックマーク「{}」を削除しました", removed.name));
        }
    });
}

pub(crate) fn action_jump_bookmark(index: usize) {
    let bookmark = with_state(|state| state.bookmarks.get(index).map(|b| b.path.clone())).flatten();
    let Some(path) = bookmark else {
        with_state_mut(|state| {
            state.set_status_notice(format!("ブックマーク {} は未登録です", index + 1));
        });
        return;
    };
    navigate_to_path(&path, "ブックマーク移動エラー");
}

fn sort_key_label_ja(key: SortKey) -> &'static str {
    match key {
        SortKey::Name => "名前順",
        SortKey::Size => "サイズ順",
        SortKey::Modified => "更新日時順",
        SortKey::Extension => "拡張子順",
    }
}

fn apply_and_save_active_pane_sort(state: &mut AppState) {
    state.active_pane_mut().rebuild_visible_entries();
    state.to_config().save();
    let (sort_key, sort_asc) = {
        let pane = state.active_pane();
        (pane.sort_key, pane.sort_asc)
    };
    let dir = if sort_asc { "昇順" } else { "降順" };
    state.update_title_and_status();
    state.set_status_notice(format!(
        "{}の並び替え: {} ({dir})",
        state.active_side.name_ja(),
        sort_key_label_ja(sort_key)
    ));
}

pub(crate) fn action_set_sort(key: SortKey) {
    with_state_mut(|state| {
        let pane = state.active_pane_mut();
        if pane.sort_key == key {
            pane.sort_asc = !pane.sort_asc;
        } else {
            pane.sort_key = key;
            pane.sort_asc = true;
        }
        apply_and_save_active_pane_sort(state);
    });
}

pub(crate) fn action_set_sort_asc(asc: bool) {
    with_state_mut(|state| {
        state.active_pane_mut().sort_asc = asc;
        apply_and_save_active_pane_sort(state);
    });
}

pub(crate) fn action_click_column_sort(side: PaneSide, col_idx: i32) {
    let key = match col_idx {
        0 => SortKey::Name,
        1 => SortKey::Size,
        2 => SortKey::Modified,
        3 => SortKey::Extension,
        _ => return,
    };
    with_state_mut(|state| {
        state.set_active_side_without_list_focus(side);
    });
    action_set_sort(key);
}

pub(crate) fn action_toggle_show_hidden() {
    with_state_mut(|state| {
        state.show_hidden = !state.show_hidden;
        state.apply_show_hidden_to_panes(true);
        state.to_config().save();
        let msg = if state.show_hidden {
            "隠しファイルを表示します"
        } else {
            "隠しファイルを非表示にしました"
        };
        state.update_title_and_status();
        state.set_status_notice(msg);
    });
}
