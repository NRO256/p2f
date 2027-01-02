use std::path::{Path, PathBuf};

use super::super::dialogs::run_with_progress_dialog;
use super::super::ffi::HWND;
use super::super::helpers::*;
use super::super::state::{with_state, with_state_mut};
use super::archive_transfer::{execute_local_to_archive_transfer, run_archive_extract_step};
use super::transfer::{
    TransferNoticeLabels, execute_transfer_batch, finalize_transfer_report,
    guard_local_to_archive_add,
};
use super::{
    ArchiveTaskResult, WriteBlockReason, check_path_writable, classify_archive_task_result,
    refresh_panes_with_affected,
};
use crate::fs;

fn find_clip_stage_root(paths: &[PathBuf]) -> Option<PathBuf> {
    let temp_root = std::env::temp_dir();
    let prefix = format!("p2f_clip_{}_", std::process::id());
    for p in paths {
        for anc in p.ancestors() {
            if anc
                .parent()
                .is_some_and(|par| fs::paths_equal_ignore_case(par, &temp_root))
                && anc
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
            {
                return Some(anc.to_path_buf());
            }
        }
    }
    None
}

fn cleanup_prev_clip_stage(prev_paths: &[PathBuf], new_stage: Option<&Path>) {
    if let Some(old_stage) = find_clip_stage_root(prev_paths)
        && new_stage.is_none_or(|n| !fs::paths_equal_ignore_case(&old_stage, n))
    {
        let _ = fs::remove_dir_all_safely(&old_stage);
    }
}

fn copy_archive_entries_to_clipboard(
    hwnd_main: HWND,
    loc: fs::ArchiveLocation,
    names: &[String],
    is_cut: bool,
) {
    if is_cut && fs::is_under_archive_preview_root(&loc.archive_path) {
        show_error_dialog(
            "切り取り不可",
            "入れ子書庫（一時展開先）は読み取り専用のため切り取りできません。コピーのみ利用できます。",
        );
        return;
    }
    let stage_guard = match fs::TempDirGuard::new("p2f_clip") {
        Ok(g) => g,
        Err(e) => {
            show_error_dialog("クリップボードエラー", &e);
            return;
        }
    };
    let stage_dir = stage_guard.path().to_path_buf();
    let inner_paths: Vec<String> = names.iter().map(|n| loc.join_inner(n)).collect();
    let arc_path = loc.archive_path.clone();
    let inner_clone = inner_paths.clone();
    let stage_clone = stage_dir.clone();

    let ext_res = run_with_progress_dialog(
        hwnd_main,
        "クリップボード用に抽出中",
        "書庫から選択項目を一時フォルダへ抽出しています...",
        move |reporter| {
            run_archive_extract_step(
                &arc_path,
                &inner_clone,
                &stage_clone,
                &reporter,
                "クリップボード用抽出中...",
            )
        },
    );
    match classify_archive_task_result(ext_res) {
        ArchiveTaskResult::Completed => {}
        ArchiveTaskResult::Cancelled | ArchiveTaskResult::DialogFailed => {
            with_state_mut(|state| {
                state.set_status_notice("クリップボード操作をキャンセルしました");
            });
            return;
        }
        ArchiveTaskResult::Failed(e) => {
            show_error_dialog("クリップボードエラー", &e);
            return;
        }
    }

    let temp_base = loc.temp_extract_base(&stage_dir);
    let extracted_paths: Vec<PathBuf> = names
        .iter()
        .map(|n| temp_base.join(n))
        .filter(|p| p.exists())
        .collect();
    if extracted_paths.is_empty() {
        show_error_dialog(
            "クリップボードエラー",
            "書庫から項目を抽出できませんでした。",
        );
        return;
    }

    match copy_files_to_clipboard(hwnd_main, &extracted_paths, is_cut) {
        Ok(()) => {
            let kept_stage = stage_guard.into_path();
            let mut prev_paths = Vec::new();
            with_state_mut(|state| {
                let count = extracted_paths.len();
                prev_paths = std::mem::replace(&mut state.clipboard.paths, extracted_paths);
                state.clipboard.archive_cut_source = if is_cut {
                    Some((loc.archive_path, inner_paths))
                } else {
                    None
                };
                let op = if is_cut { "切り取り" } else { "コピー" };
                state
                    .set_status_notice(format!("{count} 件を書庫からクリップボードへ{op}しました"));
            });
            cleanup_prev_clip_stage(&prev_paths, Some(&kept_stage));
            play_completion_sound();
        }
        Err(e) => {
            show_error_dialog("クリップボードエラー", &e);
        }
    }
}

