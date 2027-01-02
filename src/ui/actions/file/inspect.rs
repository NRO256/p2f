use std::path::{Path, PathBuf};

use super::super::super::dialogs::{
    HashDisplayEntry, ProgressReporter, run_cancellable_wait_dialog, run_with_progress_dialog,
    show_hash_dialog,
};
use super::super::super::ffi::*;
use super::super::super::helpers::{
    play_completion_sound, show_error_dialog, show_info_dialog, to_pcwstr,
};
use super::super::super::state::{with_state, with_state_mut};
use super::super::archive_transfer::run_archive_extract_step;
use super::super::selected_single_entry;
use crate::fs;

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
        run_cancellable_wait_dialog(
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
    archive_path: Option<&Path>,
    reporter: &ProgressReporter,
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
    let dir_w = super::super::super::wndproc::safe_shell_execute_dir(&path)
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
    use std::path::PathBuf;

    use super::{SingleEntryMeta, collect_hash_targets, format_selection_info_message};
    use crate::fs::{ArchiveLocation, FileEntry, SelectionStats};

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
}
