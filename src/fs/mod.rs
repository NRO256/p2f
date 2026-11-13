pub mod entry;

use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub use entry::FileEntry;

#[link(name = "shlwapi")]
unsafe extern "system" {
    fn StrCmpLogicalW(psz1: *const u16, psz2: *const u16) -> i32;
}

fn with_wide_z<F, R>(s: &str, f: F) -> R
where
    F: FnOnce(*const u16) -> R,
{
    let mut stack_buf = [0u16; 128];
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
    let read_dir = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => return Err(format!("フォルダを開けません: {e}")),
    };

    let mut dirs: Vec<FileEntry> = Vec::new();
    let mut files: Vec<FileEntry> = Vec::new();

    // 親ディレクトリ「..」を先頭に追加（ルートでなければ）
    if let Some(parent) = dir.parent() {
        dirs.push(FileEntry::new_parent_dir(parent.to_path_buf()));
    }

    for entry_res in read_dir {
        let entry = match entry_res {
            Ok(e) => e,
            Err(_) => continue,
        };

        let file_name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let metadata = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };

        let is_dir = metadata.is_dir();
        let size = if is_dir { 0 } else { metadata.len() };

        let modified_str = match metadata.modified() {
            Ok(time) => format_system_time(time),
            Err(_) => String::new(),
        };

        let file_attributes = metadata.file_attributes();
        let attr_str = format_attributes(is_dir, file_attributes);

        let item = FileEntry {
            name: file_name,
            path,
            is_dir,
            size,
            modified_str,
            attr_str,
        };

        if is_dir {
            dirs.push(item);
        } else {
            files.push(item);
        }
    }

    // フォルダ（先頭の「..」を除く）とファイルをそれぞれ自然順（StrCmpLogicalW）でソート
    if dirs.len() > 1 {
        dirs[1..].sort_by(|a, b| natural_cmp(&a.name, &b.name));
    }
    files.sort_by(|a, b| natural_cmp(&a.name, &b.name));

    dirs.extend(files);
    Ok(dirs)
}

fn format_system_time(st: SystemTime) -> String {
    // Windows 64-bit FILETIME変換
    use std::time::UNIX_EPOCH;
    if let Ok(duration) = st.duration_since(UNIX_EPOCH) {
        let secs = duration.as_secs();
        // 簡易UTC/JST変換（またはOS標準ロケール表示）
        // 秒数から 年-月-日 時:分 を計算（JST +9時間 = 32400秒）
        let jst_secs = secs + 9 * 3600;
        let days = jst_secs / 86400;
        let rem_secs = jst_secs % 86400;
        let hours = rem_secs / 3600;
        let minutes = (rem_secs % 3600) / 60;

        let (year, month, day) = days_to_ymd(days);
        format!("{year:04}-{month:02}-{day:02} {hours:02}:{minutes:02}")
    } else {
        String::new()
    }
}

fn days_to_ymd(days: u64) -> (i32, u32, u32) {
    // 1970-01-01 からの日数計算
    let mut y = 1970;
    let mut d = days as i64;
    loop {
        let leap = is_leap_year(y);
        let year_days = if leap { 366 } else { 365 };
        if d < year_days {
            break;
        }
        d -= year_days;
        y += 1;
    }

    let leap = is_leap_year(y);
    let mut m = 1;
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    for &md in &month_days {
        if d < md as i64 {
            break;
        }
        d -= md as i64;
        m += 1;
    }

    (y, m, (d + 1) as u32)
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn format_attributes(is_dir: bool, attrs: u32) -> String {
    let mut s = String::with_capacity(5);
    if is_dir {
        s.push('D');
    } else {
        s.push('-');
    }
    // Readonly: 0x01
    if attrs & 0x01 != 0 {
        s.push('R');
    } else {
        s.push('-');
    }
    // Hidden: 0x02
    if attrs & 0x02 != 0 {
        s.push('H');
    } else {
        s.push('-');
    }
    // System: 0x04
    if attrs & 0x04 != 0 {
        s.push('S');
    } else {
        s.push('-');
    }
    // Archive: 0x20
    if attrs & 0x20 != 0 {
        s.push('A');
    } else {
        s.push('-');
    }
    s
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        let kb = bytes as f64 / 1024.0;
        format!("{kb:.1} KB")
    } else if bytes < 1024 * 1024 * 1024 {
        let mb = bytes as f64 / (1024.0 * 1024.0);
        format!("{mb:.1} MB")
    } else {
        let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        format!("{gb:.2} GB")
    }
}

pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let target = parent.join(name);
    if target.exists() {
        return Err("同名のファイルまたはフォルダが既に存在します".to_string());
    }
    fs::create_dir(&target).map_err(|e| format!("フォルダ作成失敗: {e}"))?;
    Ok(target)
}

