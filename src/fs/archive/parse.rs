use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use super::super::entry::FileEntry;
use super::super::{
    SelectionStats, components_equal_ignore_case, format_size, local_ymdhms_to_unix_ms,
};
use super::command::{
    NON_INTERACTIVE_7Z_PASS_ARG, abs_path, find_7z_exe, find_tar_exe, run_output_command,
};
use super::{ArchiveLocation, is_compound_tar_name, is_safe_archive_rel_path};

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
    if s.len() < 16 || !s.is_char_boundary(16) || !s.as_bytes()[..16].is_ascii() {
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
    let Some(display_slice) = s.get(..16) else {
        return (String::new(), 0);
    };
    let display = display_slice.to_string();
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
    let second = if let Some(sec_str) = s.get(17..19)
        && bytes.get(16) == Some(&b':')
        && sec_str.is_ascii()
    {
        sec_str.parse::<u16>().unwrap_or(0)
    } else {
        0
    };
    let ms = local_ymdhms_to_unix_ms(year, month, day, hour, minute, second);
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
    let mut cur_symlink: Option<String> = None;
    let mut cur_hardlink: Option<String> = None;

    #[allow(clippy::too_many_arguments)]
    let flush_block = |entries: &mut Vec<RawArchiveEntry>,
                       cur_path: &mut Option<String>,
                       cur_folder: &mut Option<bool>,
                       cur_size: &mut u64,
                       cur_modified: &mut String,
                       cur_modified_ms: &mut u64,
                       cur_attrs: &mut String,
                       cur_mode: &mut String,
                       cur_symlink: &mut Option<String>,
                       cur_hardlink: &mut Option<String>|
     -> Result<(), String> {
        if let Some(raw_p) = cur_path.take() {
            if cur_symlink.is_some() || cur_hardlink.is_some() || cur_mode.starts_with(['l', 'L']) {
                return Err(format!(
                    "書庫内にシンボリックリンクまたはハードリンクが含まれているため処理できません: {raw_p}"
                ));
            }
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
        *cur_symlink = None;
        *cur_hardlink = None;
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
                &mut cur_symlink,
                &mut cur_hardlink,
            )?;
            continue;
        }
        let Some((key, val)) = line.split_once(" = ") else {
            if let Some(key_only) = line.strip_suffix(" =") {
                match key_only {
                    "Attributes" => cur_attrs.clear(),
                    "Mode" => cur_mode.clear(),
                    "Symbolic Link" => cur_symlink = None,
                    "Hard Link" => cur_hardlink = None,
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
            "Symbolic Link" => {
                let v = val.trim();
                cur_symlink = (!v.is_empty()).then(|| v.to_string());
            }
            "Hard Link" => {
                let v = val.trim();
                cur_hardlink = (!v.is_empty()).then(|| v.to_string());
            }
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
        &mut cur_symlink,
        &mut cur_hardlink,
    )?;

    Ok(entries)
}

fn split_tar_verbose_line(line: &str) -> Option<(&str, u64, &str)> {
    let mut tokens = [("", 0usize, 0usize); 8];
    let mut count = 0usize;
    let mut in_tok = false;
    let mut start = 0usize;

    for (idx, ch) in line.char_indices() {
        if ch.is_ascii_whitespace() {
            if in_tok {
                tokens[count] = (&line[start..idx], start, idx);
                count += 1;
                in_tok = false;
                if count == 8 {
                    let after_8 = idx + ch.len_utf8();
                    let name = line.get(after_8..)?;
                    if name.is_empty() {
                        return None;
                    }
                    let mode = tokens[0].0;
                    if mode.len() < 4
                        || !matches!(
                            mode.as_bytes()[0],
                            b'-' | b'd' | b'l' | b'L' | b'h' | b'H' | b'c' | b'b' | b'p'
                        )
                    {
                        return None;
                    }
                    let size = tokens[4].0.parse::<u64>().ok()?;
                    return Some((mode, size, name));
                }
            }
        } else if !in_tok {
            start = idx;
            in_tok = true;
        }
    }
    None
}

pub fn parse_tar_list_output(text: &str) -> Result<Vec<RawArchiveEntry>, String> {
    let mut entries = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let (is_dir, size, raw_path) = if let Some((mode, sz, name)) = split_tar_verbose_line(line)
        {
            if mode.starts_with(['l', 'L', 'h', 'H']) {
                return Err(format!(
                    "書庫内にシンボリックリンクまたはハードリンクが含まれているため処理できません: {name}"
                ));
            }
            let dir = mode.starts_with('d') || name.ends_with('/') || name.ends_with('\\');
            (dir, if dir { 0 } else { sz }, name)
        } else {
            let dir = line.ends_with('/') || line.ends_with('\\');
            (dir, 0, line)
        };
        if let Some(norm_path) = normalize_archive_rel_path(raw_path)? {
            let (_, attr_str) = format_7z_attributes(is_dir, "");
            entries.push(RawArchiveEntry {
                path: norm_path,
                is_dir,
                size,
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
    cmd.arg("-tvf").arg(&abs_archive);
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
