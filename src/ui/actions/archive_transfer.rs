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

struct ArchiveStageCollector<'a> {
    session: &'a mut fs::TransferSession,
    reporter: &'a ProgressReporter,
    dst_loc: &'a fs::ArchiveLocation,
    existing_map: &'a HashMap<String, bool>,
    is_move: bool,
    completed_items: usize,
    skipped_items: usize,
    cancelled: bool,
    files_to_remove: Vec<PathBuf>,
    dirs_to_remove_if_empty: Vec<PathBuf>,
}

impl ArchiveStageCollector<'_> {
    fn collect_entry(
        &mut self,
        src: &Path,
        stage_dst: &Path,
        archive_rel: &str,
    ) -> Result<bool, String> {
        if self.cancelled || self.session.is_cancelled() || self.reporter.is_cancelled() {
            self.cancelled = true;
            return Ok(false);
        }

        let meta = std::fs::symlink_metadata(src).map_err(|e| format!("操作元の参照失敗: {e}"))?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            return Err(format!(
                "シンボリックリンクまたはジャンクションは書庫へ追加できません: {}",
                src.display()
            ));
        }
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let rel_lower = archive_rel.to_lowercase();

        if ft.is_dir() {
            if self.existing_map.get(&rel_lower) == Some(&false) {
                return Err(format!(
                    "書庫内に同名のファイルが存在するためフォルダを統合できません: {archive_rel}"
                ));
            }
            std::fs::create_dir_all(stage_dst)
                .map_err(|e| format!("ステージングフォルダ作成失敗: {e}"))?;

            let entries =
                std::fs::read_dir(src).map_err(|e| format!("フォルダ読み込み失敗: {e}"))?;
            let mut child_count = 0usize;
            let mut had_child_skip = false;
            for entry_res in entries {
                if self.cancelled || self.reporter.is_cancelled() {
                    self.cancelled = true;
                    return Ok(false);
                }
                let entry = entry_res.map_err(|e| format!("項目読み込み失敗: {e}"))?;
                child_count += 1;
                let child_src = entry.path();
                let child_name = entry.file_name();
                let child_stage = stage_dst.join(&child_name);
                let child_rel = format!("{archive_rel}/{}", child_name.to_string_lossy());
                let staged_child = self.collect_entry(&child_src, &child_stage, &child_rel)?;
                if !staged_child {
                    had_child_skip = true;
                }
            }
            if child_count == 0 {
                self.completed_items += 1;
            }
            if !had_child_skip {
                self.dirs_to_remove_if_empty.push(src.to_path_buf());
            }
            Ok(child_count == 0 || !had_child_skip)
        } else {
            if let Some(&existing_is_dir) = self.existing_map.get(&rel_lower) {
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
                    .resolve_conflict(src, &virtual_dst, &mut |s, d| {
                        self.reporter
                            .ask_overwrite(s.to_path_buf(), d.to_path_buf(), self.is_move)
                    });
                match action {
                    fs::ConflictAction::Overwrite | fs::ConflictAction::OverwriteAll => {}
                    fs::ConflictAction::Skip => {
                        self.skipped_items += 1;
                        return Ok(false);
                    }
                    fs::ConflictAction::Cancel => {
                        self.cancelled = true;
                        return Ok(false);
                    }
                }
            }

            if let Some(parent) = stage_dst.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("ステージングフォルダ作成失敗: {e}"))?;
            }
            self.reporter.update(
                &format!("準備中: {name}"),
                "書庫追加用に準備しています...",
                250,
                1000,
            );
            std::fs::copy(src, stage_dst).map_err(|e| format!("一時コピー失敗: {e}"))?;
            self.completed_items += 1;
            self.files_to_remove.push(src.to_path_buf());
            Ok(true)
        }
    }
}

