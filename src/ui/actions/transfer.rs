use std::path::{Path, PathBuf};

use super::super::dialogs::run_with_progress_dialog;
use super::super::ffi::HWND;
use super::super::helpers::{
    ask_confirm_default_no_dialog, play_completion_sound, show_error_dialog,
};
use super::super::state::{with_state, with_state_mut};
use super::archive_transfer::{
    execute_archive_to_archive_transfer, execute_archive_to_local_transfer,
    execute_local_to_archive_transfer,
};
use super::{ProgressTotals, refresh_pane_with_parent_fallback};
use crate::fs;

#[derive(Default)]
pub(super) struct BatchTransferReport {
    pub last_completed_name: Option<String>,
    pub total_completed: usize,
    pub total_skipped: usize,
    pub cancelled: bool,
    pub first_error: Option<String>,
}

impl BatchTransferReport {
    pub(super) fn cancelled_default() -> Self {
        Self {
            cancelled: true,
            ..Self::default()
        }
    }
}

pub(super) struct TransferNoticeLabels<'a> {
    pub err_title: &'a str,
    pub cancel_label: &'a str,
    pub done_prefix: &'a str,
    pub done_suffix: &'a str,
    pub skip_label: Option<&'a str>,
}

pub(super) fn finalize_transfer_report(
    report: &BatchTransferReport,
    labels: &TransferNoticeLabels<'_>,
) {
    if let Some(ref e) = report.first_error {
        show_error_dialog(labels.err_title, e);
    } else if report.cancelled {
        with_state_mut(|state| {
            state.set_status_notice(format!(
                "{}をキャンセルしました（完了: {} 件）",
                labels.cancel_label, report.total_completed
            ));
        });
    } else if report.total_completed > 0 {
        play_completion_sound();
        with_state_mut(|state| {
            state.set_status_notice(format!(
                "{}{}{}",
                labels.done_prefix, report.total_completed, labels.done_suffix
            ));
        });
    } else if report.total_skipped > 0
        && let Some(skip_label) = labels.skip_label
    {
        with_state_mut(|state| {
            state.set_status_notice(format!(
                "{skip_label}をスキップしました（{} 件）",
                report.total_skipped
            ));
        });
    }
}

pub(super) fn execute_transfer_batch(
    hwnd_main: HWND,
    items: &[(PathBuf, String)],
    dst_dir: &Path,
    is_move: bool,
) -> BatchTransferReport {
    let owned_items = items.to_vec();
    let owned_dst = dst_dir.to_path_buf();
    let op_label = if is_move { "移動" } else { "コピー" };
    let title = format!("ファイルを{op_label}中");

    run_with_progress_dialog(
        hwnd_main,
        &title,
        &format!("{op_label}対象を確認しています..."),
        move |reporter| {
            let paths: Vec<PathBuf> = owned_items.iter().map(|(p, _)| p.clone()).collect();
            let totals = ProgressTotals::from_paths(&paths, reporter.cancel_flag());

            let mut session = fs::TransferSession::new();
            let mut report = BatchTransferReport::default();

            let mut done_bytes = 0u64;
            let mut done_items = 0usize;
            let verb = format!("{op_label}中");

            let mut on_conflict = |src: &Path, dst: &Path| {
                reporter.ask_overwrite(src.to_path_buf(), dst.to_path_buf(), is_move)
            };
            let mut on_progress = |name: &str, delta_bytes: u64, delta_items: usize| {
                done_bytes = done_bytes.saturating_add(delta_bytes);
                done_items += delta_items;
                totals.report(&reporter, &verb, name, done_items, done_bytes);
            };

            for (src_path, name) in &owned_items {
                if reporter.is_cancelled() {
                    report.cancelled = true;
                    break;
                }
                let res = if is_move {
                    fs::move_entry_with_progress(
                        src_path,
                        &owned_dst,
                        &mut session,
                        reporter.cancel_flag(),
                        &mut on_conflict,
                        &mut on_progress,
                    )
                } else {
                    fs::copy_entry_with_progress(
                        src_path,
                        &owned_dst,
                        &mut session,
                        reporter.cancel_flag(),
                        &mut on_conflict,
                        &mut on_progress,
                    )
                };
                match res {
                    Ok(stats) => {
                        report.total_completed += stats.completed_items;
                        report.total_skipped += stats.skipped_items;
                        if stats.completed_items > 0 {
                            report.last_completed_name = Some(name.clone());
                        }
                        if stats.cancelled || session.is_cancelled() || reporter.is_cancelled() {
                            report.cancelled = true;
                            break;
                        }
                    }
                    Err(e) => {
                        report.first_error = Some(e);
                        break;
                    }
                }
            }

            report
        },
    )
    .unwrap_or_else(BatchTransferReport::cancelled_default)
}

