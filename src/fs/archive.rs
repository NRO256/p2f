use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::entry::FileEntry;
use super::{
    ArchiveOutcome, SelectionStats, components_equal_ignore_case, format_size,
    is_same_or_descendant, paths_equal_ignore_case,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const NON_INTERACTIVE_7Z_PASS_ARG: &str = "-p__P2F_NO_PASSWORD__";
const MAX_STDERR_BYTES: usize = 256 * 1024;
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

const COMPOUND_TAR_EXTS: &[&str] = &[".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"];
const SHORT_COMPOUND_TAR_EXTS: &[&str] = &[".tgz", ".tbz2", ".txz", ".tzst"];

pub fn is_archive_file_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("zip")
                || ext.eq_ignore_ascii_case("7z")
                || ext.eq_ignore_ascii_case("tar")
        })
}

fn ends_with_ignore_ascii_case(s: &str, suffix: &str) -> bool {
    s.len() > suffix.len()
        && s.is_char_boundary(s.len() - suffix.len())
        && s[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

pub fn is_compound_tar_name(name: &str) -> bool {
    COMPOUND_TAR_EXTS
        .iter()
        .chain(SHORT_COMPOUND_TAR_EXTS.iter())
        .any(|ext| ends_with_ignore_ascii_case(name, ext))
}

pub fn is_extractable_archive_name(name: &str) -> bool {
    is_archive_file_name(name) || is_compound_tar_name(name)
}

pub fn strip_archive_extension(name: &str) -> &str {
    for ext in COMPOUND_TAR_EXTS
        .iter()
        .chain(SHORT_COMPOUND_TAR_EXTS.iter())
    {
        if ends_with_ignore_ascii_case(name, ext) {
            return &name[..name.len() - ext.len()];
        }
    }
    if let Some(dot) = name.rfind('.')
        && dot > 0
    {
        return &name[..dot];
    }
    name
}

pub fn normalize_archive_filename(input: &str) -> String {
    let trimmed = input.trim();
    if is_archive_file_name(trimmed) || is_compound_tar_name(trimmed) {
        trimmed.to_string()
    } else {
        format!("{trimmed}.zip")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveLocation {
    pub archive_path: PathBuf,
    pub inner_dir: String,
}

impl ArchiveLocation {
    pub fn join_inner(&self, name: &str) -> String {
        let clean = name.trim_matches(['/', '\\']);
        if self.inner_dir.is_empty() {
            clean.to_string()
        } else if clean.is_empty() {
            self.inner_dir.clone()
        } else {
            format!("{}/{clean}", self.inner_dir)
        }
    }

    pub fn virtual_child_path(&self, name: &str) -> PathBuf {
        let mut p = self.archive_path.clone();
        if !self.inner_dir.is_empty() {
            for seg in self.inner_dir.split('/') {
                if !seg.is_empty() {
                    p.push(seg);
                }
            }
        }
        p.push(name);
        p
    }

    pub fn parent_path(&self) -> Option<PathBuf> {
        if self.inner_dir.is_empty() {
            return self.archive_path.parent().map(Path::to_path_buf);
        }
        match self.inner_dir.rsplit_once('/') {
            Some((parent_inner, _)) => {
                let mut p = self.archive_path.clone();
                for seg in parent_inner.split('/') {
                    if !seg.is_empty() {
                        p.push(seg);
                    }
                }
                Some(p)
            }
            None => Some(self.archive_path.clone()),
        }
    }

    pub fn temp_extract_base(&self, temp_root: &Path) -> PathBuf {
        let mut p = temp_root.to_path_buf();
        if !self.inner_dir.is_empty() {
            for seg in self.inner_dir.split('/') {
                if !seg.is_empty() {
                    p.push(seg);
                }
            }
        }
        p
    }
}

pub fn parse_archive_location(path: &Path) -> Option<ArchiveLocation> {
    let mut prefix = PathBuf::new();
    let mut comps = path.components();

    let mut found_archive: Option<PathBuf> = None;
    for comp in &mut comps {
        prefix.push(comp);
        if let Component::Normal(os_name) = comp {
            let name = os_name.to_string_lossy();
            if is_archive_file_name(&name) && prefix.is_file() {
                found_archive = Some(prefix);
                break;
            }
        }
    }

    let archive_path = found_archive?;
    let mut inner_parts: Vec<String> = Vec::new();
    for comp in comps {
        match comp {
            Component::Normal(s) => inner_parts.push(s.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir | Component::Prefix(_) | Component::RootDir => return None,
        }
    }

    Some(ArchiveLocation {
        archive_path,
        inner_dir: inner_parts.join("/"),
    })
}

pub fn is_navigable_path(path: &Path) -> bool {
    path.is_dir() || parse_archive_location(path).is_some()
}

pub fn is_safe_archive_rel_path(rel: &str) -> bool {
    if rel.is_empty() || rel.contains('\0') || rel.contains(':') {
        return false;
    }
    let norm = rel.replace('\\', "/");
    if norm.starts_with('/') {
        return false;
    }
    let trimmed = norm.trim_end_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    for part in trimmed.split('/') {
        if part.is_empty() || part == ".." {
            return false;
        }
    }
    true
}

pub fn validate_archive_entry_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains(['/', '\\', ':', '\0'])
    {
        return Err("ファイルまたはフォルダ名に使用できない文字が含まれています".to_string());
    }
    Ok(())
}

pub fn is_archive_self_or_ancestor(src: &Path, archive_path: &Path) -> bool {
    if paths_equal_ignore_case(src, archive_path) {
        return true;
    }
    src.is_dir() && is_same_or_descendant(src, archive_path)
}

pub fn archive_rel_is_same_or_descendant(src_rel: &str, dst_dir_rel: &str) -> bool {
    let mut s_it = src_rel.split('/').filter(|s| !s.is_empty());
    let mut d_it = dst_dir_rel.split('/').filter(|s| !s.is_empty());
    loop {
        match (s_it.next(), d_it.next()) {
            (None, _) => return true,
            (Some(_), None) => return false,
            (Some(sc), Some(dc)) => {
                if !components_equal_ignore_case(sc, dc) {
                    return false;
                }
            }
        }
    }
}

fn find_tar_exe() -> &'static Path {
    static CACHE: OnceLock<PathBuf> = OnceLock::new();
    CACHE
        .get_or_init(|| super::system_root_dir().join("System32").join("tar.exe"))
        .as_path()
}

fn find_7z_exe() -> Option<&'static Path> {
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

fn is_encrypted_archive_error(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    lower.contains("wrong password")
        || lower.contains("headers error")
        || lower.contains("can not open encrypted archive")
        || lower.contains("enter password")
}

fn format_archive_error(err_prefix: &str, detail: &str) -> String {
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

fn run_output_command(cmd: &mut Command, err_prefix: &str) -> Result<Vec<u8>, String> {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawArchiveEntry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_str: String,
    pub modified_ms: u64,
    pub is_hidden: bool,
    pub attr_str: String,
}

fn parse_7z_datetime(raw: &str) -> (String, u64) {
    let s = raw.trim();
    if s.len() < 16 {
        return (String::new(), 0);
    }
    let bytes = s.as_bytes();
    if bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || bytes.get(10) != Some(&b' ')
        || bytes.get(13) != Some(&b':')
    {
        return (String::new(), 0);
    }
    let display = s[..16].to_string();
    let Ok(year) = s[0..4].parse::<u16>() else {
        return (display, 0);
    };
    let Ok(month) = s[5..7].parse::<u16>() else {
        return (display, 0);
    };
    let Ok(day) = s[8..10].parse::<u16>() else {
        return (display, 0);
    };
    let Ok(hour) = s[11..13].parse::<u16>() else {
        return (display, 0);
    };
    let Ok(minute) = s[14..16].parse::<u16>() else {
        return (display, 0);
    };
    let second = if s.len() >= 19 && bytes.get(16) == Some(&b':') {
        s[17..19].parse::<u16>().unwrap_or(0)
    } else {
        0
    };
    let ms = super::local_ymdhms_to_unix_ms(year, month, day, hour, minute, second);
    (display, ms)
}

fn format_7z_attributes(is_dir: bool, attrs: &str) -> (bool, String) {
    let mut s = String::with_capacity(5);
    s.push(if is_dir { 'D' } else { '-' });
    s.push(if attrs.contains('R') { 'R' } else { '-' });
    let is_hidden = attrs.contains('H');
    s.push(if is_hidden { 'H' } else { '-' });
    s.push(if attrs.contains('S') { 'S' } else { '-' });
    s.push(if attrs.contains('A') { 'A' } else { '-' });
    (is_hidden, s)
}

fn normalize_archive_rel_path(raw: &str) -> Result<Option<String>, String> {
    let replaced = raw.replace('\\', "/");
    let mut s = replaced.as_str();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        return Ok(None);
    }
    if !is_safe_archive_rel_path(raw) {
        return Err(format!(
            "書庫内に不正なパスが含まれているため読み込めません: {raw}"
        ));
    }
    Ok(Some(trimmed.to_string()))
}

pub fn parse_7z_slt_output(text: &str) -> Result<Vec<RawArchiveEntry>, String> {
    let mut entries = Vec::new();
    let mut in_entries = false;

    let mut cur_path: Option<String> = None;
    let mut cur_folder: Option<bool> = None;
    let mut cur_size: u64 = 0;
    let mut cur_modified = String::new();
    let mut cur_modified_ms: u64 = 0;
    let mut cur_attrs = String::new();
    let mut cur_mode = String::new();

    let flush_block = |entries: &mut Vec<RawArchiveEntry>,
                       cur_path: &mut Option<String>,
                       cur_folder: &mut Option<bool>,
                       cur_size: &mut u64,
                       cur_modified: &mut String,
                       cur_modified_ms: &mut u64,
                       cur_attrs: &mut String,
                       cur_mode: &mut String|
     -> Result<(), String> {
        if let Some(raw_p) = cur_path.take() {
            let had_trailing_slash = raw_p.ends_with('/') || raw_p.ends_with('\\');
            if let Some(norm_path) = normalize_archive_rel_path(&raw_p)? {
                let is_dir = cur_folder.unwrap_or(false)
                    || had_trailing_slash
                    || cur_attrs.contains('D')
                    || cur_mode.starts_with('d');
                let (is_hidden, attr_str) = format_7z_attributes(is_dir, cur_attrs);
                entries.push(RawArchiveEntry {
                    path: norm_path,
                    is_dir,
                    size: if is_dir { 0 } else { *cur_size },
                    modified_str: std::mem::take(cur_modified),
                    modified_ms: *cur_modified_ms,
                    is_hidden,
                    attr_str,
                });
            }
        }
        *cur_folder = None;
        *cur_size = 0;
        cur_modified.clear();
        *cur_modified_ms = 0;
        cur_attrs.clear();
        cur_mode.clear();
        Ok(())
    };

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if !in_entries {
            if line == "----------" {
                in_entries = true;
            }
            continue;
        }
        if line.is_empty() {
            flush_block(
                &mut entries,
                &mut cur_path,
                &mut cur_folder,
                &mut cur_size,
                &mut cur_modified,
                &mut cur_modified_ms,
                &mut cur_attrs,
                &mut cur_mode,
            )?;
            continue;
        }
        let Some((key, val)) = line.split_once(" = ") else {
            if let Some(key_only) = line.strip_suffix(" =") {
                match key_only {
                    "Attributes" => cur_attrs.clear(),
                    "Mode" => cur_mode.clear(),
                    _ => {}
                }
            }
            continue;
        };
        match key {
            "Path" => cur_path = Some(val.to_string()),
            "Folder" => cur_folder = Some(val == "+"),
            "Size" => cur_size = val.trim().parse::<u64>().unwrap_or(0),
            "Modified" => {
                let (disp, ms) = parse_7z_datetime(val);
                cur_modified = disp;
                cur_modified_ms = ms;
            }
            "Attributes" => cur_attrs = val.trim().to_string(),
            "Mode" => cur_mode = val.trim().to_string(),
            _ => {}
        }
    }

    flush_block(
        &mut entries,
        &mut cur_path,
        &mut cur_folder,
        &mut cur_size,
        &mut cur_modified,
        &mut cur_modified_ms,
        &mut cur_attrs,
        &mut cur_mode,
    )?;

    Ok(entries)
}

pub fn parse_tar_list_output(text: &str) -> Result<Vec<RawArchiveEntry>, String> {
    let mut entries = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let is_dir = line.ends_with('/') || line.ends_with('\\');
        if let Some(norm_path) = normalize_archive_rel_path(line)? {
            let (_, attr_str) = format_7z_attributes(is_dir, "");
            entries.push(RawArchiveEntry {
                path: norm_path,
                is_dir,
                size: 0,
                modified_str: String::new(),
                modified_ms: 0,
                is_hidden: false,
                attr_str,
            });
        }
    }
    Ok(entries)
}

pub fn list_archive_raw_entries(archive_path: &Path) -> Result<Vec<RawArchiveEntry>, String> {
    let abs_archive = abs_path(archive_path);
    if !is_compound_tar_name(&abs_archive.to_string_lossy())
        && let Some(exe_7z) = find_7z_exe()
    {
        let mut cmd = Command::new(exe_7z);
        cmd.args(["l", "-slt", "-sccUTF-8", NON_INTERACTIVE_7Z_PASS_ARG, "--"])
            .arg(&abs_archive);
        let stdout = run_output_command(&mut cmd, "書庫一覧の取得に失敗しました")?;
        let text = String::from_utf8_lossy(&stdout);
        return parse_7z_slt_output(&text);
    }

    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-tf").arg(&abs_archive);
    let stdout = run_output_command(&mut cmd, "書庫一覧の取得に失敗しました")?;
    let text = String::from_utf8_lossy(&stdout);
    parse_tar_list_output(&text)
}

fn archive_rel_paths_equal(a: &str, b: &str) -> bool {
    let mut a_it = a.split('/');
    let mut b_it = b.split('/');
    loop {
        match (a_it.next(), b_it.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                if !components_equal_ignore_case(x, y) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

fn strip_archive_dir_prefix<'a>(path: &'a str, dir_prefix: &str) -> Option<&'a str> {
    if dir_prefix.is_empty() {
        return Some(path);
    }
    let mut prefix_len = 0usize;
    let mut path_parts = path.split('/');
    for p_seg in dir_prefix.split('/') {
        let seg = path_parts.next()?;
        if !components_equal_ignore_case(seg, p_seg) {
            return None;
        }
        prefix_len += seg.len() + 1;
    }
    if prefix_len <= path.len() {
        Some(&path[prefix_len..])
    } else {
        None
    }
}

pub fn list_archive_directory(loc: &ArchiveLocation) -> Result<Vec<FileEntry>, String> {
    let raw_entries = list_archive_raw_entries(&loc.archive_path)?;
    let mut entries: Vec<FileEntry> = Vec::new();
    let parent_path = loc
        .parent_path()
        .unwrap_or_else(|| loc.archive_path.clone());
    entries.push(FileEntry::new_parent_dir(parent_path));

    let mut children: Vec<FileEntry> = Vec::new();
    let mut child_indices: HashMap<String, usize> = HashMap::new();
    let mut dir_found = loc.inner_dir.is_empty();

    for raw in raw_entries {
        if !loc.inner_dir.is_empty() && archive_rel_paths_equal(&raw.path, &loc.inner_dir) {
            if raw.is_dir {
                dir_found = true;
            }
            continue;
        }
        let Some(rest) = strip_archive_dir_prefix(&raw.path, &loc.inner_dir) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        dir_found = true;

        if let Some((child_name, _)) = rest.split_once('/') {
            let key = child_name.to_lowercase();
            if let std::collections::hash_map::Entry::Vacant(e) = child_indices.entry(key) {
                let idx = children.len();
                e.insert(idx);
                children.push(FileEntry {
                    name: child_name.to_string(),
                    path: loc.virtual_child_path(child_name),
                    is_dir: true,
                    size: 0,
                    modified_str: String::new(),
                    modified_ms: 0,
                    ext_lower: String::new(),
                    is_hidden: false,
                    attr_str: "D----".to_string(),
                });
            }
        } else {
            let child_name = rest;
            let key = child_name.to_lowercase();
            let entry = FileEntry {
                name: child_name.to_string(),
                path: loc.virtual_child_path(child_name),
                is_dir: raw.is_dir,
                size: if raw.is_dir { 0 } else { raw.size },
                modified_str: raw.modified_str,
                modified_ms: raw.modified_ms,
                ext_lower: FileEntry::extract_ext_lower(child_name, raw.is_dir),
                is_hidden: raw.is_hidden,
                attr_str: raw.attr_str,
            };
            if let Some(&idx) = child_indices.get(&key) {
                if raw.is_dir {
                    children[idx] = entry;
                }
            } else {
                let idx = children.len();
                child_indices.insert(key, idx);
                children.push(entry);
            }
        }
    }

    if !dir_found {
        return Err("書庫内の指定されたフォルダが見つかりません".to_string());
    }

    entries.extend(children);
    Ok(entries)
}

pub fn format_archive_entry_brief(loc: &ArchiveLocation) -> Option<String> {
    if loc.inner_dir.is_empty() {
        return None;
    }
    let raw_entries = list_archive_raw_entries(&loc.archive_path).ok()?;
    let entry = raw_entries
        .into_iter()
        .find(|e| archive_rel_paths_equal(&e.path, &loc.inner_dir))?;
    let size_str = if entry.is_dir {
        "フォルダ".to_string()
    } else {
        format_size(entry.size)
    };
    if entry.modified_str.is_empty() {
        Some(size_str)
    } else {
        Some(format!("{size_str} ({})", entry.modified_str))
    }
}

pub fn calculate_archive_selection_stats(
    loc: &ArchiveLocation,
    selected_items: &[(String, bool, u64)],
    max_items: usize,
) -> Result<SelectionStats, String> {
    let raw_entries = list_archive_raw_entries(&loc.archive_path)?;
    let mut stats = SelectionStats::default();
    let mut selected_dir_prefixes: Vec<String> = Vec::new();

    for (name, is_dir, size) in selected_items {
        if *is_dir {
            stats.selected_dirs += 1;
            selected_dir_prefixes.push(loc.join_inner(name));
        } else {
            stats.selected_files += 1;
            stats.direct_bytes = stats.direct_bytes.saturating_add(*size);
            stats.total_bytes = stats.total_bytes.saturating_add(*size);
        }
    }

    if selected_dir_prefixes.is_empty() {
        return Ok(stats);
    }

    let mut visited = 0usize;
    for raw in raw_entries {
        if visited >= max_items {
            stats.truncated = true;
            break;
        }
        let under_selected = selected_dir_prefixes.iter().any(|prefix| {
            strip_archive_dir_prefix(&raw.path, prefix).is_some_and(|r| !r.is_empty())
        });
        if !under_selected {
            continue;
        }
        visited += 1;
        if raw.is_dir {
            stats.nested_dirs += 1;
        } else {
            stats.nested_files += 1;
            stats.total_bytes = stats.total_bytes.saturating_add(raw.size);
        }
    }

    Ok(stats)
}

fn to_os_arg(rel: &str) -> String {
    rel.replace('/', "\\")
}

fn escape_7z_local_arg(rel: &str) -> String {
    if rel.starts_with('-') || rel.starts_with('@') {
        format!(".\\{rel}")
    } else {
        rel.to_string()
    }
}

fn escape_tar_rel_arg(rel: &str) -> String {
    let norm = rel.replace('\\', "/");
    let stripped = norm.strip_prefix("./").unwrap_or(&norm);
    if stripped.starts_with('-') || stripped.starts_with('@') {
        format!("./{stripped}")
    } else {
        norm
    }
}

fn push_7z_archive_item_args<'a, I>(cmd: &mut Command, abs_archive: &Path, inner_args: I)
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

fn abs_path(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn compress_to_archive(
    src_base_dir: &Path,
    item_names: &[String],
    dst_archive: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    if item_names.is_empty() {
        return Err("圧縮する項目が選択されていません".to_string());
    }

    let abs_dst = abs_path(dst_archive);
    if !is_compound_tar_name(&abs_dst.to_string_lossy())
        && let Some(exe_7z) = find_7z_exe()
    {
        let mut cmd = Command::new(exe_7z);
        cmd.current_dir(src_base_dir)
            .args(["a", "-y", "--"])
            .arg(&abs_dst);
        for name in item_names {
            cmd.arg(escape_7z_local_arg(name));
        }
        return run_command_with_cancel(&mut cmd, cancel, on_tick, Some(&abs_dst), "書庫圧縮失敗");
    }

    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-a")
        .arg("-c")
        .arg("-f")
        .arg(&abs_dst)
        .arg("-C")
        .arg(src_base_dir)
        .arg("--");
    for name in item_names {
        cmd.arg(escape_tar_rel_arg(name));
    }

    run_command_with_cancel(&mut cmd, cancel, on_tick, Some(&abs_dst), "書庫圧縮失敗")
}

pub fn extract_archive(
    archive_path: &Path,
    dst_dir: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    let abs_archive = abs_path(archive_path);
    // 展開前にZip Slip検証および暗号化ヘッダ確認を実施
    let _ = list_archive_raw_entries(&abs_archive)?;
    fs::create_dir_all(dst_dir).map_err(|e| format!("展開先フォルダを作成できません: {e}"))?;

    if !is_compound_tar_name(&abs_archive.to_string_lossy())
        && let Some(exe_7z) = find_7z_exe()
    {
        let out_switch = format!("-o{}", dst_dir.to_string_lossy());
        let mut cmd = Command::new(exe_7z);
        cmd.args(["x", "-y", "-aoa", NON_INTERACTIVE_7Z_PASS_ARG])
            .arg(out_switch)
            .arg("--")
            .arg(&abs_archive);
        return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫展開失敗");
    }

    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-x")
        .arg("-f")
        .arg(&abs_archive)
        .arg("-C")
        .arg(dst_dir);
    run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫展開失敗")
}

pub fn extract_archive_items_to_temp(
    archive_path: &Path,
    inner_paths: &[String],
    temp_dir: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    if inner_paths.is_empty() {
        return Ok(ArchiveOutcome::Completed);
    }
    for rel in inner_paths {
        if !is_safe_archive_rel_path(rel) {
            return Err(format!("不正な書庫内パスです: {rel}"));
        }
    }
    let abs_archive = abs_path(archive_path);
    let _ = list_archive_raw_entries(&abs_archive)?;
    fs::create_dir_all(temp_dir).map_err(|e| format!("一時展開フォルダを作成できません: {e}"))?;

    if !is_compound_tar_name(&abs_archive.to_string_lossy())
        && let Some(exe_7z) = find_7z_exe()
    {
        let out_switch = format!("-o{}", temp_dir.to_string_lossy());
        let os_items: Vec<String> = inner_paths.iter().map(|r| to_os_arg(r)).collect();
        let mut cmd = Command::new(exe_7z);
        cmd.args(["x", "-y", "-aoa", NON_INTERACTIVE_7Z_PASS_ARG])
            .arg(out_switch);
        push_7z_archive_item_args(&mut cmd, &abs_archive, os_items.iter().map(String::as_str));
        return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫項目抽出失敗");
    }

    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-x")
        .arg("-f")
        .arg(&abs_archive)
        .arg("-C")
        .arg(temp_dir)
        .arg("--");
    for rel in inner_paths {
        cmd.arg(escape_tar_rel_arg(rel));
    }
    run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫項目抽出失敗")
}

fn copy_path_into_stage(src: &Path, dst: &Path, cancel: &AtomicBool) -> Result<bool, String> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let meta = fs::symlink_metadata(src).map_err(|e| format!("追加元の参照失敗: {e}"))?;
    if meta.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("一時フォルダ作成失敗: {e}"))?;
        let entries = fs::read_dir(src).map_err(|e| format!("フォルダ読み込み失敗: {e}"))?;
        for entry_res in entries {
            if cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let entry = entry_res.map_err(|e| format!("項目読み込み失敗: {e}"))?;
            if !copy_path_into_stage(&entry.path(), &dst.join(entry.file_name()), cancel)? {
                return Ok(false);
            }
        }
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("一時フォルダ作成失敗: {e}"))?;
        }
        fs::copy(src, dst).map_err(|e| format!("一時コピー失敗: {e}"))?;
    }
    Ok(true)
}