fn copy_local_entries_to_clipboard(hwnd_main: HWND, paths: Vec<PathBuf>, is_cut: bool) {
    match copy_files_to_clipboard(hwnd_main, &paths, is_cut) {
        Ok(()) => {
            let mut prev_paths = Vec::new();
            with_state_mut(|state| {
                let count = paths.len();
                prev_paths = std::mem::replace(&mut state.clipboard.paths, paths);
                state.clipboard.archive_cut_source = None;
                let op = if is_cut { "切り取り" } else { "コピー" };
                state.set_status_notice(format!("{count} 件をクリップボードへ{op}しました"));
            });
            cleanup_prev_clip_stage(&prev_paths, None);
            play_completion_sound();
        }
        Err(e) => show_error_dialog("クリップボードエラー", &e),
    }
}

pub(crate) fn action_clipboard_copy(is_cut: bool) {
    let copy_req = with_state(|state| {
        let pane = state.active_pane();
        if pane.is_virtual_network() {
            return None;
        }
        let entries = pane.get_actionable_selected_entries();
        if entries.is_empty() {
            None
        } else {
            let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
            let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
            Some((state.hwnd_main, pane.archive_location(), paths, names))
        }
    })
    .flatten();

    let Some((hwnd_main, archive_loc, paths, names)) = copy_req else {
        return;
    };

    if let Some(loc) = archive_loc {
        copy_archive_entries_to_clipboard(hwnd_main, loc, &names, is_cut);
    } else {
        copy_local_entries_to_clipboard(hwnd_main, paths, is_cut);
    }
}

fn collect_transfer_items(src_paths: &[PathBuf]) -> Vec<(PathBuf, String)> {
    src_paths
        .iter()
        .filter_map(|p| {
            p.file_name()
                .map(|n| (p.clone(), n.to_string_lossy().into_owned()))
        })
        .collect()
}

pub(crate) fn action_select_all() {
    with_state(|state| {
        state.active_pane().select_all();
        state.update_status();
    });
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ArchiveCutDeleteStatus {
    Completed,
    Cancelled,
    Failed(String),
}

fn classify_archive_cut_delete_result(
    res: Option<Result<fs::ArchiveOutcome, String>>,
) -> ArchiveCutDeleteStatus {
    match classify_archive_task_result(res) {
        ArchiveTaskResult::Completed => ArchiveCutDeleteStatus::Completed,
        ArchiveTaskResult::Cancelled | ArchiveTaskResult::DialogFailed => {
            ArchiveCutDeleteStatus::Cancelled
        }
        ArchiveTaskResult::Failed(e) => ArchiveCutDeleteStatus::Failed(e),
    }
}

fn check_archive_cut_to_archive_guard(
    src_archive_path: &Path,
    src_inner_paths: &[String],
    dst_loc: &fs::ArchiveLocation,
) -> Result<(), &'static str> {
    if !fs::paths_equal_ignore_case(src_archive_path, &dst_loc.archive_path) {
        return Ok(());
    }
    let dst_inner_norm = dst_loc.inner_dir.trim_matches('/');
    for rel in src_inner_paths {
        let rel_norm = rel.trim_matches('/');
        let src_parent = rel_norm.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
        if fs::components_equal_ignore_case(src_parent, dst_inner_norm) {
            return Err("同一フォルダへの移動はできません。");
        }
        if !rel_norm.is_empty() && fs::archive_rel_is_same_or_descendant(rel_norm, dst_inner_norm) {
            return Err("自分自身またはそのサブフォルダへ移動することはできません。");
        }
    }
    Ok(())
}

fn clear_cut_clipboard_state(hwnd_main: HWND) {
    let mut prev_paths = Vec::new();
    with_state_mut(|state| {
        prev_paths = std::mem::take(&mut state.clipboard.paths);
        state.clipboard.archive_cut_source = None;
    });
    cleanup_prev_clip_stage(&prev_paths, None);
    clear_clipboard(hwnd_main);
}