pub(super) fn guard_local_to_archive_add(
    items: &[(PathBuf, String)],
    dst_loc: &fs::ArchiveLocation,
    err_title: &str,
) -> bool {
    for (src_path, _) in items {
        if fs::is_archive_self_or_ancestor(src_path, &dst_loc.archive_path) {
            show_error_dialog(
                err_title,
                "書庫ファイル自身またはそれを含むフォルダを書庫内へ追加することはできません。",
            );
            return false;
        }
    }
    true
}

fn build_transfer_confirm_message(
    items: &[(PathBuf, String, bool)],
    dst_dir: &Path,
    is_move: bool,
) -> String {
    let op_label = if is_move { "移動" } else { "コピー" };
    let dst_str = dst_dir.to_string_lossy();
    if items.len() == 1 {
        let (_, name, is_dir) = &items[0];
        let item_type = if *is_dir {
            "フォルダ"
        } else {
            "ファイル"
        };
        format!(
            "{item_type}「{name}」を次のフォルダへ{op_label}しますか？\n\n{op_label}先: {dst_str}"
        )
    } else {
        format!(
            "選択した {} 件の項目を次のフォルダへ{op_label}しますか？\n\n{op_label}先: {dst_str}",
            items.len()
        )
    }
}

pub(crate) fn action_toggle_confirm_transfer() {
    with_state_mut(|state| {
        state.confirm_transfer = !state.confirm_transfer;
        state.to_config().save();
        let msg = if state.confirm_transfer {
            "反対ペインへのコピー・移動前の確認を有効にしました"
        } else {
            "反対ペインへのコピー・移動前の確認を無効にしました"
        };
        state.set_status_notice(msg);
    });
}

fn validate_opposite_transfer_guards(
    src_dir: &Path,
    dst_dir: &Path,
    src_arc: Option<&fs::ArchiveLocation>,
    dst_arc: Option<&fs::ArchiveLocation>,
    items_with_dir: &[(PathBuf, String, bool)],
    is_move: bool,
    op_label: &str,
) -> bool {
    if fs::is_virtual_network_path(src_dir) || fs::is_virtual_network_path(dst_dir) {
        show_error_dialog(
            &format!("{op_label}不可"),
            &format!(
                "ネットワーク一覧やサーバー一覧を転送元・転送先にして{op_label}はできません。共有フォルダを開いてから操作してください。"
            ),
        );
        return false;
    }
    if fs::is_under_archive_preview_root(dst_dir) {
        show_error_dialog(
            &format!("{op_label}不可"),
            "入れ子書庫（一時展開先）は読み取り専用のため書き込みできません。",
        );
        return false;
    }
    if is_move && fs::is_under_archive_preview_root(src_dir) {
        show_error_dialog(
            &format!("{op_label}不可"),
            "入れ子書庫（一時展開先）は読み取り専用のため移動できません。コピーのみ利用できます。",
        );
        return false;
    }

    // 同一フォルダ自己操作・自己書庫ガード
    match (src_arc, dst_arc) {
        (None, None) => {
            if fs::paths_equal_ignore_case(src_dir, dst_dir) {
                show_error_dialog(
                    &format!("{op_label}不可"),
                    &format!("同一フォルダへの{op_label}はできません。"),
                );
                return false;
            }
        }
        (Some(sa), Some(da)) => {
            if fs::paths_equal_ignore_case(&sa.archive_path, &da.archive_path) {
                if fs::components_equal_ignore_case(&sa.inner_dir, &da.inner_dir) {
                    show_error_dialog(
                        &format!("{op_label}不可"),
                        &format!("同一フォルダへの{op_label}はできません。"),
                    );
                    return false;
                }
                for (_, name, is_dir) in items_with_dir {
                    if *is_dir {
                        let item_rel = sa.join_inner(name);
                        if fs::archive_rel_is_same_or_descendant(&item_rel, &da.inner_dir) {
                            show_error_dialog(
                                &format!("{op_label}不可"),
                                &format!(
                                    "自分自身またはそのサブフォルダへ{op_label}することはできません。"
                                ),
                            );
                            return false;
                        }
                    }
                }
            }
        }
        (None, Some(_)) | (Some(_), None) => {}
    }
    true
}