fn replace_file_safely(src_tmp: &Path, dst: &Path) -> Result<(), String> {
    if dst.exists() {
        fs::remove_file(dst).map_err(|e| format!("書庫の更新置換に失敗しました: {e}"))?;
    }
    fs::rename(src_tmp, dst).or_else(|_| {
        fs::copy(src_tmp, dst).map_err(|e| format!("書庫の更新コピーに失敗しました: {e}"))?;
        let _ = fs::remove_file(src_tmp);
        Ok(())
    })
}

fn repack_with_tar(
    stage_dir: &Path,
    archive_path: &Path,
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
    err_prefix: &str,
) -> Result<ArchiveOutcome, String> {
    let mut names = Vec::new();
    let entries = fs::read_dir(stage_dir).map_err(|e| format!("{err_prefix}: {e}"))?;
    for entry_res in entries {
        let entry = entry_res.map_err(|e| format!("{err_prefix}: {e}"))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }

    let tmp_archive_guard = TempDirGuard::new("p2f_repack_arc")?;
    let archive_name = archive_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repack.zip".to_string());
    let tmp_archive = tmp_archive_guard.path().join(archive_name);

    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-a")
        .arg("-c")
        .arg("-f")
        .arg(&tmp_archive)
        .arg("-C")
        .arg(stage_dir);
    if !names.is_empty() {
        cmd.arg("--");
        for n in &names {
            cmd.arg(escape_tar_rel_arg(n));
        }
    } else {
        return Err(format!(
            "{err_prefix}: tar.exe では空の書庫を作成できません（7-Zip が必要です）"
        ));
    }

    let outcome =
        run_command_with_cancel(&mut cmd, cancel, on_tick, Some(&tmp_archive), err_prefix)?;
    if outcome == ArchiveOutcome::Completed {
        replace_file_safely(&tmp_archive, archive_path)?;
    }
    Ok(outcome)
}