fn find_matching_archive_cut(
    is_cut: bool,
    src_paths: &[PathBuf],
) -> Option<(PathBuf, Vec<String>)> {
    if !is_cut {
        return None;
    }
    with_state(|state| {
        if let Some(ref arc_src) = state.clipboard.archive_cut_source
            && state.clipboard.paths.len() == src_paths.len()
            && state
                .clipboard
                .paths
                .iter()
                .zip(src_paths.iter())
                .all(|(a, b)| fs::paths_equal_ignore_case(a, b))
        {
            Some(arc_src.clone())
        } else {
            None
        }
    })
    .flatten()
}

fn delete_cut_items_from_source_archive(
    hwnd_main: HWND,
    src_arc_path: PathBuf,
    inner_paths: Vec<String>,
    last_completed_name: Option<&str>,
    paste_affected: &mut Vec<PathBuf>,
) -> bool {
    let src_arc_for_refresh = src_arc_path.clone();
    let arc_name = src_arc_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "書庫".to_string());
    let del_res = run_with_progress_dialog(
        hwnd_main,
        "切り取り元書庫を更新中",
        &format!("{arc_name} から移動済み項目を削除しています..."),
        move |reporter| {
            fs::delete_from_archive(
                &src_arc_path,
                &inner_paths,
                reporter.cancel_flag(),
                &mut |_| {},
            )
        },
    );
    paste_affected.push(src_arc_for_refresh);
    refresh_panes_with_affected(last_completed_name, paste_affected);
    match classify_archive_cut_delete_result(del_res) {
        ArchiveCutDeleteStatus::Completed => true,
        ArchiveCutDeleteStatus::Cancelled => {
            clear_cut_clipboard_state(hwnd_main);
            with_state_mut(|state| {
                state.set_status_notice(
                    "貼り付けは完了しましたが、元書庫からの削除をキャンセルしました",
                );
            });
            false
        }
        ArchiveCutDeleteStatus::Failed(e) => {
            clear_cut_clipboard_state(hwnd_main);
            show_error_dialog("切り取り元書庫の更新エラー", &e);
            false
        }
    }
}

pub(crate) fn action_paste() {
    let target_info =
        with_state(|state| (state.hwnd_main, state.active_pane().current_path.clone()));
    let Some((hwnd_main, dst_dir)) = target_info else {
        return;
    };

    match check_path_writable(&dst_dir) {
        Ok(()) => {}
        Err(WriteBlockReason::VirtualNetwork) => {
            show_error_dialog(
                "貼り付け不可",
                "ネットワーク一覧やサーバー一覧へは貼り付けできません。共有フォルダを開いてから操作してください。",
            );
            return;
        }
        Err(WriteBlockReason::NestedArchivePreview) => {
            show_error_dialog(
                "貼り付け不可",
                "入れ子書庫（一時展開先）は読み取り専用のため貼り付けできません。",
            );
            return;
        }
    }

    let Some((src_paths, is_cut)) = read_files_from_clipboard(hwnd_main) else {
        return;
    };

    let items = collect_transfer_items(&src_paths);
    if items.is_empty() {
        return;
    }

    let matching_archive_cut = find_matching_archive_cut(is_cut, &src_paths);

    let dst_archive_loc = fs::parse_archive_location(&dst_dir);
    let dst_is_archive = dst_archive_loc.is_some();

    let report = if let Some(dst_loc) = dst_archive_loc {
        if !guard_local_to_archive_add(&items, &dst_loc, "貼り付けエラー") {
            return;
        }
        if let Some((ref src_arc_path, ref inner_paths)) = matching_archive_cut
            && let Err(msg) =
                check_archive_cut_to_archive_guard(src_arc_path, inner_paths, &dst_loc)
        {
            show_error_dialog("貼り付けエラー", msg);
            return;
        }
        let local_move = is_cut && matching_archive_cut.is_none();
        execute_local_to_archive_transfer(hwnd_main, &items, &dst_loc, local_move)
    } else {
        execute_transfer_batch(hwnd_main, &items, &dst_dir, is_cut)
    };

    let local_cut_sources: &[PathBuf] = if is_cut && matching_archive_cut.is_none() {
        &src_paths
    } else {
        &[]
    };
    let mut paste_affected: Vec<PathBuf> = local_cut_sources.to_vec();
    if !dst_is_archive {
        paste_affected.extend(items.iter().map(|(_, name)| dst_dir.join(name)));
    }

    let will_delete_source_archive = matching_archive_cut.is_some()
        && report.total_completed > 0
        && report.total_skipped == 0
        && report.first_error.is_none()
        && !report.cancelled;

    if !will_delete_source_archive
        && (report.total_completed > 0 || (is_cut && report.first_error.is_some()))
    {
        refresh_panes_with_affected(report.last_completed_name.as_deref(), &paste_affected);
    }

    let paste_labels = TransferNoticeLabels {
        err_title: "貼り付けエラー",
        cancel_label: "貼り付け",
        done_prefix: "貼り付け完了: ",
        done_suffix: " 件",
        skip_label: None,
    };

    if report.first_error.is_some() || report.cancelled {
        if matching_archive_cut.is_some()
            && !dst_is_archive
            && src_paths.iter().any(|p| !p.exists())
        {
            clear_cut_clipboard_state(hwnd_main);
        }
        finalize_transfer_report(&report, &paste_labels);
        return;
    }

    let has_matching_archive_cut = matching_archive_cut.is_some();
    if let Some((src_arc_path, inner_paths)) = matching_archive_cut
        && report.total_completed > 0
        && report.total_skipped == 0
        && !delete_cut_items_from_source_archive(
            hwnd_main,
            src_arc_path,
            inner_paths,
            report.last_completed_name.as_deref(),
            &mut paste_affected,
        )
    {
        return;
    }

    finalize_transfer_report(&report, &paste_labels);

    // 切り取りが全件完了、またはローカル貼り付けで一時ステージングファイルが移動済みになった場合はクリップボードをクリア
    if is_cut
        && (report.total_skipped == 0
            || (has_matching_archive_cut
                && !dst_is_archive
                && src_paths.iter().any(|p| !p.exists())))
    {
        clear_cut_clipboard_state(hwnd_main);
    }
}

