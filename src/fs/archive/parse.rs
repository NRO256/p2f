use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::entry::FileEntry;
use super::super::{
    DirectoryLoadError, SelectionStats, components_equal_ignore_case, format_size,
    local_ymdhms_to_unix_ms,
};
use super::command::{
    NON_INTERACTIVE_7Z_PASS_ARG, abs_path, find_7z_exe, find_tar_exe,
    run_output_command_cancellable,
};
use super::{
    ArchiveLocation, archive_rel_is_same_or_descendant, is_compound_tar_name,
    is_safe_archive_rel_path,
};

pub const MAX_ARCHIVE_EXTRACT_ENTRIES: usize = 100_000;
pub const MAX_ARCHIVE_EXTRACT_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;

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

fn has_forbidden_7z_mode_or_attrs(mode: &str, attrs: &str) -> bool {
    if mode.starts_with(['l', 'L', 'h', 'H', 'c', 'b', 'p']) {
        return true;
    }
    for tok in attrs.split_ascii_whitespace() {
        if tok.starts_with(['l', 'L', 'c', 'b', 'p']) || tok.contains('L') {
            return true;
        }
    }
    false
}

#[derive(Default)]
struct SevenZipBlockState {
    path: Option<String>,
    folder: Option<bool>,
    size: u64,
    modified: String,
    modified_ms: u64,
    attrs: String,
    mode: String,
    symlink: Option<String>,
    hardlink: Option<String>,
}

impl SevenZipBlockState {
    fn reset(&mut self) {
        self.folder = None;
        self.size = 0;
        self.modified.clear();
        self.modified_ms = 0;
        self.attrs.clear();
        self.mode.clear();
        self.symlink = None;
        self.hardlink = None;
    }

    fn clear_empty_field(&mut self, key: &str) {
        match key {
            "Attributes" => self.attrs.clear(),
            "Mode" => self.mode.clear(),
            "Symbolic Link" => self.symlink = None,
            "Hard Link" => self.hardlink = None,
            _ => {}
        }
    }

    fn apply_field(&mut self, key: &str, val: &str) {
        match key {
            "Path" => self.path = Some(val.to_string()),
            "Folder" => self.folder = Some(val == "+"),
            "Size" => self.size = val.trim().parse::<u64>().unwrap_or(0),
            "Modified" => {
                let (disp, ms) = parse_7z_datetime(val);
                self.modified = disp;
                self.modified_ms = ms;
            }
            "Attributes" => self.attrs = val.trim().to_string(),
            "Mode" => self.mode = val.trim().to_string(),
            "Symbolic Link" => {
                let v = val.trim();
                self.symlink = (!v.is_empty()).then(|| v.to_string());
            }
            "Hard Link" => {
                let v = val.trim();
                self.hardlink = (!v.is_empty()).then(|| v.to_string());
            }
            _ => {}
        }
    }

    fn flush_into(&mut self, entries: &mut Vec<RawArchiveEntry>) -> Result<(), String> {
        if let Some(raw_p) = self.path.take() {
            if self.symlink.is_some()
                || self.hardlink.is_some()
                || has_forbidden_7z_mode_or_attrs(&self.mode, &self.attrs)
            {
                return Err(format!(
                    "書庫内にシンボリックリンク・ハードリンクまたは特殊ファイルが含まれているため処理できません: {raw_p}"
                ));
            }
            let had_trailing_slash = raw_p.ends_with('/') || raw_p.ends_with('\\');
            if let Some(norm_path) = normalize_archive_rel_path(&raw_p)? {
                let is_dir = self.folder.unwrap_or(false)
                    || had_trailing_slash
                    || self.attrs.contains('D')
                    || self.mode.starts_with('d');
                let (is_hidden, attr_str) = format_7z_attributes(is_dir, &self.attrs);
                entries.push(RawArchiveEntry {
                    path: norm_path,
                    is_dir,
                    size: if is_dir { 0 } else { self.size },
                    modified_str: std::mem::take(&mut self.modified),
                    modified_ms: self.modified_ms,
                    is_hidden,
                    attr_str,
                });
            }
        }
        self.reset();
        Ok(())
    }
}

