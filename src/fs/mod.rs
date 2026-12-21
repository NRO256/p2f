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
    create_empty_file_in_archive, create_folder_in_archive, delete_from_archive, extract_archive,
    extract_archive_items_to_temp, is_archive_file_name, is_archive_self_or_ancestor,
    is_extractable_archive_name, is_navigable_path, is_safe_archive_rel_path,
    is_under_archive_preview_root, list_archive_raw_entries, normalize_archive_filename,
    parse_archive_location, rename_in_archive, replace_file_safely, strip_archive_extension,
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
pub use network::{
    DirectoryLoadError, NETWORK_ROOT_STR, NetworkPathKind, classify_network_path, is_network_path,
    is_network_root, is_unc_share_path, is_virtual_network_path, logical_entry_name,
    logical_parent_path, network_server_name, normalize_user_path, prompt_network_credentials,
};
pub use ops::{
    SelectionStats, calculate_selection_stats, create_empty_file, create_folder,
    delete_permanently_with_progress, format_size, list_directory, list_directory_detailed,
    list_directory_detailed_cancellable, rename_entry, validate_local_entry_name,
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
    components_equal_ignore_case, is_same_or_descendant, paths_equal_ignore_case,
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

pub(crate) fn move_file_replace_existing(src: &Path, dst: &Path) -> Result<(), String> {
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x0000_0008;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(
            lpExistingFileName: *const u16,
            lpNewFileName: *const u16,
            dwFlags: u32,
        ) -> i32;
    }

    let src_w: Vec<u16> = src.as_os_str().encode_wide().chain([0]).collect();
    let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain([0]).collect();
    let moved = unsafe {
        MoveFileExW(
            src_w.as_ptr(),
            dst_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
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
