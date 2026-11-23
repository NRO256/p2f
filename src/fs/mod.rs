pub mod archive;
pub mod entry;

use std::fs;
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

pub use archive::{
    ArchiveLocation, RawArchiveEntry, TempDirGuard, add_entries_to_archive, archive_preview_root,
    archive_preview_root_in, archive_rel_is_same_or_descendant, calculate_archive_selection_stats,
    cleanup_p2f_temp_dirs_in, cleanup_stale_p2f_temp_dirs, cleanup_stale_p2f_temp_dirs_in,
    compress_to_archive, create_empty_file_in_archive, create_folder_in_archive,
    delete_from_archive, extract_archive, extract_archive_items_to_temp, is_archive_file_name,
    is_archive_self_or_ancestor, is_extractable_archive_name, is_navigable_path,
    is_safe_archive_rel_path, list_archive_raw_entries, normalize_archive_filename,
    parse_archive_location, rename_in_archive, strip_archive_extension,
};
pub use entry::{FileEntry, SortKey};

#[link(name = "shlwapi")]
unsafe extern "system" {
    fn StrCmpLogicalW(psz1: *const u16, psz2: *const u16) -> i32;
}

fn with_wide_z<F, R>(s: &str, f: F) -> R
where
    F: FnOnce(*const u16) -> R,
{
    let mut stack_buf = [0u16; 260];
    let mut len = 0usize;
    for unit in s.encode_utf16() {
        if len + 1 >= stack_buf.len() {
            let mut heap_buf: Vec<u16> = s.encode_utf16().collect();
            heap_buf.push(0);
            return f(heap_buf.as_ptr());
        }
        stack_buf[len] = unit;
        len += 1;
    }
    stack_buf[len] = 0;
    f(stack_buf.as_ptr())
}

pub fn natural_cmp(s1: &str, s2: &str) -> std::cmp::Ordering {
    with_wide_z(s1, |p1| {
        with_wide_z(s2, |p2| {
            let res = unsafe { StrCmpLogicalW(p1, p2) };
            res.cmp(&0)
        })
    })
}

pub fn list_directory(dir: &Path) -> Result<Vec<FileEntry>, String> {
    if let Some(loc) = archive::parse_archive_location(dir) {
        return archive::list_archive_directory(&loc);
    }

    let read_dir = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => return Err(format!("フォルダを開けません: {e}")),
    };

    let mut entries: Vec<FileEntry> = Vec::new();

    // 親ディレクトリ「..」を先頭に追加（ルートでなければ）
    if let Some(parent) = dir.parent() {
        entries.push(FileEntry::new_parent_dir(parent.to_path_buf()));
    }

    for entry_res in read_dir {
        let Ok(entry) = entry_res else {
            continue;
        };

        let file_name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            continue;
        };

        let is_dir = metadata.is_dir();
        let size = if is_dir { 0 } else { metadata.len() };

        let (modified_str, modified_ms) = match metadata.modified() {
            Ok(time) => match time.duration_since(std::time::UNIX_EPOCH) {
                Ok(dur) => (format_unix_secs(dur.as_secs()), dur.as_millis() as u64),
                Err(_) => (String::new(), 0),
            },
            Err(_) => (String::new(), 0),
        };

        let file_attributes = metadata.file_attributes();
        let is_hidden = (file_attributes & 0x02) != 0;
        let attr_str = format_attributes(is_dir, file_attributes);
        let ext_lower = FileEntry::extract_ext_lower(&file_name, is_dir);

        entries.push(FileEntry {
            name: file_name,
            path,
            is_dir,
            size,
            modified_str,
            modified_ms,
            ext_lower,
            is_hidden,
            attr_str,
        });
    }

    // 並び替えは呼び出し元の build_visible_entries で一括実施するためここではソートしない
    Ok(entries)
}

const WINDOWS_TO_UNIX_EPOCH_SECS: u64 = 11_644_473_600;
const TICKS_PER_SEC: u64 = 10_000_000;
const TICKS_PER_MS: u64 = 10_000;

