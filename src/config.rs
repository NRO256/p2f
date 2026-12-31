use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::fs::SortKey;

pub const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
pub const DEFAULT_WINDOW_WIDTH: i32 = 1000;
pub const DEFAULT_WINDOW_HEIGHT: i32 = 650;
pub const MIN_WINDOW_WIDTH: i32 = 640;
pub const MIN_WINDOW_HEIGHT: i32 = 420;
pub const MAX_WINDOW_DIM: i32 = 7680;
pub const MIN_WINDOW_COORD: i32 = -32768;
pub const MAX_WINDOW_COORD: i32 = 32768;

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
    pub left_sort_key: SortKey,
    pub left_sort_asc: bool,
    pub right_sort_key: SortKey,
    pub right_sort_asc: bool,
    pub confirm_transfer: bool,
    pub completion_sound: bool,
    pub window_x: Option<i32>,
    pub window_y: Option<i32>,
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
            left_sort_key: SortKey::Name,
            left_sort_asc: true,
            right_sort_key: SortKey::Name,
            right_sort_asc: true,
            confirm_transfer: true,
            completion_sound: false,
            window_x: None,
            window_y: None,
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
    crate::fs::logical_entry_name(path).unwrap_or_else(|| path.to_string_lossy().into_owned())
}

pub const MAX_BOOKMARKS: usize = 30;

pub fn upsert_bookmark(
    bookmarks: &mut Vec<Bookmark>,
    name: String,
    path: PathBuf,
) -> Result<bool, String> {
    if let Some(existing) = bookmarks
        .iter_mut()
        .find(|b| crate::fs::paths_equal_ignore_case(&b.path, &path))
    {
        existing.name = name;
        existing.path = path;
        Ok(false)
    } else if bookmarks.len() >= MAX_BOOKMARKS {
        Err(format!(
            "ブックマークは最大 {MAX_BOOKMARKS} 件まで登録できます。"
        ))
    } else {
        bookmarks.push(Bookmark { name, path });
        Ok(true)
    }
}

pub fn remove_bookmark_by_path(bookmarks: &mut Vec<Bookmark>, path: &Path) -> bool {
    let before = bookmarks.len();
    bookmarks.retain(|b| !crate::fs::paths_equal_ignore_case(&b.path, path));
    bookmarks.len() != before
}

#[derive(Default)]
struct PendingSortSettings {
    legacy_sort_key: Option<SortKey>,
    legacy_sort_asc: Option<bool>,
    left_sort_key: Option<SortKey>,
    left_sort_asc: Option<bool>,
    right_sort_key: Option<SortKey>,
    right_sort_asc: Option<bool>,
}

impl PendingSortSettings {
    fn try_apply(&mut self, key: &str, val: &str) -> bool {
        match key {
            "sort_key" => self.legacy_sort_key = Some(parse_sort_key(val)),
            "sort_asc" => self.legacy_sort_asc = Some(parse_bool(val, true)),
            "left_sort_key" => self.left_sort_key = Some(parse_sort_key(val)),
            "left_sort_asc" => self.left_sort_asc = Some(parse_bool(val, true)),
            "right_sort_key" => self.right_sort_key = Some(parse_sort_key(val)),
            "right_sort_asc" => self.right_sort_asc = Some(parse_bool(val, true)),
            _ => return false,
        }
        true
    }

    fn apply_to(self, config: &mut AppConfig) {
        if let Some(k) = self.left_sort_key.or(self.legacy_sort_key) {
            config.left_sort_key = k;
        }
        if let Some(a) = self.left_sort_asc.or(self.legacy_sort_asc) {
            config.left_sort_asc = a;
        }
        if let Some(k) = self.right_sort_key.or(self.legacy_sort_key) {
            config.right_sort_key = k;
        }
        if let Some(a) = self.right_sort_asc.or(self.legacy_sort_asc) {
            config.right_sort_asc = a;
        }
    }
}

fn parse_window_dim(val: &str, min_val: i32) -> Option<i32> {
    val.parse::<i32>()
        .ok()
        .filter(|&dim| (min_val..=MAX_WINDOW_DIM).contains(&dim))
}

