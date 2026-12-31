use std::path::PathBuf;

use super::super::dialogs::{
    HashDisplayEntry, prompt_input, run_with_progress_dialog, show_hash_dialog,
};
use super::super::ffi::*;
use super::super::helpers::*;
use super::super::state::{with_state, with_state_mut};
use super::archive::{ArchiveTaskSpec, run_archive_task};
use super::archive_transfer::run_archive_extract_step;
use super::{
    ProgressTotals, refresh_both_if_same, refresh_panes_with_affected, selected_single_entry,
};
use crate::fs;

fn ensure_writable_target(path: &std::path::Path, err_title: &str) -> bool {
    if fs::is_virtual_network_path(path) {
        show_error_dialog(
            err_title,
            "ネットワーク一覧やサーバー一覧ではこの操作は実行できません。共有フォルダを開いてから操作してください。",
        );
        return false;
    }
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

struct DeleteBatchReport {
    completed: usize,
    cancelled: bool,
    first_error: Option<String>,
}

fn build_delete_confirm_message(
    targets: &[(PathBuf, String, bool)],
    is_archive: bool,
    permanently: bool,
) -> String {
    if targets.len() == 1 {
        let (_, name, is_dir) = &targets[0];
        let item_type = if *is_dir {
            "フォルダ"
        } else {
            "ファイル"
        };
        if is_archive {
            format!("{item_type}「{name}」を書庫から削除しますか？\nこの操作は元に戻せません。")
        } else if permanently {
            format!("{item_type}「{name}」を完全に削除しますか？\nこの操作は元に戻せません。")
        } else {
            format!("{item_type}「{name}」をごみ箱へ移動しますか？")
        }
    } else {
        let count = targets.len();
        if is_archive {
            format!("選択した {count} 件の項目を書庫から削除しますか？\nこの操作は元に戻せません。")
        } else if permanently {
            format!("選択した {count} 件の項目を完全に削除しますか？\nこの操作は元に戻せません。")
        } else {
            format!("選択した {count} 件の項目をごみ箱へ移動しますか？")
        }
    }
}

fn choose_adjacent_focus_after_single_delete(names: &[&str], deleted_name: &str) -> Option<String> {
    let idx = names
        .iter()
        .position(|n| fs::components_equal_ignore_case(n, deleted_name))?;
    if idx + 1 < names.len() {
        Some(names[idx + 1].to_string())
    } else if idx > 0 {
        Some(names[idx - 1].to_string())
    } else {
        None
    }
}

fn execute_archive_delete(
    hwnd_main: HWND,
    loc: fs::ArchiveLocation,
    targets: &[(PathBuf, String, bool)],
    next_focus_name: Option<&str>,
) {
    let confirm_msg = build_delete_confirm_message(targets, true, true);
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
            select_name: next_focus_name,
            affected_paths: &[],
            success_notice: &format!("書庫から {count} 件を削除しました"),
            cancel_notice: "書庫内項目の削除をキャンセルしました",
            err_title: "書庫内項目の削除に失敗しました",
        },
        move |cancel, on_tick| fs::delete_from_archive(&arc_path, &inner_paths, cancel, on_tick),
    );
}

