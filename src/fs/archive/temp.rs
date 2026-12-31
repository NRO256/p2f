use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

fn next_temp_dir_token() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    // PID と組み合わせた 64bit 数値トークン（cleanup_stale_p2f_temp_dirs の u64 判定と互換）
    (nanos.wrapping_mul(1_000_003) ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_add(seq)
}

fn remove_temp_dir_safely(path: &Path) {
    let _ = crate::fs::remove_dir_all_safely(path);
}

pub struct TempDirGuard {
    path: PathBuf,
    active: bool,
}

impl TempDirGuard {
    pub fn new(prefix: &str) -> Result<Self, String> {
        Self::new_in(&std::env::temp_dir(), prefix)
    }

    pub fn new_in(base_dir: &Path, prefix: &str) -> Result<Self, String> {
        let pid = std::process::id();
        Self::new_in_with_tokens(base_dir, prefix, pid, next_temp_dir_token)
    }

    fn new_in_with_tokens<F>(
        base_dir: &Path,
        prefix: &str,
        pid: u32,
        mut token_gen: F,
    ) -> Result<Self, String>
    where
        F: FnMut() -> u64,
    {
        for _ in 0..64 {
            let token = token_gen();
            let path = base_dir.join(format!("{prefix}_{pid}_{token}"));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path, active: true }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("一時作業フォルダを作成できません: {e}")),
            }
        }
        Err("一時作業フォルダの作成に失敗しました（名前衝突上限超過）".to_string())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 自動削除を抑止し、作成済みの一時フォルダの所有権を呼び出し元へ移す。
    pub fn into_path(mut self) -> PathBuf {
        self.active = false;
        std::mem::take(&mut self.path)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.active && !self.path.as_os_str().is_empty() {
            remove_temp_dir_safely(&self.path);
        }
    }
}

const STALE_TEMP_PREFIXES_WITH_SEQ: &[&str] = &[
    "p2f_clip_",
    "p2f_repack_arc_",
    "p2f_add_stage_",
    "p2f_tar_add_stage_",
    "p2f_tar_del_stage_",
    "p2f_tar_rn_stage_",
    "p2f_7z_rn_cwd_",
    "p2f_arc_mkdir_",
    "p2f_arc_mkfile_",
    "p2f_arc_stage_",
    "p2f_arc_to_local_",
    "p2f_arc_to_arc_",
    "p2f_hash_extract_",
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
    remove_temp_dir_safely(&preview_dir);

    let clip_prefix = format!("p2f_clip_{pid}_");
    if let Ok(entries) = fs::read_dir(base_temp_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(&clip_prefix) {
                remove_temp_dir_safely(&entry.path());
            }
        }
    }
}

pub fn cleanup_stale_p2f_temp_dirs_in<F>(base_temp_dir: &Path, mut is_pid_alive: F)
where
    F: FnMut(u32) -> bool,
{
    let legacy_preview = base_temp_dir.join("p2f_archive_preview");
    remove_temp_dir_safely(&legacy_preview);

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
            remove_temp_dir_safely(&entry.path());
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

    #[test]
    fn test_temp_dir_guard_avoids_existing_collision() {
        let base = std::env::temp_dir().join("p2f_temp_guard_collision_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let pre_existing = base.join("p2f_add_stage_777_1");
        fs::create_dir(&pre_existing).unwrap();
        fs::write(pre_existing.join("keep.txt"), b"keep").unwrap();

        let mut seq = 0u64;
        let guard = TempDirGuard::new_in_with_tokens(&base, "p2f_add_stage", 777, || {
            seq += 1;
            seq
        })
        .expect("should skip colliding name 1 and create 2");

        assert_eq!(guard.path(), base.join("p2f_add_stage_777_2"));
        assert!(guard.path().is_dir());
        assert_eq!(fs::read(pre_existing.join("keep.txt")).unwrap(), b"keep");
        let created_path = guard.path().to_path_buf();
        drop(guard);
        assert!(!created_path.exists());
        assert!(pre_existing.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_temp_dir_guard_into_path_keeps_directory() {
        let base = std::env::temp_dir().join("p2f_temp_guard_into_path_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let guard = TempDirGuard::new_in(&base, "p2f_clip").unwrap();
        let file = guard.path().join("kept.txt");
        fs::write(&file, b"keep-me").unwrap();
        let kept = guard.into_path();
        assert!(kept.is_dir());
        assert_eq!(fs::read(&file).unwrap(), b"keep-me");

        let _ = fs::remove_dir_all(&base);
    }
}
