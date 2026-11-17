use std::path::{Path, PathBuf};

use super::dialogs::{
    ProgressReporter, prompt_filter_keyword, prompt_input, run_with_progress_dialog,
};
use super::ffi::*;
use super::helpers::*;
use super::pane::PaneSide;
use super::state::{AppState, with_state, with_state_mut};
use crate::config::{default_bookmark_name, remove_bookmark_by_path, upsert_bookmark};
use crate::fs::{self, SortKey};

fn selected_single_entry(require_file: bool) -> Option<(HWND, PathBuf, String, bool)> {
    with_state(|state| {
        let entries = state.active_pane().get_actionable_selected_entries();
        if entries.len() == 1 && (!require_file || !entries[0].is_dir) {
            let e = entries[0];
            Some((state.hwnd_main, e.path.clone(), e.name.clone(), e.is_dir))
        } else {
            None
        }
    })
    .flatten()
}

pub(crate) fn action_rename() {
    let Some((hwnd_main, old_path, old_name, is_dir)) = selected_single_entry(false) else {
        return;
    };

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

        match fs::rename_entry(&old_path, &new_name) {
            Ok(_) => {
                refresh_both_if_same(Some(&new_name));
                beep();
            }
            Err(e) => {
                show_error_dialog("名前の変更に失敗しました", &e);
            }
        }
    }
}

fn create_new_entry<F>(
    title: &str,
    label: &str,
    default_name: &str,
    select_name_only: bool,
    err_title: &str,
    create_fn: F,
) where
    F: FnOnce(&Path, &str) -> Result<PathBuf, String>,
{
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    let Some(name) = prompt_input(hwnd_main, title, label, default_name, select_name_only) else {
        return;
    };

    let Some(cur_dir) = with_state(|state| state.active_pane().current_path.clone()) else {
        return;
    };

    match create_fn(&cur_dir, &name) {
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
        fs::create_folder,
    );
}

pub(crate) fn action_new_file() {
    create_new_entry(
        "新しいファイルの作成",
        "ファイル名を入力してください(&N):",
        "新規テキスト ドキュメント.txt",
        true,
        "ファイルの作成に失敗しました",
        fs::create_empty_file,
    );
}

struct DeleteBatchReport {
    completed: usize,
    cancelled: bool,
    first_error: Option<String>,
}

struct ProgressTotals {
    est_count: usize,
    est_bytes: u64,
    est_bytes_str: String,
}

impl ProgressTotals {
    fn from_paths(paths: &[PathBuf], cancel: &std::sync::atomic::AtomicBool) -> Self {
        let (est_count, est_bytes) = fs::estimate_operation_totals(paths, cancel, 100_000);
        Self {
            est_count,
            est_bytes,
            est_bytes_str: fs::format_size(est_bytes),
        }
    }

    fn report(
        &self,
        reporter: &ProgressReporter,
        verb: &str,
        item_name: &str,
        done_items: usize,
        done_bytes: u64,
    ) {
        let summary = if self.est_bytes > 0 {
            format!(
                "{done_items} / {} 件 ({} / {})",
                self.est_count.max(done_items),
                fs::format_size(done_bytes.min(self.est_bytes)),
                self.est_bytes_str,
            )
        } else {
            format!("{done_items} / {} 件", self.est_count.max(done_items))
        };
        let cur = if self.est_bytes > 0 {
            done_bytes
        } else {
            done_items as u64
        };
        let tot = if self.est_bytes > 0 {
            self.est_bytes
        } else {
            self.est_count.max(1) as u64
        };
        reporter.update(&format!("{verb}: {item_name}"), &summary, cur, tot);
    }
}

