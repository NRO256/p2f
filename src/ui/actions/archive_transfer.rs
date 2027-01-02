use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::super::dialogs::{ProgressReporter, run_with_progress_dialog};
use super::super::ffi::HWND;
use super::ProgressTotals;
use super::transfer::BatchTransferReport;
use crate::fs;

fn build_archive_existing_map(raw_entries: &[fs::RawArchiveEntry]) -> HashMap<String, bool> {
    let mut map = HashMap::with_capacity(raw_entries.len());
    for entry in raw_entries {
        map.insert(entry.path.to_lowercase(), entry.is_dir);
        // 暗黙の親フォルダも登録
        let mut cur = entry.path.as_str();
        while let Some((parent, _)) = cur.rsplit_once('/') {
            map.entry(parent.to_lowercase()).or_insert(true);
            cur = parent;
        }
    }
    map
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StageOutcome {
    staged_any: bool,
    all_staged: bool,
}

struct ArchiveStageCollector<'a, FC, FP> {
    session: &'a mut fs::TransferSession,
    cancel: &'a std::sync::atomic::AtomicBool,
    dst_loc: &'a fs::ArchiveLocation,
    existing_map: &'a HashMap<String, bool>,
    on_conflict: FC,
    on_progress: FP,
    completed_items: usize,
    skipped_items: usize,
    cancelled: bool,
    files_to_remove: Vec<PathBuf>,
    dirs_to_remove_if_empty: Vec<PathBuf>,
}

impl<FC, FP> ArchiveStageCollector<'_, FC, FP>
where
    FC: FnMut(&Path, &Path) -> fs::ConflictAction,
    FP: FnMut(&str),
{
    fn collect_entry(
        &mut self,
        src: &Path,
        stage_dst: &Path,
        archive_rel: &str,
    ) -> Result<StageOutcome, String> {
        if self.cancelled
            || self.session.is_cancelled()
            || self.cancel.load(std::sync::atomic::Ordering::Relaxed)
        {
            self.cancelled = true;
            return Ok(StageOutcome {
                staged_any: false,
                all_staged: false,
            });
        }

        let meta = std::fs::symlink_metadata(src).map_err(|e| format!("操作元の参照失敗: {e}"))?;
        let ft = meta.file_type();
        if fs::is_link_or_junction(src, &meta) {
            return Err(format!(
                "シンボリックリンクまたはジャンクションは書庫へ追加できません: {}",
                src.display()
            ));
        }
        let rel_lower = archive_rel.to_lowercase();

        if ft.is_dir() {
            self.collect_dir(src, stage_dst, archive_rel, &rel_lower)
        } else {
            let name = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.collect_file(src, stage_dst, archive_rel, &name, &rel_lower)
        }
    }

    fn collect_dir(
        &mut self,
        src: &Path,
        stage_dst: &Path,
        archive_rel: &str,
        rel_lower: &str,
    ) -> Result<StageOutcome, String> {
        if self.existing_map.get(rel_lower) == Some(&false) {
            return Err(format!(
                "書庫内に同名のファイルが存在するためフォルダを統合できません: {archive_rel}"
            ));
        }

        let entries = std::fs::read_dir(src).map_err(|e| format!("フォルダ読み込み失敗: {e}"))?;
        let mut child_count = 0usize;
        let mut staged_any = false;
        let mut had_child_skip = false;
        for entry_res in entries {
            if self.cancelled || self.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                self.cancelled = true;
                return Ok(StageOutcome {
                    staged_any,
                    all_staged: false,
                });
            }
            let entry = entry_res.map_err(|e| format!("項目読み込み失敗: {e}"))?;
            child_count += 1;
            let child_src = entry.path();
            let child_name = entry.file_name();
            let child_stage = stage_dst.join(&child_name);
            let child_rel = format!("{archive_rel}/{}", child_name.to_string_lossy());
            let child_out = self.collect_entry(&child_src, &child_stage, &child_rel)?;
            staged_any |= child_out.staged_any;
            if !child_out.all_staged {
                had_child_skip = true;
            }
            if self.cancelled {
                return Ok(StageOutcome {
                    staged_any,
                    all_staged: false,
                });
            }
        }
        if child_count == 0 {
            std::fs::create_dir_all(stage_dst)
                .map_err(|e| format!("ステージングフォルダ作成失敗: {e}"))?;
            self.completed_items += 1;
            self.dirs_to_remove_if_empty.push(src.to_path_buf());
            return Ok(StageOutcome {
                staged_any: true,
                all_staged: true,
            });
        }
        if !had_child_skip {
            self.dirs_to_remove_if_empty.push(src.to_path_buf());
        }
        Ok(StageOutcome {
            staged_any,
            all_staged: !had_child_skip,
        })
    }

    fn collect_file(
        &mut self,
        src: &Path,
        stage_dst: &Path,
        archive_rel: &str,
        name: &str,
        rel_lower: &str,
    ) -> Result<StageOutcome, String> {
        if let Some(&existing_is_dir) = self.existing_map.get(rel_lower) {
            if existing_is_dir {
                return Err(format!(
                    "書庫内に同名のフォルダが存在するため上書きできません: {archive_rel}"
                ));
            }
            let virtual_dst = self
                .dst_loc
                .archive_path
                .join(archive_rel.replace('/', "\\"));
            let action = self
                .session
                .resolve_conflict(src, &virtual_dst, &mut self.on_conflict);
            match action {
                fs::ConflictAction::Overwrite | fs::ConflictAction::OverwriteAll => {}
                fs::ConflictAction::Skip => {
                    self.skipped_items += 1;
                    return Ok(StageOutcome {
                        staged_any: false,
                        all_staged: false,
                    });
                }
                fs::ConflictAction::Cancel => {
                    self.cancelled = true;
                    return Ok(StageOutcome {
                        staged_any: false,
                        all_staged: false,
                    });
                }
            }
        }

        if let Some(parent) = stage_dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("ステージングフォルダ作成失敗: {e}"))?;
        }
        (self.on_progress)(name);
        std::fs::copy(src, stage_dst).map_err(|e| format!("一時コピー失敗: {e}"))?;
        self.completed_items += 1;
        self.files_to_remove.push(src.to_path_buf());
        Ok(StageOutcome {
            staged_any: true,
            all_staged: true,
        })
    }
}

