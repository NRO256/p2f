use std::fs;
use std::path::{Path, PathBuf};

use crate::fs::SortKey;

pub const DEFAULT_WINDOW_WIDTH: i32 = 1000;
pub const DEFAULT_WINDOW_HEIGHT: i32 = 650;
pub const MIN_WINDOW_WIDTH: i32 = 640;
pub const MIN_WINDOW_HEIGHT: i32 = 420;
pub const MAX_WINDOW_DIM: i32 = 7680;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub left_path: PathBuf,
    pub right_path: PathBuf,
    pub bookmarks: Vec<Bookmark>,
    pub show_hidden: bool,
    pub sort_key: SortKey,
    pub sort_asc: bool,
    pub window_width: i32,
    pub window_height: i32,
    pub window_maximized: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        let default_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("C:\\"));
        Self {
            left_path: default_dir.clone(),
            right_path: default_dir,
            bookmarks: Vec::new(),
            show_hidden: true,
            sort_key: SortKey::Name,
            sort_asc: true,
            window_width: DEFAULT_WINDOW_WIDTH,
            window_height: DEFAULT_WINDOW_HEIGHT,
            window_maximized: false,
        }
    }
}

fn parse_bool(val: &str, default_val: bool) -> bool {
    match val.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => true,
        "false" | "0" | "no" | "off" => false,
        _ => default_val,
    }
}

fn parse_sort_key(val: &str) -> SortKey {
    match val.trim().to_ascii_lowercase().as_str() {
        "size" => SortKey::Size,
        "modified" => SortKey::Modified,
        "extension" | "ext" => SortKey::Extension,
        _ => SortKey::Name,
    }
}

fn sort_key_to_str(key: SortKey) -> &'static str {
    match key {
        SortKey::Name => "name",
        SortKey::Size => "size",
        SortKey::Modified => "modified",
        SortKey::Extension => "extension",
    }
}

pub fn default_bookmark_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

pub fn upsert_bookmark(bookmarks: &mut Vec<Bookmark>, name: String, path: PathBuf) {
    if let Some(existing) = bookmarks
        .iter_mut()
        .find(|b| crate::fs::paths_equal_ignore_case(&b.path, &path))
    {
        existing.name = name;
        existing.path = path;
    } else {
        bookmarks.push(Bookmark { name, path });
    }
}