fn parse_window_coord(val: &str) -> Option<i32> {
    val.parse::<i32>()
        .ok()
        .filter(|&coord| (MIN_WINDOW_COORD..=MAX_WINDOW_COORD).contains(&coord))
}

/// 起動引数 1 件をペイン初期パスとして安全に解決する。
/// フォルダ・対応書庫・仮想ネットワーク/UNC パスはそのまま採用し、
/// 実在する通常ファイルはその親フォルダへ解決する。無効な場合は `None` を返す。
pub fn resolve_cli_pane_path(raw: &OsStr) -> Option<PathBuf> {
    let text = raw.to_string_lossy();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    let normalized = crate::fs::normalize_user_path(trimmed);
    if normalized.as_os_str().is_empty() {
        return None;
    }
    if crate::fs::is_virtual_network_path(&normalized) {
        return Some(normalized);
    }
    if crate::fs::is_unc_share_path(&normalized) {
        // UNC パスは起動前の同期アクセスによるフリーズを避けるため、正規化のみ行い
        // ウィンドウ表示後の非同期ロード時に種別判定（ファイル親解決含む）と認証を行う
        return Some(normalized);
    }

    let candidate = if normalized.is_absolute() {
        normalized
    } else {
        let joined = std::env::current_dir().ok()?.join(normalized);
        crate::fs::normalize_user_path(&joined.to_string_lossy())
    };

    if crate::fs::is_navigable_path(&candidate) {
        return Some(candidate);
    }

    if candidate.is_file() {
        let parent = candidate.parent()?;
        if parent.is_dir() {
            return Some(parent.to_path_buf());
        }
    }

    None
}

fn apply_pane_path(target: &mut PathBuf, val: &str, verify_panes_exist: bool) {
    let target_dir = PathBuf::from(val);
    if verify_panes_exist {
        // 起動時遅延防止のため、仮想ネットワークおよび実UNC共有は復元せず既定フォルダへフォールバックする
        if crate::fs::is_network_path(&target_dir) {
            return;
        }
        if !crate::fs::is_navigable_path(&target_dir) {
            return;
        }
    }
    *target = target_dir;
}

fn apply_bookmark_entry(bookmarks: &mut Vec<Bookmark>, val: &str) {
    if val.is_empty() {
        return;
    }
    let (name, path_str) = match val.split_once('|') {
        Some((n, p)) => (n.trim(), p.trim()),
        None => ("", val),
    };
    if path_str.is_empty() {
        return;
    }
    let path = PathBuf::from(path_str);
    let final_name = if name.is_empty() {
        default_bookmark_name(&path)
    } else {
        name.to_string()
    };
    let _ = upsert_bookmark(bookmarks, final_name, path);
}

fn apply_config_entry(
    config: &mut AppConfig,
    sort: &mut PendingSortSettings,
    key: &str,
    val: &str,
    verify_panes_exist: bool,
) {
    if sort.try_apply(key, val) {
        return;
    }
    match key {
        "left_path" => apply_pane_path(&mut config.left_path, val, verify_panes_exist),
        "right_path" => apply_pane_path(&mut config.right_path, val, verify_panes_exist),
        "show_hidden" => config.show_hidden = parse_bool(val, config.show_hidden),
        "confirm_transfer" => config.confirm_transfer = parse_bool(val, config.confirm_transfer),
        "completion_sound" => config.completion_sound = parse_bool(val, config.completion_sound),
        "window_x" => {
            if let Some(x) = parse_window_coord(val) {
                config.window_x = Some(x);
            }
        }
        "window_y" => {
            if let Some(y) = parse_window_coord(val) {
                config.window_y = Some(y);
            }
        }
        "window_width" => {
            if let Some(w) = parse_window_dim(val, MIN_WINDOW_WIDTH) {
                config.window_width = w;
            }
        }
        "window_height" => {
            if let Some(h) = parse_window_dim(val, MIN_WINDOW_HEIGHT) {
                config.window_height = h;
            }
        }
        "window_maximized" => config.window_maximized = parse_bool(val, config.window_maximized),
        "bookmark" => apply_bookmark_entry(&mut config.bookmarks, val),
        _ => {}
    }
}