pub fn add_entries_to_archive(
    loc: &ArchiveLocation,
    src_paths: &[PathBuf],
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    if src_paths.is_empty() {
        return Ok(ArchiveOutcome::Completed);
    }
    let abs_archive = abs_path(&loc.archive_path);
    for src in src_paths {
        if is_archive_self_or_ancestor(src, &abs_archive) {
            return Err("書庫ファイル自身をその書庫内に追加することはできません".to_string());
        }
    }

    if let Some(exe_7z) = find_7z_exe() {
        if abs_archive.is_file() {
            let _ = list_archive_raw_entries(&abs_archive)?;
        }
        let common_parent = src_paths[0].parent().filter(|p| {
            loc.inner_dir.is_empty()
                && src_paths
                    .iter()
                    .all(|s| s.parent().is_some_and(|sp| paths_equal_ignore_case(sp, p)))
        });

        if let Some(base_dir) = common_parent {
            let mut cmd = Command::new(exe_7z);
            cmd.current_dir(base_dir)
                .args(["a", "-y", "--"])
                .arg(&abs_archive);
            for src in src_paths {
                let Some(name) = src.file_name() else {
                    return Err("追加対象のファイル名が不正です".to_string());
                };
                cmd.arg(escape_7z_local_arg(&name.to_string_lossy()));
            }
            return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫への追加失敗");
        }

        let stage = TempDirGuard::new("p2f_add_stage")?;
        let target_dir = loc.temp_extract_base(stage.path());
        fs::create_dir_all(&target_dir)
            .map_err(|e| format!("ステージングフォルダ作成失敗: {e}"))?;

        let mut arg_rel_paths = Vec::with_capacity(src_paths.len());
        for src in src_paths {
            let Some(file_name) = src.file_name() else {
                return Err("追加対象のファイル名が不正です".to_string());
            };
            let dst = target_dir.join(file_name);
            if !copy_path_into_stage(src, &dst, cancel)? {
                return Ok(ArchiveOutcome::Cancelled);
            }
            let name_str = file_name.to_string_lossy();
            arg_rel_paths.push(to_os_arg(&loc.join_inner(&name_str)));
        }

        let mut cmd = Command::new(exe_7z);
        cmd.current_dir(stage.path())
            .args(["a", "-y", "--"])
            .arg(&abs_archive);
        for rel in &arg_rel_paths {
            cmd.arg(escape_7z_local_arg(rel));
        }
        return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫への追加失敗");
    }

    // tar.exe フォールバック: 一時展開後に追加分をコピーして再パック
    let stage = TempDirGuard::new("p2f_tar_add_stage")?;
    if extract_archive(&abs_archive, stage.path(), cancel, on_tick)? == ArchiveOutcome::Cancelled {
        return Ok(ArchiveOutcome::Cancelled);
    }
    let target_dir = loc.temp_extract_base(stage.path());
    fs::create_dir_all(&target_dir).map_err(|e| format!("追加先フォルダ作成失敗: {e}"))?;
    for src in src_paths {
        let Some(file_name) = src.file_name() else {
            return Err("追加対象のファイル名が不正です".to_string());
        };
        if !copy_path_into_stage(src, &target_dir.join(file_name), cancel)? {
            return Ok(ArchiveOutcome::Cancelled);
        }
    }
    repack_with_tar(
        stage.path(),
        &abs_archive,
        cancel,
        on_tick,
        "書庫への追加失敗",
    )
}