pub(crate) fn action_delete(permanently: bool) {
    let (hwnd_main, targets): (HWND, Vec<(PathBuf, String, bool)>) = with_state(|state| {
        let items = state
            .active_pane()
            .get_actionable_selected_entries()
            .into_iter()
            .map(|entry| (entry.path.clone(), entry.name.clone(), entry.is_dir))
            .collect();
        (state.hwnd_main, items)
    })
    .unwrap_or((0, Vec::new()));

    if targets.is_empty() {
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

struct BatchTransferReport {
    last_completed_name: Option<String>,
    total_completed: usize,
    total_skipped: usize,
    cancelled: bool,
    first_error: Option<String>,
}

fn execute_transfer_batch(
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
            let mut report = BatchTransferReport {
                last_completed_name: None,
                total_completed: 0,
                total_skipped: 0,
                cancelled: false,
                first_error: None,
            };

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
    .unwrap_or(BatchTransferReport {
        last_completed_name: None,
        total_completed: 0,
        total_skipped: 0,
        cancelled: true,
        first_error: None,
    })
}

pub(crate) fn action_transfer_to_opposite(is_move: bool) {
    let op_info = with_state(|state| {
        let entries = state.active_pane().get_actionable_selected_entries();
        if entries.is_empty() {
            None
        } else {
            let items: Vec<(PathBuf, String)> = entries
                .into_iter()
                .map(|e| (e.path.clone(), e.name.clone()))
                .collect();
            let dst_dir = state.opposite_pane().current_path.clone();
            Some((state.hwnd_main, items, dst_dir))
        }
    })
    .flatten();

    let Some((hwnd_main, items, dst_dir)) = op_info else {
        return;
    };

    let op_label = if is_move { "移動" } else { "コピー" };

    // 同一フォルダ自己操作ガード
    if let Some((first_src, _)) = items.first()
        && let Some(src_parent) = first_src.parent()
        && fs::paths_equal_ignore_case(src_parent, &dst_dir)
    {
        show_error_dialog(
            &format!("{op_label}不可"),
            &format!("同一フォルダへの{op_label}はできません。"),
        );
        return;
    }

    let report = execute_transfer_batch(hwnd_main, &items, &dst_dir, is_move);

    if report.total_completed > 0 {
        with_state_mut(|state| {
            if is_move {
                let _ = state.active_pane_mut().refresh();
            }
            if let Some(name) = report.last_completed_name {
                state.opposite_pane_mut().last_entered_dir_name = Some(name);
            }
            let _ = state.opposite_pane_mut().refresh();
            state.update_title_and_status();
        });
    }

    if let Some(e) = report.first_error {
        show_error_dialog(&format!("{op_label}失敗"), &e);
    } else if report.cancelled {
        with_state_mut(|state| {
            state.set_status_notice(format!(
                "{op_label}をキャンセルしました（完了: {} 件）",
                report.total_completed
            ));
        });
    } else if report.total_completed > 0 {
        beep();
        with_state_mut(|state| {
            state.set_status_notice(format!("{op_label}完了: {} 件", report.total_completed));
        });
    }
}

pub(crate) fn action_clipboard_copy(is_cut: bool) {
    let copy_req = with_state(|state| {
        let paths: Vec<PathBuf> = state
            .active_pane()
            .get_actionable_selected_entries()
            .into_iter()
            .map(|e| e.path.clone())
            .collect();
        if paths.is_empty() {
            None
        } else {
            Some((state.hwnd_main, paths))
        }
    })
    .flatten();

    let Some((hwnd_main, paths)) = copy_req else {
        return;
    };

    match copy_files_to_clipboard(hwnd_main, &paths, is_cut) {
        Ok(()) => {
            with_state_mut(|state| {
                let count = paths.len();
                state.clipboard_paths = paths;
                state.is_cut_operation = is_cut;
                let op = if is_cut { "切り取り" } else { "コピー" };
                state.set_status_notice(format!("{count} 件をクリップボードへ{op}しました"));
            });
            beep();
        }
        Err(e) => show_error_dialog("クリップボードエラー", &e),
    }
}

pub(crate) fn action_select_all() {
    with_state(|state| {
        state.active_pane().select_all();
        state.update_status();
    });
}

pub(crate) fn action_paste() {
    let target_info =
        with_state(|state| (state.hwnd_main, state.active_pane().current_path.clone()));
    let Some((hwnd_main, dst_dir)) = target_info else {
        return;
    };

    let (src_paths, is_cut, from_os_clipboard) = match read_files_from_clipboard(hwnd_main) {
        Some((paths, cut)) => (paths, cut, true),
        None => match with_state(|state| {
            if state.clipboard_paths.is_empty() {
                None
            } else {
                Some((state.clipboard_paths.clone(), state.is_cut_operation))
            }
        })
        .flatten()
        {
            Some((paths, cut)) => (paths, cut, false),
            None => return,
        },
    };

    let items: Vec<(PathBuf, String)> = src_paths
        .iter()
        .filter_map(|p| {
            p.file_name()
                .map(|n| (p.clone(), n.to_string_lossy().into_owned()))
        })
        .collect();
    if items.is_empty() {
        return;
    }

    let report = execute_transfer_batch(hwnd_main, &items, &dst_dir, is_cut);

    if report.total_completed > 0 {
        refresh_both_if_same(report.last_completed_name.as_deref());
    }

    if let Some(err) = report.first_error {
        show_error_dialog("貼り付けエラー", &err);
    } else if report.cancelled {
        with_state_mut(|state| {
            state.set_status_notice(format!(
                "貼り付けをキャンセルしました（完了: {} 件）",
                report.total_completed
            ));
        });
    } else {
        if report.total_completed > 0 {
            beep();
            with_state_mut(|state| {
                state.set_status_notice(format!("貼り付け完了: {} 件", report.total_completed));
            });
        }
        // 切り取りが全件完了（スキップ・キャンセルなし）の場合のみクリップボードをクリア
        if is_cut && report.total_skipped == 0 {
            with_state_mut(|state| {
                state.clipboard_paths.clear();
                state.is_cut_operation = false;
            });
            if from_os_clipboard {
                clear_clipboard(hwnd_main);
            }
        }
    }
}

fn refresh_both_if_same(target_select_name: Option<&str>) {
    with_state_mut(|state| {
        if let Some(target) = target_select_name {
            state.active_pane_mut().last_entered_dir_name = Some(target.to_string());
        }
        let _ = state.active_pane_mut().refresh();

        // 左右が同一フォルダを開いていれば反対ペインも連動リフレッシュ
        if fs::paths_equal_ignore_case(
            &state.left_pane.current_path,
            &state.right_pane.current_path,
        ) {
            let _ = state.opposite_pane_mut().refresh();
        }

        state.update_title_and_status();
    });
}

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

pub(crate) fn action_refresh() {
    with_state_mut(|state| {
        state.status_notice = None;
        let _ = state.active_pane_mut().refresh();
        state.update_title_and_status();
    });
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
            beep();
        }
        Err(e) => {
            show_error_dialog("フルパスコピーエラー", &e);
        }
    }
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
        Some(Ok(())) => beep(),
        Some(Err(e)) => show_error_dialog("ペイン同期エラー", &e),
        None => {}
    }
}