pub fn parse_7z_slt_output(text: &str) -> Result<Vec<RawArchiveEntry>, String> {
    let mut entries = Vec::new();
    let mut in_entries = false;
    let mut block = SevenZipBlockState::default();

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if !in_entries {
            if line == "----------" {
                in_entries = true;
            }
            continue;
        }
        if line.is_empty() {
            block.flush_into(&mut entries)?;
            continue;
        }
        if let Some((key, val)) = line.split_once(" = ") {
            block.apply_field(key, val);
        } else if let Some(key_only) = line.strip_suffix(" =") {
            block.clear_empty_field(key_only);
        }
    }

    block.flush_into(&mut entries)?;
    Ok(entries)
}

fn is_tar_mode_token(tok: &str) -> bool {
    let bytes = tok.as_bytes();
    if bytes.len() < 4 {
        return false;
    }
    bytes[1..4]
        .iter()
        .all(|b| matches!(b, b'r' | b'w' | b'x' | b'-' | b's' | b'S' | b't' | b'T'))
}

fn is_tar_month_token(tok: &str) -> bool {
    if tok.is_empty() || tok.len() > 16 || tok.contains(['/', '\\', ':']) {
        return false;
    }
    if let Ok(m) = tok.parse::<u8>() {
        return (1..=12).contains(&m);
    }
    if let Some(prefix) = tok.strip_suffix('月')
        && let Ok(m) = prefix.parse::<u8>()
    {
        return (1..=12).contains(&m);
    }
    let trimmed = tok.trim_end_matches('.');
    !trimmed.is_empty() && trimmed.chars().all(char::is_alphabetic)
}

fn is_tar_day_token(tok: &str) -> bool {
    let s = tok.strip_suffix('日').unwrap_or(tok);
    s.parse::<u8>().is_ok_and(|d| (1..=31).contains(&d))
}

fn is_hhmm_token(tok: &str) -> bool {
    let bytes = tok.as_bytes();
    let valid_len = bytes.len() == 5 || (bytes.len() == 8 && bytes[5] == b':');
    if !valid_len || bytes[2] != b':' {
        return false;
    }
    let Ok(hh) = tok[0..2].parse::<u8>() else {
        return false;
    };
    let Ok(mm) = tok[3..5].parse::<u8>() else {
        return false;
    };
    if bytes.len() == 8 && tok[6..8].parse::<u8>().is_err_and(|_| true) {
        return false;
    }
    hh <= 23 && mm <= 59
}

fn is_tar_time_or_year_token(tok: &str) -> bool {
    if is_hhmm_token(tok) {
        return true;
    }
    tok.len() == 4
        && tok.as_bytes().iter().all(u8::is_ascii_digit)
        && tok.parse::<u16>().is_ok_and(|y| (1900..=2999).contains(&y))
}

fn is_iso_date_token(tok: &str) -> bool {
    let bytes = tok.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && tok[0..4].parse::<u16>().is_ok()
        && tok[5..7].parse::<u8>().is_ok_and(|m| (1..=12).contains(&m))
        && tok[8..10]
            .parse::<u8>()
            .is_ok_and(|d| (1..=31).contains(&d))
}

fn collect_line_tokens(line: &str, max_tokens: usize) -> Vec<(&str, usize, usize)> {
    let mut tokens = Vec::with_capacity(max_tokens.min(16));
    let mut in_tok = false;
    let mut start = 0usize;
    for (idx, ch) in line.char_indices() {
        if ch.is_ascii_whitespace() {
            if in_tok {
                tokens.push((&line[start..idx], start, idx));
                in_tok = false;
                if tokens.len() >= max_tokens {
                    return tokens;
                }
            }
        } else if !in_tok {
            start = idx;
            in_tok = true;
        }
    }
    if in_tok && tokens.len() < max_tokens {
        tokens.push((&line[start..], start, line.len()));
    }
    tokens
}