pub fn delete_from_archive(
    archive_path: &Path,
    inner_paths: &[String],
    cancel: &AtomicBool,
    on_tick: &mut dyn FnMut(u64),
) -> Result<ArchiveOutcome, String> {
    if inner_paths.is_empty() {
        return Ok(ArchiveOutcome::Completed);
    }
    for rel in inner_paths {
        if !is_safe_archive_rel_path(rel) {
            return Err(format!("不正な書庫内パスです: {rel}"));
        }
    }

    let abs_archive = abs_path(archive_path);
    if let Some(exe_7z) = find_7z_exe() {
        let os_items: Vec<String> = inner_paths.iter().map(|r| to_os_arg(r)).collect();
        let mut cmd = Command::new(exe_7z);
        cmd.args(["d", "-y", NON_INTERACTIVE_7Z_PASS_ARG]);
        push_7z_archive_item_args(&mut cmd, &abs_archive, os_items.iter().map(String::as_str));
        return run_command_with_cancel(&mut cmd, cancel, on_tick, None, "書庫内項目の削除失敗");
    }

    let stage = TempDirGuard::new("p2f_tar_del_stage")?;
    if extract_archive(&abs_archive, stage.path(), cancel, on_tick)? == ArchiveOutcome::Cancelled {
        return Ok(ArchiveOutcome::Cancelled);
    }
    for rel in inner_paths {
        let target = stage.path().join(to_os_arg(rel));
        if target.is_dir() {
            fs::remove_dir_all(&target).map_err(|e| format!("書庫内項目の削除失敗: {e}"))?;
        } else if target.exists() {
            fs::remove_file(&target).map_err(|e| format!("書庫内項目の削除失敗: {e}"))?;
        }
    }
    repack_with_tar(
        stage.path(),
        &abs_archive,
        cancel,
        on_tick,
        "書庫内項目の削除失敗",
    )
}

