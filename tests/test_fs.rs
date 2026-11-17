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
        use p2f_lib::fs::{
            create_empty_file, create_folder, delete_permanently_with_progress, rename_entry,
        };
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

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
        let cancel = AtomicBool::new(false);
        assert!(delete_permanently_with_progress(&renamed, &cancel, &mut |_, _, _| {}).unwrap());
        assert!(!renamed.exists());

        assert!(delete_permanently_with_progress(&folder, &cancel, &mut |_, _, _| {}).unwrap());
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

    fn copy_entry_for_test<F>(
        src: &std::path::Path,
        dst_dir: &std::path::Path,
        session: &mut p2f_lib::fs::TransferSession,
        on_conflict: &mut F,
    ) -> Result<p2f_lib::fs::TransferStats, String>
    where
        F: FnMut(&std::path::Path, &std::path::Path) -> p2f_lib::fs::ConflictAction,
    {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        p2f_lib::fs::copy_entry_with_progress(
            src,
            dst_dir,
            session,
            &cancel,
            on_conflict,
            &mut |_, _, _| {},
        )
    }

    fn move_entry_for_test<F>(
        src: &std::path::Path,
        dst_dir: &std::path::Path,
        session: &mut p2f_lib::fs::TransferSession,
        on_conflict: &mut F,
    ) -> Result<p2f_lib::fs::TransferStats, String>
    where
        F: FnMut(&std::path::Path, &std::path::Path) -> p2f_lib::fs::ConflictAction,
    {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        p2f_lib::fs::move_entry_with_progress(
            src,
            dst_dir,
            session,
            &cancel,
            on_conflict,
            &mut |_, _, _| {},
        )
    }

    #[test]
    fn test_copy_conflict_skip_overwrite_cancel() {
        use p2f_lib::fs::{ConflictAction, TransferSession};
        use std::env::temp_dir;

        let base = temp_dir().join("p2f_conflict_copy_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let src_file = src_dir.join("dup.txt");
        let dst_file = dst_dir.join("dup.txt");
        std::fs::write(&src_file, b"new_content").unwrap();
        std::fs::write(&dst_file, b"old_content").unwrap();

        // スキップ時は既存ファイル保護
        let mut session = TransferSession::new();
        let stats = copy_entry_for_test(&src_file, &dst_dir, &mut session, &mut |_, _| {
            ConflictAction::Skip
        })
        .unwrap();
        assert_eq!(stats.completed_items, 0);
        assert_eq!(stats.skipped_items, 1);
        assert!(!stats.cancelled);
        assert_eq!(std::fs::read(&dst_file).unwrap(), b"old_content");

        // キャンセル時は既存ファイル保護かつセッション中断フラグが立つ
        let mut session = TransferSession::new();
        let stats = copy_entry_for_test(&src_file, &dst_dir, &mut session, &mut |_, _| {
            ConflictAction::Cancel
        })
        .unwrap();
        assert!(stats.cancelled);
        assert!(session.is_cancelled());
        assert_eq!(std::fs::read(&dst_file).unwrap(), b"old_content");

        // 上書き時は新しい内容に置き換わる
        let mut session = TransferSession::new();
        let stats = copy_entry_for_test(&src_file, &dst_dir, &mut session, &mut |_, _| {
            ConflictAction::Overwrite
        })
        .unwrap();
        assert_eq!(stats.completed_items, 1);
        assert_eq!(stats.skipped_items, 0);
        assert!(!stats.cancelled);
        assert_eq!(std::fs::read(&dst_file).unwrap(), b"new_content");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_copy_folder_merge_overwrite_all() {
        use p2f_lib::fs::{ConflictAction, TransferSession};
        use std::env::temp_dir;

        let base = temp_dir().join("p2f_merge_copy_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_folder = base.join("src").join("pack");
        let dst_root = base.join("dst");
        let dst_folder = dst_root.join("pack");
        std::fs::create_dir_all(&src_folder).unwrap();
        std::fs::create_dir_all(&dst_folder).unwrap();

        std::fs::write(src_folder.join("a.txt"), b"new_a").unwrap();
        std::fs::write(src_folder.join("b.txt"), b"new_b").unwrap();
        std::fs::write(src_folder.join("c.txt"), b"new_c").unwrap();
        std::fs::write(dst_folder.join("a.txt"), b"old_a").unwrap();
        std::fs::write(dst_folder.join("b.txt"), b"old_b").unwrap();

        let mut calls = 0usize;
        let mut session = TransferSession::new();
        let stats = copy_entry_for_test(&src_folder, &dst_root, &mut session, &mut |_, _| {
            calls += 1;
            ConflictAction::OverwriteAll
        })
        .unwrap();

        assert_eq!(calls, 1);
        assert_eq!(stats.completed_items, 3);
        assert_eq!(stats.skipped_items, 0);
        assert_eq!(std::fs::read(dst_folder.join("a.txt")).unwrap(), b"new_a");
        assert_eq!(std::fs::read(dst_folder.join("b.txt")).unwrap(), b"new_b");
        assert_eq!(std::fs::read(dst_folder.join("c.txt")).unwrap(), b"new_c");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_move_folder_merge_partial_skip_and_complete() {
        use p2f_lib::fs::{ConflictAction, TransferSession};
        use std::env::temp_dir;

        let base = temp_dir().join("p2f_merge_move_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_folder = base.join("src").join("bundle");
        let dst_root = base.join("dst");
        let dst_folder = dst_root.join("bundle");
        std::fs::create_dir_all(&src_folder).unwrap();
        std::fs::create_dir_all(&dst_folder).unwrap();

        std::fs::write(src_folder.join("dup.txt"), b"src_dup").unwrap();
        std::fs::write(src_folder.join("fresh.txt"), b"src_fresh").unwrap();
        std::fs::write(dst_folder.join("dup.txt"), b"dst_dup").unwrap();

        // スキップ時は dup.txt が移動元にも残り、元フォルダも削除されない
        let mut session = TransferSession::new();
        let stats = move_entry_for_test(&src_folder, &dst_root, &mut session, &mut |_, _| {
            ConflictAction::Skip
        })
        .unwrap();
        assert_eq!(stats.completed_items, 1);
        assert_eq!(stats.skipped_items, 1);
        assert!(src_folder.exists());
        assert!(src_folder.join("dup.txt").exists());
        assert!(!src_folder.join("fresh.txt").exists());
        assert_eq!(
            std::fs::read(dst_folder.join("dup.txt")).unwrap(),
            b"dst_dup"
        );
        assert_eq!(
            std::fs::read(dst_folder.join("fresh.txt")).unwrap(),
            b"src_fresh"
        );

        // 上書き時は残りの dup.txt も移動し、空になった元フォルダが削除される
        let mut session = TransferSession::new();
        let stats = move_entry_for_test(&src_folder, &dst_root, &mut session, &mut |_, _| {
            ConflictAction::Overwrite
        })
        .unwrap();
        assert_eq!(stats.completed_items, 1);
        assert_eq!(stats.skipped_items, 0);
        assert!(!src_folder.exists());
        assert_eq!(
            std::fs::read(dst_folder.join("dup.txt")).unwrap(),
            b"src_dup"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_conflict_type_mismatch_and_descendant_guard() {
        use p2f_lib::fs::{ConflictAction, TransferSession};
        use std::env::temp_dir;

        let base = temp_dir().join("p2f_guard_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        let sub_dir = src_dir.join("sub");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        // ファイル vs 同名フォルダ
        let src_file = src_dir.join("item");
        std::fs::write(&src_file, b"file").unwrap();
        std::fs::create_dir_all(dst_dir.join("item")).unwrap();

        let mut session = TransferSession::new();
        let res = copy_entry_for_test(&src_file, &dst_dir, &mut session, &mut |_, _| {
            ConflictAction::Overwrite
        });
        assert!(res.is_err());

        // フォルダ vs 同名ファイル
        let src_folder = src_dir.join("dir_item");
        std::fs::create_dir_all(&src_folder).unwrap();
        std::fs::write(dst_dir.join("dir_item"), b"blocking_file").unwrap();
        let res = copy_entry_for_test(&src_folder, &dst_dir, &mut session, &mut |_, _| {
            ConflictAction::Overwrite
        });
        assert!(res.is_err());

        // 自身のサブフォルダへのコピー禁止
        let res = copy_entry_for_test(&src_dir, &sub_dir, &mut session, &mut |_, _| {
            ConflictAction::Overwrite
        });
        assert!(res.is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_filter_entries_via_build_visible_entries() {
        use p2f_lib::fs::{FileEntry, SortKey, build_visible_entries};
        use std::path::PathBuf;

        let mut entries = vec![FileEntry::new_parent_dir(PathBuf::from("C:\\"))];
        for i in 0..120 {
            let name = if i % 10 == 0 {
                format!("Report_{i:03}.TXT")
            } else {
                format!("note_{i:03}.md")
            };
            entries.push(FileEntry {
                name,
                path: PathBuf::from(format!("C:\\work\\item_{i}")),
                is_dir: false,
                size: 100,
                modified_str: String::new(),
                attr_str: "----A".to_string(),
                ..Default::default()
            });
        }

        // 大文字・小文字を無視した部分一致かつ ".." 除外
        let filtered = build_visible_entries(&entries, true, Some("report"), SortKey::Name, true);
        let filtered_upper =
            build_visible_entries(&entries, true, Some("REPORT"), SortKey::Name, true);
        assert_eq!(filtered.len(), 12);
        assert_eq!(filtered_upper.len(), 12);
        assert!(filtered.iter().all(|e| e.name.starts_with("Report_")));

        // 空キーワードは全件を返す
        let all = build_visible_entries(&entries, true, Some("   "), SortKey::Name, true);
        assert_eq!(all.len(), 121);
    }

    #[test]
    fn test_selection_stats_and_recursive_limit() {
        use p2f_lib::fs::calculate_selection_stats;
        use std::env::temp_dir;

        let base = temp_dir().join("p2f_stats_test");
        let _ = std::fs::remove_dir_all(&base);
        let sub = base.join("sub");
        let deep = sub.join("deep");
        std::fs::create_dir_all(&deep).unwrap();
        let top_file = base.join("top.bin");
        std::fs::write(&top_file, vec![1u8; 256]).unwrap();
        std::fs::write(sub.join("s1.bin"), vec![2u8; 512]).unwrap();
        std::fs::write(deep.join("d1.bin"), vec![3u8; 1024]).unwrap();

        let items = vec![(top_file.clone(), false, 256), (sub.clone(), true, 0)];
        let stats = calculate_selection_stats(&items, 100);
        assert_eq!(stats.selected_files, 1);
        assert_eq!(stats.selected_dirs, 1);
        assert_eq!(stats.direct_bytes, 256);
        assert_eq!(stats.nested_files, 2);
        assert_eq!(stats.nested_dirs, 1);
        assert_eq!(stats.total_bytes, 256 + 512 + 1024);
        assert!(!stats.truncated);

        // 上限 1 件で打ち切りテスト
        let limited = calculate_selection_stats(&items, 1);
        assert!(limited.truncated);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_sort_entries_all_keys_and_hidden_filter() {
        use p2f_lib::fs::{FileEntry, SortKey, build_visible_entries, sort_entries};
        use std::path::PathBuf;

        let make_file = |name: &str, size: u64, modified_ms: u64, is_hidden: bool| FileEntry {
            name: name.to_string(),
            path: PathBuf::from(format!("C:\\work\\{name}")),
            is_dir: false,
            size,
            modified_ms,
            ext_lower: FileEntry::extract_ext_lower(name, false),
            is_hidden,
            ..Default::default()
        };
        let make_dir = |name: &str, modified_ms: u64, is_hidden: bool| FileEntry {
            name: name.to_string(),
            path: PathBuf::from(format!("C:\\work\\{name}")),
            is_dir: true,
            size: 0,
            modified_ms,
            ext_lower: String::new(),
            is_hidden,
            ..Default::default()
        };

        let base_entries = vec![
            FileEntry::new_parent_dir(PathBuf::from("C:\\")),
            make_file("z_small.txt", 10, 300, false),
            make_file(".secret.rs", 999, 500, true),
            make_file("a_large.md", 500, 100, false),
            make_dir("dir_b", 200, false),
            make_dir(".git", 400, true),
        ];

        // Size 降順: ".." は先頭固定、ディレクトリ群はファイル群より前
        let mut by_size = base_entries.clone();
        sort_entries(&mut by_size, SortKey::Size, false);
        assert_eq!(by_size[0].name, "..");
        assert!(by_size[1].is_dir && by_size[2].is_dir);
        let file_names: Vec<&str> = by_size[3..].iter().map(|e| e.name.as_str()).collect();
        assert_eq!(file_names, vec![".secret.rs", "a_large.md", "z_small.txt"]);

        // Modified 降順
        let mut by_mod = base_entries.clone();
        sort_entries(&mut by_mod, SortKey::Modified, false);
        assert_eq!(by_mod[0].name, "..");
        assert_eq!(by_mod[1].name, ".git");
        assert_eq!(by_mod[2].name, "dir_b");
        assert_eq!(by_mod[3].name, ".secret.rs");

        // Extension 昇順 (.md -> .rs -> .txt)
        let mut by_ext = base_entries.clone();
        sort_entries(&mut by_ext, SortKey::Extension, true);
        let ext_files: Vec<&str> = by_ext[3..].iter().map(|e| e.name.as_str()).collect();
        assert_eq!(ext_files, vec!["a_large.md", ".secret.rs", "z_small.txt"]);

        // show_hidden = false かつ絞り込みなし
        let no_hidden = build_visible_entries(&base_entries, false, None, SortKey::Name, true);
        let visible_names: Vec<&str> = no_hidden.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            visible_names,
            vec!["..", "dir_b", "a_large.md", "z_small.txt"]
        );

        // show_hidden = false + キーワード絞り込みでは隠しファイルと ".." を除外
        let filtered_no_hidden =
            build_visible_entries(&base_entries, false, Some("."), SortKey::Name, true);
        let filtered_names: Vec<&str> =
            filtered_no_hidden.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(filtered_names, vec!["a_large.md", "z_small.txt"]);

        // show_hidden = true + キーワード絞り込み
        let filtered_with_hidden =
            build_visible_entries(&base_entries, true, Some("secret"), SortKey::Name, true);
        assert_eq!(filtered_with_hidden.len(), 1);
        assert_eq!(filtered_with_hidden[0].name, ".secret.rs");
    }

    #[test]
    fn test_progress_copy_and_delete_with_cancellation() {
        use p2f_lib::fs::{
            ConflictAction, TransferSession, copy_entry_with_progress,
            delete_permanently_with_progress, estimate_operation_totals,
        };
        use std::env::temp_dir;
        use std::sync::atomic::{AtomicBool, Ordering};

        let base = temp_dir().join("p2f_async_progress_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        std::fs::create_dir_all(src_dir.join("sub")).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let big_file = src_dir.join("big.bin");
        let data = vec![0x5Au8; 1024 * 1024 + 512]; // > 1MB (複数チャンク)
        std::fs::write(&big_file, &data).unwrap();
        std::fs::write(src_dir.join("sub").join("note.txt"), b"hello").unwrap();

        // 見積もり確認
        let cancel = AtomicBool::new(false);
        let (est_count, est_bytes) =
            estimate_operation_totals(std::slice::from_ref(&src_dir), &cancel, 100);
        assert_eq!(est_count, 4); // src_dir, big.bin, sub, note.txt
        assert_eq!(est_bytes, (data.len() + 5) as u64);

        // チャンク進捗コピー完了テスト
        let mut session = TransferSession::new();
        let mut reported_bytes = 0u64;
        let mut reported_items = 0usize;
        let stats = copy_entry_with_progress(
            &src_dir,
            &dst_dir,
            &mut session,
            &cancel,
            &mut |_, _| ConflictAction::Cancel,
            &mut |_, db, di| {
                reported_bytes += db;
                reported_items += di;
            },
        )
        .unwrap();
        assert!(!stats.cancelled);
        assert_eq!(stats.completed_items, 2);
        assert_eq!(reported_bytes, est_bytes);
        assert_eq!(reported_items, 2);
        assert_eq!(
            std::fs::read(dst_dir.join("src").join("big.bin"))
                .unwrap()
                .len(),
            data.len()
        );

        // チャンク途中キャンセルテスト: 1チャンク通知後にキャンセルしたら不完全ファイルが残らない
        let dst_cancel_dir = base.join("dst_cancel");
        std::fs::create_dir_all(&dst_cancel_dir).unwrap();
        let cancel_mid = AtomicBool::new(false);
        let mut session2 = TransferSession::new();
        let mut chunks_seen = 0usize;
        let mid_stats = copy_entry_with_progress(
            &big_file,
            &dst_cancel_dir,
            &mut session2,
            &cancel_mid,
            &mut |_, _| ConflictAction::Cancel,
            &mut |_, db, _| {
                if db > 0 {
                    chunks_seen += 1;
                    cancel_mid.store(true, Ordering::SeqCst);
                }
            },
        )
        .unwrap();
        assert!(mid_stats.cancelled);
        assert_eq!(chunks_seen, 1);
        assert!(!dst_cancel_dir.join("big.bin").exists());

        // 削除途中キャンセルテスト
        let del_cancel = AtomicBool::new(false);
        let mut del_items = 0usize;
        let del_res = delete_permanently_with_progress(&dst_dir, &del_cancel, &mut |_, _, di| {
            del_items += di;
            if di > 0 {
                del_cancel.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
        assert!(!del_res);
        assert_eq!(del_items, 1);
        assert!(dst_dir.exists());

        // 削除完了テスト
        let del_none = AtomicBool::new(false);
        assert!(delete_permanently_with_progress(&base, &del_none, &mut |_, _, _| {}).unwrap());
        assert!(!base.exists());
    }

    #[test]
    fn test_zip_compress_and_extract_roundtrip() {
        use p2f_lib::fs::{ArchiveOutcome, compress_to_zip, extract_zip};
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

        let base = temp_dir().join("p2f_zip_roundtrip_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("source");
        let ext_dir = base.join("extracted");
        std::fs::create_dir_all(src_dir.join("サブフォルダ")).unwrap();
        std::fs::write(src_dir.join("日本語テスト.txt"), "こんにちはZIP".as_bytes()).unwrap();
        std::fs::write(
            src_dir.join("サブフォルダ").join("data.log"),
            b"line1\nline2",
        )
        .unwrap();

        let zip_path = base.join("アーカイブ.zip");
        let cancel = AtomicBool::new(false);
        let items = vec!["日本語テスト.txt".to_string(), "サブフォルダ".to_string()];

        let comp_res = compress_to_zip(&src_dir, &items, &zip_path, &cancel, &mut |_| {}).unwrap();
        assert_eq!(comp_res, ArchiveOutcome::Completed);
        assert!(zip_path.is_file());

        let ext_res = extract_zip(&zip_path, &ext_dir, &cancel, &mut |_| {}).unwrap();
        assert_eq!(ext_res, ArchiveOutcome::Completed);
        assert_eq!(
            std::fs::read_to_string(ext_dir.join("日本語テスト.txt")).unwrap(),
            "こんにちはZIP"
        );
        assert_eq!(
            std::fs::read_to_string(ext_dir.join("サブフォルダ").join("data.log")).unwrap(),
            "line1\nline2"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