fn sanitize_ini_path(path: &Path) -> String {
    path.to_string_lossy().replace(['\r', '\n', '\0'], "")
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
        let content = content.strip_prefix('\u{feff}').unwrap_or(content);
        let mut config = Self::default();
        let mut sort = PendingSortSettings::default();

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                continue;
            }
            let Some((key, val)) = trimmed.split_once('=') else {
                continue;
            };
            apply_config_entry(
                &mut config,
                &mut sort,
                key.trim(),
                val.trim(),
                verify_panes_exist,
            );
        }

        sort.apply_to(&mut config);
        config
    }

    fn load_from_path_with_verify(path: &Path, verify_panes_exist: bool) -> Self {
        let Ok(file) = fs::File::open(path) else {
            return Self::default();
        };
        let mut buf = Vec::new();
        if file
            .take(MAX_CONFIG_BYTES + 1)
            .read_to_end(&mut buf)
            .is_err()
        {
            return Self::default();
        }
        if buf.len() as u64 > MAX_CONFIG_BYTES {
            return Self::default();
        }
        let Ok(content) = String::from_utf8(buf) else {
            return Self::default();
        };
        Self::parse_from_str(&content, verify_panes_exist)
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        Self::load_from_path_with_verify(&path, true)
    }

    pub fn apply_cli_paths(&mut self, args: &[OsString]) {
        let mut iter = args
            .iter()
            .filter(|a| !a.to_string_lossy().trim().is_empty());
        if let Some(first) = iter.next()
            && let Some(path) = resolve_cli_pane_path(first)
        {
            self.left_path = path;
        }
        if let Some(second) = iter.next()
            && let Some(path) = resolve_cli_pane_path(second)
        {
            self.right_path = path;
        }
    }

    pub fn serialize(&self) -> String {
        use std::fmt::Write;

        let mut out = String::from("# P2F Configuration File\n");
        let _ = writeln!(out, "left_path={}", sanitize_ini_path(&self.left_path));
        let _ = writeln!(out, "right_path={}", sanitize_ini_path(&self.right_path));
        let _ = writeln!(out, "show_hidden={}", self.show_hidden);
        let _ = writeln!(out, "left_sort_key={}", sort_key_to_str(self.left_sort_key));
        let _ = writeln!(out, "left_sort_asc={}", self.left_sort_asc);
        let _ = writeln!(
            out,
            "right_sort_key={}",
            sort_key_to_str(self.right_sort_key)
        );
        let _ = writeln!(out, "right_sort_asc={}", self.right_sort_asc);
        let _ = writeln!(out, "confirm_transfer={}", self.confirm_transfer);
        let _ = writeln!(out, "completion_sound={}", self.completion_sound);
        if let Some(x) = self.window_x {
            let _ = writeln!(out, "window_x={x}");
        }
        if let Some(y) = self.window_y {
            let _ = writeln!(out, "window_y={y}");
        }
        let _ = writeln!(out, "window_width={}", self.window_width);
        let _ = writeln!(out, "window_height={}", self.window_height);
        let _ = writeln!(out, "window_maximized={}", self.window_maximized);
        for bm in &self.bookmarks {
            let safe_name = bm.name.replace(['|', '\r', '\n', '\0'], "_");
            let safe_path = sanitize_ini_path(&bm.path);
            let _ = writeln!(out, "bookmark={safe_name}|{safe_path}");
        }
        out
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "config.ini".to_string());
        let pid = std::process::id();

        let mut created: Option<(PathBuf, fs::File)> = None;
        for _ in 0..64 {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!("{file_name}.{pid}.{seq}.tmp"));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    created = Some((candidate, file));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("設定一時ファイルの作成に失敗しました: {e}")),
            }
        }
        let Some((tmp_path, mut file)) = created else {
            return Err("設定一時ファイルの作成に失敗しました（名前衝突上限超過）".to_string());
        };

        let write_result = (|| -> std::io::Result<()> {
            file.write_all(self.serialize().as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        drop(file);

        if let Err(e) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("設定一時ファイルの書込に失敗しました: {e}"));
        }

        if let Err(err) = crate::fs::move_file_replace_existing(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("設定ファイルの置換に失敗しました: {err}"));
        }
        Ok(())
    }

    pub fn save(&self) {
        let path = Self::config_path();
        let _ = self.save_to_path(&path);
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
        assert_eq!(cfg.left_sort_key, SortKey::Name);
        assert!(cfg.left_sort_asc);
        assert_eq!(cfg.right_sort_key, SortKey::Name);
        assert!(cfg.right_sort_asc);
        assert!(cfg.confirm_transfer);
        assert!(!cfg.completion_sound);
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
            left_sort_key: SortKey::Modified,
            left_sort_asc: false,
            right_sort_key: SortKey::Size,
            right_sort_asc: true,
            confirm_transfer: false,
            completion_sound: true,
            window_x: Some(120),
            window_y: Some(-40),
            window_width: 1280,
            window_height: 800,
            window_maximized: true,
        };
        let _ = upsert_bookmark(
            &mut cfg.bookmarks,
            "作業".to_string(),
            PathBuf::from("C:\\Work"),
        );
        let _ = upsert_bookmark(
            &mut cfg.bookmarks,
            "Downloads".to_string(),
            PathBuf::from("C:\\Users\\nori\\Downloads"),
        );

        let serialized = cfg.serialize();
        let parsed = AppConfig::parse_from_str(&serialized, false);
        assert!(!parsed.show_hidden);
        assert_eq!(parsed.left_sort_key, SortKey::Modified);
        assert!(!parsed.left_sort_asc);
        assert_eq!(parsed.right_sort_key, SortKey::Size);
        assert!(parsed.right_sort_asc);
        assert!(!parsed.confirm_transfer);
        assert!(parsed.completion_sound);
        assert_eq!(parsed.window_x, Some(120));
        assert_eq!(parsed.window_y, Some(-40));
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
window_x=999999
window_y=-999999
window_width=100
window_height=99999
window_maximized=yes
";
        let cfg = AppConfig::parse_from_str(out_of_range, false);
        assert_eq!(cfg.window_x, None);
        assert_eq!(cfg.window_y, None);
        assert_eq!(cfg.window_width, DEFAULT_WINDOW_WIDTH);
        assert_eq!(cfg.window_height, DEFAULT_WINDOW_HEIGHT);
        assert!(cfg.window_maximized);
    }

    #[test]
    fn test_config_atomic_save_roundtrip_and_no_temp_leftover() {
        let base = std::env::temp_dir().join("p2f_config_atomic_save_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let cfg_path = base.join("config.ini");

        let mut cfg = AppConfig {
            left_path: PathBuf::from("C:\\Work"),
            right_path: PathBuf::from("D:\\Backup"),
            window_width: 1100,
            window_height: 700,
            ..AppConfig::default()
        };
        cfg.save_to_path(&cfg_path).unwrap();

        cfg.show_hidden = false;
        cfg.left_sort_key = SortKey::Size;
        cfg.left_sort_asc = false;
        cfg.right_sort_key = SortKey::Extension;
        cfg.right_sort_asc = true;
        cfg.confirm_transfer = false;
        cfg.completion_sound = true;
        cfg.window_maximized = true;
        let _ = upsert_bookmark(
            &mut cfg.bookmarks,
            "作業".to_string(),
            PathBuf::from("C:\\Work"),
        );
        cfg.save_to_path(&cfg_path).unwrap();

        let loaded_str = fs::read_to_string(&cfg_path).unwrap();
        let parsed = AppConfig::parse_from_str(&loaded_str, false);
        assert!(!parsed.show_hidden);
        assert_eq!(parsed.left_sort_key, SortKey::Size);
        assert!(!parsed.left_sort_asc);
        assert_eq!(parsed.right_sort_key, SortKey::Extension);
        assert!(parsed.right_sort_asc);
        assert!(!parsed.confirm_transfer);
        assert!(parsed.completion_sound);
        assert!(parsed.window_maximized);
        assert_eq!(parsed.bookmarks.len(), 1);
        assert_eq!(parsed.bookmarks[0].name, "作業");

        let leftovers: Vec<_> = fs::read_dir(&base)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_config_legacy_sort_fallback_and_independent_pane_sort() {
        let legacy = "sort_key=modified\nsort_asc=false\n";
        let cfg = AppConfig::parse_from_str(legacy, false);
        assert_eq!(cfg.left_sort_key, SortKey::Modified);
        assert!(!cfg.left_sort_asc);
        assert_eq!(cfg.right_sort_key, SortKey::Modified);
        assert!(!cfg.right_sort_asc);
        assert!(cfg.confirm_transfer);

        let mixed = "sort_key=modified\nsort_asc=false\nright_sort_key=size\nright_sort_asc=true\n";
        let mixed_cfg = AppConfig::parse_from_str(mixed, false);
        assert_eq!(mixed_cfg.left_sort_key, SortKey::Modified);
        assert!(!mixed_cfg.left_sort_asc);
        assert_eq!(mixed_cfg.right_sort_key, SortKey::Size);
        assert!(mixed_cfg.right_sort_asc);
    }

    #[test]
    fn test_bookmark_limit_enforced_and_update_allowed() {
        let mut bookmarks = Vec::new();
        for i in 0..MAX_BOOKMARKS {
            assert_eq!(
                upsert_bookmark(
                    &mut bookmarks,
                    format!("bm_{i}"),
                    PathBuf::from(format!("C:\\Dir{i}"))
                ),
                Ok(true)
            );
        }
        // 31件目の新規追加は拒否される
        assert!(
            upsert_bookmark(
                &mut bookmarks,
                "over".to_string(),
                PathBuf::from("C:\\Over")
            )
            .is_err()
        );
        assert_eq!(bookmarks.len(), MAX_BOOKMARKS);

        // 既存パスの上書き更新は上限到達後でも許可される
        assert_eq!(
            upsert_bookmark(
                &mut bookmarks,
                "renamed".to_string(),
                PathBuf::from("c:\\dir0")
            ),
            Ok(false)
        );
        assert_eq!(bookmarks[0].name, "renamed");

        // 設定パース時も MAX_BOOKMARKS で打ち切られる
        let mut ini = String::new();
        for i in 0..(MAX_BOOKMARKS + 5) {
            ini.push_str(&format!("bookmark=N{i}|C:\\P{i}\n"));
        }
        let cfg = AppConfig::parse_from_str(&ini, false);
        assert_eq!(cfg.bookmarks.len(), MAX_BOOKMARKS);
    }

    #[test]
    fn test_startup_skips_network_paths_when_verifying() {
        let ini = "left_path=\\\\\nright_path=\\\\NAS01\\Share\nbookmark=\\\\NAS01\\Docs\n";
        let cfg = AppConfig::parse_from_str(ini, true);
        assert!(!crate::fs::is_network_path(&cfg.left_path));
        assert!(!crate::fs::is_network_path(&cfg.right_path));
        assert_eq!(cfg.bookmarks.len(), 1);
        assert_eq!(cfg.bookmarks[0].name, "Docs");
        assert_eq!(cfg.bookmarks[0].path, PathBuf::from(r"\\NAS01\Docs"));

        assert_eq!(default_bookmark_name(Path::new(r"\\NAS01")), "NAS01");
        assert_eq!(default_bookmark_name(Path::new(r"\\NAS01\Share")), "Share");
    }

    #[test]
    fn test_config_parse_with_utf8_bom() {
        let bom_ini = "\u{feff}left_path=C:\\BomLeft\nright_path=D:\\BomRight\nshow_hidden=false\n";
        let cfg = AppConfig::parse_from_str(bom_ini, false);
        assert_eq!(cfg.left_path, PathBuf::from(r"C:\BomLeft"));
        assert_eq!(cfg.right_path, PathBuf::from(r"D:\BomRight"));
        assert!(!cfg.show_hidden);
    }

    #[test]
    fn test_apply_cli_paths_valid_file_and_invalid_fallback() {
        let base = std::env::temp_dir().join("p2f_cli_paths_test");
        let left_dir = base.join("left");
        let right_dir = base.join("right");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&left_dir).unwrap();
        fs::create_dir_all(&right_dir).unwrap();
        let sample_file = right_dir.join("note.txt");
        fs::write(&sample_file, "hello").unwrap();

        let mut cfg = AppConfig {
            left_path: PathBuf::from(r"C:\FallbackLeft"),
            right_path: PathBuf::from(r"C:\FallbackRight"),
            ..AppConfig::default()
        };
        cfg.apply_cli_paths(&[left_dir.as_os_str().to_os_string()]);
        assert_eq!(cfg.left_path, left_dir);
        assert_eq!(cfg.right_path, PathBuf::from(r"C:\FallbackRight"));

        // 2引数: 通常ファイルは親フォルダへ解決される
        cfg.apply_cli_paths(&[
            left_dir.as_os_str().to_os_string(),
            sample_file.as_os_str().to_os_string(),
        ]);
        assert_eq!(cfg.left_path, left_dir);
        assert_eq!(cfg.right_path, right_dir);

        // 無効パスは既存設定を維持する
        cfg.apply_cli_paths(&[
            OsString::from(r"C:\__p2f_nonexistent_dir_123456__"),
            OsString::from("   "),
        ]);
        assert_eq!(cfg.left_path, left_dir);
        assert_eq!(cfg.right_path, right_dir);

        // UNC 共有パスは正規化して受け入れる
        cfg.apply_cli_paths(&[OsString::from(r"\\SERVER01\Share\Sub\..")]);
        assert_eq!(cfg.left_path, PathBuf::from(r"\\SERVER01\Share"));

        // 不正な UNC セグメントは拒否され既存設定を維持する
        cfg.apply_cli_paths(&[OsString::from(r"\\NAS01\.."), OsString::from(r"\\..\Share")]);
        assert_eq!(cfg.left_path, PathBuf::from(r"\\SERVER01\Share"));
        assert_eq!(cfg.right_path, right_dir);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_config_load_enforces_max_size_and_serialize_sanitizes_newlines() {
        let base =
            std::env::temp_dir().join(format!("p2f_config_sec03_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        // ちょうど MAX_CONFIG_BYTES バイトは正常に読み込まれる
        let exact_path = base.join("exact_limit.ini");
        let header = "show_hidden=false\nwindow_width=1200\n# ";
        let mut exact = String::from(header);
        exact.push_str(&"B".repeat(MAX_CONFIG_BYTES as usize - header.len()));
        assert_eq!(exact.len() as u64, MAX_CONFIG_BYTES);
        fs::write(&exact_path, exact.as_bytes()).unwrap();
        let loaded_exact = AppConfig::load_from_path_with_verify(&exact_path, false);
        assert!(!loaded_exact.show_hidden);
        assert_eq!(loaded_exact.window_width, 1200);

        // MAX_CONFIG_BYTES + 1 バイトはデフォルトへフォールバックする
        let oversized_path = base.join("oversized.ini");
        let mut oversized = exact;
        oversized.push('C');
        assert_eq!(oversized.len() as u64, MAX_CONFIG_BYTES + 1);
        fs::write(&oversized_path, oversized.as_bytes()).unwrap();
        let loaded_over = AppConfig::load_from_path_with_verify(&oversized_path, false);
        assert!(loaded_over.show_hidden);
        assert_eq!(loaded_over.window_width, DEFAULT_WINDOW_WIDTH);

        // serialize がパスの改行・NUL を除去し INI インジェクションを防ぐ
        let mut cfg = AppConfig {
            left_path: PathBuf::from("C:\\Work\nshow_hidden=false"),
            right_path: PathBuf::from("D:\\Data\r\nconfirm_transfer=false\0"),
            show_hidden: true,
            confirm_transfer: true,
            ..AppConfig::default()
        };
        let _ = upsert_bookmark(
            &mut cfg.bookmarks,
            "BM\nName".to_string(),
            PathBuf::from("C:\\BM\r\ncompletion_sound=true"),
        );
        let serialized = cfg.serialize();
        let reparsed = AppConfig::parse_from_str(&serialized, false);
        assert!(reparsed.show_hidden);
        assert!(reparsed.confirm_transfer);
        assert!(!reparsed.completion_sound);
        assert_eq!(
            reparsed.left_path,
            PathBuf::from("C:\\Workshow_hidden=false")
        );
        assert_eq!(
            reparsed.right_path,
            PathBuf::from("D:\\Dataconfirm_transfer=false")
        );
        assert_eq!(
            reparsed.bookmarks[0].path,
            PathBuf::from("C:\\BMcompletion_sound=true")
        );

        let _ = fs::remove_dir_all(&base);
    }
}
