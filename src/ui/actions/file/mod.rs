mod delete;
mod edit;
mod inspect;

use std::path::Path;

use super::super::helpers::show_error_dialog;
use super::{WriteBlockReason, check_path_writable};

pub(crate) use delete::action_delete;
pub(crate) use edit::{action_new_file, action_new_folder, action_rename};
pub(crate) use inspect::{
    action_properties, action_run_as_admin, action_show_file_hashes, action_show_selection_info,
};

pub(super) fn ensure_writable_target(path: &Path, err_title: &str) -> bool {
    match check_path_writable(path) {
        Ok(()) => true,
        Err(WriteBlockReason::VirtualNetwork) => {
            show_error_dialog(
                err_title,
                "ネットワーク一覧やサーバー一覧ではこの操作は実行できません。共有フォルダを開いてから操作してください。",
            );
            false
        }
        Err(WriteBlockReason::NestedArchivePreview) => {
            show_error_dialog(
                err_title,
                "入れ子書庫（一時展開先）は読み取り専用のため変更できません。",
            );
            false
        }
    }
}

pub(super) fn ensure_not_nested_archive_preview(path: &Path, err_title: &str) -> bool {
    if crate::fs::is_under_archive_preview_root(path) {
        show_error_dialog(
            err_title,
            "入れ子書庫（一時展開先）は読み取り専用のため変更できません。",
        );
        return false;
    }
    true
}
