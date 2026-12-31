use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::archive;
use super::entry::FileEntry;
use super::time::{filetime_ticks_to_unix_ms, format_filetime_ticks};

pub fn list_directory(dir: &Path) -> Result<Vec<FileEntry>, String> {
    list_directory_detailed(dir).map_err(super::DirectoryLoadError::into_message)
}

pub fn list_directory_detailed(dir: &Path) -> Result<Vec<FileEntry>, super::DirectoryLoadError> {
    let cancel = AtomicBool::new(false);
    list_directory_detailed_cancellable(dir, &cancel)
}

pub fn list_directory_detailed_cancellable(
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<FileEntry>, super::DirectoryLoadError> {
    match super::classify_network_path(dir) {
        super::NetworkPathKind::NetworkRoot => {
            return super::network::list_network_computers_cancellable(cancel);
        }
        super::NetworkPathKind::Server(server) => {
            return super::network::list_server_shares(&server, cancel);
        }
        super::NetworkPathKind::SharePath { .. } | super::NetworkPathKind::Local => {}
    }

    if let Some(loc) = archive::parse_archive_location(dir) {
        return archive::list_archive_directory_cancellable(&loc, cancel);
    }

    let read_dir = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            let msg = format!("フォルダを開けません: {e}");
            if super::is_unc_share_path(dir)
                && let Some(raw_code) = e.raw_os_error()
                && raw_code >= 0
            {
                let target = dir.to_string_lossy();
                return Err(super::network::classify_win32_network_error(
                    &target,
                    raw_code as u32,
                    msg,
                ));
            }
            return Err(super::DirectoryLoadError::Other(msg));
        }
    };

    let mut entries: Vec<FileEntry> = Vec::new();

    // 親ディレクトリ「..」を先頭に追加（ルートでなければ）
    if let Some(parent) = super::logical_parent_path(dir) {
        entries.push(FileEntry::new_parent_dir(parent));
    }

    for entry_res in read_dir {
        if cancel.load(Ordering::Acquire) {
            return Err(super::DirectoryLoadError::Cancelled);
        }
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

        let last_write_ticks = metadata.last_write_time();
        let modified_str = format_filetime_ticks(last_write_ticks);
        let modified_ms = filetime_ticks_to_unix_ms(last_write_ticks);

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
    let modified = format_filetime_ticks(meta.last_write_time());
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

pub(crate) fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub(crate) fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

pub(crate) fn validate_entry_name_common(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err("ファイルまたはフォルダ名を入力してください".to_string());
    }
    if trimmed.ends_with('.') {
        return Err("ファイルまたはフォルダ名の末尾にドットは使用できません".to_string());
    }
    if trimmed.chars().any(|c| {
        c.is_control()
            || is_bidi_control(c)
            || matches!(
                c,
                '/' | '\\' | ':' | '\0' | '<' | '>' | '"' | '|' | '?' | '*'
            )
    }) {
        return Err("ファイルまたはフォルダ名に使用できない文字が含まれています".to_string());
    }
    if is_windows_reserved_name(trimmed) {
        return Err("Windows の予約デバイス名は使用できません".to_string());
    }
    Ok(trimmed)
}

pub fn validate_local_entry_name(name: &str) -> Result<&str, String> {
    validate_entry_name_common(name)
}

fn ensure_target_absent(target: &Path) -> Result<(), String> {
    if fs::symlink_metadata(target).is_ok() {
        return Err("同名のファイルまたはフォルダが既に存在します".to_string());
    }
    Ok(())
}

pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let valid_name = validate_local_entry_name(name)?;
    let target = parent.join(valid_name);
    ensure_target_absent(&target)?;
    fs::create_dir(&target).map_err(|e| format!("フォルダ作成失敗: {e}"))?;
    Ok(target)
}

pub fn create_empty_file(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let valid_name = validate_local_entry_name(name)?;
    let target = parent.join(valid_name);
    ensure_target_absent(&target)?;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "同名のファイルまたはフォルダが既に存在します".to_string()
            } else {
                format!("ファイル作成失敗: {e}")
            }
        })?;
    Ok(target)
}