pub fn rename_in_archive(
    loc: &ArchiveLocation,
    old_name: &str,
    new_name: &str,
) -> Result<(), String> {
    validate_archive_entry_name(new_name)?;
    let existing = list_archive_directory(loc)?;
    if existing
        .iter()
        .any(|e| e.name != ".." && components_equal_ignore_case(&e.name, new_name))
    {
        return Err("同名のファイルまたはフォルダが書庫内に既に存在します".to_string());
    }

    let old_rel = loc.join_inner(old_name);
    let new_rel = loc.join_inner(new_name);
    let abs_archive = abs_path(&loc.archive_path);

    if let Some(exe_7z) = find_7z_exe() {
        let mut cmd = Command::new(exe_7z);
        cmd.args(["rn", "-y", NON_INTERACTIVE_7Z_PASS_ARG, "--"])
            .arg(&abs_archive)
            .arg(to_os_arg(&old_rel))
            .arg(to_os_arg(&new_rel));
        let _ = run_output_command(&mut cmd, "書庫内項目の名前変更に失敗しました")?;
        return Ok(());
    }

    let cancel = AtomicBool::new(false);
    let stage = TempDirGuard::new("p2f_tar_rn_stage")?;
    extract_archive(&abs_archive, stage.path(), &cancel, &mut |_| {})?;
    let old_p = stage.path().join(to_os_arg(&old_rel));
    let new_p = stage.path().join(to_os_arg(&new_rel));
    fs::rename(&old_p, &new_p).map_err(|e| format!("名前変更に失敗しました: {e}"))?;
    repack_with_tar(
        stage.path(),
        &abs_archive,
        &cancel,
        &mut |_| {},
        "書庫内項目の名前変更に失敗しました",
    )?;
    Ok(())
}

