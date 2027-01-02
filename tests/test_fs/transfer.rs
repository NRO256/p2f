use super::{copy_entry_for_test, move_entry_for_test};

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
fn test_case_only_rename_empty_dir_transfer_and_preview_root_guard() {
    use p2f_lib::fs::archive::list_archive_directory;
    use p2f_lib::fs::{
        ArchiveLocation, ArchiveOutcome, ConflictAction, TransferSession, archive_preview_root,
        compress_to_archive, is_under_archive_preview_root, move_entry_with_progress, rename_entry,
        rename_in_archive,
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