fn delete_targets_permanently(
    targets: &[(PathBuf, String, bool)],
    reporter: &super::super::dialogs::ProgressReporter,
    rep: &mut DeleteBatchReport,
) {
    let paths: Vec<PathBuf> = targets.iter().map(|(p, _, _)| p.clone()).collect();
    let totals = ProgressTotals::from_paths(&paths, reporter.cancel_flag());
    let mut done_items = 0usize;
    let mut done_bytes = 0u64;
    for (path, _, _) in targets {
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
                totals.report(reporter, "削除中", item_name, done_items, done_bytes);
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
}

fn delete_targets_to_recycle_bin(
    targets: &[(PathBuf, String, bool)],
    reporter: &super::super::dialogs::ProgressReporter,
    rep: &mut DeleteBatchReport,
) {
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

fn execute_local_delete(
    hwnd_main: HWND,
    targets: Vec<(PathBuf, String, bool)>,
    permanently: bool,
    next_focus_name: Option<&str>,
) {
    let has_unc = targets.iter().any(|(p, _, _)| fs::is_unc_share_path(p));
    let effective_permanently = permanently || has_unc;
    let confirm_msg = if !permanently && has_unc {
        let base = build_delete_confirm_message(&targets, false, true);
        format!("ネットワーク共有フォルダ上の項目はごみ箱へ移動できません。\n{base}")
    } else {
        build_delete_confirm_message(&targets, false, effective_permanently)
    };
    let title = if effective_permanently {
        "完全削除の確認"
    } else {
        "ごみ箱へ移動の確認"
    };
    if !ask_confirm_default_no_dialog(hwnd_main, title, &confirm_msg, effective_permanently) {
        return;
    }

    let progress_title = if effective_permanently {
        "完全削除を実行中"
    } else {
        "ごみ箱へ移動中"
    };
    let affected: Vec<PathBuf> = targets.iter().map(|(p, _, _)| p.clone()).collect();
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
            if effective_permanently {
                delete_targets_permanently(&targets, &reporter, &mut rep);
            } else {
                delete_targets_to_recycle_bin(&targets, &reporter, &mut rep);
            }
            rep
        },
    );

    let Some(report) = report else {
        return;
    };

    if report.completed > 0 || report.cancelled || report.first_error.is_some() {
        refresh_panes_with_affected(
            if report.completed > 0 {
                next_focus_name
            } else {
                None
            },
            &affected,
        );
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
        play_completion_sound();
        with_state_mut(|state| {
            state.set_status_notice(format!("{} 件を削除しました", report.completed));
        });
    }
}

pub(crate) fn action_delete(permanently: bool) {
    let cur_dir = with_state(|state| state.active_pane().current_path.clone());
    if cur_dir.as_deref().is_some_and(fs::is_virtual_network_path) {
        show_error_dialog(
            "削除不可",
            "ネットワーク一覧やサーバー一覧の項目は削除できません。",
        );
        return;
    }
    let Some((hwnd_main, archive_loc, targets, next_focus_name)) = with_state(|state| {
        let pane = state.active_pane();
        let items: Vec<(PathBuf, String, bool)> = pane
            .get_actionable_selected_entries()
            .into_iter()
            .map(|entry| (entry.path.clone(), entry.name.clone(), entry.is_dir))
            .collect();
        let next_focus = if items.len() == 1 {
            let names: Vec<&str> = pane.entries.iter().map(|e| e.name.as_str()).collect();
            choose_adjacent_focus_after_single_delete(&names, &items[0].1)
        } else {
            None
        };
        (state.hwnd_main, pane.archive_location(), items, next_focus)
    }) else {
        return;
    };

    if targets.is_empty() {
        return;
    }
    if !ensure_writable_target(&targets[0].0, "削除に失敗しました") {
        return;
    }

    if let Some(loc) = archive_loc {
        execute_archive_delete(hwnd_main, loc, &targets, next_focus_name.as_deref());
    } else {
        execute_local_delete(hwnd_main, targets, permanently, next_focus_name.as_deref());
    }
}

struct SingleEntryMeta {
    name: String,
    path: PathBuf,
    is_dir: bool,
    modified: String,
    attr: String,
}