pub(crate) fn action_swap_panes() {
    let result = with_state_mut(|state| {
        let left_path = state.left_pane.current_path.clone();
        let right_path = state.right_pane.current_path.clone();
        state.left_pane.load_directory(&right_path)?;
        state.right_pane.load_directory(&left_path)?;
        state.active_pane().set_focus();
        state.update_title();
        state.set_status_notice("左右ペインのフォルダを入れ替えました");
        Ok::<(), String>(())
    });

    match result {
        Some(Ok(())) => beep(),
        Some(Err(e)) => show_error_dialog("ペイン入れ替えエラー", &e),
        None => {}
    }
}

pub(crate) fn action_filter_folder() {
    let Some((hwnd_main, prev_query, initial_matched, total_count)) = with_state(|state| {
        let pane = state.active_pane();
        let total = pane.total_actionable_count();
        let matched = if pane.is_filtered() {
            pane.entries.len()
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
            state.active_pane().entries.len()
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
                    let count = state.active_pane().entries.len();
                    state.set_status_notice(format!("絞り込みを解除しました ({count} 項目)"));
                });
            } else {
                with_state_mut(|state| {
                    state
                        .active_pane_mut()
                        .apply_filter(Some(trimmed.to_string()));
                    let matched = state.active_pane().entries.len();
                    let total = state.active_pane().total_actionable_count();
                    state.set_status_notice(format!(
                        "絞込 \"{trimmed}\": {matched} / {total} 件 (Escで解除)"
                    ));
                });
            }
            beep();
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
            let count = state.active_pane().entries.len();
            state.set_status_notice(format!("絞り込みを解除しました ({count} 項目)"));
            true
        } else {
            false
        }
    })
    .unwrap_or(false);

    if cleared {
        beep();
    }
    cleared
}

