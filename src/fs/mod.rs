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
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
/// Windows `IsReparseTagNameSurrogate(tag)` 相当のビットマスク（Bit 29）。
/// シンボリックリンク（`0xA000_000C`）や NTFS ジャンクション／マウントポイント（`0xA000_0003`）を捕捉し、
/// OneDrive ファイルオンデマンド（`0x9000_xxxx`）等は除外する。
const REPARSE_TAG_NAME_SURROGATE_MASK: u32 = 0x2000_0000;

pub(crate) fn is_reparse_tag_name_surrogate(tag: u32) -> bool {
    (tag & REPARSE_TAG_NAME_SURROGATE_MASK) != 0
}

fn query_reparse_tag(path: &Path) -> Option<u32> {
    #[repr(C)]
    #[allow(clippy::upper_case_acronyms)]
    struct WIN32_FIND_DATAW {
        dw_file_attributes: u32,
        ft_creation_time: [u32; 2],
        ft_last_access_time: [u32; 2],
        ft_last_write_time: [u32; 2],
        n_file_size_high: u32,
        n_file_size_low: u32,
        dw_reserved0: u32,
        dw_reserved1: u32,
        c_file_name: [u16; 260],
        c_alternate_file_name: [u16; 14],
    }
    const _: () = assert!(std::mem::size_of::<WIN32_FIND_DATAW>() == 592);
    const INVALID_HANDLE_VALUE: isize = -1;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FindFirstFileW(lpFileName: *const u16, lpFindFileData: *mut WIN32_FIND_DATAW) -> isize;
        fn FindClose(hFindFile: isize) -> i32;
    }

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    while wide.len() > 1
        && (wide[wide.len() - 1] == b'\\' as u16 || wide[wide.len() - 1] == b'/' as u16)
    {
        // "C:\" のようなドライブルートは末尾の区切りを削らない
        if wide.len() == 3 && wide[1] == b':' as u16 {
            break;
        }
        wide.pop();
    }
    wide.push(0);

    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe { FindFirstFileW(wide.as_ptr(), &mut data) };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    unsafe {
        FindClose(handle);
    }
    Some(data.dw_reserved0)
}

