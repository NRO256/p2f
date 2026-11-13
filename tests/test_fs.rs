#[cfg(test)]
mod tests {
    use p2f_lib::fs::{format_size, natural_cmp};

    #[test]
    fn test_natural_sort_ordering() {
        let mut list = vec![
            "file10.txt",
            "file1.txt",
            "file2.txt",
            "file20.txt",
            "file3.txt",
        ];
        list.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            list,
            vec![
                "file1.txt",
                "file2.txt",
                "file3.txt",
                "file10.txt",
                "file20.txt"
            ]
        );
    }

    #[test]
    fn test_format_size() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(1024 * 1024), "1.0 MB");
        assert_eq!(format_size(1024 * 1024 * 1024), "1.00 GB");
    }

    #[test]
    fn test_file_operations_lifecycle() {
        use p2f_lib::fs::{create_empty_file, create_folder, delete_permanently, rename_entry};
        use std::env::temp_dir;

        let base_dir = temp_dir().join("p2f_unit_test");
        let _ = std::fs::remove_dir_all(&base_dir);
        std::fs::create_dir_all(&base_dir).unwrap();

        // フォルダ作成
        let folder = create_folder(&base_dir, "sub_folder").unwrap();
        assert!(folder.exists());
        assert!(folder.is_dir());

        // ファイル作成
        let file = create_empty_file(&base_dir, "test.txt").unwrap();
        assert!(file.exists());
        assert!(file.is_file());

        // リネーム
        let renamed = rename_entry(&file, "renamed.txt").unwrap();
        assert!(!file.exists());
        assert!(renamed.exists());

        // 削除
        delete_permanently(&renamed).unwrap();
        assert!(!renamed.exists());

        delete_permanently(&folder).unwrap();
        assert!(!folder.exists());

        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn test_resolve_shortcut_target() {
        use p2f_lib::ui::helpers::resolve_shortcut_target;
        use std::env::temp_dir;
        use std::process::Command;

        let base_dir = temp_dir().join("p2f_lnk_test");
        let _ = std::fs::remove_dir_all(&base_dir);
        let target_dir = base_dir.join("target_folder");
        std::fs::create_dir_all(&target_dir).unwrap();

        let non_lnk = base_dir.join("note.txt");
        std::fs::write(&non_lnk, b"hello").unwrap();
        assert_eq!(resolve_shortcut_target(&non_lnk), None);

        let missing_lnk = base_dir.join("missing.lnk");
        assert_eq!(resolve_shortcut_target(&missing_lnk), None);

        let lnk_path = base_dir.join("to_target.lnk");
        let ps_script = format!(
            "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.Save()",
            lnk_path.to_string_lossy().replace('\'', "''"),
            target_dir.to_string_lossy().replace('\'', "''"),
        );
        let status = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps_script])
            .status()
            .unwrap();
        assert!(status.success());

        let resolved = resolve_shortcut_target(&lnk_path);
        assert_eq!(resolved, Some(target_dir.clone()));

        let _ = std::fs::remove_dir_all(&base_dir);
    }
}