pub(crate) fn action_show_selection_info() {
    const MAX_SCAN_ITEMS: usize = 50_000;

    let info = with_state(|state| {
        let pane = state.active_pane();
        let selected = pane.get_actionable_selected_entries();
        if selected.is_empty() {
            return None;
        }
        let items: Vec<(PathBuf, bool, u64)> = selected
            .iter()
            .map(|e| (e.path.clone(), e.is_dir, e.size))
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
        Some((items, single_meta))
    })
    .flatten();

    let Some((items, single_meta)) = info else {
        show_info_dialog("選択項目の詳細・合計サイズ", "項目が選択されていません。");
        return;
    };

    let stats = fs::calculate_selection_stats(&items, MAX_SCAN_ITEMS);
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

pub(crate) fn action_focus_address() {
    with_state(|state| {
        focus_and_select_all(state.active_pane().hwnd_edit);
    });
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

    with_state_mut(|state| {
        let final_name = if input_name.trim().is_empty() {
            default_name.clone()
        } else {
            input_name.trim().to_string()
        };
        upsert_bookmark(&mut state.bookmarks, final_name.clone(), path.clone());
        state.to_config().save();
        state.set_status_notice(format!("ブックマーク「{final_name}」を登録しました"));
    });
    beep();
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

fn apply_and_save_sort(state: &mut AppState) {
    state.apply_view_settings_to_panes(true);
    state.to_config().save();
    let dir = if state.sort_asc { "昇順" } else { "降順" };
    state.update_title_and_status();
    state.set_status_notice(format!(
        "並び替え: {} ({dir})",
        sort_key_label_ja(state.sort_key)
    ));
}

pub(crate) fn action_set_sort(key: SortKey) {
    with_state_mut(|state| {
        if state.sort_key == key {
            state.sort_asc = !state.sort_asc;
        } else {
            state.sort_key = key;
            state.sort_asc = true;
        }
        apply_and_save_sort(state);
    });
}

pub(crate) fn action_set_sort_asc(asc: bool) {
    with_state_mut(|state| {
        state.sort_asc = asc;
        apply_and_save_sort(state);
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
        if state.active_side != side {
            state.active_side = side;
            state.invalidate_panes();
        }
    });
    action_set_sort(key);
}

pub(crate) fn action_toggle_show_hidden() {
    with_state_mut(|state| {
        state.show_hidden = !state.show_hidden;
        state.apply_view_settings_to_panes(true);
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

fn launch_shell_in_current_dir(exe_name: &str, display_name: &str) {
    let info = with_state(|state| (state.hwnd_main, state.active_pane().current_path.clone()));
    let Some((hwnd_main, current_dir)) = info else {
        return;
    };

    if !current_dir.is_dir() {
        show_error_dialog(
            &format!("{display_name} 起動エラー"),
            "現在のフォルダが見つかりません。",
        );
        return;
    }

    let op_w = to_pcwstr("open");
    let exe_w = to_pcwstr(exe_name);
    let dir_str = current_dir.to_string_lossy();
    let dir_w = to_pcwstr(&dir_str);

    let ret = unsafe {
        ShellExecuteW(
            hwnd_main,
            op_w.as_ptr(),
            exe_w.as_ptr(),
            std::ptr::null(),
            dir_w.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    if ret <= 32 {
        show_error_dialog(
            &format!("{display_name} 起動エラー"),
            &format!("{display_name} ({exe_name}) を起動できませんでした (コード: {ret})。"),
        );
    } else {
        with_state_mut(|state| {
            state.set_status_notice(format!("{display_name} を現在のフォルダで起動しました"));
        });
    }
}

pub(crate) fn action_open_powershell() {
    launch_shell_in_current_dir("powershell.exe", "PowerShell");
}

pub(crate) fn action_open_cmd() {
    launch_shell_in_current_dir("cmd.exe", "コマンドプロンプト");
}

pub(crate) fn is_zip_file_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

fn normalize_zip_filename(input: &str) -> String {
    let trimmed = input.trim();
    if is_zip_file_name(trimmed) {
        trimmed.to_string()
    } else {
        format!("{trimmed}.zip")
    }
}

fn default_zip_name(names: &[String], current_dir: &Path) -> String {
    if names.len() == 1 {
        let single = &names[0];
        let p = Path::new(single);
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| single.clone());
        format!("{stem}.zip")
    } else {
        let folder = current_dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "archive".to_string());
        format!("{folder}.zip")
    }
}

struct ArchiveTaskSpec<'a> {
    dlg_title: &'a str,
    initial_detail: &'a str,
    progress_detail: String,
    select_name: Option<&'a str>,
    success_notice: &'a str,
    cancel_notice: &'a str,
    err_title: &'a str,
}

fn run_archive_task<F>(hwnd_main: HWND, spec: ArchiveTaskSpec<'_>, work_fn: F)
where
    F: FnOnce(
            &std::sync::atomic::AtomicBool,
            &mut dyn FnMut(u64),
        ) -> Result<fs::ArchiveOutcome, String>
        + Send
        + 'static,
{
    let progress_detail = spec.progress_detail;
    let res = run_with_progress_dialog(
        hwnd_main,
        spec.dlg_title,
        spec.initial_detail,
        move |reporter| {
            let mut last_tick_pulse = 0u64;
            work_fn(reporter.cancel_flag(), &mut |elapsed_ms| {
                let secs = elapsed_ms / 100;
                if secs != last_tick_pulse || last_tick_pulse == 0 {
                    last_tick_pulse = secs;
                    let bar = ((elapsed_ms / 120) % 100) * 10;
                    reporter.update(
                        &progress_detail,
                        &format!("経過時間: {:.1} 秒", elapsed_ms as f64 / 1000.0),
                        bar,
                        1000,
                    );
                }
            })
        },
    );

    match res {
        Some(Ok(fs::ArchiveOutcome::Completed)) => {
            refresh_both_if_same(spec.select_name);
            with_state_mut(|state| {
                state.set_status_notice(spec.success_notice);
            });
            beep();
        }
        Some(Ok(fs::ArchiveOutcome::Cancelled)) => {
            refresh_both_if_same(None);
            with_state_mut(|state| {
                state.set_status_notice(spec.cancel_notice);
            });
        }
        Some(Err(e)) => {
            refresh_both_if_same(None);
            show_error_dialog(spec.err_title, &e);
        }
        None => {}
    }
}

pub(crate) fn action_zip_compress() {
    let info = with_state(|state| {
        let pane = state.active_pane();
        let names: Vec<String> = pane
            .get_actionable_selected_entries()
            .into_iter()
            .map(|e| e.name.clone())
            .collect();
        if names.is_empty() {
            None
        } else {
            Some((state.hwnd_main, pane.current_path.clone(), names))
        }
    })
    .flatten();

    let Some((hwnd_main, current_dir, item_names)) = info else {
        return;
    };

    let initial_name = default_zip_name(&item_names, &current_dir);
    let Some(input_name) = prompt_input(
        hwnd_main,
        "ZIP 書庫の作成",
        "作成する ZIP ファイル名を入力してください:",
        &initial_name,
        true,
    ) else {
        return;
    };

    let zip_name = normalize_zip_filename(&input_name);
    let dst_zip = current_dir.join(&zip_name);

    if dst_zip.exists() {
        if dst_zip.is_dir() {
            show_error_dialog(
                "ZIP 圧縮エラー",
                "出力先と同じ名前のフォルダが既に存在します。",
            );
            return;
        }
        let msg = format!("「{zip_name}」は既に存在します。\n上書きしてもよろしいですか？");
        if !ask_confirm_default_no_dialog(hwnd_main, "上書き確認", &msg, true) {
            return;
        }
        if let Err(e) = std::fs::remove_file(&dst_zip) {
            show_error_dialog(
                "ZIP 圧縮エラー",
                &format!("既存の ZIP ファイルを削除できませんでした: {e}"),
            );
            return;
        }
    }

    let item_count = item_names.len();
    run_archive_task(
        hwnd_main,
        ArchiveTaskSpec {
            dlg_title: "ZIP 圧縮を実行中",
            initial_detail: &format!("圧縮先: {zip_name}"),
            progress_detail: format!("{zip_name} に {item_count} 件を圧縮中..."),
            select_name: Some(&zip_name),
            success_notice: &format!("ZIP 圧縮完了: {zip_name}"),
            cancel_notice: "ZIP 圧縮をキャンセルしました",
            err_title: "ZIP 圧縮エラー",
        },
        move |cancel, on_tick| {
            fs::compress_to_zip(&current_dir, &item_names, &dst_zip, cancel, on_tick)
        },
    );
}

pub(crate) fn action_zip_extract() {
    let info = selected_single_entry(true)
        .filter(|(_, _, name, _)| is_zip_file_name(name))
        .and_then(|(hwnd_main, zip_path, zip_name, _)| {
            with_state(|state| {
                (
                    hwnd_main,
                    state.active_pane().current_path.clone(),
                    zip_path,
                    zip_name,
                )
            })
        });

    let Some((hwnd_main, current_dir, zip_path, zip_name)) = info else {
        show_info_dialog(
            "ZIP 展開",
            "展開したい .zip ファイルを1つ選択してください。",
        );
        return;
    };

    let default_folder = Path::new(&zip_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "extracted".to_string());

    let Some(target_input) = prompt_input(
        hwnd_main,
        "ZIP ファイルの展開",
        "展開先フォルダ名またはパスを入力してください:",
        &default_folder,
        false,
    ) else {
        return;
    };

    let trimmed = target_input.trim();
    if trimmed.is_empty() {
        return;
    }

    let raw_target = PathBuf::from(trimmed);
    let dst_dir = if raw_target.is_absolute() {
        raw_target
    } else {
        current_dir.join(raw_target)
    };

    if dst_dir.is_file() {
        show_error_dialog(
            "ZIP 展開エラー",
            "展開先に同名のファイルが存在するためフォルダを作成できません。",
        );
        return;
    }

    let focus_name = dst_dir
        .parent()
        .filter(|p| fs::paths_equal_ignore_case(p, &current_dir))
        .and_then(|_| dst_dir.file_name())
        .map(|n| n.to_string_lossy().into_owned());

    let dst_display = dst_dir.to_string_lossy().into_owned();
    run_archive_task(
        hwnd_main,
        ArchiveTaskSpec {
            dlg_title: "ZIP 展開を実行中",
            initial_detail: &format!("展開中: {zip_name}"),
            progress_detail: format!("{zip_name} を展開中..."),
            select_name: focus_name.as_deref(),
            success_notice: &format!("ZIP 展開完了: {dst_display}"),
            cancel_notice: "ZIP 展開をキャンセルしました",
            err_title: "ZIP 展開エラー",
        },
        move |cancel, on_tick| fs::extract_zip(&zip_path, &dst_dir, cancel, on_tick),
    );
}

pub(crate) fn action_show_shortcuts() {
    let msg = "\
【移動・フォーカス】
  Enter / ダブルクリック : フォルダを開く / ファイルを既定のアプリで実行
  BackSpace / Alt+↑ : 親フォルダへ戻る
  Tab : 左右ペインの切り替え
  Alt+1 / Alt+2 : 左ペイン / 右ペインへ移動
  Ctrl+L : アドレス欄へ移動（Escで一覧に戻る）
  Ctrl+= : 反対ペインを現在のフォルダに同期
  Ctrl+U : 左右ペインのフォルダを入れ替え
  Ctrl+F : フォルダ内検索・絞り込み（Escで解除）
  Ctrl+D : 現在のフォルダをブックマーク登録
  Ctrl+1〜Ctrl+9 : 登録済みブックマークへ移動
  Alt+D : ドライブメニューを開く（ドライブ文字キーで即移動）

【ファイル操作】
  F2 : 名前の変更
  F5 : 反対ペインへコピー
  F6 : 反対ペインへ移動
  F7 / Ctrl+Shift+N : 新規フォルダ作成
  Shift+F7 / Ctrl+Alt+N : 新規ファイル作成
  Delete : ごみ箱へ移動
  Shift+Delete : 完全に削除
  Ctrl+C / Ctrl+X / Ctrl+V : コピー / 切り取り / 貼り付け（Explorer連携対応）
  Ctrl+Shift+C : 選択項目のフルパスをコピー
  Ctrl+I : 選択項目の詳細・合計サイズを確認
  Ctrl+A : すべて選択
  Shift+↑/↓ : 範囲選択

【表示・外部連携・その他】
  Ctrl+H : 隠しファイルの表示切り替え
  Ctrl+T : 現在のフォルダで PowerShell を開く
  Alt+T : ツールメニューを開く（コマンドプロンプト / ZIP圧縮・展開）
  列見出しクリック : 名前 / サイズ / 更新日時 / 拡張子で並び替え
  Ctrl+R : 最新の情報に更新
  Shift+F10 / アプリケーションキー : 右クリックメニュー表示
  Alt+F4 : 終了";
    show_info_dialog("キーボードショートカット一覧", msg);
}

fn build_about_message() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let authors = env!("CARGO_PKG_AUTHORS");
    format!(
        "P2F - 2-Pane Filer (v{version})\n\
        作成者: {authors}\n\n\
        レジストリを使用しない軽量・ポータブルなツインペイン・ファイルマネージャーです。\n\
        スクリーンリーダーおよびキーボード操作に最適化されています。"
    )
}

pub(crate) fn action_show_about() {
    let msg = build_about_message();
    show_info_dialog("P2F について", &msg);
}

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn enable_shutdown_privilege() -> Result<(), String> {
    let mut token: HANDLE = 0;
    let ok = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &raw mut token,
        )
    };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        return Err(format!(
            "プロセストークンの取得に失敗しました (エラーコード: {err})。"
        ));
    }
    let _token_guard = HandleGuard(token);

    let priv_name = to_pcwstr("SeShutdownPrivilege");
    let mut luid = LUID::default();
    if unsafe { LookupPrivilegeValueW(std::ptr::null(), priv_name.as_ptr(), &raw mut luid) } == 0 {
        let err = unsafe { GetLastError() };
        return Err(format!(
            "シャットダウン特権の参照に失敗しました (エラーコード: {err})。"
        ));
    }

    let tp = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    if unsafe {
        AdjustTokenPrivileges(
            token,
            0,
            &raw const tp,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        let err = unsafe { GetLastError() };
        return Err(format!(
            "シャットダウン特権の有効化に失敗しました (エラーコード: {err})。"
        ));
    }
    let last_err = unsafe { GetLastError() };
    if last_err != ERROR_SUCCESS {
        return Err(format!(
            "シャットダウン特権の付与が許可されませんでした (エラーコード: {last_err})。"
        ));
    }
    Ok(())
}

fn confirm_and_run_power_action<F>(title: &str, msg: &str, is_warning: bool, op: F)
where
    F: FnOnce() -> Result<(), String>,
{
    let hwnd_main = with_state(|state| state.hwnd_main).unwrap_or(0);
    if !ask_confirm_default_no_dialog(hwnd_main, title, msg, is_warning) {
        return;
    }
    if let Err(err) = op() {
        show_error_dialog(title, &err);
    }
}

pub(crate) fn action_power_suspend(hibernate: bool) {
    let (title, state_label) = if hibernate {
        ("休止状態", "休止状態")
    } else {
        ("スリープ", "スリープ状態")
    };
    confirm_and_run_power_action(
        title,
        &format!("コンピューターを{state_label}にしますか？"),
        false,
        || {
            let _ = enable_shutdown_privilege();
            if unsafe { SetSuspendState(u8::from(hibernate), 0, 0) } == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!(
                    "{title}への移行に失敗しました (エラーコード: {err})。"
                ));
            }
            Ok(())
        },
    );
}

