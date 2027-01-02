use super::super::super::dialogs::prompt_input;
use super::super::super::helpers::{play_completion_sound, show_error_dialog};
use super::super::super::state::{with_state, with_state_mut};
use super::super::archive::{ArchiveTaskSpec, run_archive_task};
use super::super::{refresh_both_if_same, refresh_panes_with_affected, selected_single_entry};
use super::{ensure_not_nested_archive_preview, ensure_writable_target};
use crate::fs;

pub(crate) fn action_rename() {
    let cur_dir = with_state(|state| state.active_pane().current_path.clone());
    if cur_dir.as_deref().is_some_and(fs::is_virtual_network_path) {
        show_error_dialog(
            "名前の変更に失敗しました",
            "ネットワーク一覧やサーバー一覧では名前を変更できません。",
        );
        return;
    }
    let Some((hwnd_main, old_path, old_name, is_dir)) = selected_single_entry(false) else {
        return;
    };
    if !ensure_not_nested_archive_preview(&old_path, "名前の変更に失敗しました") {
        return;
    }
    let archive_loc = with_state(|state| state.active_pane().archive_location()).flatten();

    let title = if is_dir {
        "フォルダ名の変更"
    } else {
        "ファイル名の変更"
    };

    if let Some(new_name) = prompt_input(
        hwnd_main,
        title,
        "新しい名前を入力してください(&N):",
        &old_name,
        !is_dir, // ファイルの場合は拡張子を除いた部分を初期選択
    ) {
        let trimmed_name = new_name.trim();
        if trimmed_name == old_name {
            return;
        }

        if let Some(loc) = archive_loc {
            let old_name_owned = old_name.clone();
            let new_name_owned = trimmed_name.to_string();
            let success_notice = format!("名前を「{trimmed_name}」に変更しました");
            run_archive_task(
                hwnd_main,
                ArchiveTaskSpec {
                    dlg_title: "書庫内の名前変更",
                    initial_detail: &format!("「{old_name}」の名前を変更中..."),
                    progress_detail: format!("「{old_name}」→「{trimmed_name}」へ変更中..."),
                    select_name: Some(trimmed_name),
                    affected_paths: &[],
                    success_notice: &success_notice,
                    cancel_notice: "書庫内の名前変更をキャンセルしました",
                    err_title: "名前の変更に失敗しました",
                },
                move |cancel, on_tick| {
                    fs::rename_in_archive_cancellable(
                        &loc,
                        &old_name_owned,
                        &new_name_owned,
                        cancel,
                        on_tick,
                    )
                },
            );
            return;
        }

        match fs::rename_entry(&old_path, trimmed_name).map(|_| ()) {
            Ok(()) => {
                let mut affected = vec![old_path.clone()];
                if let Some(parent) = old_path.parent() {
                    affected.push(parent.join(trimmed_name));
                }
                refresh_panes_with_affected(Some(trimmed_name), &affected);
                with_state_mut(|state| {
                    state.set_status_notice(format!("名前を「{trimmed_name}」に変更しました"));
                });
                play_completion_sound();
            }
            Err(e) => {
                show_error_dialog("名前の変更に失敗しました", &e);
            }
        }
    }
}

fn create_new_entry(
    title: &str,
    label: &str,
    default_name: &str,
    select_name_only: bool,
    err_title: &str,
    is_folder: bool,
) {
    let Some((hwnd_main, cur_dir)) =
        with_state(|state| (state.hwnd_main, state.active_pane().current_path.clone()))
    else {
        return;
    };
    if !ensure_writable_target(&cur_dir, err_title) {
        return;
    }
    let Some(name) = prompt_input(hwnd_main, title, label, default_name, select_name_only) else {
        return;
    };
    let trimmed_name = name.trim();

    if let Some(loc) = fs::parse_archive_location(&cur_dir) {
        let kind = if is_folder {
            "フォルダ"
        } else {
            "ファイル"
        };
        let name_owned = trimmed_name.to_string();
        let dlg_title = if is_folder {
            "書庫内にフォルダを作成中"
        } else {
            "書庫内にファイルを作成中"
        };
        let initial_detail = format!("{kind}「{trimmed_name}」を作成中...");
        let success_notice = format!("{kind}「{trimmed_name}」を作成しました");
        let cancel_notice = format!("書庫内の{kind}作成をキャンセルしました");
        run_archive_task(
            hwnd_main,
            ArchiveTaskSpec {
                dlg_title,
                initial_detail: &initial_detail,
                progress_detail: initial_detail.clone(),
                select_name: Some(trimmed_name),
                affected_paths: &[],
                success_notice: &success_notice,
                cancel_notice: &cancel_notice,
                err_title,
            },
            move |cancel, on_tick| {
                if is_folder {
                    fs::create_folder_in_archive_cancellable(&loc, &name_owned, cancel, on_tick)
                } else {
                    fs::create_empty_file_in_archive_cancellable(&loc, &name_owned, cancel, on_tick)
                }
            },
        );
        return;
    }

    let res = if is_folder {
        fs::create_folder(&cur_dir, trimmed_name)
    } else {
        fs::create_empty_file(&cur_dir, trimmed_name)
    };

    match res {
        Ok(_) => {
            refresh_both_if_same(Some(trimmed_name));
            let kind = if is_folder {
                "フォルダ"
            } else {
                "ファイル"
            };
            with_state_mut(|state| {
                state.set_status_notice(format!("{kind}「{trimmed_name}」を作成しました"));
            });
            play_completion_sound();
        }
        Err(e) => {
            show_error_dialog(err_title, &e);
        }
    }
}

pub(crate) fn action_new_folder() {
    create_new_entry(
        "新しいフォルダの作成",
        "フォルダ名を入力してください(&N):",
        "新しいフォルダー",
        false,
        "フォルダの作成に失敗しました",
        true,
    );
}

pub(crate) fn action_new_file() {
    create_new_entry(
        "新しいファイルの作成",
        "ファイル名を入力してください(&N):",
        "新規テキスト ドキュメント.txt",
        true,
        "ファイルの作成に失敗しました",
        false,
    );
}
