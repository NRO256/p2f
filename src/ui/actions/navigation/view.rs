use super::super::super::dialogs::{prompt_filter_keyword, prompt_input};
use super::super::super::helpers::{play_completion_sound, show_error_dialog, show_info_dialog};
use super::super::super::pane::PaneSide;
use super::super::super::state::{AppState, with_state, with_state_mut};
use super::browse::navigate_to_path;
use crate::config::{default_bookmark_name, remove_bookmark_by_path, upsert_bookmark};
use crate::fs::{self, SortKey};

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

pub(crate) fn action_add_bookmark() {
    let info = with_state(|state| (state.hwnd_main, state.active_pane().current_path.clone()));
    let Some((hwnd_main, path)) = info else {
        return;
    };

    if fs::is_network_root(&path) {
        show_info_dialog(
            "ブックマークの追加",
            "ネットワーク一覧は「表示・移動」メニューの「ネットワーク」から開けるため、ブックマーク登録は不要です。",
        );
        return;
    }

    let default_name = default_bookmark_name(&path);
    let Some(input_name) = prompt_input(
        hwnd_main,
        "ブックマークの追加",
        "ブックマーク名を入力してください(&N):",
        &default_name,
        false,
    ) else {
        return;
    };

    let err = with_state_mut(|state| {
        let final_name = input_name.trim().to_string();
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
    state.active_pane().sync_sort_header();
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
