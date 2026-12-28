pub mod archive;
pub mod entry;

mod drive;
mod filter_sort;
mod hash;
mod network;
mod ops;
mod time;
mod transfer;

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub use archive::{
    ArchiveLocation, MAX_ARCHIVE_EXTRACT_ENTRIES, MAX_ARCHIVE_EXTRACT_TOTAL_BYTES, RawArchiveEntry,
    TempDirGuard, add_entries_to_archive, archive_preview_root, archive_preview_root_in,
    archive_rel_is_same_or_descendant, calculate_archive_selection_stats, cleanup_p2f_temp_dirs_in,
    cleanup_stale_p2f_temp_dirs, cleanup_stale_p2f_temp_dirs_in, compress_to_archive,
    create_empty_file_in_archive, create_empty_file_in_archive_cancellable,
    create_folder_in_archive, create_folder_in_archive_cancellable, delete_from_archive,
    extract_archive, extract_archive_items_to_temp, is_archive_file_name,
    is_archive_self_or_ancestor, is_extractable_archive_name, is_navigable_path,
    is_safe_archive_rel_path, is_under_archive_preview_root, list_archive_raw_entries,
    list_archive_raw_entries_cancellable, normalize_archive_filename, parse_archive_location,
    rename_in_archive, rename_in_archive_cancellable, replace_file_safely, strip_archive_extension,
    validate_archive_entry_name, validate_archive_extract_limits,
};
pub(crate) use drive::list_drives;
pub use drive::query_disk_space;
pub use entry::{FileEntry, SortKey};
pub use filter_sort::{
    build_visible_entries, natural_cmp, sort_entries, wildcard_match_ignore_case,
};
pub use hash::{
    FileHashes, HashAlgorithm, HashOutcome, HashVerificationResult, compute_bytes_hashes,
    compute_file_hashes_with_progress, normalize_expected_hash, verify_multi_file_hashes,
    verify_single_file_hash,
};
pub(crate) use network::classify_win32_network_error;
pub use network::{
    DirectoryLoadError, NETWORK_ROOT_STR, NetworkPathKind, classify_network_path, is_network_path,
    is_network_root, is_unc_share_path, is_virtual_network_path, logical_entry_name,
    logical_parent_path, network_server_name, normalize_user_path, prompt_network_credentials,
};
pub use ops::{
    SelectionStats, calculate_selection_stats, calculate_selection_stats_cancellable,
    create_empty_file, create_folder, delete_permanently_with_progress, format_size,
    list_directory, list_directory_detailed, list_directory_detailed_cancellable, rename_entry,
    validate_local_entry_name,
};
pub(crate) use ops::{
    delete_to_recycle_bin, format_file_brief, format_size_into, validate_entry_name_common,
};
pub(crate) use time::local_ymdhms_to_unix_ms;
pub use transfer::{
    ConflictAction, TransferSession, TransferStats, copy_entry_with_progress,
    estimate_operation_totals, move_entry_with_progress,
};
pub(crate) use transfer::{
    components_equal_ignore_case, is_same_or_descendant, is_same_or_descendant_lexical,
    paths_equal_ignore_case,
};

pub(crate) fn with_wide_z<F, R>(s: &str, f: F) -> R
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

const FILE_ATTRIBUTE_READONLY: u32 = 0x0000_0001;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

fn set_win32_file_attributes(path: &Path, attrs: u32) -> std::io::Result<()> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileAttributesW(lpFileName: *const u16, dwFileAttributes: u32) -> i32;
    }

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    if unsafe { SetFileAttributesW(wide.as_ptr(), attrs) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// 通常の読み取り専用ファイル（リパースポイント非追従）の読み取り専用属性のみ解除する。
/// 解除した場合は `true` を返す。
pub(crate) fn clear_readonly_if_regular_file(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    let ft = meta.file_type();
    if ft.is_symlink() || !ft.is_file() {
        return false;
    }
    let attrs = meta.file_attributes();
    if (attrs & FILE_ATTRIBUTE_READONLY) == 0 {
        return false;
    }
    let cleared = attrs & !FILE_ATTRIBUTE_READONLY;
    let next_attrs = if cleared == 0 {
        FILE_ATTRIBUTE_NORMAL
    } else {
        cleared
    };
    set_win32_file_attributes(path, next_attrs).is_ok()
}

fn restore_readonly_if_regular_file(path: &Path) {
    use std::os::windows::fs::MetadataExt;
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    let ft = meta.file_type();
    if ft.is_symlink() || !ft.is_file() {
        return;
    }
    let attrs = meta.file_attributes();
    let next_attrs = (attrs & !FILE_ATTRIBUTE_NORMAL) | FILE_ATTRIBUTE_READONLY;
    let _ = set_win32_file_attributes(path, next_attrs);
}

fn clear_readonly_if_regular_dir(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    let ft = meta.file_type();
    if ft.is_symlink() || !ft.is_dir() {
        return false;
    }
    let attrs = meta.file_attributes();
    if (attrs & FILE_ATTRIBUTE_READONLY) == 0 {
        return false;
    }
    let cleared = attrs & !FILE_ATTRIBUTE_READONLY;
    let next_attrs = if cleared == 0 {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        cleared
    };
    set_win32_file_attributes(path, next_attrs).is_ok()
}

pub(crate) fn remove_file_clearing_readonly(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            if clear_readonly_if_regular_file(path) {
                std::fs::remove_file(path)
            } else {
                Err(e)
            }
        }
        Err(e) => Err(e),
    }
}