fn ensure_archive_child_absent(loc: &ArchiveLocation, name: &str) -> Result<(), String> {
    validate_archive_entry_name(name)?;
    let existing = list_archive_directory(loc)?;
    if existing
        .iter()
        .any(|e| e.name != ".." && components_equal_ignore_case(&e.name, name))
    {
        return Err("同名のファイルまたはフォルダが既に存在します".to_string());
    }
    Ok(())
}

pub fn create_folder_in_archive(loc: &ArchiveLocation, name: &str) -> Result<PathBuf, String> {
    ensure_archive_child_absent(loc, name)?;
    let stage = TempDirGuard::new("p2f_arc_mkdir")?;
    let folder_path = stage.path().join(name);
    fs::create_dir(&folder_path).map_err(|e| format!("フォルダ作成失敗: {e}"))?;
    let cancel = AtomicBool::new(false);
    add_entries_to_archive(loc, &[folder_path], &cancel, &mut |_| {})?;
    Ok(loc.virtual_child_path(name))
}

pub fn create_empty_file_in_archive(loc: &ArchiveLocation, name: &str) -> Result<PathBuf, String> {
    ensure_archive_child_absent(loc, name)?;
    let stage = TempDirGuard::new("p2f_arc_mkfile")?;
    let file_path = stage.path().join(name);
    let mut f = fs::File::create(&file_path).map_err(|e| format!("ファイル作成失敗: {e}"))?;
    f.flush().map_err(|e| format!("ファイル作成失敗: {e}"))?;
    drop(f);
    let cancel = AtomicBool::new(false);
    add_entries_to_archive(loc, &[file_path], &cancel, &mut |_| {})?;
    Ok(loc.virtual_child_path(name))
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
    fn test_archive_name_helpers() {
        assert!(is_archive_file_name("data.zip"));
        assert!(is_archive_file_name("BACKUP.7Z"));
        assert!(is_archive_file_name("source.tar"));
        assert!(!is_archive_file_name("archive.tar.gz"));
        assert!(!is_archive_file_name("readme.txt"));

        assert!(is_extractable_archive_name("archive.tar.gz"));
        assert!(is_extractable_archive_name("archive.TGZ"));
        assert!(is_extractable_archive_name("archive.tar.zst"));
        assert!(is_extractable_archive_name("archive.7z"));

        assert_eq!(strip_archive_extension("pkg.tar.gz"), "pkg");
        assert_eq!(strip_archive_extension("pkg.7z"), "pkg");
        assert_eq!(strip_archive_extension("pkg.tgz"), "pkg");

        assert_eq!(normalize_archive_filename("backup"), "backup.zip");
        assert_eq!(normalize_archive_filename("backup.7z"), "backup.7z");
        assert_eq!(normalize_archive_filename("backup.tar"), "backup.tar");
    }

    #[test]
    fn test_zip_slip_path_validation() {
        assert!(is_safe_archive_rel_path("hello.txt"));
        assert!(is_safe_archive_rel_path("sub/deep/日本語.txt"));
        assert!(is_safe_archive_rel_path("sub\\deep\\item.txt"));
        assert!(!is_safe_archive_rel_path("../evil.txt"));
        assert!(!is_safe_archive_rel_path("sub/../../evil.txt"));
        assert!(!is_safe_archive_rel_path("/abs/path.txt"));
        assert!(!is_safe_archive_rel_path("C:\\evil.txt"));
        assert!(!is_safe_archive_rel_path(""));

        let malicious_slt = "\
Listing archive: evil.zip
----------
Path = ../outside.txt
Folder = -
Size = 5
";
        assert!(parse_7z_slt_output(malicious_slt).is_err());

        let valid_slt = "\
Listing archive: ok.7z
----------
Path = docs
Folder = +
Size = 0
Modified = 2026-11-18 13:45:00.000
Attributes = D

Path = docs\\guide.txt
Folder = -
Size = 128
Modified = 2026-11-18 13:45:10.000
Attributes = HA
";
        let parsed = parse_7z_slt_output(valid_slt).expect("valid slt");
        assert_eq!(parsed.len(), 2);
        assert!(parsed[0].is_dir);
        assert_eq!(parsed[0].path, "docs");
        assert_eq!(parsed[0].attr_str, "D----");
        assert!(!parsed[1].is_dir);
        assert_eq!(parsed[1].path, "docs/guide.txt");
        assert_eq!(parsed[1].size, 128);
        assert!(parsed[1].is_hidden);
        assert_eq!(parsed[1].attr_str, "--H-A");
        assert_eq!(parsed[1].modified_str, "2026-11-18 13:45");
    }

    #[test]
    fn test_archive_argument_escaping_and_error_formatting() {
        assert_eq!(escape_7z_local_arg("-dash.txt"), ".\\-dash.txt");
        assert_eq!(escape_7z_local_arg("@list.txt"), ".\\@list.txt");
        assert_eq!(escape_7z_local_arg("normal.txt"), "normal.txt");

        assert_eq!(escape_tar_rel_arg("-dash.txt"), "./-dash.txt");
        assert_eq!(escape_tar_rel_arg("@list.txt"), "./@list.txt");
        assert_eq!(escape_tar_rel_arg("sub\\file.txt"), "sub/file.txt");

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