fn exit_windows_with_privilege(title: &str, msg: &str, flags: UINT) {
    confirm_and_run_power_action(title, msg, true, || {
        enable_shutdown_privilege()?;
        if unsafe { ExitWindowsEx(flags, SHTDN_REASON_FLAG_PLANNED) } == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("{title}に失敗しました (エラーコード: {err})。"));
        }
        Ok(())
    });
}

pub(crate) fn action_power_lock() {
    if unsafe { LockWorkStation() } == 0 {
        let err = unsafe { GetLastError() };
        show_error_dialog(
            "ロック",
            &format!("画面のロックに失敗しました (エラーコード: {err})。"),
        );
    }
}

pub(crate) fn action_power_sign_out() {
    confirm_and_run_power_action(
        "サインアウト",
        "現在のWindowsセッションからサインアウトしますか？\n保存されていない作業内容は失われる可能性があります。",
        true,
        || {
            if unsafe { ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED) } == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!(
                    "サインアウトに失敗しました (エラーコード: {err})。"
                ));
            }
            Ok(())
        },
    );
}

pub(crate) fn action_power_restart() {
    exit_windows_with_privilege(
        "再起動",
        "コンピューターを再起動しますか？\n保存されていない作業内容は失われる可能性があります。",
        EWX_REBOOT,
    );
}

