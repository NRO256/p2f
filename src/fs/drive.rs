use std::path::{Path, PathBuf};

use super::archive;
use super::with_wide_z;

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
    fn SetThreadErrorMode(dwNewMode: u32, lpOldMode: *mut u32) -> i32;
}

struct ThreadErrorModeGuard {
    prev_mode: u32,
    active: bool,
}

impl ThreadErrorModeGuard {
    fn new(new_mode: u32) -> Self {
        let mut prev_mode: u32 = 0;
        let ok = unsafe { SetThreadErrorMode(new_mode, &raw mut prev_mode) };
        Self {
            prev_mode,
            active: ok != 0,
        }
    }
}

impl Drop for ThreadErrorModeGuard {
    fn drop(&mut self) {
        if self.active {
            let mut ignored: u32 = 0;
            unsafe {
                SetThreadErrorMode(self.prev_mode, &raw mut ignored);
            }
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

    let _guard = ThreadErrorModeGuard::new(SEM_FAILCRITICALERRORS);

    if base.is_dir() {
        return with_wide_z(&base.to_string_lossy(), query_disk_space_wide);
    }

    // 非ディレクトリパスはまず親ディレクトリを対象とする（UNC ファイルやマウントポイント対応）
    if let Some(parent) = base.parent().filter(|p| !p.as_os_str().is_empty())
        && let Some(space) = with_wide_z(&parent.to_string_lossy(), query_disk_space_wide)
    {
        return Some(space);
    }

    let s = base.to_string_lossy();
    let mut chars = s.chars();
    let fallback = match (chars.next(), chars.next()) {
        (Some(c), Some(':')) if c.is_ascii_alphabetic() => {
            PathBuf::from(format!("{}:\\", c.to_ascii_uppercase()))
        }
        _ => base,
    };
    with_wide_z(&fallback.to_string_lossy(), query_disk_space_wide)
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
    let _guard = ThreadErrorModeGuard::new(SEM_FAILCRITICALERRORS);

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

        // 切断済みネットワークドライブへの同期問い合わせによる UI フリーズを防ぐ
        if drive_type == DRIVE_REMOTE {
            drives.push(DriveInfo {
                letter,
                label: String::new(),
                kind_label: drive_type_label(drive_type),
                free_bytes: None,
                total_bytes: None,
            });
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
    fn test_query_disk_space_returns_valid_values() {
        let cur = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("C:\\"));
        if let Some((free, total)) = query_disk_space(&cur) {
            assert!(total > 0);
            assert!(free <= total);
        }
        // 非ディレクトリ（ファイルパス）でも親ディレクトリ経由で空き容量を取得できる
        let cargo_toml = cur.join("Cargo.toml");
        if cargo_toml.is_file()
            && let Some((free, total)) = query_disk_space(&cargo_toml)
        {
            assert!(total > 0);
            assert!(free <= total);
        }
        let drives = list_drives();
        assert!(!drives.is_empty());
        assert!(drives.iter().any(|d| d.letter.is_ascii_uppercase()));
    }
}
