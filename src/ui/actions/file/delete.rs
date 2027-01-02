use std::path::PathBuf;

use super::super::super::dialogs::{ProgressReporter, run_with_progress_dialog};
use super::super::super::ffi::HWND;
use super::super::super::helpers::{
    ask_confirm_default_no_dialog, play_completion_sound, show_error_dialog,
};
use super::super::super::state::{with_state, with_state_mut};
use super::super::archive::{ArchiveTaskSpec, run_archive_task};
use super::super::{ProgressTotals, refresh_panes_with_affected};
use super::ensure_not_nested_archive_preview;
use crate::fs;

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
    reporter: &ProgressReporter,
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
    reporter: &ProgressReporter,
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
    if !ensure_not_nested_archive_preview(&targets[0].0, "削除に失敗しました") {
        return;
    }

    if let Some(loc) = archive_loc {
        execute_archive_delete(hwnd_main, loc, &targets, next_focus_name.as_deref());
    } else {
        execute_local_delete(hwnd_main, targets, permanently, next_focus_name.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{build_delete_confirm_message, choose_adjacent_focus_after_single_delete};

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
    fn test_choose_adjacent_focus_after_single_delete() {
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