fn cleanup_moved_local_sources(
    files_to_remove: &[PathBuf],
    dirs_to_remove_if_empty: &[PathBuf],
) -> Result<(), String> {
    for f in files_to_remove {
        fs::remove_file_clearing_readonly(f).map_err(|e| format!("元ファイル削除失敗: {e}"))?;
    }
    for d in dirs_to_remove_if_empty {
        let is_empty = std::fs::read_dir(d)
            .map(|mut rd| rd.next().is_none())
            .unwrap_or(false);
        if is_empty {
            let _ = fs::remove_dir_clearing_readonly(d);
        }
    }
    Ok(())
}

struct CollectedStageItems {
    staged_top_items: Vec<PathBuf>,
    completed_items: usize,
    files_to_remove: Vec<PathBuf>,
    dirs_to_remove_if_empty: Vec<PathBuf>,
}

fn collect_staged_archive_items(
    items: &[(PathBuf, String)],
    stage_root: &Path,
    dst_loc: &fs::ArchiveLocation,
    existing_map: &HashMap<String, bool>,
    is_move: bool,
    reporter: &ProgressReporter,
    report: &mut BatchTransferReport,
) -> Option<CollectedStageItems> {
    let mut session = fs::TransferSession::new();
    let mut collector = ArchiveStageCollector {
        session: &mut session,
        cancel: reporter.cancel_flag(),
        dst_loc,
        existing_map,
        on_conflict: |s: &Path, d: &Path| {
            reporter.ask_overwrite(s.to_path_buf(), d.to_path_buf(), is_move)
        },
        on_progress: |name: &str| {
            reporter.update(
                &format!("準備中: {name}"),
                "書庫追加用に準備しています...",
                250,
                1000,
            );
        },
        completed_items: 0,
        skipped_items: 0,
        cancelled: false,
        files_to_remove: Vec::new(),
        dirs_to_remove_if_empty: Vec::new(),
    };

    let mut staged_top_items: Vec<PathBuf> = Vec::new();
    for (src_path, name) in items {
        let stage_dst = stage_root.join(name);
        let arc_rel = dst_loc.join_inner(name);
        match collector.collect_entry(src_path, &stage_dst, &arc_rel) {
            Ok(outcome) => {
                if outcome.staged_any && stage_dst.exists() {
                    staged_top_items.push(stage_dst);
                    report.last_completed_name = Some(name.clone());
                }
            }
            Err(e) => {
                report.first_error = Some(e);
                return None;
            }
        }
        if collector.cancelled {
            report.cancelled = true;
            report.total_skipped = collector.skipped_items;
            return None;
        }
    }

    report.total_skipped = collector.skipped_items;
    Some(CollectedStageItems {
        staged_top_items,
        completed_items: collector.completed_items,
        files_to_remove: collector.files_to_remove,
        dirs_to_remove_if_empty: collector.dirs_to_remove_if_empty,
    })
}