fn parse_tar_month_num(tok: &str) -> Option<u16> {
    if let Ok(m) = tok.parse::<u16>()
        && (1..=12).contains(&m)
    {
        return Some(m);
    }
    if let Some(prefix) = tok.strip_suffix('月')
        && let Ok(m) = prefix.parse::<u16>()
        && (1..=12).contains(&m)
    {
        return Some(m);
    }
    let lower = tok.trim_end_matches('.').to_ascii_lowercase();
    match lower.as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn current_local_year_month_day() -> (u16, u16, u16) {
    #[repr(C)]
    #[derive(Default)]
    struct LocalSystemTime {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(lpSystemTime: *mut LocalSystemTime);
    }
    let mut st = LocalSystemTime::default();
    unsafe {
        GetLocalTime(&raw mut st);
    }
    (
        st.w_year.max(1970),
        st.w_month.clamp(1, 12),
        st.w_day.clamp(1, 31),
    )
}

fn parse_tar_bsdtar_datetime(
    month_tok: &str,
    day_tok: &str,
    time_or_year_tok: &str,
) -> (String, u64) {
    let Some(month) = parse_tar_month_num(month_tok) else {
        return (String::new(), 0);
    };
    let Some(day) = day_tok
        .strip_suffix('日')
        .unwrap_or(day_tok)
        .parse::<u16>()
        .ok()
    else {
        return (String::new(), 0);
    };
    if time_or_year_tok.len() == 4
        && let Ok(year) = time_or_year_tok.parse::<u16>()
    {
        let ms = local_ymdhms_to_unix_ms(year, month, day, 0, 0, 0);
        return (format!("{year:04}-{month:02}-{day:02} 00:00"), ms);
    }
    if is_hhmm_token(time_or_year_tok)
        && let (Ok(hh), Ok(mm)) = (
            time_or_year_tok[0..2].parse::<u16>(),
            time_or_year_tok[3..5].parse::<u16>(),
        )
    {
        let (now_y, now_m, now_d) = current_local_year_month_day();
        let year = if (month, day) > (now_m, now_d) {
            now_y.saturating_sub(1)
        } else {
            now_y
        };
        let ms = local_ymdhms_to_unix_ms(year, month, day, hh, mm, 0);
        return (format!("{year:04}-{month:02}-{day:02} {hh:02}:{mm:02}"), ms);
    }
    (String::new(), 0)
}

fn parse_tar_iso_datetime(date_tok: &str, hhmm_tok: &str) -> (String, u64) {
    let (Ok(year), Ok(month), Ok(day), Ok(hh), Ok(mm)) = (
        date_tok[0..4].parse::<u16>(),
        date_tok[5..7].parse::<u16>(),
        date_tok[8..10].parse::<u16>(),
        hhmm_tok[0..2].parse::<u16>(),
        hhmm_tok[3..5].parse::<u16>(),
    ) else {
        return (String::new(), 0);
    };
    let ms = local_ymdhms_to_unix_ms(year, month, day, hh, mm, 0);
    (format!("{year:04}-{month:02}-{day:02} {hh:02}:{mm:02}"), ms)
}

fn decode_tar_output(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    const CP_ACP: u32 = 0;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MultiByteToWideChar(
            CodePage: u32,
            dwFlags: u32,
            lpMultiByteStr: *const u8,
            cbMultiByte: i32,
            lpWideCharStr: *mut u16,
            cchWideChar: i32,
        ) -> i32;
    }
    if bytes.len() <= i32::MAX as usize {
        let needed = unsafe {
            MultiByteToWideChar(
                CP_ACP,
                0,
                bytes.as_ptr(),
                bytes.len() as i32,
                std::ptr::null_mut(),
                0,
            )
        };
        if needed > 0 {
            let mut wide = vec![0u16; needed as usize];
            let written = unsafe {
                MultiByteToWideChar(
                    CP_ACP,
                    0,
                    bytes.as_ptr(),
                    bytes.len() as i32,
                    wide.as_mut_ptr(),
                    needed,
                )
            };
            if written > 0 {
                return String::from_utf16_lossy(&wide[..written as usize]);
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn split_tar_verbose_line(line: &str) -> Result<(&str, u64, String, u64, &str), String> {
    let tokens = collect_line_tokens(line, 32);
    let Some(&(mode, _, _)) = tokens.first() else {
        return Err(format!(
            "書庫一覧の形式を解釈できないため安全のため中止しました: {line}"
        ));
    };
    if !is_tar_mode_token(mode) {
        return Err(format!(
            "書庫一覧の形式を解釈できないため安全のため中止しました: {line}"
        ));
    }

    match mode.as_bytes()[0] {
        b'l' | b'L' | b'h' | b'H' => {
            return Err(format!(
                "書庫内にシンボリックリンクまたはハードリンクが含まれているため処理できません: {line}"
            ));
        }
        b'c' | b'b' | b'p' => {
            return Err(format!(
                "書庫内にデバイスノードまたは特殊ファイルが含まれているため処理できません: {line}"
            ));
        }
        b'-' | b'd' => {}
        _ => {
            return Err(format!(
                "書庫内に非対応の特殊エントリが含まれているため処理できません: {line}"
            ));
        }
    }

    // bsdtar -tvf 形式: <mode> <nlink> <owner...> <group...> <size> <month> <day> <HH:MM|YYYY> <name>
    for i in 4..tokens.len().saturating_sub(3) {
        let Ok(size) = tokens[i].0.parse::<u64>() else {
            continue;
        };
        if !is_tar_month_token(tokens[i + 1].0)
            || !is_tar_day_token(tokens[i + 2].0)
            || !is_tar_time_or_year_token(tokens[i + 3].0)
        {
            continue;
        }
        let after = tokens[i + 3].2;
        if line.as_bytes().get(after) == Some(&b' ')
            && let Some(name) = line.get(after + 1..)
            && !name.is_empty()
        {
            let (modified_str, modified_ms) =
                parse_tar_bsdtar_datetime(tokens[i + 1].0, tokens[i + 2].0, tokens[i + 3].0);
            return Ok((mode, size, modified_str, modified_ms, name));
        }
    }

    // GNU tar -tvf 形式: <mode> <owner/group...> <size> <YYYY-MM-DD> <HH:MM> <name>
    for i in 2..tokens.len().saturating_sub(2) {
        let Ok(size) = tokens[i].0.parse::<u64>() else {
            continue;
        };
        if !is_iso_date_token(tokens[i + 1].0) || !is_hhmm_token(tokens[i + 2].0) {
            continue;
        }
        let after = tokens[i + 2].2;
        if line.as_bytes().get(after) == Some(&b' ')
            && let Some(name) = line.get(after + 1..)
            && !name.is_empty()
        {
            let (modified_str, modified_ms) =
                parse_tar_iso_datetime(tokens[i + 1].0, tokens[i + 2].0);
            return Ok((mode, size, modified_str, modified_ms, name));
        }
    }

    Err(format!(
        "書庫一覧の形式を解釈できないため安全のため中止しました: {line}"
    ))
}

pub fn parse_tar_list_output(text: &str) -> Result<Vec<RawArchiveEntry>, String> {
    let mut entries = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let (mode, sz, modified_str, modified_ms, raw_path) = split_tar_verbose_line(line)?;
        let is_dir = mode.starts_with('d') || raw_path.ends_with('/') || raw_path.ends_with('\\');
        let size = if is_dir { 0 } else { sz };
        if let Some(norm_path) = normalize_archive_rel_path(raw_path)? {
            let (_, attr_str) = format_7z_attributes(is_dir, "");
            entries.push(RawArchiveEntry {
                path: norm_path,
                is_dir,
                size,
                modified_str,
                modified_ms,
                is_hidden: false,
                attr_str,
            });
        }
    }
    Ok(entries)
}

pub fn validate_archive_extract_limits(entries: &[RawArchiveEntry]) -> Result<(), String> {
    validate_archive_extract_limits_with(
        entries,
        MAX_ARCHIVE_EXTRACT_ENTRIES,
        MAX_ARCHIVE_EXTRACT_TOTAL_BYTES,
    )
}

pub(crate) fn validate_archive_extract_limits_with(
    entries: &[RawArchiveEntry],
    max_entries: usize,
    max_total_bytes: u64,
) -> Result<(), String> {
    if entries.len() > max_entries {
        return Err(format!(
            "書庫内の項目数が上限（{max_entries} 件）を超えているため安全のため展開を中止しました"
        ));
    }
    let mut total_bytes = 0u64;
    for entry in entries {
        if !entry.is_dir {
            total_bytes = total_bytes.checked_add(entry.size).ok_or_else(|| {
                "書庫の展開後合計サイズが上限を超えているため安全のため展開を中止しました"
                    .to_string()
            })?;
            if total_bytes > max_total_bytes {
                return Err(format!(
                    "書庫の展開後合計サイズが上限（{}）を超えているため安全のため展開を中止しました",
                    format_size(max_total_bytes)
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_archive_selected_extract_limits(
    entries: &[RawArchiveEntry],
    inner_paths: &[String],
) -> Result<(), String> {
    if entries.len() > MAX_ARCHIVE_EXTRACT_ENTRIES {
        return Err(format!(
            "書庫内の項目数が上限（{MAX_ARCHIVE_EXTRACT_ENTRIES} 件）を超えているため安全のため展開を中止しました"
        ));
    }
    let mut selected_bytes = 0u64;
    for entry in entries {
        if entry.is_dir {
            continue;
        }
        let matched = inner_paths
            .iter()
            .any(|sel| archive_rel_is_same_or_descendant(sel, &entry.path));
        if matched {
            selected_bytes = selected_bytes.checked_add(entry.size).ok_or_else(|| {
                "書庫の展開後合計サイズが上限を超えているため安全のため展開を中止しました"
                    .to_string()
            })?;
            if selected_bytes > MAX_ARCHIVE_EXTRACT_TOTAL_BYTES {
                return Err(format!(
                    "書庫の展開後合計サイズが上限（{}）を超えているため安全のため展開を中止しました",
                    format_size(MAX_ARCHIVE_EXTRACT_TOTAL_BYTES)
                ));
            }
        }
    }
    Ok(())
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
    let text = decode_tar_output(&stdout);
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

    #[test]
    fn test_parse_7z_slt_rejects_links_and_clears_empty_fields() {
        let symlink_slt = "\
Listing archive: link.7z
----------
Path = link.txt
Folder = -
Symbolic Link = target.txt
";
        assert!(parse_7z_slt_output(symlink_slt).is_err());

        let cleared_slt = "\
Listing archive: ok.7z
----------
Path = plain.txt
Folder = -
Size = 10
Attributes = H
Attributes =
Symbolic Link =
";
        let parsed = parse_7z_slt_output(cleared_slt).expect("cleared fields should succeed");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].path, "plain.txt");
        assert!(!parsed[0].is_hidden);
        assert_eq!(parsed[0].attr_str, "-----");
    }

    #[test]
    fn test_phase2_archive_parser_security_and_limits() {
        // 7-Zip Attributes の POSIX シンボリックリンク・Windows リパースポイント拒否
        let posix_sym = "\
Listing archive: zip_sym.zip
----------
Path = evil_sym
Folder = -
Size = 12
Attributes = A_ lrwxrwxrwx
";
        assert!(parse_7z_slt_output(posix_sym).is_err());

        let win_reparse = "\
Listing archive: win_rep.7z
----------
Path = evil_dir
Folder = +
Size = 0
Attributes = DL
";
        assert!(parse_7z_slt_output(win_reparse).is_err());

        // 通常の Unix Attributes 付き ZIP は通る
        let posix_ok = "\
Listing archive: zip_ok.zip
----------
Path = docs/readme.txt
Folder = -
Size = 42
Attributes = A_ -rw-r--r--
";
        let ok = parse_7z_slt_output(posix_ok).expect("normal unix zip should pass");
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].path, "docs/readme.txt");

        // tar -tvf: 空白入り所有者名＋年表記のリンク／デバイス／不明行を確実に拒否
        let tar_spaced_sym = "lrwxrwxrwx  0 NT AUTHORITY\\SYSTEM Users           0 Jan  2  2024 evil -> /etc/passwd\n";
        assert!(parse_tar_list_output(tar_spaced_sym).is_err());

        let tar_spaced_hard = "hrw-rw-rw-  0 NT AUTHORITY\\SYSTEM Users           0 Jan  2  2024 hlink link to target.txt\n";
        assert!(parse_tar_list_output(tar_spaced_hard).is_err());

        let tar_char_dev = "crw-rw-rw-  0 root   root       1,  3 Jan  2  2024 devnull\n";
        assert!(parse_tar_list_output(tar_char_dev).is_err());

        let tar_block_dev = "brw-rw----  0 root   disk       8,  0 Jan  2  2024 sda\n";
        assert!(parse_tar_list_output(tar_block_dev).is_err());

        let tar_fifo = "prw-r--r--  0 root   root           0 Jan  2  2024 mypipe\n";
        assert!(parse_tar_list_output(tar_fifo).is_err());

        let tar_malformed = "not a valid tar verbose listing line\n";
        assert!(parse_tar_list_output(tar_malformed).is_err());

        // 空白入り所有者名・年表記・日本語月の通常ファイルは正しく解釈できる
        let tar_spaced_ok = "\
-rw-r--r--  0 NT AUTHORITY\\SYSTEM Users        1234 Jan  2  2024 report 2024.txt
drwxr-xr-x  0 NT AUTHORITY\\SYSTEM Users           0 12月 20 09:30 sub dir/
";
        let parsed_tar = parse_tar_list_output(tar_spaced_ok).expect("spaced owner tar ok");
        assert_eq!(parsed_tar.len(), 2);
        assert_eq!(parsed_tar[0].path, "report 2024.txt");
        assert_eq!(parsed_tar[0].size, 1234);
        assert_eq!(parsed_tar[0].modified_str, "2024-01-02 00:00");
        assert!(parsed_tar[0].modified_ms > 0);
        assert!(!parsed_tar[0].is_dir);
        assert_eq!(parsed_tar[1].path, "sub dir");
        assert!(parsed_tar[1].is_dir);
        assert!(parsed_tar[1].modified_str.ends_with("-12-20 09:30"));

        // GNU tar ISO 日時形式
        let gnu_tar = "-rw-r--r-- root/root 42 2025-03-15 14:22 readme.md\n";
        let parsed_gnu = parse_tar_list_output(gnu_tar).expect("gnu tar ok");
        assert_eq!(parsed_gnu.len(), 1);
        assert_eq!(parsed_gnu[0].modified_str, "2025-03-15 14:22");
        assert!(parsed_gnu[0].modified_ms > 0);

        // is_safe_archive_rel_path: 予約名・末尾ドット/空白・制御文字拒否
        assert!(!is_safe_archive_rel_path("CON"));
        assert!(!is_safe_archive_rel_path("sub/NUL.txt"));
        assert!(!is_safe_archive_rel_path("sub/COM1 .log"));
        assert!(!is_safe_archive_rel_path("sub/trailing."));
        assert!(!is_safe_archive_rel_path("sub/trailing "));
        assert!(!is_safe_archive_rel_path("sub/bad\x07name.txt"));
        assert!(is_safe_archive_rel_path("./-dash.txt"));
        assert!(is_safe_archive_rel_path("sub/@at.txt"));

        // Zip Bomb 上限検証
        let big = vec![RawArchiveEntry {
            path: "bomb.bin".to_string(),
            is_dir: false,
            size: 1000,
            modified_str: String::new(),
            modified_ms: 0,
            is_hidden: false,
            attr_str: String::new(),
        }];
        assert!(validate_archive_extract_limits_with(&big, 10, 999).is_err());
        assert!(validate_archive_extract_limits_with(&big, 10, 1000).is_ok());
        assert!(validate_archive_extract_limits_with(&big, 0, 10_000).is_err());
    }
}