pub fn rename_entry(old_path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let valid_name = validate_local_entry_name(new_name)?;
    let Some(parent) = old_path.parent() else {
        return Err("ルートフォルダの名前は変更できません".to_string());
    };
    let new_path = parent.join(valid_name);
    if !super::paths_equal_ignore_case(old_path, &new_path) {
        ensure_target_absent(&new_path)?;
    }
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

fn normalize_recycle_bin_path(path: &Path) -> PathBuf {
    super::transfer::strip_verbatim_prefix(path)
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
    const _: () = assert!(cfg!(target_pointer_width = "64"));
    const _: () = assert!(std::mem::size_of::<SHFILEOPSTRUCTW>() == 56);

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHFileOperationW(lpFileOp: *mut SHFILEOPSTRUCTW) -> i32;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pvReserved: *mut std::ffi::c_void, dwCoInit: u32) -> i32;
        fn CoUninitialize();
    }

    struct ComAptGuard {
        should_uninit: bool,
    }

    impl ComAptGuard {
        fn init() -> Self {
            const COINIT_APARTMENTTHREADED: u32 = 0x2;
            let hr = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
            Self {
                should_uninit: hr == 0 || hr == 1,
            }
        }
    }

    impl Drop for ComAptGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    let _com_guard = ComAptGuard::init();

    let clean_path = normalize_recycle_bin_path(path);
    let wide: Vec<u16> = clean_path.as_os_str().encode_wide().chain([0, 0]).collect();
    let path_utf16_len = wide.len().saturating_sub(2);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: 0,
        w_func: 0x0003, // FO_DELETE
        p_from: wide.as_ptr(),
        p_to: std::ptr::null(),
        f_flags: 0x0004 | 0x0040 | 0x0010 | 0x0400, // FOF_SILENT | FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI
        f_any_operations_aborted: 0,
        h_name_mappings: 0,
        lpsz_progress_title: std::ptr::null(),
    };

    let ret = unsafe { SHFileOperationW(&mut op) };
    if ret != 0 {
        return Err(format_recycle_bin_error(path_utf16_len, ret));
    }
    if op.f_any_operations_aborted != 0 {
        return Err("ごみ箱への移動がキャンセルまたは中断されました".to_string());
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
    let is_link = super::is_link_or_junction(path, &meta);

    if ft.is_dir() && !is_link {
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
        super::remove_dir_clearing_readonly(path).map_err(|e| format!("フォルダ削除失敗: {e}"))?;
        on_progress(&name, 0, 1);
    } else if ft.is_dir() || (is_link && (meta.file_attributes() & 0x10) != 0) {
        // ジャンクション・ディレクトリシンボリックリンクは中身へ潜らずリンクのみ削除
        fs::remove_dir(path).map_err(|e| format!("リンク削除失敗: {e}"))?;
        on_progress(&name, 0, 1);
    } else {
        let size = meta.len();
        super::remove_file_clearing_readonly(path).map_err(|e| format!("ファイル削除失敗: {e}"))?;
        on_progress(&name, size, 1);
    }

    Ok(true)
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
    let cancel = AtomicBool::new(false);
    calculate_selection_stats_cancellable(items, max_items, &cancel).unwrap_or_default()
}

pub fn calculate_selection_stats_cancellable(
    items: &[(PathBuf, bool, u64)],
    max_items: usize,
    cancel: &AtomicBool,
) -> Option<SelectionStats> {
    let mut stats = SelectionStats::default();
    let mut stack: Vec<PathBuf> = Vec::new();

    for (path, is_dir, size) in items {
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        if *is_dir {
            stats.selected_dirs += 1;
            if let Ok(meta) = fs::symlink_metadata(path)
                && !super::is_link_or_junction(path, &meta)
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
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry_res in rd {
            if cancel.load(Ordering::Acquire) {
                return None;
            }
            if visited >= max_items {
                stats.truncated = true;
                return Some(stats);
            }
            let Ok(entry) = entry_res else {
                continue;
            };
            visited += 1;
            let entry_path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&entry_path) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_dir() {
                stats.nested_dirs += 1;
                if !super::is_link_or_junction(&entry_path, &meta) {
                    stack.push(entry_path);
                }
            } else if ft.is_file() {
                stats.nested_files += 1;
                stats.total_bytes = stats.total_bytes.saturating_add(meta.len());
            }
        }
    }

    Some(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn test_list_directory_and_selection_stats_respect_cancel() {
        let cur = std::env::current_dir().unwrap();
        let cancel = AtomicBool::new(true);
        let res = list_directory_detailed_cancellable(&cur, &cancel);
        assert!(matches!(
            res,
            Err(super::super::DirectoryLoadError::Cancelled)
        ));

        let stats = calculate_selection_stats_cancellable(&[(cur, true, 0)], 100, &cancel);
        assert!(stats.is_none());
    }

    #[test]
    fn test_validate_entry_name_rejects_bidi_controls() {
        assert!(validate_entry_name_common("normal_file.txt").is_ok());
        assert!(validate_entry_name_common("invoice_\u{202E}fdp.exe").is_err());
        assert!(validate_entry_name_common("test\u{200E}name.txt").is_err());
        assert!(validate_entry_name_common("test\u{2066}name.txt").is_err());
        assert!(validate_entry_name_common("test\u{061C}name.txt").is_err());
    }

    #[test]
    fn test_normalize_recycle_bin_path_strips_verbatim_prefix() {
        assert_eq!(
            normalize_recycle_bin_path(Path::new(r"\\?\C:\Work\sample.txt")),
            PathBuf::from(r"C:\Work\sample.txt")
        );
        assert_eq!(
            normalize_recycle_bin_path(Path::new(r"\\?\UNC\NAS01\Share\sample.txt")),
            PathBuf::from(r"\\NAS01\Share\sample.txt")
        );
        assert_eq!(
            normalize_recycle_bin_path(Path::new(r"C:\Work\日本語.txt")),
            PathBuf::from(r"C:\Work\日本語.txt")
        );
    }
}
