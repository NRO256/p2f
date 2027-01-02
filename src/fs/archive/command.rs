use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use super::super::{ArchiveOutcome, DirectoryLoadError, paths_equal_ignore_case, system32_dir};

pub(super) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub(super) const NON_INTERACTIVE_7Z_PASS_ARG: &str = "-p__P2F_NO_PASSWORD__";
const MAX_STDERR_BYTES: usize = 256 * 1024;
const MAX_STDOUT_BYTES: usize = 32 * 1024 * 1024;

pub(super) fn find_tar_exe() -> &'static Path {
    static CACHE: OnceLock<PathBuf> = OnceLock::new();
    CACHE
        .get_or_init(|| system32_dir().join("tar.exe"))
        .as_path()
}

fn trusted_7z_candidates() -> Vec<PathBuf> {
    use std::path::Component;

    let mut sys_drive_root = PathBuf::new();
    let sys32 = system32_dir();
    for comp in sys32.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir => sys_drive_root.push(comp),
            _ => break,
        }
    }
    if sys_drive_root.as_os_str().is_empty() {
        sys_drive_root = PathBuf::from(r"C:\");
    }

    let mut candidates = vec![
        sys_drive_root
            .join("Program Files")
            .join("7-Zip")
            .join("7z.exe"),
        sys_drive_root
            .join("Program Files (x86)")
            .join("7-Zip")
            .join("7z.exe"),
    ];
    for fallback in [
        PathBuf::from(r"C:\Program Files\7-Zip\7z.exe"),
        PathBuf::from(r"C:\Program Files (x86)\7-Zip\7z.exe"),
    ] {
        if !candidates
            .iter()
            .any(|existing| paths_equal_ignore_case(existing, &fallback))
        {
            candidates.push(fallback);
        }
    }
    candidates
}

pub(super) fn find_7z_exe() -> Option<&'static Path> {
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            for cand in trusted_7z_candidates() {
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
) -> std::io::Result<std::thread::JoinHandle<String>> {
    std::thread::Builder::new()
        .name("p2f-archive-stderr".to_string())
        .spawn(move || {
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

    let stderr_handle = match spawn_stderr_drain(child.stderr.take()) {
        Ok(handle) => handle,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "{err_prefix}: 出力監視スレッドを作成できませんでした: {e}"
            ));
        }
    };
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

#[derive(Debug, PartialEq, Eq)]
enum PipeReadError {
    LimitExceeded,
    Io(String),
}

fn read_pipe_with_limit<R: Read>(
    mut reader: R,
    max_bytes: usize,
) -> Result<Vec<u8>, PipeReadError> {
    let mut collected = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => return Ok(collected),
            Ok(n) => {
                if collected.len().saturating_add(n) > max_bytes {
                    return Err(PipeReadError::LimitExceeded);
                }
                collected.extend_from_slice(&chunk[..n]);
            }
            Err(e) => return Err(PipeReadError::Io(e.to_string())),
        }
    }
}

fn map_pipe_read_error(err: PipeReadError, err_prefix: &str) -> DirectoryLoadError {
    match err {
        PipeReadError::LimitExceeded => DirectoryLoadError::Other(format!(
            "{err_prefix}: コマンド出力が上限（{} MB）を超過したため中止しました",
            MAX_STDOUT_BYTES / (1024 * 1024)
        )),
        PipeReadError::Io(e) => {
            DirectoryLoadError::Other(format!("{err_prefix}: 出力の読み込みに失敗しました: {e}"))
        }
    }
}

fn spawn_stdout_drain(
    stdout_pipe: Option<std::process::ChildStdout>,
    stdout_aborted: Arc<AtomicBool>,
) -> std::io::Result<std::thread::JoinHandle<Result<Vec<u8>, PipeReadError>>> {
    std::thread::Builder::new()
        .name("p2f-archive-stdout".to_string())
        .spawn(move || match stdout_pipe {
            Some(pipe) => {
                let res = read_pipe_with_limit(pipe, MAX_STDOUT_BYTES);
                if res.is_err() {
                    stdout_aborted.store(true, Ordering::Release);
                }
                res
            }
            None => Ok(Vec::new()),
        })
}

fn join_stdout_drain(
    stdout_handle: std::thread::JoinHandle<Result<Vec<u8>, PipeReadError>>,
) -> Result<Vec<u8>, PipeReadError> {
    stdout_handle
        .join()
        .unwrap_or_else(|_| Err(PipeReadError::Io("stdout スレッド異常終了".to_string())))
}

