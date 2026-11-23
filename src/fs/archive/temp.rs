use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const STILL_ACTIVE: u32 = 259;
const ERROR_ACCESS_DENIED: u32 = 5;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
    fn GetExitCodeProcess(hProcess: isize, lpExitCode: *mut u32) -> i32;
    fn CloseHandle(hObject: isize) -> i32;
    fn GetLastError() -> u32;
}

pub struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    pub fn new(prefix: &str) -> Result<Self, String> {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("{prefix}_{pid}_{id}"));
        fs::create_dir_all(&path).map_err(|e| format!("一時作業フォルダを作成できません: {e}"))?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

const STALE_TEMP_PREFIXES_WITH_SEQ: &[&str] = &[
    "p2f_clip_",
    "p2f_repack_arc_",
    "p2f_add_stage_",
    "p2f_tar_add_stage_",
    "p2f_tar_del_stage_",
    "p2f_tar_rn_stage_",
    "p2f_arc_mkdir_",
    "p2f_arc_mkfile_",
    "p2f_arc_stage_",
    "p2f_arc_to_local_",
    "p2f_arc_to_arc_",
];

pub fn archive_preview_root_in(base_temp_dir: &Path, pid: u32) -> PathBuf {
    base_temp_dir.join(format!("p2f_archive_preview_{pid}"))
}

pub fn archive_preview_root() -> PathBuf {
    archive_preview_root_in(&std::env::temp_dir(), std::process::id())
}

fn extract_pid_from_temp_dir_name(name: &str) -> Option<u32> {
    if let Some(rest) = name.strip_prefix("p2f_archive_preview_") {
        return rest.parse::<u32>().ok();
    }
    for prefix in STALE_TEMP_PREFIXES_WITH_SEQ {
        if let Some(rest) = name.strip_prefix(prefix)
            && let Some((pid_str, seq_str)) = rest.split_once('_')
            && let Ok(pid) = pid_str.parse::<u32>()
            && seq_str.parse::<u64>().is_ok()
        {
            return Some(pid);
        }
    }
    None
}

fn is_process_alive(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return true;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle == 0 {
        return unsafe { GetLastError() == ERROR_ACCESS_DENIED };
    }
    let mut exit_code: u32 = 0;
    let ok = unsafe { GetExitCodeProcess(handle, &raw mut exit_code) };
    unsafe {
        CloseHandle(handle);
    }
    ok != 0 && exit_code == STILL_ACTIVE
}

pub fn cleanup_p2f_temp_dirs_in(base_temp_dir: &Path, pid: u32) {
    let preview_dir = archive_preview_root_in(base_temp_dir, pid);
    if preview_dir.exists() {
        let _ = fs::remove_dir_all(&preview_dir);
    }

    let clip_prefix = format!("p2f_clip_{pid}_");
    if let Ok(entries) = fs::read_dir(base_temp_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(&clip_prefix) {
                let p = entry.path();
                if p.is_dir() {
                    let _ = fs::remove_dir_all(&p);
                }
            }
        }
    }
}

pub fn cleanup_stale_p2f_temp_dirs_in<F>(base_temp_dir: &Path, mut is_pid_alive: F)
where
    F: FnMut(u32) -> bool,
{
    let legacy_preview = base_temp_dir.join("p2f_archive_preview");
    if legacy_preview.is_dir() {
        let _ = fs::remove_dir_all(&legacy_preview);
    }

    let Ok(entries) = fs::read_dir(base_temp_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let Some(pid) = extract_pid_from_temp_dir_name(&name_str) else {
            continue;
        };
        if !is_pid_alive(pid) {
            let p = entry.path();
            if p.is_dir() {
                let _ = fs::remove_dir_all(&p);
            }
        }
    }
}

pub fn cleanup_stale_p2f_temp_dirs() {
    cleanup_stale_p2f_temp_dirs_in(&std::env::temp_dir(), is_process_alive);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_pid_from_temp_dir_name() {
        assert_eq!(
            extract_pid_from_temp_dir_name("p2f_archive_preview_4242"),
            Some(4242)
        );
        assert_eq!(
            extract_pid_from_temp_dir_name("p2f_clip_4242_7"),
            Some(4242)
        );
        assert_eq!(
            extract_pid_from_temp_dir_name("p2f_add_stage_100_2"),
            Some(100)
        );
        assert_eq!(extract_pid_from_temp_dir_name("p2f_archive_preview"), None);
        assert_eq!(extract_pid_from_temp_dir_name("p2f_unrelated_dir"), None);
    }
}
