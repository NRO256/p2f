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

    let resolved = resolve_shortcut_target(&lnk_path).and_then(|p| std::fs::canonicalize(p).ok());
    let expected = std::fs::canonicalize(&target_dir).ok();
    assert_eq!(resolved, expected);

    let _ = std::fs::remove_dir_all(&base_dir);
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
    let filtered_upper = build_visible_entries(&entries, true, Some("REPORT"), SortKey::Name, true);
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
    let filtered_names: Vec<&str> = filtered_no_hidden.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(filtered_names, vec!["a_large.md", "z_small.txt"]);

    // show_hidden = true + キーワード絞り込み
    let filtered_with_hidden =
        build_visible_entries(&base_entries, true, Some("secret"), SortKey::Name, true);
    assert_eq!(filtered_with_hidden.len(), 1);
    assert_eq!(filtered_with_hidden[0].name, ".secret.rs");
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