fn wait_output_child_cancellable(
    child: &mut std::process::Child,
    cancel: &AtomicBool,
    stdout_aborted: &AtomicBool,
    err_prefix: &str,
) -> Result<Option<std::process::ExitStatus>, DirectoryLoadError> {
    loop {
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(DirectoryLoadError::Cancelled);
        }
        if stdout_aborted.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        match child.try_wait() {
            Ok(Some(st)) => return Ok(Some(st)),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(DirectoryLoadError::Other(format!(
                    "{err_prefix}: 待機に失敗しました: {e}"
                )));
            }
        }
    }
}

fn format_failed_output_error(
    status: std::process::ExitStatus,
    stdout_bytes: &[u8],
    stderr_msg: String,
    err_prefix: &str,
) -> DirectoryLoadError {
    let stdout_msg = String::from_utf8_lossy(stdout_bytes).trim().to_string();
    let detail = if !stderr_msg.is_empty() {
        stderr_msg
    } else if !stdout_msg.is_empty() {
        stdout_msg
    } else {
        format!(
            "終了コード: {}",
            status
                .code()
                .map_or_else(|| "不明".to_string(), |c| c.to_string())
        )
    };
    DirectoryLoadError::Other(format_archive_error(err_prefix, &detail))
}

pub(super) fn run_output_command_cancellable(
    cmd: &mut Command,
    cancel: &AtomicBool,
    err_prefix: &str,
) -> Result<Vec<u8>, DirectoryLoadError> {
    if cancel.load(Ordering::Acquire) {
        return Err(DirectoryLoadError::Cancelled);
    }

    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            DirectoryLoadError::Other(format!("{err_prefix}: コマンドを起動できませんでした: {e}"))
        })?;

    let stderr_handle = match spawn_stderr_drain(child.stderr.take()) {
        Ok(handle) => handle,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(DirectoryLoadError::Other(format!(
                "{err_prefix}: エラー出力監視スレッドを作成できませんでした: {e}"
            )));
        }
    };

    let stdout_aborted = Arc::new(AtomicBool::new(false));
    let stdout_handle = match spawn_stdout_drain(child.stdout.take(), Arc::clone(&stdout_aborted)) {
        Ok(handle) => handle,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stderr_handle.join();
            return Err(DirectoryLoadError::Other(format!(
                "{err_prefix}: 出力監視スレッドを作成できませんでした: {e}"
            )));
        }
    };

    let status =
        match wait_output_child_cancellable(&mut child, cancel, &stdout_aborted, err_prefix) {
            Ok(Some(st)) => st,
            Ok(None) => {
                let _ = stderr_handle.join();
                return match join_stdout_drain(stdout_handle) {
                    Err(err) => Err(map_pipe_read_error(err, err_prefix)),
                    Ok(_) => Err(DirectoryLoadError::Other(format!(
                        "{err_prefix}: 出力の読み込みが中断されました"
                    ))),
                };
            }
            Err(err) => {
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                return Err(err);
            }
        };

    let stdout_bytes = match join_stdout_drain(stdout_handle) {
        Ok(bytes) => bytes,
        Err(err) => {
            let _ = stderr_handle.join();
            return Err(map_pipe_read_error(err, err_prefix));
        }
    };
    let stderr_msg = stderr_handle.join().unwrap_or_default();

    if status.success() {
        return Ok(stdout_bytes);
    }
    Err(format_failed_output_error(
        status,
        &stdout_bytes,
        stderr_msg,
        err_prefix,
    ))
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

pub(super) fn normalize_tar_extract_arg(rel: &str) -> String {
    let norm = rel.replace('\\', "/");
    let mut s = norm.as_str();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    s.to_string()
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

        let sys32 = system32_dir();
        assert!(sys32.is_absolute());
        assert!(tar_exe.starts_with(&sys32));

        assert_eq!(normalize_tar_extract_arg("-dash.txt"), "-dash.txt");
        assert_eq!(normalize_tar_extract_arg("@at.txt"), "@at.txt");
        assert_eq!(normalize_tar_extract_arg("./-dash.txt"), "-dash.txt");
        assert_eq!(normalize_tar_extract_arg("sub\\-dash.txt"), "sub/-dash.txt");

        let candidates = trusted_7z_candidates();
        assert!(!candidates.is_empty());
        assert!(candidates.iter().all(|p| p.is_absolute()));
        assert!(
            candidates
                .iter()
                .all(|p| p.ends_with(Path::new("7-Zip").join("7z.exe")))
        );

        // パイプ上限読み込みテスト
        let ok_data = read_pipe_with_limit(std::io::Cursor::new(b"hello".to_vec()), 5).unwrap();
        assert_eq!(ok_data, b"hello");
        assert_eq!(
            read_pipe_with_limit(std::io::Cursor::new(b"hello!".to_vec()), 5),
            Err(PipeReadError::LimitExceeded)
        );
    }
}