pub(crate) fn action_power_shutdown() {
    exit_windows_with_privilege(
        "シャットダウン",
        "コンピューターをシャットダウンしますか？\n保存されていない作業内容は失われる可能性があります。",
        EWX_SHUTDOWN | EWX_POWEROFF,
    );
}

#[cfg(test)]
mod tests {
    use super::{build_about_message, default_zip_name, is_zip_file_name, normalize_zip_filename};
    use std::path::Path;

    #[test]
    fn test_zip_name_helpers() {
        assert!(is_zip_file_name("archive.zip"));
        assert!(is_zip_file_name("ARCHIVE.ZIP"));
        assert!(!is_zip_file_name("archive.txt"));
        assert!(!is_zip_file_name("zip"));

        assert_eq!(normalize_zip_filename("backup"), "backup.zip");
        assert_eq!(normalize_zip_filename("backup.zip"), "backup.zip");
        assert_eq!(normalize_zip_filename("Backup.ZIP"), "Backup.ZIP");

        assert_eq!(
            default_zip_name(&["report.txt".to_string()], Path::new("C:\\Work")),
            "report.zip"
        );
        assert_eq!(
            default_zip_name(
                &["a.txt".to_string(), "b.txt".to_string()],
                Path::new("C:\\Work")
            ),
            "Work.zip"
        );
    }

    #[test]
    fn test_about_message_includes_version_and_author() {
        let msg = build_about_message();
        assert!(msg.contains(env!("CARGO_PKG_VERSION")));
        assert!(msg.contains("作成者: NRO / Antigravity"));
    }
}