pub(crate) fn action_transfer_to_opposite(is_move: bool) {
    let op_info = with_state(|state| {
        let active = state.active_pane();
        let entries = active.get_actionable_selected_entries();
        if entries.is_empty() {
            None
        } else {
            let items: Vec<(PathBuf, String, bool)> = entries
                .into_iter()
                .map(|e| (e.path.clone(), e.name.clone(), e.is_dir))
                .collect();
            let src_dir = active.current_path.clone();
            let dst_dir = state.opposite_pane().current_path.clone();
            Some((
                state.hwnd_main,
                items,
                src_dir,
                dst_dir,
                state.confirm_transfer,
            ))
        }
    })
    .flatten();

    let Some((hwnd_main, items_with_dir, src_dir, dst_dir, confirm_transfer)) = op_info else {
        return;
    };

    let op_label = if is_move { "移動" } else { "コピー" };
    let src_arc = fs::parse_archive_location(&src_dir);
    let dst_arc = fs::parse_archive_location(&dst_dir);

    if !validate_opposite_transfer_guards(
        &src_dir,
        &dst_dir,
        src_arc.as_ref(),
        dst_arc.as_ref(),
        &items_with_dir,
        is_move,
        op_label,
    ) {
        return;
    }

    let items: Vec<(PathBuf, String)> = items_with_dir
        .iter()
        .map(|(p, n, _)| (p.clone(), n.clone()))
        .collect();

    if let Some(ref da) = dst_arc
        && src_arc.is_none()
        && !guard_local_to_archive_add(&items, da, &format!("{op_label}不可"))
    {
        return;
    }

    if confirm_transfer {
        let confirm_title = if is_move {
            "移動の確認"
        } else {
            "コピーの確認"
        };
        let confirm_msg = build_transfer_confirm_message(&items_with_dir, &dst_dir, is_move);
        if !ask_confirm_default_no_dialog(hwnd_main, confirm_title, &confirm_msg, is_move) {
            return;
        }
    }

    let report = match (src_arc, dst_arc) {
        (None, None) => execute_transfer_batch(hwnd_main, &items, &dst_dir, is_move),
        (Some(sa), None) => {
            execute_archive_to_local_transfer(hwnd_main, &sa, &items, &dst_dir, is_move)
        }
        (None, Some(da)) => execute_local_to_archive_transfer(hwnd_main, &items, &da, is_move),
        (Some(sa), Some(da)) => {
            execute_archive_to_archive_transfer(hwnd_main, &sa, &items, &da, is_move)
        }
    };

    if report.total_completed > 0 || report.first_error.is_some() || report.cancelled {
        with_state_mut(|state| {
            if is_move || report.total_completed > 0 || report.first_error.is_some() {
                refresh_pane_with_parent_fallback(state.active_pane_mut());
            }
            if let Some(ref name) = report.last_completed_name {
                state.opposite_pane_mut().last_entered_dir_name = Some(name.clone());
            }
            refresh_pane_with_parent_fallback(state.opposite_pane_mut());
            state.update_title_and_status();
        });
    }

    let err_title = format!("{op_label}失敗");
    let done_prefix = format!("{op_label}完了: ");
    finalize_transfer_report(
        &report,
        &TransferNoticeLabels {
            err_title: &err_title,
            cancel_label: op_label,
            done_prefix: &done_prefix,
            done_suffix: " 件",
            skip_label: Some(op_label),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::build_transfer_confirm_message;
    use std::path::{Path, PathBuf};

    #[test]
    fn test_build_transfer_confirm_message() {
        let single_file = vec![(PathBuf::from("C:\\Src\\a.txt"), "a.txt".to_string(), false)];
        let msg_copy = build_transfer_confirm_message(&single_file, Path::new("D:\\Dst"), false);
        assert!(msg_copy.contains("ファイル「a.txt」"));
        assert!(msg_copy.contains("コピーしますか？"));
        assert!(msg_copy.contains("コピー先: D:\\Dst"));

        let single_dir = vec![(PathBuf::from("C:\\Src\\Dir"), "Dir".to_string(), true)];
        let msg_move_dir = build_transfer_confirm_message(&single_dir, Path::new("D:\\Dst"), true);
        assert!(msg_move_dir.contains("フォルダ「Dir」"));
        assert!(msg_move_dir.contains("移動しますか？"));
        assert!(msg_move_dir.contains("移動先: D:\\Dst"));

        let multi = vec![
            (PathBuf::from("C:\\Src\\a.txt"), "a.txt".to_string(), false),
            (PathBuf::from("C:\\Src\\Dir"), "Dir".to_string(), true),
        ];
        let msg_multi = build_transfer_confirm_message(&multi, Path::new("D:\\Dst"), true);
        assert!(msg_multi.contains("選択した 2 件の項目"));
        assert!(msg_multi.contains("移動しますか？"));
        assert!(msg_multi.contains("移動先: D:\\Dst"));
    }
}