pub(crate) fn action_accept_dropped_files(src_paths: Vec<PathBuf>) {
    let target_info =
        with_state(|state| (state.hwnd_main, state.active_pane().current_path.clone()));
    let Some((hwnd_main, dst_dir)) = target_info else {
        return;
    };

    match check_path_writable(&dst_dir) {
        Ok(()) => {}
        Err(WriteBlockReason::VirtualNetwork) => {
            show_error_dialog(
                "ドロップ不可",
                "ネットワーク一覧やサーバー一覧へはドロップできません。共有フォルダを開いてから操作してください。",
            );
            return;
        }
        Err(WriteBlockReason::NestedArchivePreview) => {
            show_error_dialog(
                "ドロップ不可",
                "入れ子書庫（一時展開先）は読み取り専用のため追加できません。",
            );
            return;
        }
    }

    let items = collect_transfer_items(&src_paths);
    if items.is_empty() {
        return;
    }

    let dst_archive_loc = fs::parse_archive_location(&dst_dir);
    let dst_is_archive = dst_archive_loc.is_some();
    let report = if let Some(dst_loc) = dst_archive_loc {
        if !guard_local_to_archive_add(&items, &dst_loc, "ドロップエラー") {
            return;
        }
        execute_local_to_archive_transfer(hwnd_main, &items, &dst_loc, false)
    } else {
        for (src_path, _) in &items {
            if src_path
                .parent()
                .is_some_and(|p| fs::paths_equal_ignore_case(p, &dst_dir))
            {
                show_error_dialog("ドロップ不可", "同一フォルダへのコピーはできません。");
                return;
            }
        }
        execute_transfer_batch(hwnd_main, &items, &dst_dir, false)
    };

    if report.total_completed > 0 {
        let drop_affected: Vec<PathBuf> = if dst_is_archive {
            Vec::new()
        } else {
            items.iter().map(|(_, name)| dst_dir.join(name)).collect()
        };
        refresh_panes_with_affected(report.last_completed_name.as_deref(), &drop_affected);
    }

    finalize_transfer_report(
        &report,
        &TransferNoticeLabels {
            err_title: "ドロップエラー",
            cancel_label: "ドロップによるコピー",
            done_prefix: "ドロップ完了: ",
            done_suffix: " 件をコピーしました",
            skip_label: Some("ドロップコピー"),
        },
    );
}

