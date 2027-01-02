use super::super::super::local_ymdhms_to_unix_ms;
use super::{RawArchiveEntry, format_7z_attributes, normalize_archive_rel_path};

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

pub(super) fn decode_tar_output(bytes: &[u8]) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::is_safe_archive_rel_path;

    #[test]
    fn test_tar_parser_security_and_formats() {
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
    }
}
