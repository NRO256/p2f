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

        let resolved =
            resolve_shortcut_target(&lnk_path).and_then(|p| std::fs::canonicalize(p).ok());
        let expected = std::fs::canonicalize(&target_dir).ok();
        assert_eq!(resolved, expected);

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

    #[test]
    fn test_archive_location_parsing() {
        use p2f_lib::fs::{
            ArchiveOutcome, compress_to_archive, is_navigable_path, parse_archive_location,
        };
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

        let base = temp_dir().join("p2f_arc_loc_parse_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let fake_zip_dir = base.join("folder.zip");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&fake_zip_dir).unwrap();
        std::fs::write(src_dir.join("a.txt"), b"hello").unwrap();

        // 実フォルダ名が .zip で終わっていても書庫とは誤認しない
        assert_eq!(parse_archive_location(&fake_zip_dir), None);
        assert!(is_navigable_path(&fake_zip_dir));

        let arc_7z = base.join("bundle.7z");
        let cancel = AtomicBool::new(false);
        assert_eq!(
            compress_to_archive(
                &src_dir,
                &["a.txt".to_string()],
                &arc_7z,
                &cancel,
                &mut |_| {}
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );

        // 書庫ルート
        let loc_root = parse_archive_location(&arc_7z).expect("archive root");
        assert_eq!(loc_root.archive_path, arc_7z);
        assert_eq!(loc_root.inner_dir, "");

        // 書庫内サブフォルダ
        let sub_virtual = arc_7z.join("docs").join("v1");
        let loc_sub = parse_archive_location(&sub_virtual).expect("archive sub");
        assert_eq!(loc_sub.archive_path, arc_7z);
        assert_eq!(loc_sub.inner_dir, "docs/v1");
        assert_eq!(loc_sub.parent_path(), Some(arc_7z.join("docs")));
        assert!(is_navigable_path(&sub_virtual));

        // 親参照(..)を含む不正パスは拒否
        assert_eq!(
            parse_archive_location(&arc_7z.join("docs").join("..")),
            None
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_zip_and_7z_virtual_folder_lifecycle() {
        use p2f_lib::fs::{
            ArchiveOutcome, add_entries_to_archive, calculate_archive_selection_stats,
            compress_to_archive, create_empty_file_in_archive, create_folder_in_archive,
            delete_from_archive, extract_archive_items_to_temp, is_archive_self_or_ancestor,
            list_directory, parse_archive_location, rename_in_archive,
        };
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

        let base = temp_dir().join("p2f_virtual_arc_lifecycle_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let add_dir = base.join("extra");
        std::fs::create_dir_all(src_dir.join("サブフォルダ")).unwrap();
        std::fs::create_dir_all(&add_dir).unwrap();
        std::fs::write(src_dir.join("root.txt"), b"root-data").unwrap();
        std::fs::write(
            src_dir.join("サブフォルダ").join("元ファイル.txt"),
            b"1234567890",
        )
        .unwrap();
        let extra_file = add_dir.join("追加日本語.txt");
        std::fs::write(&extra_file, b"added-body").unwrap();

        let cancel = AtomicBool::new(false);

        for ext in ["zip", "7z"] {
            let arc_path = base.join(format!("test_virtual.{ext}"));
            let items = vec!["root.txt".to_string(), "サブフォルダ".to_string()];
            assert_eq!(
                compress_to_archive(&src_dir, &items, &arc_path, &cancel, &mut |_| {}).unwrap(),
                ArchiveOutcome::Completed
            );

            // 自己包含ガード検証
            assert!(is_archive_self_or_ancestor(&arc_path, &arc_path));
            assert!(is_archive_self_or_ancestor(&base, &arc_path));
            assert!(!is_archive_self_or_ancestor(&extra_file, &arc_path));

            // ルート閲覧
            let root_entries = list_directory(&arc_path).unwrap();
            assert_eq!(root_entries[0].name, "..");
            assert!(
                root_entries
                    .iter()
                    .any(|e| e.name == "root.txt" && !e.is_dir)
            );
            assert!(
                root_entries
                    .iter()
                    .any(|e| e.name == "サブフォルダ" && e.is_dir)
            );

            // サブフォルダ閲覧
            let sub_path = arc_path.join("サブフォルダ");
            let sub_entries = list_directory(&sub_path).unwrap();
            assert_eq!(sub_entries[0].name, "..");
            assert!(
                sub_entries
                    .iter()
                    .any(|e| e.name == "元ファイル.txt" && !e.is_dir && e.size == 10)
            );

            // サブフォルダへ追加
            let sub_loc = parse_archive_location(&sub_path).unwrap();
            assert_eq!(
                add_entries_to_archive(
                    &sub_loc,
                    std::slice::from_ref(&extra_file),
                    &cancel,
                    &mut |_| {}
                )
                .unwrap(),
                ArchiveOutcome::Completed
            );

            // サブフォルダ内に新規フォルダ・空ファイル作成
            create_folder_in_archive(&sub_loc, "新規作成フォルダ").unwrap();
            create_empty_file_in_archive(&sub_loc, "empty.log").unwrap();

            let after_add = list_directory(&sub_path).unwrap();
            assert!(after_add.iter().any(|e| e.name == "追加日本語.txt"));
            assert!(
                after_add
                    .iter()
                    .any(|e| e.name == "新規作成フォルダ" && e.is_dir)
            );
            assert!(after_add.iter().any(|e| e.name == "empty.log" && !e.is_dir));

            // 名前変更＆同名衝突エラー検証
            rename_in_archive(&sub_loc, "追加日本語.txt", "リネーム済み.txt").unwrap();
            assert!(rename_in_archive(&sub_loc, "リネーム済み.txt", "元ファイル.txt").is_err());

            // 選択統計検証
            let root_loc = parse_archive_location(&arc_path).unwrap();
            let stats = calculate_archive_selection_stats(
                &root_loc,
                &[("サブフォルダ".to_string(), true, 0)],
                1000,
            )
            .unwrap();
            assert_eq!(stats.selected_dirs, 1);
            assert_eq!(stats.nested_files, 3);
            assert_eq!(stats.total_bytes, 20);

            // サブフォルダ内項目の個別抽出
            let ext_temp = base.join(format!("ext_{ext}"));
            let rel_target = sub_loc.join_inner("リネーム済み.txt");
            assert_eq!(
                extract_archive_items_to_temp(
                    &arc_path,
                    std::slice::from_ref(&rel_target),
                    &ext_temp,
                    &cancel,
                    &mut |_| {}
                )
                .unwrap(),
                ArchiveOutcome::Completed
            );
            let extracted_file = sub_loc
                .temp_extract_base(&ext_temp)
                .join("リネーム済み.txt");
            assert_eq!(std::fs::read(&extracted_file).unwrap(), b"added-body");

            // 書庫内項目の削除
            assert_eq!(
                delete_from_archive(
                    &arc_path,
                    &[sub_loc.join_inner("リネーム済み.txt")],
                    &cancel,
                    &mut |_| {}
                )
                .unwrap(),
                ArchiveOutcome::Completed
            );
            let after_del = list_directory(&sub_path).unwrap();
            assert!(!after_del.iter().any(|e| e.name == "リネーム済み.txt"));
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_zip_slip_path_traversal_guard() {
        use p2f_lib::fs::{extract_archive_items_to_temp, is_safe_archive_rel_path};
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

        assert!(!is_safe_archive_rel_path("../evil.txt"));
        assert!(!is_safe_archive_rel_path("a/../../evil.txt"));
        assert!(!is_safe_archive_rel_path("/windows/system32/evil.dll"));
        assert!(!is_safe_archive_rel_path("C:\\evil.txt"));
        assert!(is_safe_archive_rel_path("safe/sub/file.txt"));

        let cancel = AtomicBool::new(false);
        let dummy_arc = temp_dir().join("nonexistent.zip");
        let dummy_out = temp_dir().join("p2f_slip_out");
        assert!(
            extract_archive_items_to_temp(
                &dummy_arc,
                &["../evil.txt".to_string()],
                &dummy_out,
                &cancel,
                &mut |_| {}
            )
            .is_err()
        );
    }

    #[test]
    fn test_compound_tar_gz_extract() {
        use p2f_lib::fs::{
            ArchiveOutcome, compress_to_archive, extract_archive, is_extractable_archive_name,
            strip_archive_extension,
        };
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

        assert!(is_extractable_archive_name("pkg.tar.gz"));
        assert_eq!(strip_archive_extension("pkg.tar.gz"), "pkg");

        let base = temp_dir().join("p2f_targz_roundtrip_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join("hello.txt"), b"tar-gz-ok").unwrap();

        let tgz_path = base.join("pkg.tar.gz");
        let cancel = AtomicBool::new(false);
        assert_eq!(
            compress_to_archive(
                &src_dir,
                &["hello.txt".to_string()],
                &tgz_path,
                &cancel,
                &mut |_| {}
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            extract_archive(&tgz_path, &dst_dir, &cancel, &mut |_| {}).unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            std::fs::read(dst_dir.join("hello.txt")).unwrap(),
            b"tar-gz-ok"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_cleanup_p2f_temp_dirs_in() {
        use p2f_lib::fs::cleanup_p2f_temp_dirs_in;
        use std::env::temp_dir;

        let base = temp_dir().join("p2f_cleanup_unit_test");
        let _ = std::fs::remove_dir_all(&base);
        let preview_own = base.join("p2f_archive_preview_4242").join("sub");
        let preview_other = base.join("p2f_archive_preview_9999").join("sub");
        let clip_own = base.join("p2f_clip_4242_1");
        let clip_other = base.join("p2f_clip_9999_1");
        let keep_dir = base.join("unrelated_dir");
        std::fs::create_dir_all(&preview_own).unwrap();
        std::fs::create_dir_all(&preview_other).unwrap();
        std::fs::create_dir_all(&clip_own).unwrap();
        std::fs::create_dir_all(&clip_other).unwrap();
        std::fs::create_dir_all(&keep_dir).unwrap();
        std::fs::write(preview_own.join("tmp.txt"), b"x").unwrap();
        std::fs::write(preview_other.join("keep.txt"), b"z").unwrap();
        std::fs::write(clip_own.join("c.txt"), b"y").unwrap();

        cleanup_p2f_temp_dirs_in(&base, 4242);

        assert!(!base.join("p2f_archive_preview_4242").exists());
        assert!(base.join("p2f_archive_preview_9999").exists());
        assert!(!clip_own.exists());
        assert!(clip_other.exists());
        assert!(keep_dir.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_cleanup_stale_p2f_temp_dirs_in() {
        use p2f_lib::fs::cleanup_stale_p2f_temp_dirs_in;
        use std::env::temp_dir;

        let base = temp_dir().join("p2f_cleanup_stale_test");
        let _ = std::fs::remove_dir_all(&base);

        let stale_preview = base.join("p2f_archive_preview_1111").join("sub");
        let stale_clip = base.join("p2f_clip_1111_1");
        let stale_stage = base.join("p2f_add_stage_1111_2");
        let legacy_preview = base.join("p2f_archive_preview");
        let alive_preview = base.join("p2f_archive_preview_2222");
        let alive_clip = base.join("p2f_clip_2222_3");
        let unrelated = base.join("p2f_unrelated");

        for p in [
            &stale_preview,
            &stale_clip,
            &stale_stage,
            &legacy_preview,
            &alive_preview,
            &alive_clip,
            &unrelated,
        ] {
            std::fs::create_dir_all(p).unwrap();
        }

        cleanup_stale_p2f_temp_dirs_in(&base, |pid| pid == 2222);

        assert!(!base.join("p2f_archive_preview_1111").exists());
        assert!(!stale_clip.exists());
        assert!(!stale_stage.exists());
        assert!(!legacy_preview.exists());
        assert!(alive_preview.exists());
        assert!(alive_clip.exists());
        assert!(unrelated.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_archive_special_filenames_dash_and_at() {
        use p2f_lib::fs::{
            ArchiveLocation, ArchiveOutcome, compress_to_archive, compress_to_zip,
            delete_from_archive, extract_archive, extract_archive_items_to_temp,
            list_archive_raw_entries,
        };
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

        let base = temp_dir().join("p2f_special_filenames_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let out_zip = base.join("out_zip");
        let out_partial = base.join("out_partial");
        let out_tgz = base.join("out_tgz");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join("-dash.txt"), b"dash-body").unwrap();
        std::fs::write(src_dir.join("@at.txt"), b"at-body").unwrap();

        let names = vec!["-dash.txt".to_string(), "@at.txt".to_string()];
        let cancel = AtomicBool::new(false);

        // ZIP 経路（7z 導入環境は 7z.exe、未導入環境は tar.exe）
        let zip_path = base.join("special.zip");
        assert_eq!(
            compress_to_zip(&src_dir, &names, &zip_path, &cancel, &mut |_| {}).unwrap(),
            ArchiveOutcome::Completed
        );
        let raw_entries = list_archive_raw_entries(&zip_path).unwrap();
        assert!(raw_entries.iter().any(|e| e.path == "-dash.txt"));
        assert!(raw_entries.iter().any(|e| e.path == "@at.txt"));

        assert_eq!(
            extract_archive(&zip_path, &out_zip, &cancel, &mut |_| {}).unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            std::fs::read(out_zip.join("-dash.txt")).unwrap(),
            b"dash-body"
        );
        assert_eq!(std::fs::read(out_zip.join("@at.txt")).unwrap(), b"at-body");

        assert_eq!(
            extract_archive_items_to_temp(
                &zip_path,
                &["@at.txt".to_string(), "-dash.txt".to_string()],
                &out_partial,
                &cancel,
                &mut |_| {},
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            std::fs::read(out_partial.join("-dash.txt")).unwrap(),
            b"dash-body"
        );
        assert_eq!(
            std::fs::read(out_partial.join("@at.txt")).unwrap(),
            b"at-body"
        );

        let loc = ArchiveLocation {
            archive_path: zip_path.clone(),
            inner_dir: String::new(),
        };
        assert_eq!(
            delete_from_archive(
                &loc.archive_path,
                &["@at.txt".to_string()],
                &cancel,
                &mut |_| {},
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );
        let after_del = list_archive_raw_entries(&zip_path).unwrap();
        assert!(!after_del.iter().any(|e| e.path == "@at.txt"));
        assert!(after_del.iter().any(|e| e.path == "-dash.txt"));

        // .tar.gz 経路（tar.exe 強制経路）
        let tgz_path = base.join("special.tar.gz");
        assert_eq!(
            compress_to_archive(&src_dir, &names, &tgz_path, &cancel, &mut |_| {}).unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            extract_archive(&tgz_path, &out_tgz, &cancel, &mut |_| {}).unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            std::fs::read(out_tgz.join("-dash.txt")).unwrap(),
            b"dash-body"
        );
        assert_eq!(std::fs::read(out_tgz.join("@at.txt")).unwrap(), b"at-body");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_encrypted_archive_fails_without_hanging() {
        use p2f_lib::fs::{
            ArchiveLocation, add_entries_to_archive, extract_archive, list_archive_raw_entries,
        };
        use std::env::temp_dir;
        use std::os::windows::process::CommandExt;
        use std::path::PathBuf;
        use std::process::{Command, Stdio};
        use std::sync::atomic::AtomicBool;

        let Some(exe_7z) = [
            PathBuf::from(r"C:\Program Files\7-Zip\7z.exe"),
            PathBuf::from(r"C:\Program Files (x86)\7-Zip\7z.exe"),
        ]
        .into_iter()
        .find(|p| p.is_file()) else {
            return;
        };

        let base = temp_dir().join("p2f_encrypted_archive_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let out_dir = base.join("out");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join("secret.txt"), b"top-secret").unwrap();
        std::fs::write(src_dir.join("extra.txt"), b"extra").unwrap();

        let enc_zip = base.join("enc.zip");
        let enc_7z = base.join("enc.7z");

        let st_zip = Command::new(&exe_7z)
            .current_dir(&src_dir)
            .args(["a", "-y", "-psecret123", "--"])
            .arg(&enc_zip)
            .arg("secret.txt")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status()
            .unwrap();
        assert!(st_zip.success());

        let st_7z = Command::new(&exe_7z)
            .current_dir(&src_dir)
            .args(["a", "-y", "-psecret123", "-mhe=on", "--"])
            .arg(&enc_7z)
            .arg("secret.txt")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status()
            .unwrap();
        assert!(st_7z.success());

        let cancel = AtomicBool::new(false);
        let err_zip = extract_archive(&enc_zip, &out_dir, &cancel, &mut |_| {}).unwrap_err();
        assert!(err_zip.contains("パスワード保護"));

        let err_7z_list = list_archive_raw_entries(&enc_7z).unwrap_err();
        assert!(err_7z_list.contains("パスワード保護"));

        let loc = ArchiveLocation {
            archive_path: enc_7z.clone(),
            inner_dir: String::new(),
        };
        let err_7z_add =
            add_entries_to_archive(&loc, &[src_dir.join("extra.txt")], &cancel, &mut |_| {})
                .unwrap_err();
        assert!(err_7z_add.contains("パスワード保護"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_archive_symlink_hardlink_and_non_ascii_datetime_rejected() {
        use p2f_lib::fs::archive::{parse_7z_slt_output, parse_tar_list_output};

        let symlink_slt = "\
Listing archive: sym.7z
----------
Path = evil_link
Folder = -
Size = 0
Mode = lrwxrwxrwx
Symbolic Link = C:\\Windows\\System32\\cmd.exe
";
        assert!(parse_7z_slt_output(symlink_slt).is_err());

        let hardlink_slt = "\
Listing archive: hard.7z
----------
Path = evil_hard
Folder = -
Size = 0
Hard Link = ..\\secret.txt
";
        assert!(parse_7z_slt_output(hardlink_slt).is_err());

        let tar_symlink =
            "lrwxrwxrwx  0 0      0           0 11 28 11:20 evil -> ../../etc/passwd\n";
        assert!(parse_tar_list_output(tar_symlink).is_err());

        let tar_hardlink =
            "hrw-rw-rw-  0 0      0           0 11 28 11:20 hlink link to target.txt\n";
        assert!(parse_tar_list_output(tar_hardlink).is_err());

        let tar_normal = "\
-rw-rw-rw-  0 0      0          12 11 28 11:20 a b.txt
drwxrwxrwx  0 0      0           0 11 28 11:20 sub dir/
";
        let tar_entries = parse_tar_list_output(tar_normal).expect("normal tar");
        assert_eq!(tar_entries.len(), 2);
        assert_eq!(tar_entries[0].path, "a b.txt");
        assert_eq!(tar_entries[0].size, 12);
        assert!(!tar_entries[0].is_dir);
        assert_eq!(tar_entries[1].path, "sub dir");
        assert!(tar_entries[1].is_dir);

        // 非ASCIIが16バイト境界を跨ぐModifiedでもパニックしない
        let non_ascii_dt_slt = "\
Listing archive: dt.7z
----------
Path = note.txt
Folder = -
Size = 4
Modified = 2026-11-28 11:あ
";
        let dt_entries = parse_7z_slt_output(non_ascii_dt_slt).expect("non-ascii dt");
        assert_eq!(dt_entries.len(), 1);
        assert_eq!(dt_entries[0].modified_str, "");
    }

    #[test]
    fn test_junction_copy_non_recursive_and_verbatim_same_file_guard() {
        use p2f_lib::fs::{ConflictAction, TransferSession};
        use std::env::temp_dir;
        use std::os::windows::process::CommandExt;
        use std::path::PathBuf;
        use std::process::{Command, Stdio};

        let base = temp_dir().join("p2f_sec02_bug01_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        let target_dir = base.join("target");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();
        std::fs::write(target_dir.join("keep.txt"), b"keep_data").unwrap();

        // \\?\ プレフィックス付き同一ファイルへの上書きコピー拒否（0バイト破壊防止）
        let file_a = src_dir.join("same.txt");
        std::fs::write(&file_a, b"important_content").unwrap();
        let verbatim_file = PathBuf::from(format!(r"\\?\{}", file_a.display()));
        let mut session = TransferSession::new();
        let same_res = copy_entry_for_test(&verbatim_file, &src_dir, &mut session, &mut |_, _| {
            ConflictAction::Overwrite
        });
        assert!(same_res.is_err());
        assert_eq!(std::fs::read(&file_a).unwrap(), b"important_content");

        // 循環・外部ジャンクションのコピー非再帰ガード
        let junction = src_dir.join("junc");
        let status = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                &junction.to_string_lossy(),
                &target_dir.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status()
            .unwrap();
        assert!(status.success());

        let junc_res = copy_entry_for_test(&junction, &dst_dir, &mut session, &mut |_, _| {
            ConflictAction::Overwrite
        });
        assert!(junc_res.is_err());
        assert!(!dst_dir.join("junc").exists());
        assert_eq!(
            std::fs::read(target_dir.join("keep.txt")).unwrap(),
            b"keep_data"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_replace_file_safely_preserves_original_on_failure_and_invalid_names() {
        use p2f_lib::fs::{
            create_empty_file, create_folder, rename_entry, replace_file_safely,
            validate_archive_entry_name, validate_local_entry_name,
        };
        use std::env::temp_dir;

        let base = temp_dir().join("p2f_bug02_sec03_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        // replace_file_safely 失敗時に既存ターゲットが無傷で残る（dst がディレクトリ等で失敗するケース）
        let tmp_src = base.join("new.zip");
        std::fs::write(&tmp_src, b"new_zip").unwrap();
        let existing_file = base.join("orig.zip");
        std::fs::write(&existing_file, b"orig_zip").unwrap();
        let missing_src = base.join("missing.zip");
        assert!(replace_file_safely(&missing_src, &existing_file).is_err());
        assert_eq!(std::fs::read(&existing_file).unwrap(), b"orig_zip");

        // 正常置換も確認
        replace_file_safely(&tmp_src, &existing_file).unwrap();
        assert_eq!(std::fs::read(&existing_file).unwrap(), b"new_zip");

        // 不正ファイル名拒否
        for bad in [
            "",
            "   ",
            ".",
            "..",
            "..\\evil",
            "sub/evil",
            "C:\\evil",
            "CON",
            "con.txt",
            "LPT1",
            "foo.",
            "a*b",
            "a?b",
            "bad\x01name",
        ] {
            assert!(
                validate_local_entry_name(bad).is_err(),
                "local should reject {bad:?}"
            );
            assert!(
                validate_archive_entry_name(bad).is_err(),
                "archive should reject {bad:?}"
            );
            assert!(create_folder(&base, bad).is_err());
            assert!(create_empty_file(&base, bad).is_err());
            assert!(rename_entry(&existing_file, bad).is_err());
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_case_only_rename_empty_dir_transfer_and_preview_root_guard() {
        use p2f_lib::fs::archive::list_archive_directory;
        use p2f_lib::fs::{
            ArchiveLocation, ArchiveOutcome, ConflictAction, TransferSession, archive_preview_root,
            compress_to_archive, is_under_archive_preview_root, move_entry_with_progress,
            rename_entry, rename_in_archive,
        };
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

        let base = temp_dir().join("p2f_phase3_bug_test");
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("work");
        std::fs::create_dir_all(&dir).unwrap();

        // ローカル 大文字・小文字のみのリネーム
        let f_lower = dir.join("readme.txt");
        std::fs::write(&f_lower, b"hello").unwrap();
        let f_upper = rename_entry(&f_lower, "README.txt").unwrap();
        assert_eq!(f_upper.file_name().unwrap().to_string_lossy(), "README.txt");

        // 書庫内 大文字・小文字のみのリネーム
        let zip_path = base.join("case.zip");
        let cancel = AtomicBool::new(false);
        assert_eq!(
            compress_to_archive(
                &dir,
                &["README.txt".to_string()],
                &zip_path,
                &cancel,
                &mut |_| {}
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );
        let loc = ArchiveLocation {
            archive_path: zip_path.clone(),
            inner_dir: String::new(),
        };
        rename_in_archive(&loc, "README.txt", "readme.txt").unwrap();
        let arc_entries = list_archive_directory(&loc).unwrap();
        assert!(arc_entries.iter().any(|e| e.name == "readme.txt"));

        // 空フォルダを既存空フォルダへ転送したときの完了カウント
        let empty_src = base.join("empty_src").join("sub");
        let empty_dst_root = base.join("empty_dst");
        std::fs::create_dir_all(&empty_src).unwrap();
        std::fs::create_dir_all(empty_dst_root.join("sub")).unwrap();
        let mut session = TransferSession::new();
        let stats = copy_entry_for_test(&empty_src, &empty_dst_root, &mut session, &mut |_, _| {
            ConflictAction::Overwrite
        })
        .unwrap();
        assert_eq!(stats.completed_items, 1);

        // 同ドライブフォルダ移動で配下ファイル数・バイト数が進捗へ反映される
        let move_src = base.join("move_src").join("pack");
        let move_dst = base.join("move_dst");
        std::fs::create_dir_all(&move_src).unwrap();
        std::fs::create_dir_all(&move_dst).unwrap();
        std::fs::write(move_src.join("a.bin"), vec![1u8; 100]).unwrap();
        std::fs::write(move_src.join("b.bin"), vec![2u8; 200]).unwrap();
        let mut reported_bytes = 0u64;
        let mut reported_items = 0usize;
        let move_stats = move_entry_with_progress(
            &move_src,
            &move_dst,
            &mut session,
            &cancel,
            &mut |_, _| ConflictAction::Overwrite,
            &mut |_, db, di| {
                reported_bytes += db;
                reported_items += di;
            },
        )
        .unwrap();
        assert_eq!(move_stats.completed_items, 3);
        assert_eq!(reported_items, 3);
        assert_eq!(reported_bytes, 300);

        // 入れ子書庫一時展開ルート判定
        let nested = archive_preview_root().join("abc123").join("inner.zip");
        assert!(is_under_archive_preview_root(&nested));
        assert!(!is_under_archive_preview_root(&zip_path));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_overwrite_copy_cancel_preserves_existing_file() {
        use p2f_lib::fs::{ConflictAction, TransferSession, copy_entry_with_progress};
        use std::env::temp_dir;
        use std::sync::atomic::{AtomicBool, Ordering};

        let base = temp_dir().join("p2f_overwrite_cancel_preserve_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let src_file = src_dir.join("target.bin");
        let dst_file = dst_dir.join("target.bin");
        std::fs::write(&src_file, vec![0xAAu8; 1024 * 1024 + 128]).unwrap();
        std::fs::write(&dst_file, b"original-important-data").unwrap();

        let cancel = AtomicBool::new(false);
        let mut session = TransferSession::new();
        let mut chunks_seen = 0usize;
        let stats = copy_entry_with_progress(
            &src_file,
            &dst_dir,
            &mut session,
            &cancel,
            &mut |_, _| ConflictAction::Overwrite,
            &mut |_, db, _| {
                if db > 0 {
                    chunks_seen += 1;
                    cancel.store(true, Ordering::SeqCst);
                }
            },
        )
        .unwrap();

        assert!(stats.cancelled);
        assert_eq!(chunks_seen, 1);
        assert_eq!(
            std::fs::read(&dst_file).unwrap(),
            b"original-important-data"
        );
        // 一時ファイルが残留していないことも確認
        let leftovers: Vec<_> = std::fs::read_dir(&dst_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(leftovers.len(), 1);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_readonly_permanent_delete_and_reserved_name_spaces() {
        use p2f_lib::fs::{
            create_empty_file, delete_permanently_with_progress, validate_archive_entry_name,
            validate_local_entry_name,
        };
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

        let base = temp_dir().join("p2f_phase1_ops_security_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        // 読み取り専用ファイルの完全削除が成功する
        let ro_file = base.join("readonly.txt");
        std::fs::write(&ro_file, b"protected").unwrap();
        let mut perms = std::fs::metadata(&ro_file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&ro_file, perms).unwrap();

        let cancel = AtomicBool::new(false);
        assert!(delete_permanently_with_progress(&ro_file, &cancel, &mut |_, _, _| {}).unwrap());
        assert!(!ro_file.exists());

        // create_empty_file は既存ファイルを破壊せずエラーを返す
        let existing = base.join("keep.txt");
        std::fs::write(&existing, b"keep-body").unwrap();
        assert!(create_empty_file(&base, "keep.txt").is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep-body");

        // ドット前空白付き Windows 予約名を拒否する
        for bad in ["CON .txt", "nul   .log", "COM1 .dat", "LPT9  .bin"] {
            assert!(
                validate_local_entry_name(bad).is_err(),
                "local should reject {bad:?}"
            );
            assert!(
                validate_archive_entry_name(bad).is_err(),
                "archive should reject {bad:?}"
            );
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_phase2_tar_special_item_extract_rename_at_and_system32() {
        use p2f_lib::fs::{
            ArchiveLocation, ArchiveOutcome, compress_to_archive, extract_archive_items_to_temp,
            list_archive_raw_entries, rename_in_archive, system32_dir,
        };
        use std::env::temp_dir;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        use std::sync::atomic::AtomicBool;

        // system32_dir が絶対パスで tar.exe を指す
        let sys32 = system32_dir();
        assert!(sys32.is_absolute());
        assert!(sys32.join("tar.exe").is_file());

        let base = temp_dir().join("p2f_phase2_tar_and_at_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let out_tgz_partial = base.join("out_tgz_partial");
        let out_nodot_partial = base.join("out_nodot_partial");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join("-dash.txt"), b"dash-tar").unwrap();
        std::fs::write(src_dir.join("@at.txt"), b"at-tar").unwrap();
        std::fs::write(src_dir.join("normal.txt"), b"normal-body").unwrap();

        let cancel = AtomicBool::new(false);

        // .tar.gz 経路（tar.exe）で -dash.txt / @at.txt の個別抽出が成功する
        let tgz_path = base.join("special.tar.gz");
        assert_eq!(
            compress_to_archive(
                &src_dir,
                &["-dash.txt".to_string(), "@at.txt".to_string()],
                &tgz_path,
                &cancel,
                &mut |_| {}
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            extract_archive_items_to_temp(
                &tgz_path,
                &["-dash.txt".to_string(), "@at.txt".to_string()],
                &out_tgz_partial,
                &cancel,
                &mut |_| {}
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            std::fs::read(out_tgz_partial.join("-dash.txt")).unwrap(),
            b"dash-tar"
        );
        assert_eq!(
            std::fs::read(out_tgz_partial.join("@at.txt")).unwrap(),
            b"at-tar"
        );

        // tar.exe 経路でグロブ文字を含む個別抽出は拒否される
        assert!(
            extract_archive_items_to_temp(
                &tgz_path,
                &["[a-z].txt".to_string()],
                &out_tgz_partial,
                &cancel,
                &mut |_| {}
            )
            .is_err()
        );

        // "./" プレフィックスなしで格納された .tar.gz の "-dash.txt" も個別抽出できる（BUG-04 回帰）
        let nodot_tgz = base.join("nodot.tar.gz");
        let st = Command::new(sys32.join("tar.exe"))
            .args(["-a", "-c", "-f"])
            .arg(&nodot_tgz)
            .arg("-C")
            .arg(&src_dir)
            .args(["--", "-dash.txt"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status()
            .unwrap();
        assert!(st.success());
        assert_eq!(
            extract_archive_items_to_temp(
                &nodot_tgz,
                &["-dash.txt".to_string()],
                &out_nodot_partial,
                &cancel,
                &mut |_| {}
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            std::fs::read(out_nodot_partial.join("-dash.txt")).unwrap(),
            b"dash-tar"
        );

        // @at.txt の rename_in_archive（相互リネームおよび不正 old_rel 拒否）
        let zip_path = base.join("rename_at.zip");
        assert_eq!(
            compress_to_archive(
                &src_dir,
                &["@at.txt".to_string(), "normal.txt".to_string()],
                &zip_path,
                &cancel,
                &mut |_| {}
            )
            .unwrap(),
            ArchiveOutcome::Completed
        );
        let loc = ArchiveLocation {
            archive_path: zip_path.clone(),
            inner_dir: String::new(),
        };
        rename_in_archive(&loc, "@at.txt", "renamed_from_at.txt").unwrap();
        rename_in_archive(&loc, "normal.txt", "@renamed_to_at.txt").unwrap();
        assert!(rename_in_archive(&loc, "../evil.txt", "safe.txt").is_err());

        let entries = list_archive_raw_entries(&zip_path).unwrap();
        assert!(entries.iter().any(|e| e.path == "renamed_from_at.txt"));
        assert!(entries.iter().any(|e| e.path == "@renamed_to_at.txt"));
        assert!(!entries.iter().any(|e| e.path == "@at.txt"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_phase3_dst_junction_rejected_and_temp_cleanup_safe_on_junction() {
        use p2f_lib::fs::{ConflictAction, TransferSession, cleanup_p2f_temp_dirs_in};
        use std::env::temp_dir;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        let base = temp_dir().join("p2f_phase3_dst_junction_test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        let victim_dir = base.join("victim");
        let temp_sim = base.join("temp_sim");
        std::fs::create_dir_all(src_dir.join("pack")).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();
        std::fs::create_dir_all(&victim_dir).unwrap();
        std::fs::create_dir_all(&temp_sim).unwrap();

        std::fs::write(src_dir.join("pack").join("injected.txt"), b"attack").unwrap();
        std::fs::write(src_dir.join("solo.txt"), b"solo").unwrap();
        std::fs::write(victim_dir.join("keep.txt"), b"victim-intact").unwrap();

        // 転送先にジャンクション "pack" と "solo.txt"（ディレクトリジャンクション）を作成
        let dst_pack_junc = dst_dir.join("pack");
        let st1 = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                &dst_pack_junc.to_string_lossy(),
                &victim_dir.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status()
            .unwrap();
        assert!(st1.success());

        let dst_file_junc = dst_dir.join("solo.txt");
        let st2 = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                &dst_file_junc.to_string_lossy(),
                &victim_dir.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status()
            .unwrap();
        assert!(st2.success());

        // フォルダコピー・移動ともに既存ジャンクションへの統合を拒否する
        let mut session = TransferSession::new();
        assert!(
            copy_entry_for_test(
                &src_dir.join("pack"),
                &dst_dir,
                &mut session,
                &mut |_, _| { ConflictAction::Overwrite }
            )
            .is_err()
        );
        assert!(
            move_entry_for_test(
                &src_dir.join("pack"),
                &dst_dir,
                &mut session,
                &mut |_, _| { ConflictAction::Overwrite }
            )
            .is_err()
        );
        // ファイルコピー・移動ともに既存ジャンクションへの上書きを拒否する
        assert!(
            copy_entry_for_test(
                &src_dir.join("solo.txt"),
                &dst_dir,
                &mut session,
                &mut |_, _| ConflictAction::Overwrite
            )
            .is_err()
        );
        assert!(
            move_entry_for_test(
                &src_dir.join("solo.txt"),
                &dst_dir,
                &mut session,
                &mut |_, _| ConflictAction::Overwrite
            )
            .is_err()
        );

        // victim_dir に一切書き込まれていないことを確認
        assert!(!victim_dir.join("injected.txt").exists());
        assert_eq!(
            std::fs::read(victim_dir.join("keep.txt")).unwrap(),
            b"victim-intact"
        );
        assert!(src_dir.join("pack").exists());
        assert!(src_dir.join("solo.txt").exists());

        // 一時フォルダ清掃でジャンクションがあってもリンク先の中身を削除しない
        let preview_junc = temp_sim.join("p2f_archive_preview_8888");
        let st3 = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                &preview_junc.to_string_lossy(),
                &victim_dir.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status()
            .unwrap();
        assert!(st3.success());

        cleanup_p2f_temp_dirs_in(&temp_sim, 8888);
        assert!(std::fs::symlink_metadata(&preview_junc).is_err());
        assert_eq!(
            std::fs::read(victim_dir.join("keep.txt")).unwrap(),
            b"victim-intact"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_file_hash_and_tamper_detection_including_archive() {
        use p2f_lib::fs::{
            ArchiveOutcome, HashAlgorithm, HashOutcome, HashVerificationResult, TempDirGuard,
            cleanup_stale_p2f_temp_dirs_in, compress_to_archive, compute_file_hashes_with_progress,
            extract_archive_items_to_temp, verify_single_file_hash,
        };
        use std::env::temp_dir;
        use std::sync::atomic::AtomicBool;

        let base = temp_dir().join(format!("p2f_hash_integration_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let target = base.join("document.txt");
        std::fs::write(&target, b"abc").unwrap();

        let cancel = AtomicBool::new(false);
        let HashOutcome::Completed(orig_hashes) =
            compute_file_hashes_with_progress(&target, &cancel, &mut |_, _| {}).unwrap()
        else {
            panic!("expected completed hash");
        };
        assert_eq!(
            orig_hashes.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            verify_single_file_hash(&orig_hashes, &orig_hashes.sha256),
            HashVerificationResult::Matched {
                algorithm: HashAlgorithm::Sha256,
                target_name: None,
            }
        );

        // ZIP 圧縮後に書庫内ファイルを一時抽出してハッシュ一致を確認
        let zip_path = base.join("archive.zip");
        let comp = compress_to_archive(
            &base,
            &["document.txt".to_string()],
            &zip_path,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(comp, ArchiveOutcome::Completed);

        let guard = TempDirGuard::new_in(&base, "p2f_hash_extract").unwrap();
        let ext = extract_archive_items_to_temp(
            &zip_path,
            &["document.txt".to_string()],
            guard.path(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ext, ArchiveOutcome::Completed);

        let HashOutcome::Completed(arc_hashes) = compute_file_hashes_with_progress(
            &guard.path().join("document.txt"),
            &cancel,
            &mut |_, _| {},
        )
        .unwrap() else {
            panic!("expected completed archive file hash");
        };
        assert_eq!(arc_hashes, orig_hashes);
        drop(guard);

        // 1バイト改ざんすると全アルゴリズムで不一致となる
        std::fs::write(&target, b"abd").unwrap();
        let HashOutcome::Completed(tampered_hashes) =
            compute_file_hashes_with_progress(&target, &cancel, &mut |_, _| {}).unwrap()
        else {
            panic!("expected completed tampered hash");
        };
        assert_eq!(
            verify_single_file_hash(&tampered_hashes, &orig_hashes.sha256),
            HashVerificationResult::Mismatch {
                invalid_format: false,
            }
        );
        assert_eq!(
            verify_single_file_hash(&tampered_hashes, &orig_hashes.sha512),
            HashVerificationResult::Mismatch {
                invalid_format: false,
            }
        );
        assert_eq!(
            verify_single_file_hash(&tampered_hashes, &orig_hashes.sha1),
            HashVerificationResult::Mismatch {
                invalid_format: false,
            }
        );
        assert_eq!(
            verify_single_file_hash(&tampered_hashes, &orig_hashes.md5),
            HashVerificationResult::Mismatch {
                invalid_format: false,
            }
        );

        // 終了済み PID の p2f_hash_extract_ 一時フォルダが自動清掃されること
        let stale_dir = base.join("p2f_hash_extract_999999_1");
        std::fs::create_dir(&stale_dir).unwrap();
        cleanup_stale_p2f_temp_dirs_in(&base, |_| false);
        assert!(!stale_dir.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_v103_archive_guards_and_cancellable_ops() {
        use p2f_lib::fs::{
            ArchiveOutcome, DirectoryLoadError, compress_to_archive,
            create_empty_file_in_archive_cancellable, create_folder_in_archive_cancellable,
            list_directory_detailed_cancellable, parse_archive_location,
            rename_in_archive_cancellable,
        };
        use std::sync::atomic::AtomicBool;

        let base = std::env::temp_dir().join(format!(
            "p2f_v103_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let src_dir = base.join("src");
        let sub_dir = src_dir.join("folder");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::write(sub_dir.join("hello.txt"), b"hello").unwrap();

        let no_cancel = AtomicBool::new(false);
        let pre_cancel = AtomicBool::new(true);

        // 1. compress_to_archive: 圧縮対象フォルダ自身配下への出力書庫を拒否
        let self_dst = sub_dir.join("inside.zip");
        let self_res = compress_to_archive(
            &src_dir,
            &["folder".to_string()],
            &self_dst,
            &no_cancel,
            &mut |_| {},
        );
        assert!(self_res.is_err());

        // 2. 正常に ZIP を作成
        let arc_path = base.join("sample.zip");
        let ok_res = compress_to_archive(
            &src_dir,
            &["folder".to_string()],
            &arc_path,
            &no_cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ok_res, ArchiveOutcome::Completed);

        // 3. list_directory_detailed_cancellable の書庫一覧取得へキャンセルが伝播する
        let cancelled_list = list_directory_detailed_cancellable(&arc_path, &pre_cancel);
        assert!(matches!(cancelled_list, Err(DirectoryLoadError::Cancelled)));

        // 4. 書庫内リネーム・新規作成のキャンセル版が事前キャンセル時に Cancelled を返す
        let loc = parse_archive_location(&arc_path).unwrap();
        assert_eq!(
            rename_in_archive_cancellable(&loc, "folder", "folder2", &pre_cancel, &mut |_| {})
                .unwrap(),
            ArchiveOutcome::Cancelled
        );
        assert_eq!(
            create_folder_in_archive_cancellable(&loc, "new_dir", &pre_cancel, &mut |_| {})
                .unwrap(),
            ArchiveOutcome::Cancelled
        );
        assert_eq!(
            create_empty_file_in_archive_cancellable(&loc, "new.txt", &pre_cancel, &mut |_| {})
                .unwrap(),
            ArchiveOutcome::Cancelled
        );

        // 5. 通常実行（キャンセルなし）で作成・リネームが成功する
        assert_eq!(
            create_folder_in_archive_cancellable(&loc, "new_dir", &no_cancel, &mut |_| {}).unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            create_empty_file_in_archive_cancellable(&loc, "new.txt", &no_cancel, &mut |_| {})
                .unwrap(),
            ArchiveOutcome::Completed
        );
        assert_eq!(
            rename_in_archive_cancellable(&loc, "new.txt", "renamed.txt", &no_cancel, &mut |_| {})
                .unwrap(),
            ArchiveOutcome::Completed
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
