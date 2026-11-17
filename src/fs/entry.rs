use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Extension,
}

#[derive(Debug, Clone, Default)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified_str: String,
    pub modified_ms: u64,
    pub ext_lower: String,
    pub is_hidden: bool,
    pub attr_str: String,
}

impl FileEntry {
    pub fn new_parent_dir(parent_path: PathBuf) -> Self {
        Self {
            name: "..".to_string(),
            path: parent_path,
            is_dir: true,
            size: 0,
            modified_str: String::new(),
            modified_ms: 0,
            ext_lower: String::new(),
            is_hidden: false,
            attr_str: "<DIR>".to_string(),
        }
    }

    pub fn extract_ext_lower(name: &str, is_dir: bool) -> String {
        if is_dir {
            return String::new();
        }
        Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| {
                if e.is_ascii() {
                    e.to_ascii_lowercase()
                } else {
                    e.to_lowercase()
                }
            })
            .unwrap_or_default()
    }
}