pub(crate) fn action_copy_full_paths() {
    let info = with_state(|state| {
        let pane = state.active_pane();
        let selected = pane.get_actionable_selected_entries();
        let paths: Vec<&Path> = selected.iter().map(|e| e.path.as_path()).collect();
        let (text, count) = format_paths_for_clipboard(&paths, &pane.current_path);
        (state.hwnd_main, text, count, paths.is_empty())
    });

    let Some((hwnd_main, text, count, used_folder_fallback)) = info else {
        return;
    };

    match copy_text_to_clipboard(hwnd_main, &text) {
        Ok(()) => {
            let notice = if used_folder_fallback {
                "現在のフォルダパスをクリップボードにコピーしました".to_string()
            } else {
                format!("フルパスをクリップボードにコピーしました ({count} 件)")
            };
            with_state_mut(|state| {
                state.set_status_notice(notice);
            });
            play_completion_sound();
        }
        Err(e) => {
            show_error_dialog("フルパスコピーエラー", &e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ArchiveCutDeleteStatus, check_archive_cut_to_archive_guard,
        classify_archive_cut_delete_result, find_clip_stage_root,
    };
    use crate::fs::{ArchiveLocation, ArchiveOutcome};
    use std::path::{Path, PathBuf};

    #[test]
    fn test_archive_cut_delete_classification_and_stage_root() {
        assert_eq!(
            classify_archive_cut_delete_result(Some(Ok(ArchiveOutcome::Completed))),
            ArchiveCutDeleteStatus::Completed
        );
        assert_eq!(
            classify_archive_cut_delete_result(Some(Ok(ArchiveOutcome::Cancelled))),
            ArchiveCutDeleteStatus::Cancelled
        );
        assert_eq!(
            classify_archive_cut_delete_result(None),
            ArchiveCutDeleteStatus::Cancelled
        );
        assert_eq!(
            classify_archive_cut_delete_result(Some(Err("locked".to_string()))),
            ArchiveCutDeleteStatus::Failed("locked".to_string())
        );

        let stage = std::env::temp_dir().join(format!("p2f_clip_{}_99", std::process::id()));
        let nested = stage.join("sub").join("a.txt");
        assert_eq!(find_clip_stage_root(&[nested]), Some(stage));
        assert_eq!(
            find_clip_stage_root(&[PathBuf::from("C:\\work\\a.txt")]),
            None
        );
    }

    #[test]
    fn test_check_archive_cut_to_archive_guard() {
        let arc = Path::new("C:\\work\\data.zip");
        let other_arc = Path::new("C:\\work\\other.zip");

        // 同一書庫の同階層（ルート）は拒否
        let dst_root = ArchiveLocation {
            archive_path: PathBuf::from("c:\\WORK\\DATA.ZIP"),
            inner_dir: String::new(),
        };
        assert!(
            check_archive_cut_to_archive_guard(arc, &["a.txt".to_string()], &dst_root).is_err()
        );

        // 同一書庫の同階層（サブフォルダ・大文字小文字無視）は拒否
        let dst_sub = ArchiveLocation {
            archive_path: arc.to_path_buf(),
            inner_dir: "Docs/Sub".to_string(),
        };
        assert!(
            check_archive_cut_to_archive_guard(arc, &["docs/sub/note.txt".to_string()], &dst_sub)
                .is_err()
        );

        // 同一書庫の切り取り元フォルダ自身および配下サブフォルダは拒否
        let dst_self = ArchiveLocation {
            archive_path: arc.to_path_buf(),
            inner_dir: "docs".to_string(),
        };
        assert!(check_archive_cut_to_archive_guard(arc, &["Docs".to_string()], &dst_self).is_err());
        assert!(check_archive_cut_to_archive_guard(arc, &["Docs".to_string()], &dst_sub).is_err());

        // 同一書庫の別階層への移動は許可
        let dst_other_dir = ArchiveLocation {
            archive_path: arc.to_path_buf(),
            inner_dir: "archive".to_string(),
        };
        assert!(
            check_archive_cut_to_archive_guard(arc, &["Docs/note.txt".to_string()], &dst_other_dir)
                .is_ok()
        );
        assert!(
            check_archive_cut_to_archive_guard(arc, &["Docs/Sub".to_string()], &dst_root).is_ok()
        );

        // 別書庫への移動は同階層名でも許可
        let dst_diff_arc = ArchiveLocation {
            archive_path: other_arc.to_path_buf(),
            inner_dir: String::new(),
        };
        assert!(
            check_archive_cut_to_archive_guard(arc, &["a.txt".to_string()], &dst_diff_arc).is_ok()
        );
    }
}
