use std::path::PathBuf;

use super::super::dialogs::{prompt_input, run_with_progress_dialog};
use super::super::ffi::*;
use super::super::helpers::*;
use super::super::state::{with_state, with_state_mut};
use super::archive::{ArchiveTaskSpec, run_archive_task};
use super::{ProgressTotals, refresh_both_if_same, selected_single_entry};
use crate::fs;

fn ensure_writable_target(path: &std::path::Path, err_title: &str) -> bool {
    if fs::is_under_archive_preview_root(path) {
        show_error_dialog(
            err_title,
            "入れ子書庫（一時展開先）は読み取り専用のため変更できません。",
        );
        return false;
    }
    true
}

pub(crate) fn action_rename() {
    let Some((hwnd_main, old_path, old_name, is_dir)) = selected_single_entry(false) else {
        return;
    };
    if !ensure_writable_target(&old_path, "名前の変更に失敗しました") {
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
        if new_name == old_name {
            return;
        }

        let res = if let Some(loc) = archive_loc {
            fs::rename_in_archive(&loc, &old_name, &new_name)
        } else {
            fs::rename_entry(&old_path, &new_name).map(|_| ())
        };
        match res {
            Ok(()) => {
                refresh_both_if_same(Some(&new_name));
                beep();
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

    let res = if let Some(loc) = fs::parse_archive_location(&cur_dir) {
        if is_folder {
            fs::create_folder_in_archive(&loc, &name)
        } else {
            fs::create_empty_file_in_archive(&loc, &name)
        }
    } else if is_folder {
        fs::create_folder(&cur_dir, &name)
    } else {
        fs::create_empty_file(&cur_dir, &name)
    };

    match res {
        Ok(_) => {
            refresh_both_if_same(Some(&name));
            beep();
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

struct DeleteBatchReport {
    completed: usize,
    cancelled: bool,
    first_error: Option<String>,
}

pub(crate) fn action_delete(permanently: bool) {
    let (hwnd_main, archive_loc, targets): (
        HWND,
        Option<fs::ArchiveLocation>,
        Vec<(PathBuf, String, bool)>,
    ) = with_state(|state| {
        let pane = state.active_pane();
        let items = pane
            .get_actionable_selected_entries()
            .into_iter()
            .map(|entry| (entry.path.clone(), entry.name.clone(), entry.is_dir))
            .collect();
        (state.hwnd_main, pane.archive_location(), items)
    })
    .unwrap_or((0, None, Vec::new()));

    if targets.is_empty() {
        return;
    }
    if !ensure_writable_target(&targets[0].0, "削除に失敗しました") {
        return;
    }

    if let Some(loc) = archive_loc {
        let confirm_msg = if targets.len() == 1 {
            let (_, name, is_dir) = &targets[0];
            let item_type = if *is_dir {
                "フォルダ"
            } else {
                "ファイル"
            };
            format!("{item_type}「{name}」を書庫から削除しますか？\nこの操作は元に戻せません。")
        } else {
            format!(
                "選択した {} 件の項目を書庫から削除しますか？\nこの操作は元に戻せません。",
                targets.len()
            )
        };
        if !ask_confirm_default_no_dialog(hwnd_main, "書庫内項目の削除確認", &confirm_msg, true)
        {
            return;
        }
        let inner_paths: Vec<String> = targets
            .iter()
            .map(|(_, name, _)| loc.join_inner(name))
            .collect();
        let count = inner_paths.len();
        let arc_path = loc.archive_path;
        let arc_name = arc_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "書庫".to_string());
        run_archive_task(
            hwnd_main,
            ArchiveTaskSpec {
                dlg_title: "書庫内項目の削除を実行中",
                initial_detail: &format!("対象書庫: {arc_name}"),
                progress_detail: format!("{arc_name} から {count} 件を削除中..."),
                select_name: None,
                success_notice: &format!("書庫から {count} 件を削除しました"),
                cancel_notice: "書庫内項目の削除をキャンセルしました",
                err_title: "書庫内項目の削除に失敗しました",
            },
            move |cancel, on_tick| {
                fs::delete_from_archive(&arc_path, &inner_paths, cancel, on_tick)
            },
        );
        return;
    }

    let confirm_msg = if targets.len() == 1 {
        let (_, name, is_dir) = &targets[0];
        let item_type = if *is_dir {
            "フォルダ"
        } else {
            "ファイル"
        };
        if permanently {
            format!("{item_type}「{name}」を完全に削除しますか？\nこの操作は元に戻せません。")
        } else {
            format!("{item_type}「{name}」をごみ箱へ移動しますか？")
        }
    } else {
        let count = targets.len();
        if permanently {
            format!("選択した {count} 件の項目を完全に削除しますか？\nこの操作は元に戻せません。")
        } else {
            format!("選択した {count} 件の項目をごみ箱へ移動しますか？")
        }
    };

    let title = if permanently {
        "完全削除の確認"
    } else {
        "ごみ箱へ移動の確認"
    };

    if !ask_confirm_default_no_dialog(hwnd_main, title, &confirm_msg, permanently) {
        return;
    }

    let progress_title = if permanently {
        "完全削除を実行中"
    } else {
        "ごみ箱へ移動中"
    };
    let report = run_with_progress_dialog(
        hwnd_main,
        progress_title,
        "削除対象を確認しています...",
        move |reporter| {
            let mut rep = DeleteBatchReport {
                completed: 0,
                cancelled: false,
                first_error: None,
            };

            if permanently {
                let paths: Vec<PathBuf> = targets.iter().map(|(p, _, _)| p.clone()).collect();
                let totals = ProgressTotals::from_paths(&paths, reporter.cancel_flag());
                let mut done_items = 0usize;
                let mut done_bytes = 0u64;
                for (path, _, _) in &targets {
                    if reporter.is_cancelled() {
                        rep.cancelled = true;
                        break;
                    }
                    let res = fs::delete_permanently_with_progress(
                        path,
                        reporter.cancel_flag(),
                        &mut |item_name, delta_bytes, delta_items| {
                            done_items += delta_items;
                            done_bytes = done_bytes.saturating_add(delta_bytes);
                            totals.report(&reporter, "削除中", item_name, done_items, done_bytes);
                        },
                    );
                    match res {
                        Ok(true) => rep.completed += 1,
                        Ok(false) => {
                            rep.cancelled = true;
                            break;
                        }
                        Err(e) => {
                            rep.first_error = Some(e);
                            break;
                        }
                    }
                }
            } else {
                let total = targets.len() as u64;
                for (idx, (path, name, _)) in targets.iter().enumerate() {
                    if reporter.is_cancelled() {
                        rep.cancelled = true;
                        break;
                    }
                    reporter.update(
                        &format!("ごみ箱へ移動中: {name}"),
                        &format!("{idx} / {total} 件"),
                        idx as u64,
                        total.max(1),
                    );
                    match fs::delete_to_recycle_bin(path) {
                        Ok(()) => rep.completed += 1,
                        Err(e) => {
                            rep.first_error = Some(e);
                            break;
                        }
                    }
                    reporter.update(
                        &format!("ごみ箱へ移動中: {name}"),
                        &format!("{} / {total} 件", idx + 1),
                        (idx + 1) as u64,
                        total.max(1),
                    );
                }
            }
            rep
        },
    );

    let Some(report) = report else {
        return;
    };

    if report.completed > 0 || report.cancelled {
        refresh_both_if_same(None);
    }

    if let Some(e) = report.first_error {
        show_error_dialog("削除に失敗しました", &e);
    } else if report.cancelled {
        with_state_mut(|state| {
            state.set_status_notice(format!(
                "削除をキャンセルしました（完了: {} 件）",
                report.completed
            ));
        });
    } else if report.completed > 0 {
        beep();
        with_state_mut(|state| {
            state.set_status_notice(format!("{} 件を削除しました", report.completed));
        });
    }
}

pub(crate) fn action_show_selection_info() {
    const MAX_SCAN_ITEMS: usize = 50_000;

    let info = with_state(|state| {
        let pane = state.active_pane();
        let selected = pane.get_actionable_selected_entries();
        if selected.is_empty() {
            return None;
        }
        let archive_loc = pane.archive_location();
        let items: Vec<(PathBuf, bool, u64)> = selected
            .iter()
            .map(|e| (e.path.clone(), e.is_dir, e.size))
            .collect();
        let arc_items: Vec<(String, bool, u64)> = selected
            .iter()
            .map(|e| (e.name.clone(), e.is_dir, e.size))
            .collect();
        let single_meta = if selected.len() == 1 {
            let e = selected[0];
            Some((
                e.name.clone(),
                e.path.clone(),
                e.is_dir,
                e.modified_str.clone(),
                e.attr_str.clone(),
            ))
        } else {
            None
        };
        Some((archive_loc, items, arc_items, single_meta))
    })
    .flatten();

    let Some((archive_loc, items, arc_items, single_meta)) = info else {
        show_info_dialog("選択項目の詳細・合計サイズ", "項目が選択されていません。");
        return;
    };

    let stats = if let Some(loc) = archive_loc {
        match fs::calculate_archive_selection_stats(&loc, &arc_items, MAX_SCAN_ITEMS) {
            Ok(s) => s,
            Err(e) => {
                show_error_dialog("選択項目の詳細取得エラー", &e);
                return;
            }
        }
    } else {
        fs::calculate_selection_stats(&items, MAX_SCAN_ITEMS)
    };
    let total_size_str = fs::format_size(stats.total_bytes);
    let truncated_note = if stats.truncated {
        format!("\n※ 計測上限（{MAX_SCAN_ITEMS} 件）に達したため、以降の項目は未計上です。")
    } else {
        String::new()
    };

    let msg = if let Some((name, path, is_dir, modified, attr)) = single_meta {
        let path_str = path.to_string_lossy();
        if is_dir {
            format!(
                "種類: フォルダ\n\
                名前: {name}\n\
                パス: {path_str}\n\
                合計サイズ: {total_size_str} ({} バイト)\n\
                内訳: ファイル {} 件, サブフォルダ {} 件\n\
                更新日時: {modified}\n\
                属性: {attr}{truncated_note}",
                stats.total_bytes, stats.nested_files, stats.nested_dirs
            )
        } else {
            format!(
                "種類: ファイル\n\
                名前: {name}\n\
                パス: {path_str}\n\
                サイズ: {total_size_str} ({} バイト)\n\
                更新日時: {modified}\n\
                属性: {attr}",
                stats.total_bytes
            )
        }
    } else if stats.selected_dirs > 0 {
        let direct_size_str = fs::format_size(stats.direct_bytes);
        format!(
            "選択項目数: {} 件（ファイル {} 件, フォルダ {} 件）\n\
            選択ファイルの合計: {direct_size_str} ({} バイト)\n\
            フォルダ配下を含む合計サイズ: {total_size_str} ({} バイト)\n\
            配下の内訳: ファイル {} 件, サブフォルダ {} 件{truncated_note}",
            stats.selected_files + stats.selected_dirs,
            stats.selected_files,
            stats.selected_dirs,
            stats.direct_bytes,
            stats.total_bytes,
            stats.nested_files,
            stats.nested_dirs
        )
    } else {
        format!(
            "選択項目数: {} 件（すべてファイル）\n\
            合計サイズ: {total_size_str} ({} バイト)",
            stats.selected_files, stats.total_bytes
        )
    };

    show_info_dialog("選択項目の詳細・合計サイズ", &msg);
}

pub(crate) fn action_properties() {
    let Some((hwnd, path, _, _)) = selected_single_entry(false) else {
        return;
    };

    let verb = to_pcwstr("properties");
    let file = to_pcwstr(&path.to_string_lossy());
    let mut sei = SHELLEXECUTEINFOW {
        fMask: SEE_MASK_INVOKEIDLIST,
        hwnd,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };

    unsafe {
        if ShellExecuteExW(&raw mut sei) == 0 {
            show_error_dialog("プロパティ表示エラー", "プロパティを開けませんでした。");
        }
    }
}

pub(crate) fn action_run_as_admin() {
    let Some((hwnd, path, _, _)) = selected_single_entry(true) else {
        return;
    };

    let verb = to_pcwstr("runas");
    let file = to_pcwstr(&path.to_string_lossy());
    let dir_w = path.parent().map(|p| to_pcwstr(&p.to_string_lossy()));
    let dir_ptr = dir_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());

    let mut sei = SHELLEXECUTEINFOW {
        hwnd,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpDirectory: dir_ptr,
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };

    unsafe {
        if ShellExecuteExW(&raw mut sei) == 0 {
            let err = GetLastError();
            if err != ERROR_CANCELLED {
                show_error_dialog(
                    "管理者として実行エラー",
                    &format!("管理者権限で実行できませんでした。\n(コード: {err})"),
                );
            }
        }
    }
}