pub fn create_empty_file(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let target = parent.join(name);
    if target.exists() {
        return Err("同名のファイルまたはフォルダが既に存在します".to_string());
    }
    fs::File::create(&target).map_err(|e| format!("ファイル作成失敗: {e}"))?;
    Ok(target)
}

pub fn rename_entry(old_path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let parent = match old_path.parent() {
        Some(p) => p,
        None => return Err("ルートフォルダの名前は変更できません".to_string()),
    };
    let new_path = parent.join(new_name);
    if new_path.exists() {
        return Err("同名のファイルまたはフォルダが既に存在します".to_string());
    }
    fs::rename(old_path, &new_path).map_err(|e| format!("名前変更失敗: {e}"))?;
    Ok(new_path)
}

pub fn delete_to_recycle_bin(path: &Path) -> Result<(), String> {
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

    let path_str = path.to_string_lossy();
    let mut wide: Vec<u16> = path_str.encode_utf16().collect();
    // SHFileOperationW は二重NULL終端が必須
    wide.push(0);
    wide.push(0);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: 0,
        w_func: 0x0003, // FO_DELETE
        p_from: wide.as_ptr(),
        p_to: std::ptr::null(),
        f_flags: 0x0040 | 0x0010, // FOF_ALLOWUNDO | FOF_NOCONFIRMATION
        f_any_operations_aborted: 0,
        h_name_mappings: 0,
        lpsz_progress_title: std::ptr::null(),
    };

    let ret = unsafe { SHFileOperationW(&mut op) };
    if ret != 0 {
        return Err(format!("ごみ箱への移動に失敗しました (エラーコード: {ret})"));
    }
    Ok(())
}

pub fn delete_permanently(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        fs::remove_dir_all(path).map_err(|e| format!("フォルダ削除失敗: {e}"))?;
    } else {
        fs::remove_file(path).map_err(|e| format!("ファイル削除失敗: {e}"))?;
    }
    Ok(())
}

pub fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let entry_path = entry.path();
            let dest_child = dst.join(entry.file_name());
            copy_recursive(&entry_path, &dest_child)?;
        }
    } else {
        fs::copy(src, dst)?;
    }
    Ok(())
}

pub fn move_entry(src: &Path, dst_dir: &Path) -> Result<(), String> {
    let file_name = match src.file_name() {
        Some(n) => n,
        None => return Err("ファイル名が不正です".to_string()),
    };
    let target = dst_dir.join(file_name);

    // 同一パスのガード
    if src == target {
        return Err("同一フォルダへの移動はできません".to_string());
    }

    // まず rename を試みる（同ドライブなら高速）
    if fs::rename(src, &target).is_ok() {
        return Ok(());
    }

    // 異なるドライブ間の場合はコピー＋削除
    copy_recursive(src, &target).map_err(|e| format!("コピー失敗: {e}"))?;
    delete_permanently(src).map_err(|e| format!("元ファイル削除失敗: {e}"))?;
    Ok(())
}

pub fn copy_entry(src: &Path, dst_dir: &Path) -> Result<(), String> {
    let file_name = match src.file_name() {
        Some(n) => n,
        None => return Err("ファイル名が不正です".to_string()),
    };
    let target = dst_dir.join(file_name);

    // 同一パスのガード
    if src == target {
        return Err("同一フォルダへのコピーはできません".to_string());
    }

    copy_recursive(src, &target).map_err(|e| format!("コピー失敗: {e}"))?;
    Ok(())
}

#[allow(dead_code)]
pub const DRIVE_UNKNOWN: u32 = 0;
pub const DRIVE_NO_ROOT_DIR: u32 = 1;
pub const DRIVE_REMOVABLE: u32 = 2;
pub const DRIVE_FIXED: u32 = 3;
pub const DRIVE_REMOTE: u32 = 4;
pub const DRIVE_CDROM: u32 = 5;
pub const DRIVE_RAMDISK: u32 = 6;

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
pub struct DriveInfo {
    pub letter: char,
    #[allow(dead_code)]
    pub root_path: PathBuf,
    pub label: String,
    pub kind_label: &'static str,
}

pub fn drive_type_label(drive_type: u32) -> &'static str {
    match drive_type {
        DRIVE_FIXED => "固定",
        DRIVE_REMOVABLE => "リムーバブル",
        DRIVE_REMOTE => "ネットワーク",
        DRIVE_CDROM => "光学ドライブ",
        DRIVE_RAMDISK => "RAMディスク",
        _ => "不明",
    }
}

pub fn list_drives() -> Vec<DriveInfo> {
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

        drives.push(DriveInfo {
            letter,
            root_path: PathBuf::from(format!("{letter}:\\")),
            label,
            kind_label: drive_type_label(drive_type),
        });
    }

    drives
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
}