fn stage_and_add_to_archive(
    items: &[(PathBuf, String)],
    dst_loc: &fs::ArchiveLocation,
    is_move: bool,
    reporter: &ProgressReporter,
) -> BatchTransferReport {
    let mut report = BatchTransferReport {
        last_completed_name: None,
        total_completed: 0,
        total_skipped: 0,
        cancelled: false,
        first_error: None,
    };

    let raw_entries = match fs::list_archive_raw_entries(&dst_loc.archive_path) {
        Ok(e) => e,
        Err(e) => {
            report.first_error = Some(e);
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

    let mut session = fs::TransferSession::new();
    let mut collector = ArchiveStageCollector {
        session: &mut session,
        reporter,
        dst_loc,
        existing_map: &existing_map,
        is_move,
        completed_items: 0,
        skipped_items: 0,
        cancelled: false,
        files_to_remove: Vec::new(),
        dirs_to_remove_if_empty: Vec::new(),
    };

    let mut staged_top_items: Vec<PathBuf> = Vec::new();
    for (src_path, name) in items {
        let stage_dst = stage.path().join(name);
        let arc_rel = dst_loc.join_inner(name);
        match collector.collect_entry(src_path, &stage_dst, &arc_rel) {
            Ok(_) => {
                if stage_dst.exists() {
                    staged_top_items.push(stage_dst);
                    report.last_completed_name = Some(name.clone());
                }
            }
            Err(e) => {
                report.first_error = Some(e);
                return report;
            }
        }
        if collector.cancelled {
            report.cancelled = true;
            report.total_skipped = collector.skipped_items;
            return report;
        }
    }

    report.total_skipped = collector.skipped_items;
    if staged_top_items.is_empty() {
        return report;
    }

    let arc_name = dst_loc
        .archive_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "書庫".to_string());
    let mut last_tick = 0u64;
    match fs::add_entries_to_archive(
        dst_loc,
        &staged_top_items,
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
            report.total_completed = collector.completed_items;
            if is_move {
                for f in &collector.files_to_remove {
                    if let Err(e) = std::fs::remove_file(f) {
                        report.first_error = Some(format!("元ファイル削除失敗: {e}"));
                        return report;
                    }
                }
                for d in &collector.dirs_to_remove_if_empty {
                    let is_empty = std::fs::read_dir(d)
                        .map(|mut rd| rd.next().is_none())
                        .unwrap_or(false);
                    if is_empty {
                        let _ = std::fs::remove_dir(d);
                    }
                }
            }
        }
        Ok(fs::ArchiveOutcome::Cancelled) => {
            report.cancelled = true;
        }
        Err(e) => {
            report.first_error = Some(e);
        }
    }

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
    .unwrap_or(BatchTransferReport {
        last_completed_name: None,
        total_completed: 0,
        total_skipped: 0,
        cancelled: true,
        first_error: None,
    })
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
            let mut report = BatchTransferReport {
                last_completed_name: None,
                total_completed: 0,
                total_skipped: 0,
                cancelled: false,
                first_error: None,
            };

            let temp = match fs::TempDirGuard::new("p2f_arc_to_local") {
                Ok(t) => t,
                Err(e) => {
                    report.first_error = Some(e);
                    return report;
                }
            };
            let inner_paths: Vec<String> = owned_items
                .iter()
                .map(|(_, name)| owned_src.join_inner(name))
                .collect();

            match run_archive_extract_step(
                &owned_src.archive_path,
                &inner_paths,
                temp.path(),
                &reporter,
                "書庫から抽出中...",
            ) {
                Ok(fs::ArchiveOutcome::Completed) => {}
                Ok(fs::ArchiveOutcome::Cancelled) => {
                    report.cancelled = true;
                    return report;
                }
                Err(e) => {
                    report.first_error = Some(e);
                    return report;
                }
            }

            let temp_base = owned_src.temp_extract_base(temp.path());
            let mut extracted_items: Vec<(PathBuf, String, String)> = Vec::new();
            for ((_, name), inner_rel) in owned_items.iter().zip(inner_paths) {
                let p = temp_base.join(name);
                if p.exists() {
                    extracted_items.push((p, name.clone(), inner_rel));
                }
            }
            if extracted_items.is_empty() {
                report.first_error =
                    Some("書庫から抽出できる項目が見つかりませんでした".to_string());
                return report;
            }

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
                totals.report(&reporter, &verb, name, done_items, done_bytes);
            };

            let mut moved_inner_paths: Vec<String> = Vec::new();
            for (temp_item, name, inner_rel) in &extracted_items {
                if reporter.is_cancelled() {
                    report.cancelled = true;
                    break;
                }
                match fs::move_entry_with_progress(
                    temp_item,
                    &owned_dst,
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

            if is_move
                && !moved_inner_paths.is_empty()
                && !report.cancelled
                && report.first_error.is_none()
            {
                reporter.update("元書庫から移動済み項目を削除中...", "", 950, 1000);
                match fs::delete_from_archive(
                    &owned_src.archive_path,
                    &moved_inner_paths,
                    reporter.cancel_flag(),
                    &mut |_| {},
                ) {
                    Ok(fs::ArchiveOutcome::Completed) => {}
                    Ok(fs::ArchiveOutcome::Cancelled) => {
                        report.cancelled = true;
                    }
                    Err(e) => {
                        report.first_error = Some(e);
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
            let mut report = BatchTransferReport {
                last_completed_name: None,
                total_completed: 0,
                total_skipped: 0,
                cancelled: false,
                first_error: None,
            };

            let temp = match fs::TempDirGuard::new("p2f_arc_to_arc") {
                Ok(t) => t,
                Err(e) => {
                    report.first_error = Some(e);
                    return report;
                }
            };
            let inner_paths: Vec<String> = owned_items
                .iter()
                .map(|(_, name)| owned_src.join_inner(name))
                .collect();

            match run_archive_extract_step(
                &owned_src.archive_path,
                &inner_paths,
                temp.path(),
                &reporter,
                "元書庫から抽出中...",
            ) {
                Ok(fs::ArchiveOutcome::Completed) => {}
                Ok(fs::ArchiveOutcome::Cancelled) => {
                    report.cancelled = true;
                    return report;
                }
                Err(e) => {
                    report.first_error = Some(e);
                    return report;
                }
            }

            let temp_base = owned_src.temp_extract_base(temp.path());
            let mut extracted_pairs: Vec<(PathBuf, String)> = Vec::new();
            let mut inner_by_name: Vec<(PathBuf, String)> = Vec::new();
            for ((_, name), inner_rel) in owned_items.iter().zip(inner_paths) {
                let p = temp_base.join(name);
                if p.exists() {
                    extracted_pairs.push((p.clone(), name.clone()));
                    inner_by_name.push((p, inner_rel));
                }
            }
            if extracted_pairs.is_empty() {
                report.first_error =
                    Some("書庫から抽出できる項目が見つかりませんでした".to_string());
                return report;
            }

            report = stage_and_add_to_archive(&extracted_pairs, &owned_dst, is_move, &reporter);
            if is_move && !report.cancelled && report.first_error.is_none() {
                let moved_inner_paths: Vec<String> = inner_by_name
                    .into_iter()
                    .filter(|(p, _)| !p.exists())
                    .map(|(_, rel)| rel)
                    .collect();
                if !moved_inner_paths.is_empty() {
                    reporter.update("元書庫から移動済み項目を削除中...", "", 950, 1000);
                    match fs::delete_from_archive(
                        &owned_src.archive_path,
                        &moved_inner_paths,
                        reporter.cancel_flag(),
                        &mut |_| {},
                    ) {
                        Ok(fs::ArchiveOutcome::Completed) => {}
                        Ok(fs::ArchiveOutcome::Cancelled) => report.cancelled = true,
                        Err(e) => report.first_error = Some(e),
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
