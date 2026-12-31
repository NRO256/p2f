use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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
            if !super::is_link_or_junction(path, &meta) {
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
                if !super::is_link_or_junction(&p, &meta) {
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

pub(crate) fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy().replace('/', "\\");
    if s.as_bytes()
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(br"\\?\UNC\"))
    {
        PathBuf::from(format!(r"\\{}", &s[8..]))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        PathBuf::from(s)
    }
}

fn normalize_lexical_components(path: &Path) -> PathBuf {
    use std::path::Component;
    let stripped = strip_verbatim_prefix(path);
    let mut out = PathBuf::new();
    for comp in stripped.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_)) | None
                ) {
                    out.pop();
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    normalize_lexical_components(&abs)
}

fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return strip_verbatim_prefix(&canon);
    }
    let lex = lexical_normalize(path);
    let mut suffix_parts: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = lex.as_path();
    while let Some(name) = cur.file_name() {
        suffix_parts.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        if let Ok(canon_parent) = fs::canonicalize(parent) {
            let mut res = strip_verbatim_prefix(&canon_parent);
            for part in suffix_parts.iter().rev() {
                res.push(part);
            }
            return res;
        }
        cur = parent;
    }
    lex
}

pub(crate) fn paths_equal_ignore_case(a: &Path, b: &Path) -> bool {
    if let Some(eq) = super::network::virtual_network_paths_equal(a, b) {
        return eq;
    }
    let a_norm = strip_verbatim_prefix(a);
    let b_norm = strip_verbatim_prefix(b);
    let mut a_it = a_norm.components();
    let mut b_it = b_norm.components();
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

pub(crate) fn same_physical_path(a: &Path, b: &Path) -> bool {
    paths_equal_ignore_case(&canonicalize_best_effort(a), &canonicalize_best_effort(b))
}

fn components_is_same_or_descendant(anc: &Path, path: &Path) -> bool {
    let mut anc_it = anc.components();
    let mut path_it = path.components();
    let mut has_any = false;
    loop {
        match (anc_it.next(), path_it.next()) {
            (None, _) => return has_any,
            (Some(_), None) => return false,
            (Some(ac), Some(pc)) => {
                has_any = true;
                let s = ac.as_os_str().to_string_lossy();
                let d = pc.as_os_str().to_string_lossy();
                if !components_equal_ignore_case(&s, &d) {
                    return false;
                }
            }
        }
    }
}

/// ファイルシステム I/O を一切行わず、字句ベースで `path` が `ancestor` 自身またはその配下かを判定する。
pub(crate) fn is_same_or_descendant_lexical(ancestor: &Path, path: &Path) -> bool {
    let anc_norm = normalize_lexical_components(ancestor);
    let path_norm = normalize_lexical_components(path);
    components_is_same_or_descendant(&anc_norm, &path_norm)
}

pub(crate) fn is_same_or_descendant(src: &Path, dst_dir: &Path) -> bool {
    let src_abs = canonicalize_best_effort(src);
    let dst_abs = canonicalize_best_effort(dst_dir);
    components_is_same_or_descendant(&src_abs, &dst_abs)
}

fn resolve_transfer_target(src: &Path, dst_dir: &Path, op_label: &str) -> Result<PathBuf, String> {
    let Some(file_name) = src.file_name() else {
        return Err("ファイル名が不正です".to_string());
    };
    let target = dst_dir.join(file_name);

    // 同一実体パスのガード
    if same_physical_path(src, &target) {
        return Err(format!("同一フォルダへの{op_label}はできません"));
    }
    let is_real_dir = fs::symlink_metadata(src)
        .is_ok_and(|m| m.file_type().is_dir() && !super::is_link_or_junction(src, &m));
    if is_real_dir && is_same_or_descendant(src, dst_dir) {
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
    fast_rename_disabled: bool,
}

struct TempCopyFileGuard {
    path: PathBuf,
    active: bool,
}

impl TempCopyFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn defuse(&mut self) {
        self.active = false;
    }
}

impl Drop for TempCopyFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn create_temp_copy_file(dst: &Path) -> Result<(TempCopyFileGuard, fs::File), String> {
    static COPY_TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    for _ in 0..64 {
        let seq = COPY_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = parent.join(format!(".p2f_copy_{pid}_{seq}.tmp"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(file) => return Ok((TempCopyFileGuard::new(tmp_path), file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("コピー先を作成できません: {e}")),
        }
    }
    Err("コピー先の一時ファイルを作成できませんでした".to_string())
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
    if same_physical_path(src, dst) {
        return Err("コピー元とコピー先が同一ファイルのため操作を中止しました".to_string());
    }
    let mut src_file = fs::File::open(src).map_err(|e| format!("コピー元を開けません: {e}"))?;
    let mtime = src_file.metadata().ok().and_then(|m| m.modified().ok());
    let (mut tmp_guard, mut dst_file) = create_temp_copy_file(dst)?;

    on_progress(display_name, 0, 0);

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(dst_file);
            return Ok(false);
        }

        let read_len = src_file
            .read(buf)
            .map_err(|e| format!("読み込み失敗: {e}"))?;
        if read_len == 0 {
            break;
        }

        dst_file
            .write_all(&buf[..read_len])
            .map_err(|e| format!("書き込み失敗: {e}"))?;
        on_progress(display_name, read_len as u64, 0);
    }

    dst_file.flush().map_err(|e| format!("書き込み失敗: {e}"))?;
    if let Some(time) = mtime {
        let _ = dst_file.set_modified(time);
    }
    drop(dst_file);

    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }

    super::move_file_replace_existing(tmp_guard.path(), dst)
        .map_err(|e| format!("コピー先の置換失敗: {e}"))?;
    tmp_guard.defuse();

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
        if super::is_link_or_junction(dst, &dst_meta) {
            return Err(format!(
                "操作先がシンボリックリンクまたはジャンクションのため上書きできません: {}",
                dst.display()
            ));
        }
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

    if is_move && !ctx.fast_rename_disabled && fs::rename(src, dst).is_ok() {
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
        super::remove_file_clearing_readonly(src)
            .map_err(|e| format!("元ファイル削除失敗: {e}"))?;
    }
    (ctx.on_progress)(&name, 0, 1);
    stats.completed_items = 1;
    Ok(stats)
}