fn commit_staged_items_to_archive(
    dst_loc: &fs::ArchiveLocation,
    staged: &CollectedStageItems,
    is_move: bool,
    reporter: &ProgressReporter,
    report: &mut BatchTransferReport,
) {
    let arc_name = dst_loc
        .archive_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "書庫".to_string());
    let mut last_tick = 0u64;
    match fs::add_entries_to_archive(
        dst_loc,
        &staged.staged_top_items,
        reporter.cancel_flag(),
        &mut |elapsed_ms| {
            let secs = elapsed_ms / 100;
            if secs != last_tick || last_tick == 0 {
                last_tick = secs;
                let bar = 300 + ((elapsed_ms / 120) % 70) * 10;
                reporter.update(
                    &format!("{arc_name} へ書庫追加中..."),
                    &format!("経過時間: {:.1} 秒", elapsed_ms as f64 / 1000.0),
                    bar,
                    1000,
                );
            }
        },
    ) {
        Ok(fs::ArchiveOutcome::Completed) => {
            report.total_completed = staged.completed_items;
            if is_move
                && let Err(e) = cleanup_moved_local_sources(
                    &staged.files_to_remove,
                    &staged.dirs_to_remove_if_empty,
                )
            {
                report.first_error = Some(e);
            }
        }
        Ok(fs::ArchiveOutcome::Cancelled) => {
            report.cancelled = true;
        }
        Err(e) => {
            report.first_error = Some(e);
        }
    }
}

fn stage_and_add_to_archive(
    items: &[(PathBuf, String)],
    dst_loc: &fs::ArchiveLocation,
    is_move: bool,
    reporter: &ProgressReporter,
) -> BatchTransferReport {
    let mut report = BatchTransferReport::default();

    let raw_entries = match fs::list_archive_raw_entries_cancellable(
        &dst_loc.archive_path,
        reporter.cancel_flag(),
    ) {
        Ok(e) => e,
        Err(fs::DirectoryLoadError::Cancelled) => {
            report.cancelled = true;
            return report;
        }
        Err(e) => {
            report.first_error = Some(e.into_message());
            return report;
        }
    };
    let existing_map = build_archive_existing_map(&raw_entries);
    let stage = match fs::TempDirGuard::new("p2f_arc_stage") {
        Ok(g) => g,
        Err(e) => {
            report.first_error = Some(e);
            return report;
        }
    };

    let Some(staged) = collect_staged_archive_items(
        items,
        stage.path(),
        dst_loc,
        &existing_map,
        is_move,
        reporter,
        &mut report,
    ) else {
        return report;
    };

    if staged.staged_top_items.is_empty() {
        return report;
    }

    commit_staged_items_to_archive(dst_loc, &staged, is_move, reporter, &mut report);
    report
}