pub(crate) fn remove_dir_clearing_readonly(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            if clear_readonly_if_regular_dir(path) {
                std::fs::remove_dir(path)
            } else {
                Err(e)
            }
        }
        Err(e) => Err(e),
    }
}

/// リパースポイント（シンボリックリンク・ジャンクション）を追従せず、
/// 読み取り専用属性を解除しながら安全に再帰削除する。
pub(crate) fn remove_dir_all_safely(path: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let ft = meta.file_type();
    if ft.is_symlink() {
        if (meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY) != 0 {
            return std::fs::remove_dir(path);
        }
        return std::fs::remove_file(path);
    }
    if ft.is_dir() {
        for entry_res in std::fs::read_dir(path)? {
            let entry = entry_res?;
            remove_dir_all_safely(&entry.path())?;
        }
        return remove_dir_clearing_readonly(path);
    }
    remove_file_clearing_readonly(path)
}

pub(crate) fn move_file_replace_existing(src: &Path, dst: &Path) -> Result<(), String> {
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x0000_0008;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(
            lpExistingFileName: *const u16,
            lpNewFileName: *const u16,
            dwFlags: u32,
        ) -> i32;
    }

    let cleared_readonly = clear_readonly_if_regular_file(dst);
    let src_w: Vec<u16> = src.as_os_str().encode_wide().chain([0]).collect();
    let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain([0]).collect();
    let mut last_err = String::new();
    for attempt in 0..3 {
        let moved = unsafe {
            MoveFileExW(
                src_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if moved != 0 {
            return Ok(());
        }
        let io_err = std::io::Error::last_os_error();
        let retryable = matches!(
            io_err.raw_os_error(),
            Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
        );
        last_err = io_err.to_string();
        if retryable && attempt < 2 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        }
        break;
    }
    if cleared_readonly {
        restore_readonly_if_regular_file(dst);
    }
    Err(last_err)
}

pub fn system32_dir() -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(lpBuffer: *mut u16, uSize: u32) -> u32;
    }

    let mut buf = vec![0u16; 260];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len > 0 && len < buf.len() {
        let p = PathBuf::from(OsString::from_wide(&buf[..len]));
        if p.is_absolute() {
            return p;
        }
    } else if len >= buf.len() {
        buf.resize(len + 1, 0);
        let len2 = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if len2 > 0 && len2 < buf.len() {
            let p = PathBuf::from(OsString::from_wide(&buf[..len2]));
            if p.is_absolute() {
                return p;
            }
        }
    }
    PathBuf::from(r"C:\Windows\System32")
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
mod tests {
    use super::*;
    use std::os::windows::fs::MetadataExt;

    #[test]
    fn test_move_file_replace_existing_overwrites_readonly_and_rolls_back_on_error() {
        let base = std::env::temp_dir().join(format!("p2f_ro_replace_test_{}", std::process::id()));
        let _ = remove_dir_all_safely(&base);
        std::fs::create_dir_all(&base).unwrap();

        let src = base.join("src.txt");
        let dst = base.join("dst.txt");
        std::fs::write(&src, b"new-content").unwrap();
        std::fs::write(&dst, b"old-content").unwrap();
        let mut perms = std::fs::metadata(&dst).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&dst, perms).unwrap();

        // 読み取り専用の上書き先を置換できる
        move_file_replace_existing(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"new-content");
        assert!(!src.exists());

        // 置換失敗時（存在しない src）は dst の読み取り専用属性がロールバックされる
        let mut perms2 = std::fs::metadata(&dst).unwrap().permissions();
        perms2.set_readonly(true);
        std::fs::set_permissions(&dst, perms2).unwrap();
        let missing_src = base.join("missing.txt");
        assert!(move_file_replace_existing(&missing_src, &dst).is_err());
        let attrs = std::fs::symlink_metadata(&dst).unwrap().file_attributes();
        assert_ne!(attrs & FILE_ATTRIBUTE_READONLY, 0);

        // 読み取り専用ファイルを含むディレクトリを安全に再帰削除できる
        remove_dir_all_safely(&base).unwrap();
        assert!(!base.exists());
    }
}