fn try_fast_move_dir_with<E, P>(
    src: &Path,
    dst: &Path,
    name: &str,
    cancel: &AtomicBool,
    estimate_fn: E,
    on_progress: &mut P,
) -> Option<TransferStats>
where
    E: FnOnce(&Path, &AtomicBool) -> (usize, u64),
    P: FnMut(&str, u64, usize),
{
    let (est_items, est_bytes) = estimate_fn(src, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Some(TransferStats {
            completed_items: 0,
            skipped_items: 0,
            cancelled: true,
        });
    }
    if fs::rename(src, dst).is_ok() {
        let count = est_items.max(1);
        on_progress(name, est_bytes, count);
        return Some(TransferStats {
            completed_items: count,
            skipped_items: 0,
            cancelled: false,
        });
    }
    None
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

    match fs::symlink_metadata(dst) {
        Ok(dst_meta) => {
            if super::is_link_or_junction(dst, &dst_meta) {
                return Err(format!(
                    "操作先がシンボリックリンクまたはジャンクションのためフォルダを統合できません: {}",
                    dst.display()
                ));
            }
            if !dst_meta.is_dir() {
                return Err(format!(
                    "操作先に同名のファイルが存在するためフォルダを統合できません: {}",
                    dst.display()
                ));
            }
        }
        Err(_) => {
            if is_move && !ctx.fast_rename_disabled {
                if let Some(fast_stats) = try_fast_move_dir_with(
                    src,
                    dst,
                    &name,
                    ctx.cancel,
                    |p, c| estimate_operation_totals(&[p.to_path_buf()], c, 10_000),
                    ctx.on_progress,
                ) {
                    if fast_stats.cancelled {
                        ctx.session.cancelled = true;
                    }
                    return Ok(fast_stats);
                }
                // 異ボリューム等で上位フォルダの高速移動に失敗したため、配下サブフォルダでの重複見積もりと rename 試行を抑止する
                ctx.fast_rename_disabled = true;
            }
            fs::create_dir_all(dst).map_err(|e| format!("フォルダ作成失敗: {e}"))?;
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

    if child_count == 0 && !stats.cancelled {
        (ctx.on_progress)(&name, 0, 1);
        stats.completed_items += 1;
    }

    // 移動時はスキップやキャンセルが無い場合のみ空になった元フォルダを削除する
    if is_move && stats.skipped_items == 0 && !stats.cancelled {
        let is_empty = fs::read_dir(src)
            .map(|mut rd| rd.next().is_none())
            .unwrap_or(false);
        if is_empty {
            super::remove_dir_clearing_readonly(src)
                .map_err(|e| format!("元フォルダ削除失敗: {e}"))?;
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
    let ft = src_meta.file_type();
    if super::is_link_or_junction(src, &src_meta) {
        if is_move && fs::symlink_metadata(dst).is_err() && fs::rename(src, dst).is_ok() {
            let name = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            (ctx.on_progress)(&name, 0, 1);
            return Ok(TransferStats {
                completed_items: 1,
                skipped_items: 0,
                cancelled: false,
            });
        }
        return Err(format!(
            "シンボリックリンクまたはジャンクションは{}できません: {}",
            if is_move {
                "異ドライブ移動・上書き"
            } else {
                "コピー"
            },
            src.display()
        ));
    }
    if ft.is_dir() {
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
        fast_rename_disabled: false,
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
        assert!(paths_equal_ignore_case(
            Path::new(r"\\?\unc\NAS\Share\Docs"),
            Path::new(r"\\nas\share\docs")
        ));
        assert!(!paths_equal_ignore_case(
            Path::new("C:\\Work"),
            Path::new("C:\\Work\\Docs")
        ));
    }

    #[test]
    fn test_is_same_or_descendant_lexical_edge_cases() {
        assert!(!is_same_or_descendant_lexical(
            Path::new(""),
            Path::new(r"C:\Work")
        ));
        assert!(is_same_or_descendant_lexical(
            Path::new(r"C:\Work"),
            Path::new(r"c:\work\sub\file.txt")
        ));
        assert!(!is_same_or_descendant_lexical(
            Path::new(r"C:\Work"),
            Path::new(r"C:\Work2")
        ));
        assert!(is_same_or_descendant_lexical(
            Path::new(r"C:\Work\data.zip"),
            Path::new(r"C:\Work\data.zip\docs\sub")
        ));
        assert!(is_same_or_descendant_lexical(
            Path::new(r"\\?\unc\NAS\Share"),
            Path::new(r"\\nas\share\sub")
        ));
        assert!(is_same_or_descendant_lexical(
            Path::new(r"C:\"),
            Path::new(r"C:\a.txt")
        ));
        // 8 バイト目が日本語文字の途中になるパスでもパニックしない
        assert!(is_same_or_descendant_lexical(
            Path::new(r"C:\テスト"),
            Path::new(r"C:\テスト\資料.txt")
        ));
        assert!(paths_equal_ignore_case(
            Path::new(r"D:\ソフト\p2f"),
            Path::new(r"d:\ソフト\p2f")
        ));
    }

    #[test]
    fn test_fast_move_dir_aborts_when_cancelled_during_estimate() {
        let base = std::env::temp_dir().join("p2f_fast_move_cancel_test");
        let _ = fs::remove_dir_all(&base);
        let src = base.join("src_dir");
        let dst = base.join("dst_dir");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), b"keep").unwrap();

        let cancel = AtomicBool::new(false);
        let mut progress_called = false;
        let stats = try_fast_move_dir_with(
            &src,
            &dst,
            "src_dir",
            &cancel,
            |_, c| {
                // 見積もり中にキャンセルが立ったケースを再現
                c.store(true, Ordering::SeqCst);
                (2, 4)
            },
            &mut |_, _, _| {
                progress_called = true;
            },
        )
        .expect("cancelled fast move should return Some(stats)");

        assert!(stats.cancelled);
        assert_eq!(stats.completed_items, 0);
        assert!(!progress_called);
        assert!(src.exists(), "src must remain intact when cancelled");
        assert!(!dst.exists(), "dst must not be created by rename");

        let _ = fs::remove_dir_all(&base);
    }
}