pub(super) fn execute_local_to_archive_transfer(
    hwnd_main: HWND,
    items: &[(PathBuf, String)],
    dst_loc: &fs::ArchiveLocation,
    is_move: bool,
) -> BatchTransferReport {
    let owned_items = items.to_vec();
    let owned_dst = dst_loc.clone();
    let op_label = if is_move { "移動" } else { "コピー" };
    let title = format!("書庫へ{op_label}中");

    run_with_progress_dialog(
        hwnd_main,
        &title,
        &format!("{op_label}対象を確認しています..."),
        move |reporter| stage_and_add_to_archive(&owned_items, &owned_dst, is_move, &reporter),
    )
    .unwrap_or_else(BatchTransferReport::cancelled_default)
}

pub(super) fn run_archive_extract_step(
    archive_path: &Path,
    inner_paths: &[String],
    temp_dir: &Path,
    reporter: &ProgressReporter,
    detail: &str,
) -> Result<fs::ArchiveOutcome, String> {
    let mut last_tick = 0u64;
    fs::extract_archive_items_to_temp(
        archive_path,
        inner_paths,
        temp_dir,
        reporter.cancel_flag(),
        &mut |elapsed_ms| {
            let secs = elapsed_ms / 100;
            if secs != last_tick || last_tick == 0 {
                last_tick = secs;
                let bar = ((elapsed_ms / 120) % 50) * 10;
                reporter.update(
                    detail,
                    &format!("経過時間: {:.1} 秒", elapsed_ms as f64 / 1000.0),
                    bar,
                    1000,
                );
            }
        },
    )
}

enum ExtractTempResult {
    Ready {
        _temp: fs::TempDirGuard,
        items: Vec<(PathBuf, String, String)>,
    },
    EarlyReport(BatchTransferReport),
}

fn extract_items_to_temp_guard(
    src_loc: &fs::ArchiveLocation,
    items: &[(PathBuf, String)],
    temp_prefix: &str,
    extract_detail: &str,
    reporter: &ProgressReporter,
) -> ExtractTempResult {
    let mut report = BatchTransferReport::default();
    let temp = match fs::TempDirGuard::new(temp_prefix) {
        Ok(t) => t,
        Err(e) => {
            report.first_error = Some(e);
            return ExtractTempResult::EarlyReport(report);
        }
    };
    let inner_paths: Vec<String> = items
        .iter()
        .map(|(_, name)| src_loc.join_inner(name))
        .collect();

    match run_archive_extract_step(
        &src_loc.archive_path,
        &inner_paths,
        temp.path(),
        reporter,
        extract_detail,
    ) {
        Ok(fs::ArchiveOutcome::Completed) => {}
        Ok(fs::ArchiveOutcome::Cancelled) => {
            report.cancelled = true;
            return ExtractTempResult::EarlyReport(report);
        }
        Err(e) => {
            report.first_error = Some(e);
            return ExtractTempResult::EarlyReport(report);
        }
    }

    let temp_base = src_loc.temp_extract_base(temp.path());
    let mut extracted_items: Vec<(PathBuf, String, String)> = Vec::new();
    for ((_, name), inner_rel) in items.iter().zip(inner_paths) {
        let p = temp_base.join(name);
        if p.exists() {
            extracted_items.push((p, name.clone(), inner_rel));
        }
    }
    if extracted_items.is_empty() {
        report.first_error = Some("書庫から抽出できる項目が見つかりませんでした".to_string());
        return ExtractTempResult::EarlyReport(report);
    }

    ExtractTempResult::Ready {
        _temp: temp,
        items: extracted_items,
    }
}

fn delete_moved_from_source_archive(
    archive_path: &Path,
    moved_inner_paths: &[String],
    reporter: &ProgressReporter,
    report: &mut BatchTransferReport,
) {
    if moved_inner_paths.is_empty() || report.cancelled || report.first_error.is_some() {
        return;
    }
    reporter.update("元書庫から移動済み項目を削除中...", "", 950, 1000);
    match fs::delete_from_archive(
        archive_path,
        moved_inner_paths,
        reporter.cancel_flag(),
        &mut |_| {},
    ) {
        Ok(fs::ArchiveOutcome::Completed) => {}
        Ok(fs::ArchiveOutcome::Cancelled) => report.cancelled = true,
        Err(e) => report.first_error = Some(e),
    }
}