#[repr(C)]
#[derive(Default, Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
struct FILETIME {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
struct SYSTEMTIME {
    w_year: u16,
    w_month: u16,
    w_day_of_week: u16,
    w_day: u16,
    w_hour: u16,
    w_minute: u16,
    w_second: u16,
    w_milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToSystemTime(lpFileTime: *const FILETIME, lpSystemTime: *mut SYSTEMTIME) -> i32;
    fn SystemTimeToFileTime(lpSystemTime: *const SYSTEMTIME, lpFileTime: *mut FILETIME) -> i32;
    fn SystemTimeToTzSpecificLocalTime(
        lpTimeZoneInformation: *const std::ffi::c_void,
        lpUniversalTime: *const SYSTEMTIME,
        lpLocalTime: *mut SYSTEMTIME,
    ) -> i32;
    fn TzSpecificLocalTimeToSystemTime(
        lpTimeZoneInformation: *const std::ffi::c_void,
        lpLocalTime: *const SYSTEMTIME,
        lpUniversalTime: *mut SYSTEMTIME,
    ) -> i32;
}

pub(crate) fn system_root_dir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

pub(crate) fn format_unix_secs(secs: u64) -> String {
    let Some(ticks) = secs
        .checked_add(WINDOWS_TO_UNIX_EPOCH_SECS)
        .and_then(|s| s.checked_mul(TICKS_PER_SEC))
    else {
        return String::new();
    };
    let ft = FILETIME {
        dw_low_date_time: (ticks & 0xFFFF_FFFF) as u32,
        dw_high_date_time: (ticks >> 32) as u32,
    };
    let mut utc_st = SYSTEMTIME::default();
    let mut local_st = SYSTEMTIME::default();
    let ok = unsafe {
        FileTimeToSystemTime(&raw const ft, &raw mut utc_st) != 0
            && SystemTimeToTzSpecificLocalTime(
                std::ptr::null(),
                &raw const utc_st,
                &raw mut local_st,
            ) != 0
    };
    if !ok {
        return String::new();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        local_st.w_year, local_st.w_month, local_st.w_day, local_st.w_hour, local_st.w_minute
    )
}

pub(crate) fn local_ymdhms_to_unix_ms(
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
) -> u64 {
    let local_st = SYSTEMTIME {
        w_year: year,
        w_month: month,
        w_day_of_week: 0,
        w_day: day,
        w_hour: hour,
        w_minute: minute,
        w_second: second,
        w_milliseconds: 0,
    };
    let mut utc_st = SYSTEMTIME::default();
    let mut ft = FILETIME::default();
    let ok = unsafe {
        TzSpecificLocalTimeToSystemTime(std::ptr::null(), &raw const local_st, &raw mut utc_st) != 0
            && SystemTimeToFileTime(&raw const utc_st, &raw mut ft) != 0
    };
    if !ok {
        return 0;
    }
    let ticks = ((ft.dw_high_date_time as u64) << 32) | (ft.dw_low_date_time as u64);
    let epoch_ticks = WINDOWS_TO_UNIX_EPOCH_SECS * TICKS_PER_SEC;
    ticks.saturating_sub(epoch_ticks) / TICKS_PER_MS
}

fn format_system_time(st: SystemTime) -> String {
    use std::time::UNIX_EPOCH;
    st.duration_since(UNIX_EPOCH)
        .map(|d| format_unix_secs(d.as_secs()))
        .unwrap_or_default()
}

pub(crate) fn format_file_brief(path: &Path) -> String {
    if let Some(loc) = archive::parse_archive_location(path)
        && let Some(brief) = archive::format_archive_entry_brief(&loc)
    {
        return brief;
    }
    let Ok(meta) = fs::metadata(path) else {
        return "詳細不明".to_string();
    };
    let size_str = if meta.is_dir() {
        "フォルダ".to_string()
    } else {
        format_size(meta.len())
    };
    let modified = meta.modified().map(format_system_time).unwrap_or_default();
    if modified.is_empty() {
        size_str
    } else {
        format!("{size_str} ({modified})")
    }
}

fn format_attributes(is_dir: bool, attrs: u32) -> String {
    const ATTR_FLAGS: [(u32, char); 4] = [
        (0x01, 'R'), // Readonly
        (0x02, 'H'), // Hidden
        (0x04, 'S'), // System
        (0x20, 'A'), // Archive
    ];

    let mut s = String::with_capacity(5);
    s.push(if is_dir { 'D' } else { '-' });
    for (flag, ch) in ATTR_FLAGS {
        s.push(if attrs & flag != 0 { ch } else { '-' });
    }
    s
}

pub(crate) fn format_size_into(bytes: u64, buf: &mut String) {
    use std::fmt::Write;
    buf.clear();
    let _ = if bytes < 1024 {
        write!(buf, "{bytes} B")
    } else if bytes < 1024 * 1024 {
        write!(buf, "{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        write!(buf, "{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        write!(buf, "{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    };
}

pub fn format_size(bytes: u64) -> String {
    let mut buf = String::with_capacity(16);
    format_size_into(bytes, &mut buf);
    buf
}

fn ensure_target_absent(target: &Path) -> Result<(), String> {
    if target.exists() {
        return Err("同名のファイルまたはフォルダが既に存在します".to_string());
    }
    Ok(())
}

pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let target = parent.join(name);
    ensure_target_absent(&target)?;
    fs::create_dir(&target).map_err(|e| format!("フォルダ作成失敗: {e}"))?;
    Ok(target)
}

pub fn create_empty_file(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let target = parent.join(name);
    ensure_target_absent(&target)?;
    fs::File::create(&target).map_err(|e| format!("ファイル作成失敗: {e}"))?;
    Ok(target)
}

pub fn rename_entry(old_path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let Some(parent) = old_path.parent() else {
        return Err("ルートフォルダの名前は変更できません".to_string());
    };
    let new_path = parent.join(new_name);
    ensure_target_absent(&new_path)?;
    fs::rename(old_path, &new_path).map_err(|e| format!("名前変更失敗: {e}"))?;
    Ok(new_path)
}

fn format_recycle_bin_error(path_utf16_len: usize, code: i32) -> String {
    if path_utf16_len >= 259 && (code == 124 || code == 206 || path_utf16_len >= 260) {
        return format!(
            "パスが長すぎる（260文字超過）ためごみ箱へ移動できませんでした。Shift+Delete による完全削除、または短いパス名へ変更してから操作してください (エラーコード: {code})"
        );
    }
    format!("ごみ箱への移動に失敗しました (エラーコード: {code})")
}

pub(crate) fn delete_to_recycle_bin(path: &Path) -> Result<(), String> {
    #[repr(C)]
    #[allow(clippy::upper_case_acronyms)]
    struct SHFILEOPSTRUCTW {
        hwnd: isize,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_operations_aborted: i32,
        h_name_mappings: isize,
        lpsz_progress_title: *const u16,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHFileOperationW(lpFileOp: *mut SHFILEOPSTRUCTW) -> i32;
    }

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let path_utf16_len = wide.len().saturating_sub(2);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: 0,
        w_func: 0x0003, // FO_DELETE
        p_from: wide.as_ptr(),
        p_to: std::ptr::null(),
        f_flags: 0x0040 | 0x0010 | 0x0400, // FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI
        f_any_operations_aborted: 0,
        h_name_mappings: 0,
        lpsz_progress_title: std::ptr::null(),
    };

    let ret = unsafe { SHFileOperationW(&mut op) };
    if ret != 0 {
        return Err(format_recycle_bin_error(path_utf16_len, ret));
    }
    Ok(())
}

pub fn delete_permanently_with_progress<P>(
    path: &Path,
    cancel: &AtomicBool,
    on_progress: &mut P,
) -> Result<bool, String>
where
    P: FnMut(&str, u64, usize),
{
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }

    let meta = fs::symlink_metadata(path).map_err(|e| format!("削除対象の参照失敗: {e}"))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let ft = meta.file_type();

    if ft.is_dir() && !ft.is_symlink() {
        let entries = fs::read_dir(path).map_err(|e| format!("フォルダ読み込み失敗: {e}"))?;
        for entry_res in entries {
            if cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let entry = entry_res.map_err(|e| format!("項目読み込み失敗: {e}"))?;
            if !delete_permanently_with_progress(&entry.path(), cancel, on_progress)? {
                return Ok(false);
            }
        }
        fs::remove_dir(path).map_err(|e| format!("フォルダ削除失敗: {e}"))?;
        on_progress(&name, 0, 1);
    } else if ft.is_dir() {
        // ジャンクション・ディレクトリシンボリックリンクは中身へ潜らずリンクのみ削除
        fs::remove_dir(path).map_err(|e| format!("リンク削除失敗: {e}"))?;
        on_progress(&name, 0, 1);
    } else {
        let size = meta.len();
        fs::remove_file(path).map_err(|e| format!("ファイル削除失敗: {e}"))?;
        on_progress(&name, size, 1);
    }

    Ok(true)
}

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

fn components_equal_ignore_case(a: &str, b: &str) -> bool {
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

fn is_same_or_descendant(src: &Path, dst_dir: &Path) -> bool {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveOutcome {
    Completed,
    Cancelled,
}

pub fn compress_to_zip(
    src_base_dir: &Path,
    item_names: &[String],
    dst_zip: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    archive::compress_to_archive(src_base_dir, item_names, dst_zip, cancel, on_tick)
}

pub fn extract_zip(
    zip_path: &Path,
    dst_dir: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    archive::extract_archive(zip_path, dst_dir, cancel, on_tick)
}

#[cfg(test)]
const DRIVE_UNKNOWN: u32 = 0;
const DRIVE_NO_ROOT_DIR: u32 = 1;
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

const SEM_FAILCRITICALERRORS: u32 = 0x0001;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(lpRootPathName: *const u16) -> u32;
    fn GetVolumeInformationW(
        lpRootPathName: *const u16,
        lpVolumeNameBuffer: *mut u16,
        nVolumeNameSize: u32,
        lpVolumeSerialNumber: *mut u32,
        lpMaximumComponentLength: *mut u32,
        lpFileSystemFlags: *mut u32,
        lpFileSystemNameBuffer: *mut u16,
        nFileSystemNameSize: u32,
    ) -> i32;
    fn GetDiskFreeSpaceExW(
        lpDirectoryName: *const u16,
        lpFreeBytesAvailableToCaller: *mut u64,
        lpTotalNumberOfBytes: *mut u64,
        lpTotalNumberOfFreeBytes: *mut u64,
    ) -> i32;
    fn SetErrorMode(uMode: u32) -> u32;
}

struct ErrorModeGuard(u32);

impl Drop for ErrorModeGuard {
    fn drop(&mut self) {
        unsafe {
            SetErrorMode(self.0);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DriveInfo {
    pub letter: char,
    pub label: String,
    pub kind_label: &'static str,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

fn query_disk_space_wide(wide_ptr: *const u16) -> Option<(u64, u64)> {
    let mut free_avail: u64 = 0;
    let mut total_bytes: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide_ptr,
            &raw mut free_avail,
            &raw mut total_bytes,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        Some((free_avail, total_bytes))
    } else {
        None
    }
}

pub fn query_disk_space(path: &Path) -> Option<(u64, u64)> {
    let base = if let Some(loc) = archive::parse_archive_location(path) {
        loc.archive_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or(loc.archive_path)
    } else {
        path.to_path_buf()
    };

    let target = if base.is_dir() {
        base
    } else {
        let s = base.to_string_lossy();
        let mut chars = s.chars();
        match (chars.next(), chars.next()) {
            (Some(c), Some(':')) if c.is_ascii_alphabetic() => {
                PathBuf::from(format!("{}:\\", c.to_ascii_uppercase()))
            }
            _ => base,
        }
    };

    let prev_mode = unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let _guard = ErrorModeGuard(prev_mode);
    with_wide_z(&target.to_string_lossy(), query_disk_space_wide)
}

pub(crate) fn drive_type_label(drive_type: u32) -> &'static str {
    match drive_type {
        DRIVE_FIXED => "固定",
        DRIVE_REMOVABLE => "リムーバブル",
        DRIVE_REMOTE => "ネットワーク",
        DRIVE_CDROM => "光学ドライブ",
        DRIVE_RAMDISK => "RAMディスク",
        _ => "不明",
    }
}

pub(crate) fn list_drives() -> Vec<DriveInfo> {
    let prev_mode = unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let _guard = ErrorModeGuard(prev_mode);

    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();

    for i in 0..26u8 {
        if (mask & (1 << i)) == 0 {
            continue;
        }

        let letter = (b'A' + i) as char;
        let root_w: [u16; 4] = [letter as u16, b':' as u16, b'\\' as u16, 0];
        let drive_type = unsafe { GetDriveTypeW(root_w.as_ptr()) };
        if drive_type == DRIVE_NO_ROOT_DIR {
            continue;
        }

        let mut vol_name = [0u16; 261];
        let ok = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                vol_name.as_mut_ptr(),
                vol_name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };

        let label = if ok != 0 {
            let end = vol_name
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(vol_name.len());
            String::from_utf16_lossy(&vol_name[..end])
        } else {
            String::new()
        };

        let (free_bytes, total_bytes) = match query_disk_space_wide(root_w.as_ptr()) {
            Some((f, t)) => (Some(f), Some(t)),
            None => (None, None),
        };

        drives.push(DriveInfo {
            letter,
            label,
            kind_label: drive_type_label(drive_type),
            free_bytes,
            total_bytes,
        });
    }

    drives
}

fn contains_ascii_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return true;
    }
    haystack
        .as_bytes()
        .windows(n.len())
        .any(|w| w.eq_ignore_ascii_case(n))
}

fn wildcard_match_slices<T: Copy>(
    text: &[T],
    pattern: &[T],
    star: T,
    qmark: T,
    eq: impl Fn(T, T) -> bool,
) -> bool {
    let mut ti = 0usize;
    let mut pi = 0usize;
    let mut star_pi: Option<usize> = None;
    let mut match_ti = 0usize;

    while ti < text.len() {
        if pi < pattern.len() && (eq(pattern[pi], qmark) || eq(pattern[pi], text[ti])) {
            ti += 1;
            pi += 1;
        } else if pi < pattern.len() && eq(pattern[pi], star) {
            star_pi = Some(pi);
            match_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }

    while pi < pattern.len() && eq(pattern[pi], star) {
        pi += 1;
    }
    pi == pattern.len()
}

pub fn wildcard_match_ignore_case(text: &str, pattern: &str) -> bool {
    if text.is_ascii() && pattern.is_ascii() {
        return wildcard_match_slices(text.as_bytes(), pattern.as_bytes(), b'*', b'?', |a, b| {
            a.eq_ignore_ascii_case(&b)
        });
    }
    let text_chars: Vec<char> = text.to_lowercase().chars().collect();
    let pat_chars: Vec<char> = pattern.to_lowercase().chars().collect();
    wildcard_match_slices(&text_chars, &pat_chars, '*', '?', |a, b| a == b)
}

fn entry_matches_token(entry_name: &str, entry_lower: &mut Option<String>, token: &str) -> bool {
    if token.contains(['*', '?']) {
        return wildcard_match_ignore_case(entry_name, token);
    }
    if entry_name.is_ascii() && token.is_ascii() {
        return contains_ascii_ignore_case(entry_name, token);
    }
    let lower = entry_lower.get_or_insert_with(|| entry_name.to_lowercase());
    lower.contains(token)
}

fn entry_matches_query(entry: &FileEntry, query_lower: &str) -> bool {
    if entry.name == ".." {
        return false;
    }
    let mut entry_lower: Option<String> = None;
    query_lower
        .split_whitespace()
        .all(|token| entry_matches_token(&entry.name, &mut entry_lower, token))
}

fn compare_entries(a: &FileEntry, b: &FileEntry, key: SortKey, asc: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    match (a.name == "..", b.name == "..") {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Less,
        (false, true) => return Ordering::Greater,
        (false, false) => {}
    }

    if a.is_dir != b.is_dir {
        return if a.is_dir {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }

    let apply_dir = |ord: Ordering| if asc { ord } else { ord.reverse() };

    if a.is_dir {
        return match key {
            SortKey::Modified => apply_dir(a.modified_ms.cmp(&b.modified_ms))
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Name => apply_dir(natural_cmp(&a.name, &b.name)),
            SortKey::Size | SortKey::Extension => natural_cmp(&a.name, &b.name),
        };
    }

    match key {
        SortKey::Name => apply_dir(natural_cmp(&a.name, &b.name)),
        SortKey::Size => apply_dir(a.size.cmp(&b.size)).then_with(|| natural_cmp(&a.name, &b.name)),
        SortKey::Modified => {
            apply_dir(a.modified_ms.cmp(&b.modified_ms)).then_with(|| natural_cmp(&a.name, &b.name))
        }
        SortKey::Extension => {
            apply_dir(a.ext_lower.cmp(&b.ext_lower)).then_with(|| natural_cmp(&a.name, &b.name))
        }
    }
}

pub fn sort_entries(entries: &mut [FileEntry], key: SortKey, asc: bool) {
    entries.sort_by(|a, b| compare_entries(a, b, key, asc));
}

pub fn build_visible_entries(
    all_entries: &[FileEntry],
    show_hidden: bool,
    filter_query: Option<&str>,
    sort_key: SortKey,
    sort_asc: bool,
) -> Vec<FileEntry> {
    let trimmed_query = filter_query.map(str::trim).filter(|q| !q.is_empty());
    let query_lower = trimmed_query.map(str::to_lowercase);

    let mut visible: Vec<FileEntry> = all_entries
        .iter()
        .filter(|e| {
            if !show_hidden && e.name != ".." && e.is_hidden {
                return false;
            }
            if let Some(ref ql) = query_lower {
                return entry_matches_query(e, ql);
            }
            true
        })
        .cloned()
        .collect();

    sort_entries(&mut visible, sort_key, sort_asc);
    visible
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelectionStats {
    pub selected_files: usize,
    pub selected_dirs: usize,
    pub direct_bytes: u64,
    pub nested_files: usize,
    pub nested_dirs: usize,
    pub total_bytes: u64,
    pub truncated: bool,
}

pub fn calculate_selection_stats(
    items: &[(PathBuf, bool, u64)],
    max_items: usize,
) -> SelectionStats {
    let mut stats = SelectionStats::default();
    let mut stack: Vec<PathBuf> = Vec::new();

    for (path, is_dir, size) in items {
        if *is_dir {
            stats.selected_dirs += 1;
            if let Ok(meta) = fs::symlink_metadata(path)
                && !meta.file_type().is_symlink()
            {
                stack.push(path.clone());
            }
        } else {
            stats.selected_files += 1;
            stats.direct_bytes = stats.direct_bytes.saturating_add(*size);
            stats.total_bytes = stats.total_bytes.saturating_add(*size);
        }
    }

    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry_res in rd {
            if visited >= max_items {
                stats.truncated = true;
                return stats;
            }
            let Ok(entry) = entry_res else {
                continue;
            };
            visited += 1;
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_dir() {
                stats.nested_dirs += 1;
                if !ft.is_symlink() {
                    stack.push(entry.path());
                }
            } else if ft.is_file() {
                stats.nested_files += 1;
                stats.total_bytes = stats.total_bytes.saturating_add(meta.len());
            }
        }
    }

    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_drive_type_label() {
        assert_eq!(drive_type_label(DRIVE_FIXED), "固定");
        assert_eq!(drive_type_label(DRIVE_REMOVABLE), "リムーバブル");
        assert_eq!(drive_type_label(DRIVE_REMOTE), "ネットワーク");
        assert_eq!(drive_type_label(DRIVE_CDROM), "光学ドライブ");
        assert_eq!(drive_type_label(DRIVE_RAMDISK), "RAMディスク");
        assert_eq!(drive_type_label(DRIVE_UNKNOWN), "不明");
        assert_eq!(drive_type_label(999), "不明");
    }

    #[test]
    fn test_format_attributes() {
        assert_eq!(format_attributes(false, 0), "-----");
        assert_eq!(format_attributes(true, 0), "D----");
        assert_eq!(format_attributes(false, 0x01 | 0x02 | 0x20), "-RH-A");
        assert_eq!(format_attributes(true, 0x01 | 0x04), "DR-S-");
    }

    #[test]
    fn test_format_size_into_reuses_buffer() {
        let mut buf = String::with_capacity(24);
        format_size_into(512, &mut buf);
        assert_eq!(buf, "512 B");
        format_size_into(1536, &mut buf);
        assert_eq!(buf, "1.5 KB");
    }

    #[test]
    fn test_contains_ascii_ignore_case() {
        assert!(contains_ascii_ignore_case("Report_010.TXT", "report"));
        assert!(contains_ascii_ignore_case("Report_010.TXT", "txt"));
        assert!(contains_ascii_ignore_case("Report_010.TXT", ""));
        assert!(!contains_ascii_ignore_case("note.md", "txt"));
        assert!(!contains_ascii_ignore_case("ab", "abcd"));
    }

    #[test]
    fn test_components_equal_ignore_case() {
        assert!(components_equal_ignore_case("Windows", "windows"));
        assert!(!components_equal_ignore_case("Windows", "System32"));
        assert!(components_equal_ignore_case("作業Folder", "作業folder"));
    }

    #[test]
    fn test_local_timezone_roundtrip_and_paths_equal() {
        // うるう日や任意日時を含めて Win32 ローカルTZ変換の往復整合を検証
        for &unix_secs in &[
            86_400u64,        // 1970-01-02 UTC
            951_825_600u64,   // 2000-02-29 12:00 UTC
            1_709_208_000u64, // 2024-02-29 12:00 UTC
            1_795_003_200u64, // 2026-11-18 12:00 UTC
        ] {
            let formatted = format_unix_secs(unix_secs);
            assert_eq!(formatted.len(), 16);
            let y: u16 = formatted[0..4].parse().unwrap();
            let m: u16 = formatted[5..7].parse().unwrap();
            let d: u16 = formatted[8..10].parse().unwrap();
            let hh: u16 = formatted[11..13].parse().unwrap();
            let mm: u16 = formatted[14..16].parse().unwrap();
            let roundtrip_ms = local_ymdhms_to_unix_ms(y, m, d, hh, mm, 0);
            let expected_minute_ms = (unix_secs - (unix_secs % 60)) * 1000;
            assert_eq!(roundtrip_ms, expected_minute_ms);
        }

        assert!(paths_equal_ignore_case(
            Path::new("C:\\Work\\Docs"),
            Path::new("c:\\work\\docs")
        ));
        assert!(!paths_equal_ignore_case(
            Path::new("C:\\Work"),
            Path::new("C:\\Work\\Docs")
        ));
    }

    #[test]
    fn test_wildcard_and_multi_token_and_filter() {
        assert!(wildcard_match_ignore_case("Report_2026.TXT", "*.txt"));
        assert!(wildcard_match_ignore_case("report_01.md", "report_??.md"));
        assert!(!wildcard_match_ignore_case("report_1.md", "report_??.md"));
        assert!(wildcard_match_ignore_case(
            "資料_2026_最終版.pdf",
            "*2026*最終*"
        ));
        assert!(!wildcard_match_ignore_case("資料_2025.pdf", "*2026*"));

        let entries = vec![
            FileEntry::new_parent_dir(PathBuf::from("C:\\")),
            FileEntry {
                name: "report_2026_final.txt".to_string(),
                path: PathBuf::from("C:\\report_2026_final.txt"),
                ..Default::default()
            },
            FileEntry {
                name: "report_2025_draft.txt".to_string(),
                path: PathBuf::from("C:\\report_2025_draft.txt"),
                ..Default::default()
            },
            FileEntry {
                name: "日本語_議事録_2026.md".to_string(),
                path: PathBuf::from("C:\\日本語_議事録_2026.md"),
                ..Default::default()
            },
        ];

        // 複数語 AND 検索
        let res_and =
            build_visible_entries(&entries, true, Some("report 2026"), SortKey::Name, true);
        assert_eq!(res_and.len(), 1);
        assert_eq!(res_and[0].name, "report_2026_final.txt");

        // ワイルドカード + キーワード AND 検索
        let res_wc =
            build_visible_entries(&entries, true, Some("*.md 議事録"), SortKey::Name, true);
        assert_eq!(res_wc.len(), 1);
        assert_eq!(res_wc[0].name, "日本語_議事録_2026.md");
    }

    #[test]
    fn test_query_disk_space_returns_valid_values() {
        let cur = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("C:\\"));
        if let Some((free, total)) = query_disk_space(&cur) {
            assert!(total > 0);
            assert!(free <= total);
        }
    }

    #[test]
    fn test_format_recycle_bin_error_long_path() {
        let short_msg = format_recycle_bin_error(40, 2);
        assert!(short_msg.contains("ごみ箱への移動に失敗しました"));
        assert!(!short_msg.contains("260文字超過"));

        let long_msg = format_recycle_bin_error(265, 206);
        assert!(long_msg.contains("260文字超過"));
        assert!(long_msg.contains("Shift+Delete"));

        let boundary_msg = format_recycle_bin_error(259, 124);
        assert!(boundary_msg.contains("260文字超過"));
    }
}
