mod command;
mod ops;
mod parse;
mod temp;

use std::path::{Component, Path, PathBuf};

use super::{components_equal_ignore_case, is_same_or_descendant, paths_equal_ignore_case};

pub use ops::{
    add_entries_to_archive, compress_to_archive, create_empty_file_in_archive,
    create_empty_file_in_archive_cancellable, create_folder_in_archive,
    create_folder_in_archive_cancellable, delete_from_archive, extract_archive,
    extract_archive_items_to_temp, rename_in_archive, rename_in_archive_cancellable,
    replace_file_safely,
};
pub use parse::{
    MAX_ARCHIVE_EXTRACT_ENTRIES, MAX_ARCHIVE_EXTRACT_TOTAL_BYTES, RawArchiveEntry,
    calculate_archive_selection_stats, calculate_archive_selection_stats_cancellable,
    format_archive_entry_brief, list_archive_directory, list_archive_directory_cancellable,
    list_archive_raw_entries, list_archive_raw_entries_cancellable, parse_7z_slt_output,
    parse_tar_list_output, validate_archive_extract_limits,
};
pub use temp::{
    TempDirGuard, archive_preview_root, archive_preview_root_in, cleanup_p2f_temp_dirs_in,
    cleanup_stale_p2f_temp_dirs, cleanup_stale_p2f_temp_dirs_in,
};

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
    let mut s = norm.as_str();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return false;
        }
        if part.ends_with('.') || part.ends_with(char::is_whitespace) {
            return false;
        }
        if part.chars().any(|c| {
            c.is_control() || super::ops::is_bidi_control(c) || matches!(c, '<' | '>' | '"' | '|')
        }) {
            return false;
        }
        if super::ops::is_windows_reserved_name(part) {
            return false;
        }
    }
    true
}

pub fn validate_archive_entry_name(name: &str) -> Result<&str, String> {
    super::validate_entry_name_common(name)
}

pub fn is_under_archive_preview_root(path: &Path) -> bool {
    is_same_or_descendant(&archive_preview_root(), path)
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
    fn test_is_safe_archive_rel_path_rejects_forbidden_and_bidi_chars() {
        assert!(is_safe_archive_rel_path("docs/readme.txt"));
        assert!(!is_safe_archive_rel_path("docs/bad<name>.txt"));
        assert!(!is_safe_archive_rel_path("docs/bad\"quote.txt"));
        assert!(!is_safe_archive_rel_path("docs/bad|pipe.txt"));
        assert!(!is_safe_archive_rel_path("docs/spoof\u{202E}fdp.exe"));
        assert!(!is_safe_archive_rel_path("docs/mark\u{200F}.txt"));
        assert!(!is_safe_archive_rel_path("docs/iso\u{2069}.txt"));
    }
}
