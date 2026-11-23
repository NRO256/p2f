use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub fn estimate_operation_totals(
    paths: &[PathBuf],
    cancel: &AtomicBool,
    max_entries: usize,
) -> (usize, u64) {
    let mut count = 0usize;
    let mut bytes = 0u64;
    let mut stack = Vec::new();

    for path in paths {
        if cancel.load(Ordering::Relaxed) || count >= max_entries {
            return (count, bytes);
        }
        let Ok(meta) = fs::symlink_metadata(path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_dir() {
            if !ft.is_symlink() {
                stack.push(path.clone());
            }
            count += 1;
        } else {
            count += 1;
            bytes = bytes.saturating_add(meta.len());
        }
    }

    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry_res in rd {
            if cancel.load(Ordering::Relaxed) || count >= max_entries {
                return (count, bytes);
            }
            let Ok(entry) = entry_res else {
                continue;
            };
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            let ft = meta.file_type();
            count += 1;
            if ft.is_dir() {
                if !ft.is_symlink() {
                    stack.push(p);
                }
            } else if ft.is_file() {
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }

    (count, bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictAction {
    Overwrite,
    OverwriteAll,
    Skip,
    Cancel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TransferStats {
    pub completed_items: usize,
    pub skipped_items: usize,
    pub cancelled: bool,
}

impl TransferStats {
    fn merge(&mut self, other: Self) {
        self.completed_items += other.completed_items;
        self.skipped_items += other.skipped_items;
        self.cancelled |= other.cancelled;
    }
}

#[derive(Debug, Default)]
pub struct TransferSession {
    overwrite_all: bool,
    cancelled: bool,
}

impl TransferSession {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn resolve_conflict<F>(
        &mut self,
        src: &Path,
        dst: &Path,
        on_conflict: &mut F,
    ) -> ConflictAction
    where
        F: FnMut(&Path, &Path) -> ConflictAction,
    {
        if self.cancelled {
            return ConflictAction::Cancel;
        }
        if self.overwrite_all {
            return ConflictAction::Overwrite;
        }
        let action = on_conflict(src, dst);
        match action {
            ConflictAction::OverwriteAll => {
                self.overwrite_all = true;
                ConflictAction::Overwrite
            }
            ConflictAction::Cancel => {
                self.cancelled = true;
                ConflictAction::Cancel
            }
            other => other,
        }
    }
}

pub(crate) fn components_equal_ignore_case(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.to_lowercase() == b.to_lowercase()
    }
}

pub(crate) fn paths_equal_ignore_case(a: &Path, b: &Path) -> bool {
    let mut a_it = a.components();
    let mut b_it = b.components();
    loop {
        match (a_it.next(), b_it.next()) {
            (None, None) => return true,
            (Some(ac), Some(bc)) => {
                let s = ac.as_os_str().to_string_lossy();
                let d = bc.as_os_str().to_string_lossy();
                if !components_equal_ignore_case(&s, &d) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

pub(crate) fn is_same_or_descendant(src: &Path, dst_dir: &Path) -> bool {
    let src_abs = fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
    let dst_abs = fs::canonicalize(dst_dir).unwrap_or_else(|_| dst_dir.to_path_buf());
    let mut src_it = src_abs.components();
    let mut dst_it = dst_abs.components();
    loop {
        match (src_it.next(), dst_it.next()) {
            (None, _) => return true,
            (Some(_), None) => return false,
            (Some(sc), Some(dc)) => {
                let s = sc.as_os_str().to_string_lossy();
                let d = dc.as_os_str().to_string_lossy();
                if !components_equal_ignore_case(&s, &d) {
                    return false;
                }
            }
        }
    }
}

fn resolve_transfer_target(src: &Path, dst_dir: &Path, op_label: &str) -> Result<PathBuf, String> {
    let Some(file_name) = src.file_name() else {
        return Err("ファイル名が不正です".to_string());
    };
    let target = dst_dir.join(file_name);

    // 同一パスのガード
    if paths_equal_ignore_case(src, &target) {
        return Err(format!("同一フォルダへの{op_label}はできません"));
    }
    if src.is_dir() && is_same_or_descendant(src, dst_dir) {
        return Err(format!(
            "自分自身またはそのサブフォルダへ{op_label}することはできません"
        ));
    }

    Ok(target)
}

const TRANSFER_CHUNK_SIZE: usize = 512 * 1024;

struct TransferCtx<'a, F, P> {
    session: &'a mut TransferSession,
    cancel: &'a AtomicBool,
    buf: &'a mut [u8],
    on_conflict: &'a mut F,
    on_progress: &'a mut P,
}

fn copy_file_chunked<P>(
    src: &Path,
    dst: &Path,
    display_name: &str,
    cancel: &AtomicBool,
    buf: &mut [u8],
    on_progress: &mut P,
) -> Result<bool, String>
where
    P: FnMut(&str, u64, usize),
{
    let mut src_file = fs::File::open(src).map_err(|e| format!("コピー元を開けません: {e}"))?;
    let mtime = src_file.metadata().ok().and_then(|m| m.modified().ok());
    let mut dst_file =
        fs::File::create(dst).map_err(|e| format!("コピー先を作成できません: {e}"))?;

    on_progress(display_name, 0, 0);

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(dst_file);
            let _ = fs::remove_file(dst);
            return Ok(false);
        }

        let read_len = src_file
            .read(buf)
            .map_err(|e| format!("読み込み失敗: {e}"))?;
        if read_len == 0 {
            break;
        }

        if let Err(e) = dst_file.write_all(&buf[..read_len]) {
            drop(dst_file);
            let _ = fs::remove_file(dst);
            return Err(format!("書き込み失敗: {e}"));
        }
        on_progress(display_name, read_len as u64, 0);
    }

    if let Some(time) = mtime {
        let _ = dst_file.set_modified(time);
    }

    Ok(true)
}

fn transfer_file_with<F, P>(
    src: &Path,
    dst: &Path,
    is_move: bool,
    ctx: &mut TransferCtx<'_, F, P>,
) -> Result<TransferStats, String>
where
    F: FnMut(&Path, &Path) -> ConflictAction,
    P: FnMut(&str, u64, usize),
{
    let mut stats = TransferStats::default();
    if ctx.session.is_cancelled() || ctx.cancel.load(Ordering::Relaxed) {
        ctx.session.cancelled = true;
        stats.cancelled = true;
        return Ok(stats);
    }

    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    if let Ok(dst_meta) = fs::symlink_metadata(dst) {
        if dst_meta.is_dir() {
            return Err(format!(
                "操作先に同名のフォルダが存在するため上書きできません: {}",
                dst.display()
            ));
        }
        match ctx.session.resolve_conflict(src, dst, ctx.on_conflict) {
            ConflictAction::Overwrite | ConflictAction::OverwriteAll => {}
            ConflictAction::Skip => {
                stats.skipped_items = 1;
                let skip_bytes = fs::symlink_metadata(src).map(|m| m.len()).unwrap_or(0);
                (ctx.on_progress)(&name, skip_bytes, 1);
                return Ok(stats);
            }
            ConflictAction::Cancel => {
                stats.cancelled = true;
                return Ok(stats);
            }
        }
    }

    if is_move && fs::rename(src, dst).is_ok() {
        let moved_bytes = fs::symlink_metadata(dst).map(|m| m.len()).unwrap_or(0);
        (ctx.on_progress)(&name, moved_bytes, 1);
        stats.completed_items = 1;
        return Ok(stats);
    }

    if !copy_file_chunked(src, dst, &name, ctx.cancel, ctx.buf, ctx.on_progress)? {
        ctx.session.cancelled = true;
        stats.cancelled = true;
        return Ok(stats);
    }

    if is_move {
        fs::remove_file(src).map_err(|e| format!("元ファイル削除失敗: {e}"))?;
    }
    (ctx.on_progress)(&name, 0, 1);
    stats.completed_items = 1;
    Ok(stats)
}

fn transfer_dir_with<F, P>(
    src: &Path,
    dst: &Path,
    is_move: bool,
    ctx: &mut TransferCtx<'_, F, P>,
) -> Result<TransferStats, String>
where
    F: FnMut(&Path, &Path) -> ConflictAction,
    P: FnMut(&str, u64, usize),
{
    let mut stats = TransferStats::default();
    if ctx.session.is_cancelled() || ctx.cancel.load(Ordering::Relaxed) {
        ctx.session.cancelled = true;
        stats.cancelled = true;
        return Ok(stats);
    }

    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut created_new_dir = false;
    match fs::symlink_metadata(dst) {
        Ok(dst_meta) => {
            if !dst_meta.is_dir() {
                return Err(format!(
                    "操作先に同名のファイルが存在するためフォルダを統合できません: {}",
                    dst.display()
                ));
            }
        }
        Err(_) => {
            if is_move && fs::rename(src, dst).is_ok() {
                (ctx.on_progress)(&name, 0, 1);
                stats.completed_items = 1;
                return Ok(stats);
            }
            fs::create_dir_all(dst).map_err(|e| format!("フォルダ作成失敗: {e}"))?;
            created_new_dir = true;
        }
    }

    let entries = fs::read_dir(src).map_err(|e| format!("フォルダ読み込み失敗: {e}"))?;
    let mut child_count = 0usize;
    for entry_res in entries {
        if ctx.session.is_cancelled() || ctx.cancel.load(Ordering::Relaxed) {
            ctx.session.cancelled = true;
            stats.cancelled = true;
            break;
        }
        let entry = entry_res.map_err(|e| format!("項目読み込み失敗: {e}"))?;
        child_count += 1;
        let child_src = entry.path();
        let child_dst = dst.join(entry.file_name());
        let child_stats = transfer_recursive_with(&child_src, &child_dst, is_move, ctx)?;
        stats.merge(child_stats);
        if stats.cancelled {
            break;
        }
    }

    if created_new_dir && child_count == 0 && !stats.cancelled {
        (ctx.on_progress)(&name, 0, 1);
        stats.completed_items += 1;
    }

    // 移動時はスキップやキャンセルが無い場合のみ空になった元フォルダを削除する
    if is_move && stats.skipped_items == 0 && !stats.cancelled {
        let is_empty = fs::read_dir(src)
            .map(|mut rd| rd.next().is_none())
            .unwrap_or(false);
        if is_empty {
            fs::remove_dir(src).map_err(|e| format!("元フォルダ削除失敗: {e}"))?;
        }
    }

    Ok(stats)
}

fn transfer_recursive_with<F, P>(
    src: &Path,
    dst: &Path,
    is_move: bool,
    ctx: &mut TransferCtx<'_, F, P>,
) -> Result<TransferStats, String>
where
    F: FnMut(&Path, &Path) -> ConflictAction,
    P: FnMut(&str, u64, usize),
{
    let src_meta = fs::symlink_metadata(src).map_err(|e| format!("操作元の参照失敗: {e}"))?;
    if src_meta.is_dir() {
        transfer_dir_with(src, dst, is_move, ctx)
    } else {
        transfer_file_with(src, dst, is_move, ctx)
    }
}

fn transfer_entry_with_progress<F, P>(
    src: &Path,
    dst_dir: &Path,
    is_move: bool,
    session: &mut TransferSession,
    cancel: &AtomicBool,
    on_conflict: &mut F,
    on_progress: &mut P,
) -> Result<TransferStats, String>
where
    F: FnMut(&Path, &Path) -> ConflictAction,
    P: FnMut(&str, u64, usize),
{
    let op_label = if is_move { "移動" } else { "コピー" };
    let target = resolve_transfer_target(src, dst_dir, op_label)?;
    let mut buf = vec![0u8; TRANSFER_CHUNK_SIZE];
    let mut ctx = TransferCtx {
        session,
        cancel,
        buf: &mut buf,
        on_conflict,
        on_progress,
    };
    transfer_recursive_with(src, &target, is_move, &mut ctx)
}

pub fn move_entry_with_progress<F, P>(
    src: &Path,
    dst_dir: &Path,
    session: &mut TransferSession,
    cancel: &AtomicBool,
    on_conflict: &mut F,
    on_progress: &mut P,
) -> Result<TransferStats, String>
where
    F: FnMut(&Path, &Path) -> ConflictAction,
    P: FnMut(&str, u64, usize),
{
    transfer_entry_with_progress(
        src,
        dst_dir,
        true,
        session,
        cancel,
        on_conflict,
        on_progress,
    )
}

pub fn copy_entry_with_progress<F, P>(
    src: &Path,
    dst_dir: &Path,
    session: &mut TransferSession,
    cancel: &AtomicBool,
    on_conflict: &mut F,
    on_progress: &mut P,
) -> Result<TransferStats, String>
where
    F: FnMut(&Path, &Path) -> ConflictAction,
    P: FnMut(&str, u64, usize),
{
    transfer_entry_with_progress(
        src,
        dst_dir,
        false,
        session,
        cancel,
        on_conflict,
        on_progress,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_components_equal_ignore_case() {
        assert!(components_equal_ignore_case("Windows", "windows"));
        assert!(!components_equal_ignore_case("Windows", "System32"));
        assert!(components_equal_ignore_case("作業Folder", "作業folder"));
    }

    #[test]
    fn test_paths_equal_ignore_case() {
        assert!(paths_equal_ignore_case(
            Path::new("C:\\Work\\Docs"),
            Path::new("c:\\work\\docs")
        ));
        assert!(!paths_equal_ignore_case(
            Path::new("C:\\Work"),
            Path::new("C:\\Work\\Docs")
        ));
    }
}