fn format_selection_info_message(
    stats: &fs::SelectionStats,
    single_meta: Option<&SingleEntryMeta>,
    max_scan_items: usize,
) -> String {
    let total_size_str = fs::format_size(stats.total_bytes);
    let truncated_note = if stats.truncated {
        format!("\n※ 計測上限（{max_scan_items} 件）に達したため、以降の項目は未計上です。")
    } else {
        String::new()
    };

    if let Some(meta) = single_meta {
        let path_str = meta.path.to_string_lossy();
        if meta.is_dir {
            format!(
                "種類: フォルダ\n\
                名前: {}\n\
                パス: {path_str}\n\
                合計サイズ: {total_size_str} ({} バイト)\n\
                内訳: ファイル {} 件, サブフォルダ {} 件\n\
                更新日時: {}\n\
                属性: {}{truncated_note}",
                meta.name,
                stats.total_bytes,
                stats.nested_files,
                stats.nested_dirs,
                meta.modified,
                meta.attr
            )
        } else {
            format!(
                "種類: ファイル\n\
                名前: {}\n\
                パス: {path_str}\n\
                サイズ: {total_size_str} ({} バイト)\n\
                更新日時: {}\n\
                属性: {}",
                meta.name, stats.total_bytes, meta.modified, meta.attr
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
    }
}

pub(crate) fn action_show_selection_info() {
    const MAX_SCAN_ITEMS: usize = 50_000;

    if with_state(|state| state.active_pane().is_virtual_network()).unwrap_or(false) {
        show_info_dialog(
            "選択項目の詳細・合計サイズ",
            "ネットワーク一覧やサーバー一覧では詳細・合計サイズを集計できません。",
        );
        return;
    }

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
            Some(SingleEntryMeta {
                name: e.name.clone(),
                path: e.path.clone(),
                is_dir: e.is_dir,
                modified: e.modified_str.clone(),
                attr: e.attr_str.clone(),
            })
        } else {
            None
        };
        Some((state.hwnd_main, archive_loc, items, arc_items, single_meta))
    })
    .flatten();

    let Some((hwnd_main, archive_loc, items, arc_items, single_meta)) = info else {
        show_info_dialog("選択項目の詳細・合計サイズ", "項目が選択されていません。");
        return;
    };

    let needs_wait_dialog = archive_loc.is_some() || items.iter().any(|(_, is_dir, _)| *is_dir);
    let stats_result: Option<Result<fs::SelectionStats, String>> = if needs_wait_dialog {
        super::super::dialogs::run_cancellable_wait_dialog(
            hwnd_main,
            "詳細・合計サイズを集計中",
            "選択項目のファイル数と合計サイズを集計しています...",
            move |cancel| {
                if let Some(loc) = archive_loc {
                    match fs::calculate_archive_selection_stats_cancellable(
                        &loc,
                        &arc_items,
                        MAX_SCAN_ITEMS,
                        cancel,
                    ) {
                        Ok(Some(stats)) => Ok(stats),
                        Ok(None) => Err("キャンセルされました".to_string()),
                        Err(e) => Err(e),
                    }
                } else {
                    fs::calculate_selection_stats_cancellable(&items, MAX_SCAN_ITEMS, cancel)
                        .ok_or_else(|| "キャンセルされました".to_string())
                }
            },
        )
    } else {
        Some(Ok(fs::calculate_selection_stats(&items, MAX_SCAN_ITEMS)))
    };

    let stats = match stats_result {
        Some(Ok(s)) => s,
        Some(Err(e)) => {
            show_error_dialog("選択項目の詳細取得エラー", &e);
            return;
        }
        None => {
            with_state_mut(|state| {
                state.set_status_notice("選択項目の詳細集計をキャンセルしました");
            });
            return;
        }
    };

    let msg = format_selection_info_message(&stats, single_meta.as_ref(), MAX_SCAN_ITEMS);
    show_info_dialog("選択項目の詳細・合計サイズ", &msg);
}

struct HashTargetSpec {
    name: String,
    display_path: String,
    local_path: PathBuf,
    archive_inner_path: Option<String>,
    size: u64,
}

enum HashBatchOutcome {
    Completed(Vec<HashDisplayEntry>),
    Cancelled,
    Error(String),
}

