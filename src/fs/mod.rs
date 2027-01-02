pub mod archive;
pub mod entry;

mod drive;
mod filter_sort;
mod hash;
mod network;
mod ops;
mod time;
mod transfer;
mod win32_fs;

use std::path::Path;
use std::sync::atomic::AtomicBool;

pub(crate) use crate::win32_common::with_wide_null as with_wide_z;
pub use archive::{
    ArchiveLocation, MAX_ARCHIVE_EXTRACT_ENTRIES, MAX_ARCHIVE_EXTRACT_TOTAL_BYTES, RawArchiveEntry,
    TempDirGuard, add_entries_to_archive, archive_preview_root, archive_preview_root_in,
    archive_rel_is_same_or_descendant, calculate_archive_selection_stats,
    calculate_archive_selection_stats_cancellable, cleanup_p2f_temp_dirs_in,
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
pub use win32_fs::system32_dir;
pub(crate) use win32_fs::{
    is_link_or_junction, move_file_replace_existing, remove_dir_all_safely,
    remove_dir_clearing_readonly, remove_file_clearing_readonly,
};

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