/// 対象パスがシンボリックリンク、NTFS ジャンクション、またはマウントポイント等の
/// 名前代理リパースポイントであるかを判定する。
/// 通常ファイル・通常フォルダでは追加 API を呼ばず、OneDrive 等の非代理リパースポイントは `false` を返す。
pub(crate) fn is_link_or_junction(path: &Path, meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    if meta.file_type().is_symlink() {
        return true;
    }
    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0 {
        return false;
    }
    // リパースタグ取得に失敗した場合は安全側（リンク扱い）へ倒して再帰追従を防ぐ
    query_reparse_tag(path).is_none_or(is_reparse_tag_name_surrogate)
}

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
    if is_link_or_junction(path, &meta) || !ft.is_file() {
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
    if is_link_or_junction(path, &meta) || !ft.is_file() {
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
    if is_link_or_junction(path, &meta) || !ft.is_dir() {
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
    if is_link_or_junction(path, &meta) {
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
    const ERROR_LOCK_VIOLATION: i32 = 33;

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
            Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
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

    #[test]
    fn test_is_reparse_tag_name_surrogate() {
        // シンボリックリンク / NTFS ジャンクション（マウントポイント）
        assert!(is_reparse_tag_name_surrogate(0xA000_000C));
        assert!(is_reparse_tag_name_surrogate(0xA000_0003));
        // OneDrive ファイルオンデマンド (IO_REPARSE_TAG_CLOUD*) や AppExecLink 等は非代理
        assert!(!is_reparse_tag_name_surrogate(0x9000_001A));
        assert!(!is_reparse_tag_name_surrogate(0x9000_101A));
        assert!(!is_reparse_tag_name_surrogate(0x9000_201A));
        assert!(!is_reparse_tag_name_surrogate(0x8000_001B));
        assert!(!is_reparse_tag_name_surrogate(0));
    }

    #[test]
    fn test_ntfs_junction_protection_end_to_end() {
        let base =
            std::env::temp_dir().join(format!("p2f_junction_protect_test_{}", std::process::id()));
        let _ = remove_dir_all_safely(&base);
        let victim = base.join("victim_dir");
        let work = base.join("work");
        let dst_dir = base.join("dst_dir");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let victim_file = victim.join("precious.txt");
        std::fs::write(&victim_file, b"do-not-touch-or-delete").unwrap();

        let make_junction = |link: &Path, target: &Path| {
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .status()
                .expect("cmd /C mklink /J execution failed");
            assert!(status.success(), "mklink /J failed for {}", link.display());
        };

        let junc = work.join("link_to_victim");
        make_junction(&junc, &victim);

        // 1. リパースポイント判定
        let junc_meta = std::fs::symlink_metadata(&junc).unwrap();
        let victim_meta = std::fs::symlink_metadata(&victim).unwrap();
        assert!(is_link_or_junction(&junc, &junc_meta));
        assert!(!is_link_or_junction(&victim, &victim_meta));

        // 2. 選択統計・見積もりがジャンクション先へ潜らないこと
        let stats = calculate_selection_stats(&[(junc.clone(), true, 0)], 100);
        assert_eq!(stats.selected_dirs, 1);
        assert_eq!(stats.nested_files, 0);
        assert_eq!(stats.total_bytes, 0);

        let cancel = AtomicBool::new(false);
        let (est_count, est_bytes) =
            estimate_operation_totals(std::slice::from_ref(&junc), &cancel, 100);
        assert_eq!(est_count, 1);
        assert_eq!(est_bytes, 0);

        // 3. コピー元がジャンクションの場合は拒否されること
        let mut session = TransferSession::new();
        let copy_res = copy_entry_with_progress(
            &junc,
            &dst_dir,
            &mut session,
            &cancel,
            &mut |_, _| ConflictAction::Overwrite,
            &mut |_, _, _| {},
        );
        assert!(copy_res.is_err());

        // 4. 操作先に同名ジャンクションがあるフォルダ統合・ファイル上書きは拒否されリンク先無傷であること
        let src_folder = work.join("incoming");
        std::fs::create_dir_all(&src_folder).unwrap();
        std::fs::write(src_folder.join("evil.txt"), b"overwrite").unwrap();
        let dst_junc = dst_dir.join("incoming");
        make_junction(&dst_junc, &victim);

        let mut session2 = TransferSession::new();
        let merge_res = copy_entry_with_progress(
            &src_folder,
            &dst_dir,
            &mut session2,
            &cancel,
            &mut |_, _| ConflictAction::Overwrite,
            &mut |_, _, _| {},
        );
        assert!(merge_res.is_err());
        assert!(!victim.join("evil.txt").exists());
        assert_eq!(
            std::fs::read(&victim_file).unwrap(),
            b"do-not-touch-or-delete"
        );

        // 4b. move_entry_with_progress でも操作先同名ジャンクションおよび操作元ジャンクションの上書き移動が拒否されること
        let mut session3 = TransferSession::new();
        let move_merge_res = move_entry_with_progress(
            &src_folder,
            &dst_dir,
            &mut session3,
            &cancel,
            &mut |_, _| ConflictAction::Overwrite,
            &mut |_, _, _| {},
        );
        assert!(move_merge_res.is_err());
        assert!(src_folder.is_dir());
        assert!(!victim.join("evil.txt").exists());
        assert_eq!(
            std::fs::read(&victim_file).unwrap(),
            b"do-not-touch-or-delete"
        );

        // 操作元がジャンクションかつ操作先に既存項目がある場合の上書き移動拒否
        let existing_dst_link_target = dst_dir.join("link_to_victim");
        std::fs::create_dir_all(&existing_dst_link_target).unwrap();
        let mut session4 = TransferSession::new();
        let move_junc_overwrite_res = move_entry_with_progress(
            &junc,
            &dst_dir,
            &mut session4,
            &cancel,
            &mut |_, _| ConflictAction::Overwrite,
            &mut |_, _, _| {},
        );
        assert!(move_junc_overwrite_res.is_err());
        assert!(std::fs::symlink_metadata(&junc).is_ok());
        assert_eq!(
            std::fs::read(&victim_file).unwrap(),
            b"do-not-touch-or-delete"
        );

        // 5. 書庫圧縮・書庫追加がジャンクションを含むフォルダを拒否すること
        let arc_out = base.join("out.zip");
        let comp_res = compress_to_archive(
            &work,
            &["link_to_victim".to_string()],
            &arc_out,
            &cancel,
            &mut |_| {},
        );
        assert!(comp_res.is_err());

        let loc = ArchiveLocation {
            archive_path: arc_out.clone(),
            inner_dir: String::new(),
        };
        let add_res =
            add_entries_to_archive(&loc, std::slice::from_ref(&junc), &cancel, &mut |_| {});
        assert!(add_res.is_err());

        // 6. 完全削除がジャンクション本体のみを削除し、リンク先と中身を無傷に保つこと
        let del_ok = delete_permanently_with_progress(&junc, &cancel, &mut |_, _, _| {}).unwrap();
        assert!(del_ok);
        assert!(std::fs::symlink_metadata(&junc).is_err());
        assert!(victim.is_dir());
        assert_eq!(
            std::fs::read(&victim_file).unwrap(),
            b"do-not-touch-or-delete"
        );

        // 7. remove_dir_all_safely がジャンクション本体のみを削除し、リンク先と中身を無傷に保つこと
        let parent_with_junc = base.join("parent_with_junc");
        std::fs::create_dir_all(&parent_with_junc).unwrap();
        let nested_junc = parent_with_junc.join("nested_link");
        make_junction(&nested_junc, &victim);
        remove_dir_all_safely(&parent_with_junc).unwrap();
        assert!(!parent_with_junc.exists());
        assert!(victim.is_dir());
        assert_eq!(
            std::fs::read(&victim_file).unwrap(),
            b"do-not-touch-or-delete"
        );

        // 後片付け
        remove_dir_all_safely(&base).unwrap();
        assert!(!base.exists());
    }
}
