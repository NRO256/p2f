use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::super::{ArchiveOutcome, paths_equal_ignore_case, system_root_dir};

pub(super) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub(super) const NON_INTERACTIVE_7Z_PASS_ARG: &str = "-p__P2F_NO_PASSWORD__";
const MAX_STDERR_BYTES: usize = 256 * 1024;

pub(super) fn find_tar_exe() -> &'static Path {
    static CACHE: OnceLock<PathBuf> = OnceLock::new();
    CACHE
        .get_or_init(|| system_root_dir().join("System32").join("tar.exe"))
        .as_path()
}

pub(super) fn find_7z_exe() -> Option<&'static Path> {
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut candidates = vec![
                PathBuf::from(r"C:\Program Files\7-Zip\7z.exe"),
                PathBuf::from(r"C:\Program Files (x86)\7-Zip\7z.exe"),
            ];
            if let Some(path_env) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&path_env) {
                    if !dir.is_absolute() {
                        continue;
                    }
                    let cand = dir.join("7z.exe");
                    if !candidates
                        .iter()
                        .any(|existing| paths_equal_ignore_case(existing, &cand))
                    {
                        candidates.push(cand);
                    }
                }
            }
            for cand in candidates {
                if !cand.is_absolute() || !cand.is_file() {
                    continue;
                }
                let ok = Command::new(&cand)
                    .arg("i")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                    .is_ok_and(|s| s.success());
                if ok {
                    return Some(cand);
                }
            }
            None
        })
        .as_deref()
}

fn is_encrypted_archive_error(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    lower.contains("wrong password")
        || lower.contains("headers error")
        || lower.contains("can not open encrypted archive")
        || lower.contains("enter password")
}

pub(super) fn format_archive_error(err_prefix: &str, detail: &str) -> String {
    let trimmed = detail.trim();
    if trimmed.is_empty() {
        return err_prefix.to_string();
    }
    if is_encrypted_archive_error(trimmed) {
        return format!("{err_prefix}: パスワード保護された書庫には対応していません ({trimmed})");
    }
    format!("{err_prefix}: {trimmed}")
}

fn spawn_stderr_drain(
    stderr: Option<std::process::ChildStderr>,
) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let Some(mut pipe) = stderr else {
            return String::new();
        };
        let mut collected = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if collected.len() < MAX_STDERR_BYTES {
                        let remain = MAX_STDERR_BYTES - collected.len();
                        collected.extend_from_slice(&chunk[..n.min(remain)]);
                    }
                }
            }
        }
        String::from_utf8_lossy(&collected).trim().to_string()
    })
}

pub(crate) fn run_command_with_cancel(
    cmd: &mut Command,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
    cleanup_on_cancel: Option<&Path>,
    err_prefix: &str,
) -> Result<ArchiveOutcome, String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("{err_prefix}: 実行コマンドを起動できませんでした: {e}"))?;

    let stderr_handle = spawn_stderr_drain(child.stderr.take());
    let started = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stderr_handle.join();
            if let Some(p) = cleanup_on_cancel {
                let _ = fs::remove_file(p);
            }
            return Ok(ArchiveOutcome::Cancelled);
        }

        match child.try_wait() {
            Ok(Some(status)) => {
                let stderr_msg = stderr_handle.join().unwrap_or_default();
                if status.success() {
                    return Ok(ArchiveOutcome::Completed);
                }
                let code_desc = status
                    .code()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "不明".to_string());
                if stderr_msg.is_empty() {
                    return Err(format!("{err_prefix} (終了コード: {code_desc})"));
                }
                return Err(format_archive_error(err_prefix, &stderr_msg));
            }
            Ok(None) => {
                on_tick(started.elapsed().as_millis() as u64);
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stderr_handle.join();
                return Err(format!("{err_prefix}: 待機に失敗しました: {e}"));
            }
        }
    }
}

pub(super) fn run_output_command(cmd: &mut Command, err_prefix: &str) -> Result<Vec<u8>, String> {
    let out = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("{err_prefix}: コマンドを起動できませんでした: {e}"))?;

    if out.status.success() {
        return Ok(out.stdout);
    }
    let stderr_msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let stdout_msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let detail = if !stderr_msg.is_empty() {
        stderr_msg
    } else if !stdout_msg.is_empty() {
        stdout_msg
    } else {
        format!(
            "終了コード: {}",
            out.status
                .code()
                .map_or_else(|| "不明".to_string(), |c| c.to_string())
        )
    };
    Err(format_archive_error(err_prefix, &detail))
}

pub(super) fn to_os_arg(rel: &str) -> String {
    rel.replace('/', "\\")
}

pub(super) fn escape_7z_local_arg(rel: &str) -> String {
    if rel.starts_with('-') || rel.starts_with('@') {
        format!(".\\{rel}")
    } else {
        rel.to_string()
    }
}

pub(super) fn escape_tar_rel_arg(rel: &str) -> String {
    let norm = rel.replace('\\', "/");
    let stripped = norm.strip_prefix("./").unwrap_or(&norm);
    if stripped.starts_with('-') || stripped.starts_with('@') {
        format!("./{stripped}")
    } else {
        norm
    }
}

pub(super) fn push_7z_archive_item_args<'a, I>(cmd: &mut Command, abs_archive: &Path, inner_args: I)
where
    I: IntoIterator<Item = &'a str>,
{
    let mut after_sep = Vec::new();
    for item in inner_args {
        if item.starts_with('@') {
            cmd.arg(format!("-i!{item}"));
        } else {
            after_sep.push(item);
        }
    }
    cmd.arg("--").arg(abs_archive);
    for item in after_sep {
        cmd.arg(item);
    }
}

pub(super) fn abs_path(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_archive_argument_escaping_and_error_formatting() {
        assert_eq!(escape_7z_local_arg("-dash.txt"), ".\\-dash.txt");
        assert_eq!(escape_7z_local_arg("@list.txt"), ".\\@list.txt");
        assert_eq!(escape_7z_local_arg("normal.txt"), "normal.txt");

        assert_eq!(escape_tar_rel_arg("-dash.txt"), "./-dash.txt");
        assert_eq!(escape_tar_rel_arg("@list.txt"), "./@list.txt");
        assert_eq!(escape_tar_rel_arg("sub\\file.txt"), "sub/file.txt");

        let enc_msg = format_archive_error("書庫展開失敗", "ERROR: Wrong password : secret.txt");
        assert!(enc_msg.contains("パスワード保護された書庫には対応していません"));
        let normal_msg = format_archive_error("書庫展開失敗", "CRC Failed");
        assert_eq!(normal_msg, "書庫展開失敗: CRC Failed");

        let tar_exe = find_tar_exe();
        assert!(tar_exe.is_absolute());
        assert_eq!(
            tar_exe.file_name().and_then(|n| n.to_str()),
            Some("tar.exe")
        );
    }
}
