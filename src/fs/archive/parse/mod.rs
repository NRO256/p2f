mod limits;
mod seven_zip;
mod tar;

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::entry::FileEntry;
use super::super::{DirectoryLoadError, SelectionStats, components_equal_ignore_case, format_size};
use super::command::{
    NON_INTERACTIVE_7Z_PASS_ARG, abs_path, find_7z_exe, find_tar_exe,
    run_output_command_cancellable,
};
use super::{ArchiveLocation, is_compound_tar_name, is_safe_archive_rel_path};

pub(super) use limits::validate_archive_selected_extract_limits;
pub use limits::{
    MAX_ARCHIVE_EXTRACT_ENTRIES, MAX_ARCHIVE_EXTRACT_TOTAL_BYTES, validate_archive_extract_limits,
};
pub use seven_zip::parse_7z_slt_output;
pub use tar::parse_tar_list_output;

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

pub(super) fn format_7z_attributes(is_dir: bool, attrs: &str) -> (bool, String) {
    let mut s = String::with_capacity(5);
    s.push(if is_dir { 'D' } else { '-' });
    s.push(if attrs.contains('R') { 'R' } else { '-' });
    let is_hidden = attrs.contains('H');
    s.push(if is_hidden { 'H' } else { '-' });
    s.push(if attrs.contains('S') { 'S' } else { '-' });
    s.push(if attrs.contains('A') { 'A' } else { '-' });
    (is_hidden, s)
}

pub(super) fn normalize_archive_rel_path(raw: &str) -> Result<Option<String>, String> {
    if raw.is_empty() || raw.contains('\0') || raw.contains(':') {
        return Err(format!(
            "書庫内に不正なパスが含まれているため読み込めません: {raw}"
        ));
    }
    let replaced = raw.replace('\\', "/");
    if replaced.starts_with('/') {
        return Err(format!(
            "書庫内に不正なパスが含まれているため読み込めません: {raw}"
        ));
    }
    let mut s = replaced.as_str();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        return Ok(None);
    }
    if !is_safe_archive_rel_path(trimmed) {
        return Err(format!(
            "書庫内に不正なパスが含まれているため読み込めません: {raw}"
        ));
    }
    Ok(Some(trimmed.to_string()))
}

pub fn list_archive_raw_entries(archive_path: &Path) -> Result<Vec<RawArchiveEntry>, String> {
    let cancel = AtomicBool::new(false);
    list_archive_raw_entries_cancellable(archive_path, &cancel)
        .map_err(DirectoryLoadError::into_message)
}

pub fn list_archive_raw_entries_cancellable(
    archive_path: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<RawArchiveEntry>, DirectoryLoadError> {
    if cancel.load(Ordering::Acquire) {
        return Err(DirectoryLoadError::Cancelled);
    }
    let abs_archive = abs_path(archive_path);
    if !is_compound_tar_name(&abs_archive.to_string_lossy())
        && let Some(exe_7z) = find_7z_exe()
    {
        let mut cmd = Command::new(exe_7z);
        cmd.args(["l", "-slt", "-sccUTF-8", NON_INTERACTIVE_7Z_PASS_ARG, "--"])
            .arg(&abs_archive);
        let stdout =
            run_output_command_cancellable(&mut cmd, cancel, "書庫一覧の取得に失敗しました")?;
        if cancel.load(Ordering::Acquire) {
            return Err(DirectoryLoadError::Cancelled);
        }
        let text = String::from_utf8_lossy(&stdout);
        return parse_7z_slt_output(&text).map_err(DirectoryLoadError::Other);
    }

    let mut cmd = Command::new(find_tar_exe());
    cmd.arg("-tvf").arg(&abs_archive);
    let stdout = run_output_command_cancellable(&mut cmd, cancel, "書庫一覧の取得に失敗しました")?;
    if cancel.load(Ordering::Acquire) {
        return Err(DirectoryLoadError::Cancelled);
    }
    let text = tar::decode_tar_output(&stdout);
    parse_tar_list_output(&text).map_err(DirectoryLoadError::Other)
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
    let cancel = AtomicBool::new(false);
    list_archive_directory_cancellable(loc, &cancel).map_err(DirectoryLoadError::into_message)
}

pub fn list_archive_directory_cancellable(
    loc: &ArchiveLocation,
    cancel: &AtomicBool,
) -> Result<Vec<FileEntry>, DirectoryLoadError> {
    let raw_entries = list_archive_raw_entries_cancellable(&loc.archive_path, cancel)?;
    let mut entries: Vec<FileEntry> = Vec::new();
    let parent_path = loc
        .parent_path()
        .unwrap_or_else(|| loc.archive_path.clone());
    entries.push(FileEntry::new_parent_dir(parent_path));

    let mut children: Vec<FileEntry> = Vec::new();
    let mut child_indices: HashMap<String, usize> = HashMap::new();
    let mut dir_found = loc.inner_dir.is_empty();

    for raw in raw_entries {
        if cancel.load(Ordering::Acquire) {
            return Err(DirectoryLoadError::Cancelled);
        }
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
        return Err(DirectoryLoadError::Other(
            "書庫内の指定されたフォルダが見つかりません".to_string(),
        ));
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
    let cancel = AtomicBool::new(false);
    calculate_archive_selection_stats_cancellable(loc, selected_items, max_items, &cancel)
        .map(|opt| opt.unwrap_or_default())
}

pub fn calculate_archive_selection_stats_cancellable(
    loc: &ArchiveLocation,
    selected_items: &[(String, bool, u64)],
    max_items: usize,
    cancel: &AtomicBool,
) -> Result<Option<SelectionStats>, String> {
    let raw_entries = match list_archive_raw_entries_cancellable(&loc.archive_path, cancel) {
        Ok(entries) => entries,
        Err(DirectoryLoadError::Cancelled) => return Ok(None),
        Err(e) => return Err(e.into_message()),
    };
    let mut stats = SelectionStats::default();
    let mut selected_dir_prefixes: Vec<String> = Vec::new();

    for (name, is_dir, size) in selected_items {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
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
        return Ok(Some(stats));
    }

    let mut visited = 0usize;
    for raw in raw_entries {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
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

    Ok(Some(stats))
}