pub fn remove_bookmark_by_path(bookmarks: &mut Vec<Bookmark>, path: &Path) -> bool {
    let before = bookmarks.len();
    bookmarks.retain(|b| !crate::fs::paths_equal_ignore_case(&b.path, path));
    bookmarks.len() != before
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        if let Ok(mut exe_path) = std::env::current_exe() {
            exe_path.set_file_name("config.ini");
            exe_path
        } else {
            PathBuf::from("config.ini")
        }
    }

    pub fn parse_from_str(content: &str, verify_panes_exist: bool) -> Self {
        let mut config = Self::default();

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                continue;
            }
            let Some((key, val)) = trimmed.split_once('=') else {
                continue;
            };
            let k = key.trim();
            let v = val.trim();

            match k {
                "left_path" => {
                    let target_dir = PathBuf::from(v);
                    if !verify_panes_exist || crate::fs::is_navigable_path(&target_dir) {
                        config.left_path = target_dir;
                    }
                }
                "right_path" => {
                    let target_dir = PathBuf::from(v);
                    if !verify_panes_exist || crate::fs::is_navigable_path(&target_dir) {
                        config.right_path = target_dir;
                    }
                }
                "show_hidden" => {
                    config.show_hidden = parse_bool(v, config.show_hidden);
                }
                "sort_key" => {
                    config.sort_key = parse_sort_key(v);
                }
                "sort_asc" => {
                    config.sort_asc = parse_bool(v, config.sort_asc);
                }
                "window_width" => {
                    if let Ok(w) = v.parse::<i32>()
                        && (MIN_WINDOW_WIDTH..=MAX_WINDOW_DIM).contains(&w)
                    {
                        config.window_width = w;
                    }
                }
                "window_height" => {
                    if let Ok(h) = v.parse::<i32>()
                        && (MIN_WINDOW_HEIGHT..=MAX_WINDOW_DIM).contains(&h)
                    {
                        config.window_height = h;
                    }
                }
                "window_maximized" => {
                    config.window_maximized = parse_bool(v, config.window_maximized);
                }
                "bookmark" => {
                    if v.is_empty() {
                        continue;
                    }
                    let (name, path_str) = match v.split_once('|') {
                        Some((n, p)) => (n.trim(), p.trim()),
                        None => ("", v),
                    };
                    if path_str.is_empty() {
                        continue;
                    }
                    let path = PathBuf::from(path_str);
                    let final_name = if name.is_empty() {
                        default_bookmark_name(&path)
                    } else {
                        name.to_string()
                    };
                    upsert_bookmark(&mut config.bookmarks, final_name, path);
                }
                _ => {}
            }
        }

        config
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(content) = fs::read_to_string(&path) {
            Self::parse_from_str(&content, true)
        } else {
            Self::default()
        }
    }

    pub fn serialize(&self) -> String {
        use std::fmt::Write;

        let mut out = String::from("# P2F Configuration File\n");
        let _ = writeln!(out, "left_path={}", self.left_path.to_string_lossy());
        let _ = writeln!(out, "right_path={}", self.right_path.to_string_lossy());
        let _ = writeln!(out, "show_hidden={}", self.show_hidden);
        let _ = writeln!(out, "sort_key={}", sort_key_to_str(self.sort_key));
        let _ = writeln!(out, "sort_asc={}", self.sort_asc);
        let _ = writeln!(out, "window_width={}", self.window_width);
        let _ = writeln!(out, "window_height={}", self.window_height);
        let _ = writeln!(out, "window_maximized={}", self.window_maximized);
        for bm in &self.bookmarks {
            let safe_name = bm.name.replace(['|', '\r', '\n'], "_");
            let _ = writeln!(out, "bookmark={safe_name}|{}", bm.path.to_string_lossy());
        }
        out
    }

    pub fn save(&self) {
        let path = Self::config_path();
        let _ = fs::write(path, self.serialize());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_backward_compatibility() {
        let legacy = "# P2F Configuration File\nleft_path=C:\\Work\nright_path=D:\\Data\n";
        let cfg = AppConfig::parse_from_str(legacy, false);
        assert_eq!(cfg.left_path, PathBuf::from("C:\\Work"));
        assert_eq!(cfg.right_path, PathBuf::from("D:\\Data"));
        assert!(cfg.show_hidden);
        assert_eq!(cfg.sort_key, SortKey::Name);
        assert!(cfg.sort_asc);
        assert_eq!(cfg.window_width, DEFAULT_WINDOW_WIDTH);
        assert_eq!(cfg.window_height, DEFAULT_WINDOW_HEIGHT);
        assert!(!cfg.window_maximized);
        assert!(cfg.bookmarks.is_empty());
    }

    #[test]
    fn test_config_bookmarks_and_view_settings_roundtrip() {
        let mut cfg = AppConfig {
            left_path: PathBuf::from("C:\\A"),
            right_path: PathBuf::from("D:\\B"),
            bookmarks: Vec::new(),
            show_hidden: false,
            sort_key: SortKey::Modified,
            sort_asc: false,
            window_width: 1280,
            window_height: 800,
            window_maximized: true,
        };
        upsert_bookmark(
            &mut cfg.bookmarks,
            "作業".to_string(),
            PathBuf::from("C:\\Work"),
        );
        upsert_bookmark(
            &mut cfg.bookmarks,
            "Downloads".to_string(),
            PathBuf::from("C:\\Users\\nori\\Downloads"),
        );

        let serialized = cfg.serialize();
        let parsed = AppConfig::parse_from_str(&serialized, false);
        assert!(!parsed.show_hidden);
        assert_eq!(parsed.sort_key, SortKey::Modified);
        assert!(!parsed.sort_asc);
        assert_eq!(parsed.window_width, 1280);
        assert_eq!(parsed.window_height, 800);
        assert!(parsed.window_maximized);
        assert_eq!(parsed.bookmarks.len(), 2);
        assert_eq!(parsed.bookmarks[0].name, "作業");
        assert_eq!(
            parsed.bookmarks[1].path,
            PathBuf::from("C:\\Users\\nori\\Downloads")
        );

        assert!(remove_bookmark_by_path(
            &mut cfg.bookmarks,
            Path::new("c:\\work")
        ));
        assert_eq!(cfg.bookmarks.len(), 1);
    }

    #[test]
    fn test_config_window_bounds_validation() {
        let out_of_range = "\
window_width=100
window_height=99999
window_maximized=yes
";
        let cfg = AppConfig::parse_from_str(out_of_range, false);
        assert_eq!(cfg.window_width, DEFAULT_WINDOW_WIDTH);
        assert_eq!(cfg.window_height, DEFAULT_WINDOW_HEIGHT);
        assert!(cfg.window_maximized);
    }
}