fn compute_hash_batch(
    targets: &[HashTargetSpec],
    archive_path: Option<&std::path::Path>,
    reporter: &super::super::dialogs::ProgressReporter,
) -> HashBatchOutcome {
    let total_files = targets.len();
    let total_bytes: u64 = targets
        .iter()
        .fold(0u64, |acc, t| acc.saturating_add(t.size));
    let total_bytes_str = fs::format_size(total_bytes);

    let _temp_guard: Option<fs::TempDirGuard>;
    let resolved_paths: Vec<PathBuf> = if let Some(arc_path) = archive_path {
        let guard = match fs::TempDirGuard::new("p2f_hash_extract") {
            Ok(g) => g,
            Err(e) => return HashBatchOutcome::Error(e),
        };
        let inner_paths: Vec<String> = targets
            .iter()
            .filter_map(|t| t.archive_inner_path.clone())
            .collect();
        reporter.update(
            "書庫から対象ファイルを一時抽出しています...",
            &format!("0 / {total_files} 件"),
            0,
            1000,
        );
        let extract_detail = format!("書庫から対象ファイルを一時抽出中 ({total_files} 件)...");
        let extract_res = run_archive_extract_step(
            arc_path,
            &inner_paths,
            guard.path(),
            reporter,
            &extract_detail,
        );
        match extract_res {
            Ok(fs::ArchiveOutcome::Completed) => {}
            Ok(fs::ArchiveOutcome::Cancelled) => return HashBatchOutcome::Cancelled,
            Err(e) => return HashBatchOutcome::Error(e),
        }
        let mut paths = Vec::with_capacity(targets.len());
        for t in targets {
            let Some(ref inner) = t.archive_inner_path else {
                return HashBatchOutcome::Error(format!(
                    "書庫内パスの解決に失敗しました: {}",
                    t.name
                ));
            };
            let rel_os = inner.replace('/', "\\");
            let extracted = guard.path().join(rel_os);
            if !extracted.is_file() {
                return HashBatchOutcome::Error(format!(
                    "書庫から抽出したファイルが見つかりません: {}",
                    t.name
                ));
            }
            paths.push(extracted);
        }
        _temp_guard = Some(guard);
        paths
    } else {
        _temp_guard = None;
        targets.iter().map(|t| t.local_path.clone()).collect()
    };

    let mut results = Vec::with_capacity(targets.len());
    let mut done_bytes_before = 0u64;

    for (idx, (target, actual_path)) in targets.iter().zip(resolved_paths.iter()).enumerate() {
        if reporter.is_cancelled() {
            return HashBatchOutcome::Cancelled;
        }
        let file_index = idx + 1;
        let detail = format!("ハッシュ計算中: {}", target.name);
        let res = fs::compute_file_hashes_with_progress(
            actual_path,
            reporter.cancel_flag(),
            &mut |cur, file_total| {
                let overall_cur = done_bytes_before.saturating_add(cur);
                let overall_tot = total_bytes.max(done_bytes_before.saturating_add(file_total));
                let summary = if overall_tot > 0 {
                    format!(
                        "{file_index} / {total_files} 件 ({} / {})",
                        fs::format_size(overall_cur.min(overall_tot)),
                        if overall_tot == total_bytes {
                            total_bytes_str.clone()
                        } else {
                            fs::format_size(overall_tot)
                        }
                    )
                } else {
                    format!("{file_index} / {total_files} 件")
                };
                if overall_tot > 0 {
                    reporter.update(&detail, &summary, overall_cur, overall_tot);
                } else {
                    reporter.update(&detail, &summary, file_index as u64, total_files as u64);
                }
            },
        );
        match res {
            Ok(fs::HashOutcome::Completed(hashes)) => {
                done_bytes_before = done_bytes_before.saturating_add(hashes.bytes);
                results.push(HashDisplayEntry {
                    name: target.name.clone(),
                    display_path: target.display_path.clone(),
                    hashes,
                });
            }
            Ok(fs::HashOutcome::Cancelled) => return HashBatchOutcome::Cancelled,
            Err(e) => return HashBatchOutcome::Error(e),
        }
    }

    HashBatchOutcome::Completed(results)
}

fn collect_hash_targets(
    selected: &[&fs::FileEntry],
    archive_loc: Option<&fs::ArchiveLocation>,
) -> (Vec<HashTargetSpec>, usize) {
    let mut targets = Vec::new();
    let mut skipped_dirs = 0usize;
    for entry in selected {
        if entry.is_dir {
            skipped_dirs += 1;
            continue;
        }
        let archive_inner_path = archive_loc.map(|loc| loc.join_inner(&entry.name));
        targets.push(HashTargetSpec {
            name: entry.name.clone(),
            display_path: entry.path.to_string_lossy().into_owned(),
            local_path: entry.path.clone(),
            archive_inner_path,
            size: entry.size,
        });
    }
    (targets, skipped_dirs)
}

