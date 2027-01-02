use super::{copy_entry_for_test, move_entry_for_test};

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

    let tar_symlink = "lrwxrwxrwx  0 0      0           0 11 28 11:20 evil -> ../../etc/passwd\n";
    assert!(parse_tar_list_output(tar_symlink).is_err());

    let tar_hardlink = "hrw-rw-rw-  0 0      0           0 11 28 11:20 hlink link to target.txt\n";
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
            &mut |_, _| { ConflictAction::Overwrite }
        )
        .is_err()
    );
    assert!(
        move_entry_for_test(
            &src_dir.join("solo.txt"),
            &dst_dir,
            &mut session,
            &mut |_, _| { ConflictAction::Overwrite }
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
