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
        ArchiveLocation, ArchiveOutcome, compress_to_archive, compress_to_zip, delete_from_archive,
        extract_archive, extract_archive_items_to_temp, list_archive_raw_entries,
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
fn test_v103_archive_guards_and_cancellable_ops() {
    use p2f_lib::fs::{
        ArchiveOutcome, DirectoryLoadError, compress_to_archive,
        create_empty_file_in_archive_cancellable, create_folder_in_archive_cancellable,
        list_directory_detailed_cancellable, parse_archive_location, rename_in_archive_cancellable,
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
        rename_in_archive_cancellable(&loc, "folder", "folder2", &pre_cancel, &mut |_| {}).unwrap(),
        ArchiveOutcome::Cancelled
    );
    assert_eq!(
        create_folder_in_archive_cancellable(&loc, "new_dir", &pre_cancel, &mut |_| {}).unwrap(),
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
        create_empty_file_in_archive_cancellable(&loc, "new.txt", &no_cancel, &mut |_| {}).unwrap(),
        ArchiveOutcome::Completed
    );
    assert_eq!(
        rename_in_archive_cancellable(&loc, "new.txt", "renamed.txt", &no_cancel, &mut |_| {})
            .unwrap(),
        ArchiveOutcome::Completed
    );

    let _ = std::fs::remove_dir_all(&base);
}
