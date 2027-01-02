use super::super::super::local_ymdhms_to_unix_ms;
use super::{RawArchiveEntry, format_7z_attributes, normalize_archive_rel_path};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::is_safe_archive_rel_path;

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
    fn test_7z_parser_posix_and_reparse_attrs() {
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
    }
}