pub(crate) fn action_show_file_hashes() {
    if with_state(|state| state.active_pane().is_virtual_network()).unwrap_or(false) {
        show_info_dialog(
            "ハッシュ値の表示",
            "ネットワーク一覧やサーバー一覧ではハッシュ値を計算できません。共有フォルダ内のファイルを選択してください。",
        );
        return;
    }

    let selection = with_state(|state| {
        let pane = state.active_pane();
        let selected = pane.get_actionable_selected_entries();
        let archive_loc = pane.archive_location();
        let (targets, skipped_dirs) = collect_hash_targets(&selected, archive_loc.as_ref());
        (
            state.hwnd_main,
            archive_loc.map(|loc| loc.archive_path),
            targets,
            skipped_dirs,
        )
    });

    let Some((hwnd_main, archive_path, targets, skipped_dirs)) = selection else {
        return;
    };

    if targets.is_empty() {
        show_info_dialog(
            "ハッシュ値の表示",
            "ハッシュ値を計算するファイルを選択してください（フォルダは対象外です）。",
        );
        return;
    }

    let initial_detail = if targets.len() == 1 {
        format!("対象ファイル: {}", targets[0].name)
    } else {
        format!("対象ファイル: {} 件", targets.len())
    };
    let count = targets.len();

    let outcome = run_with_progress_dialog(
        hwnd_main,
        "ハッシュ値を計算中",
        &initial_detail,
        move |reporter| compute_hash_batch(&targets, archive_path.as_deref(), &reporter),
    );

    let Some(outcome) = outcome else {
        return;
    };

    match outcome {
        HashBatchOutcome::Completed(entries) => {
            play_completion_sound();
            with_state_mut(|state| {
                state.set_status_notice(format!("ハッシュ値を計算しました（{count} 件）"));
            });
            show_hash_dialog(hwnd_main, &entries, skipped_dirs);
        }
        HashBatchOutcome::Cancelled => {
            with_state_mut(|state| {
                state.set_status_notice("ハッシュ値の計算をキャンセルしました");
            });
        }
        HashBatchOutcome::Error(e) => {
            show_error_dialog("ハッシュ値の計算エラー", &e);
        }
    }
}

