#[path = "test_fs/archive.rs"]
mod archive;
#[path = "test_fs/basic_ops.rs"]
mod basic_ops;
#[path = "test_fs/security.rs"]
mod security;
#[path = "test_fs/transfer.rs"]
mod transfer;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use p2f_lib::fs::{ConflictAction, TransferSession, TransferStats};

fn copy_entry_for_test<F>(
    src: &Path,
    dst_dir: &Path,
    session: &mut TransferSession,
    on_conflict: &mut F,
) -> Result<TransferStats, String>
where
    F: FnMut(&Path, &Path) -> ConflictAction,
{
    let cancel = AtomicBool::new(false);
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
    src: &Path,
    dst_dir: &Path,
    session: &mut TransferSession,
    on_conflict: &mut F,
) -> Result<TransferStats, String>
where
    F: FnMut(&Path, &Path) -> ConflictAction,
{
    let cancel = AtomicBool::new(false);
    p2f_lib::fs::move_entry_with_progress(
        src,
        dst_dir,
        session,
        &cancel,
        on_conflict,
        &mut |_, _, _| {},
    )
}
