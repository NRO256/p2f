use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified_str: String,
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
            attr_str: "<DIR>".to_string(),
        }
    }
}