pub(crate) fn action_properties() {
    if with_state(|state| {
        let pane = state.active_pane();
        pane.is_virtual_network() || pane.is_in_archive()
    })
    .unwrap_or(false)
    {
        return;
    }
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
    if with_state(|state| {
        let pane = state.active_pane();
        pane.is_virtual_network() || pane.is_in_archive()
    })
    .unwrap_or(false)
    {
        return;
    }
    let Some((hwnd, path, _, _)) = selected_single_entry(true) else {
        return;
    };

    let verb = to_pcwstr("runas");
    let file = to_pcwstr(&path.to_string_lossy());
    let dir_w = super::super::wndproc::safe_shell_execute_dir(&path)
        .map(|p| to_pcwstr(&p.to_string_lossy()));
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

#[cfg(test)]
mod tests {
    use super::{SingleEntryMeta, build_delete_confirm_message, format_selection_info_message};
    use crate::fs::SelectionStats;
    use std::path::PathBuf;

    #[test]
    fn test_build_delete_confirm_message() {
        let single_file = vec![(PathBuf::from("C:\\a.txt"), "a.txt".to_string(), false)];
        let single_dir = vec![(PathBuf::from("C:\\dir"), "dir".to_string(), true)];
        let multi = vec![
            (PathBuf::from("C:\\a.txt"), "a.txt".to_string(), false),
            (PathBuf::from("C:\\dir"), "dir".to_string(), true),
        ];

        assert!(
            build_delete_confirm_message(&single_file, false, false)
                .contains("ファイル「a.txt」をごみ箱へ移動しますか？")
        );
        let perm = build_delete_confirm_message(&single_dir, false, true);
        assert!(perm.contains("フォルダ「dir」を完全に削除しますか？"));
        assert!(perm.contains("元に戻せません"));

        let arc = build_delete_confirm_message(&single_file, true, false);
        assert!(arc.contains("ファイル「a.txt」を書庫から削除しますか？"));
        assert!(arc.contains("元に戻せません"));

        assert!(
            build_delete_confirm_message(&multi, true, true)
                .contains("選択した 2 件の項目を書庫から削除しますか？")
        );
        assert!(
            build_delete_confirm_message(&multi, false, true)
                .contains("選択した 2 件の項目を完全に削除しますか？")
        );
        assert!(
            build_delete_confirm_message(&multi, false, false)
                .contains("選択した 2 件の項目をごみ箱へ移動しますか？")
        );
    }

    #[test]
    fn test_format_selection_info_message() {
        let file_meta = SingleEntryMeta {
            name: "note.txt".to_string(),
            path: PathBuf::from("C:\\Work\\note.txt"),
            is_dir: false,
            modified: "2026-12-02 10:00".to_string(),
            attr: "----A".to_string(),
        };
        let file_stats = SelectionStats {
            selected_files: 1,
            direct_bytes: 2048,
            total_bytes: 2048,
            ..SelectionStats::default()
        };
        let msg_file = format_selection_info_message(&file_stats, Some(&file_meta), 50_000);
        assert!(msg_file.contains("種類: ファイル"));
        assert!(msg_file.contains("2048 バイト"));

        let dir_meta = SingleEntryMeta {
            name: "docs".to_string(),
            path: PathBuf::from("C:\\Work\\docs"),
            is_dir: true,
            modified: "2026-12-02 10:00".to_string(),
            attr: "D----".to_string(),
        };
        let dir_stats = SelectionStats {
            selected_dirs: 1,
            nested_files: 10,
            nested_dirs: 2,
            total_bytes: 4096,
            truncated: true,
            ..SelectionStats::default()
        };
        let msg_dir = format_selection_info_message(&dir_stats, Some(&dir_meta), 50_000);
        assert!(msg_dir.contains("種類: フォルダ"));
        assert!(msg_dir.contains("計測上限（50000 件）"));

        let multi_stats = SelectionStats {
            selected_files: 3,
            total_bytes: 1024,
            ..SelectionStats::default()
        };
        let msg_multi = format_selection_info_message(&multi_stats, None, 50_000);
        assert!(msg_multi.contains("選択項目数: 3 件（すべてファイル）"));
    }

    #[test]
    fn test_collect_hash_targets_skips_dirs_and_resolves_archive_paths() {
        use super::collect_hash_targets;
        use crate::fs::{ArchiveLocation, FileEntry};

        let dir_entry = FileEntry {
            name: "sub".to_string(),
            path: PathBuf::from(r"C:\Work\sub"),
            is_dir: true,
            ..FileEntry::default()
        };
        let file_entry = FileEntry {
            name: "doc.txt".to_string(),
            path: PathBuf::from(r"C:\Work\doc.txt"),
            is_dir: false,
            size: 128,
            ..FileEntry::default()
        };

        // フォルダのみ選択
        let (targets, skipped) = collect_hash_targets(&[&dir_entry], None);
        assert!(targets.is_empty());
        assert_eq!(skipped, 1);

        // 混在選択（ローカル）
        let (targets, skipped) = collect_hash_targets(&[&dir_entry, &file_entry], None);
        assert_eq!(targets.len(), 1);
        assert_eq!(skipped, 1);
        assert_eq!(targets[0].name, "doc.txt");
        assert_eq!(targets[0].archive_inner_path, None);
        assert_eq!(targets[0].size, 128);

        // 書庫内サブフォルダ選択
        let loc = ArchiveLocation {
            archive_path: PathBuf::from(r"C:\Work\pack.zip"),
            inner_dir: "nested".to_string(),
        };
        let (targets, skipped) = collect_hash_targets(&[&file_entry], Some(&loc));
        assert_eq!(targets.len(), 1);
        assert_eq!(skipped, 0);
        assert_eq!(
            targets[0].archive_inner_path.as_deref(),
            Some("nested/doc.txt")
        );
    }

    #[test]
    fn test_choose_adjacent_focus_after_single_delete() {
        use super::choose_adjacent_focus_after_single_delete;

        let list = ["..", "a.txt", "b.txt", "c.txt"];
        // 中間要素の削除は次の行へ
        assert_eq!(
            choose_adjacent_focus_after_single_delete(&list, "a.txt").as_deref(),
            Some("b.txt")
        );
        // 末尾要素の削除は前の行へ
        assert_eq!(
            choose_adjacent_focus_after_single_delete(&list, "C.TXT").as_deref(),
            Some("b.txt")
        );
        // 最後の1件（先頭が ".."）なら ".." へ
        assert_eq!(
            choose_adjacent_focus_after_single_delete(&["..", "only.txt"], "only.txt").as_deref(),
            Some("..")
        );
        // 要素が1件だけなら None
        assert_eq!(
            choose_adjacent_focus_after_single_delete(&["only.txt"], "only.txt"),
            None
        );
    }
}
