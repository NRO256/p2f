use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub left_path: PathBuf,
    pub right_path: PathBuf,
}

impl Default for AppConfig {
    fn default() -> Self {
        let default_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("C:\\"));
        Self {
            left_path: default_dir.clone(),
            right_path: default_dir,
        }
    }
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

    pub fn load() -> Self {
        let mut config = Self::default();
        let path = Self::config_path();

        if let Ok(content) = fs::read_to_string(&path) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                    continue;
                }
                if let Some((key, val)) = trimmed.split_once('=') {
                    let k = key.trim();
                    let v = val.trim();
                    let target_dir = PathBuf::from(v);
                    if target_dir.exists() && target_dir.is_dir() {
                        match k {
                            "left_path" => config.left_path = target_dir,
                            "right_path" => config.right_path = target_dir,
                            _ => {}
                        }
                    }
                }
            }
        }

        config
    }

    pub fn save(&self) {
        let path = Self::config_path();
        let content = format!(
            "# P2F Configuration File\nleft_path={}\nright_path={}\n",
            self.left_path.to_string_lossy(),
            self.right_path.to_string_lossy()
        );
        let _ = fs::write(path, content);
    }
}