fn move_extracted_items_to_local(
    extracted_items: &[(PathBuf, String, String)],
    dst_dir: &Path,
    is_move: bool,
    op_label: &str,
    reporter: &ProgressReporter,
    report: &mut BatchTransferReport,
) -> Vec<String> {
    let paths: Vec<PathBuf> = extracted_items.iter().map(|(p, _, _)| p.clone()).collect();
    let totals = ProgressTotals::from_paths(&paths, reporter.cancel_flag());
    let mut session = fs::TransferSession::new();
    let mut done_bytes = 0u64;
    let mut done_items = 0usize;
    let verb = format!("{op_label}中");

    let mut on_conflict = |src: &Path, dst: &Path| {
        reporter.ask_overwrite(src.to_path_buf(), dst.to_path_buf(), is_move)
    };
    let mut on_progress = |name: &str, delta_bytes: u64, delta_items: usize| {
        done_bytes = done_bytes.saturating_add(delta_bytes);
        done_items += delta_items;
        totals.report(reporter, &verb, name, done_items, done_bytes);
    };

    let mut moved_inner_paths: Vec<String> = Vec::new();
    for (temp_item, name, inner_rel) in extracted_items {
        if reporter.is_cancelled() {
            report.cancelled = true;
            break;
        }
        match fs::move_entry_with_progress(
            temp_item,
            dst_dir,
            &mut session,
            reporter.cancel_flag(),
            &mut on_conflict,
            &mut on_progress,
        ) {
            Ok(stats) => {
                report.total_completed += stats.completed_items;
                report.total_skipped += stats.skipped_items;
                if stats.completed_items > 0 {
                    report.last_completed_name = Some(name.clone());
                }
                if !temp_item.exists() {
                    moved_inner_paths.push(inner_rel.clone());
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
    moved_inner_paths
}

pub(super) fn execute_archive_to_local_transfer(
    hwnd_main: HWND,
    src_loc: &fs::ArchiveLocation,
    items: &[(PathBuf, String)],
    dst_dir: &Path,
    is_move: bool,
) -> BatchTransferReport {
    let owned_src = src_loc.clone();
    let owned_items = items.to_vec();
    let owned_dst = dst_dir.to_path_buf();
    let op_label = if is_move { "移動" } else { "コピー" };
    let title = format!("書庫から{op_label}中");

    run_with_progress_dialog(
        hwnd_main,
        &title,
        "書庫から項目を抽出しています...",
        move |reporter| {
            let extracted_items = match extract_items_to_temp_guard(
                &owned_src,
                &owned_items,
                "p2f_arc_to_local",
                "書庫から抽出中...",
                &reporter,
            ) {
                ExtractTempResult::Ready { _temp, items } => (_temp, items),
                ExtractTempResult::EarlyReport(report) => return report,
            };
            let (_temp, extracted_items) = extracted_items;

            let mut report = BatchTransferReport::default();
            let moved_inner_paths = move_extracted_items_to_local(
                &extracted_items,
                &owned_dst,
                is_move,
                op_label,
                &reporter,
                &mut report,
            );
            if is_move {
                delete_moved_from_source_archive(
                    &owned_src.archive_path,
                    &moved_inner_paths,
                    &reporter,
                    &mut report,
                );
            }
            report
        },
    )
    .unwrap_or_else(BatchTransferReport::cancelled_default)
}

pub(super) fn execute_archive_to_archive_transfer(
    hwnd_main: HWND,
    src_loc: &fs::ArchiveLocation,
    items: &[(PathBuf, String)],
    dst_loc: &fs::ArchiveLocation,
    is_move: bool,
) -> BatchTransferReport {
    let owned_src = src_loc.clone();
    let owned_dst = dst_loc.clone();
    let owned_items = items.to_vec();
    let op_label = if is_move { "移動" } else { "コピー" };
    let title = format!("書庫間で{op_label}中");

    run_with_progress_dialog(
        hwnd_main,
        &title,
        "元書庫から項目を抽出しています...",
        move |reporter| {
            let (_temp, extracted_items) = match extract_items_to_temp_guard(
                &owned_src,
                &owned_items,
                "p2f_arc_to_arc",
                "元書庫から抽出中...",
                &reporter,
            ) {
                ExtractTempResult::Ready { _temp, items } => (_temp, items),
                ExtractTempResult::EarlyReport(report) => return report,
            };

            let extracted_pairs: Vec<(PathBuf, String)> = extracted_items
                .iter()
                .map(|(p, name, _)| (p.clone(), name.clone()))
                .collect();

            let mut report =
                stage_and_add_to_archive(&extracted_pairs, &owned_dst, is_move, &reporter);
            if is_move && !report.cancelled && report.first_error.is_none() {
                let moved_inner_paths: Vec<String> = extracted_items
                    .into_iter()
                    .filter(|(p, _, _)| !p.exists())
                    .map(|(_, _, rel)| rel)
                    .collect();
                delete_moved_from_source_archive(
                    &owned_src.archive_path,
                    &moved_inner_paths,
                    &reporter,
                    &mut report,
                );
            }

            report
        },
    )
    .unwrap_or_else(BatchTransferReport::cancelled_default)
}

#[cfg(test)]
mod tests {
    use super::{ArchiveStageCollector, StageOutcome, build_archive_existing_map};
    use crate::fs::{ArchiveLocation, ConflictAction, RawArchiveEntry, TransferSession};
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn test_archive_stage_collector_skips_empty_dir_creation_when_all_children_skipped() {
        let base = std::env::temp_dir().join("p2f_stage_collector_skip_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_pack = base.join("src").join("pack");
        let src_empty = base.join("src").join("empty_dir");
        let stage_root = base.join("stage");
        std::fs::create_dir_all(&src_pack).unwrap();
        std::fs::create_dir_all(&src_empty).unwrap();
        std::fs::create_dir_all(&stage_root).unwrap();
        std::fs::write(src_pack.join("dup.txt"), b"new").unwrap();

        let existing = build_archive_existing_map(&[RawArchiveEntry {
            path: "pack/dup.txt".to_string(),
            is_dir: false,
            size: 3,
            modified_str: String::new(),
            modified_ms: 0,
            is_hidden: false,
            attr_str: String::new(),
        }]);
        let dst_loc = ArchiveLocation {
            archive_path: base.join("target.zip"),
            inner_dir: String::new(),
        };
        let cancel = AtomicBool::new(false);
        let mut session = TransferSession::new();
        let mut collector = ArchiveStageCollector {
            session: &mut session,
            cancel: &cancel,
            dst_loc: &dst_loc,
            existing_map: &existing,
            on_conflict: |_: &Path, _: &Path| ConflictAction::Skip,
            on_progress: |_: &str| {},
            completed_items: 0,
            skipped_items: 0,
            cancelled: false,
            files_to_remove: Vec::new(),
            dirs_to_remove_if_empty: Vec::new(),
        };

        // 全子ファイルスキップ時はステージングフォルダ自体を作成しない
        let stage_pack = stage_root.join("pack");
        let out_pack = collector
            .collect_entry(&src_pack, &stage_pack, "pack")
            .unwrap();
        assert_eq!(
            out_pack,
            StageOutcome {
                staged_any: false,
                all_staged: false,
            }
        );
        assert!(!stage_pack.exists());
        assert_eq!(collector.skipped_items, 1);

        // 元が空フォルダの場合はステージングフォルダを作成する
        let stage_empty = stage_root.join("empty_dir");
        let out_empty = collector
            .collect_entry(&src_empty, &stage_empty, "empty_dir")
            .unwrap();
        assert_eq!(
            out_empty,
            StageOutcome {
                staged_any: true,
                all_staged: true,
            }
        );
        assert!(stage_empty.is_dir());
        assert_eq!(collector.completed_items, 1);

        let _ = std::fs::remove_dir_all(&base);
    }
}
