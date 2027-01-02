mod archive;
mod archive_transfer;
mod clipboard;
mod file;
mod navigation;
mod system;
mod transfer;

use std::path::{Path, PathBuf};

use super::dialogs::ProgressReporter;
use super::ffi::HWND;
use super::state::{with_state, with_state_mut};
use crate::fs;

pub(crate) use archive::{action_open_archive_file, action_zip_compress, action_zip_extract};
pub(crate) use clipboard::{
    action_accept_dropped_files, action_clipboard_copy, action_copy_full_paths, action_paste,
    action_select_all,
};
pub(crate) use file::{
    action_delete, action_new_file, action_new_folder, action_properties, action_rename,
    action_run_as_admin, action_show_file_hashes, action_show_selection_info,
};
pub(crate) use navigation::{
    action_add_bookmark, action_clear_filter_if_active, action_click_column_sort,
    action_delete_bookmark, action_filter_folder, action_focus_address, action_go_back,
    action_go_desktop, action_go_forward, action_go_network, action_go_parent,
    action_go_user_profile, action_jump_bookmark, action_refresh, action_remove_current_bookmark,
    action_set_sort, action_set_sort_asc, action_swap_panes, action_switch_drive,
    action_sync_opposite_pane, action_toggle_mark_item, action_toggle_show_hidden,
    load_startup_network_pane, navigate_pane_to, open_approved_network_shortcut_target,
};
pub(crate) use system::{
    action_open_cmd, action_open_portal, action_open_powershell, action_open_releases,
    action_power_lock, action_power_restart, action_power_shutdown, action_power_sign_out,
    action_power_suspend, action_show_about, action_show_shortcuts, action_toggle_completion_sound,
};
pub(crate) use transfer::{action_toggle_confirm_transfer, action_transfer_to_opposite};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WriteBlockReason {
    VirtualNetwork,
    NestedArchivePreview,
}

/// 単一パスに対する書き込み可否を純粋に判定する。
/// 入れ子書庫でのコピー許可／切り取り拒否や操作固有のエラー文言は呼び出し側で制御する。
pub(super) fn check_path_writable(path: &Path) -> Result<(), WriteBlockReason> {
    if fs::is_virtual_network_path(path) {
        Err(WriteBlockReason::VirtualNetwork)
    } else if fs::is_under_archive_preview_root(path) {
        Err(WriteBlockReason::NestedArchivePreview)
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ArchiveTaskResult {
    Completed,
    Cancelled,
    Failed(String),
    DialogFailed,
}

/// 書庫処理ダイアログの戻り値を分類する。
/// `None`（ダイアログ起動失敗等）を無条件にキャンセルへ丸めず、呼び出し側の契約に応じて扱う。
pub(super) fn classify_archive_task_result(
    res: Option<Result<fs::ArchiveOutcome, String>>,
) -> ArchiveTaskResult {
    match res {
        Some(Ok(fs::ArchiveOutcome::Completed)) => ArchiveTaskResult::Completed,
        Some(Ok(fs::ArchiveOutcome::Cancelled)) => ArchiveTaskResult::Cancelled,
        Some(Err(e)) => ArchiveTaskResult::Failed(e),
        None => ArchiveTaskResult::DialogFailed,
    }
}

pub(super) fn selected_single_entry(require_file: bool) -> Option<(HWND, PathBuf, String, bool)> {
    with_state(|state| {
        let entries = state.active_pane().get_actionable_selected_entries();
        if entries.len() == 1 && (!require_file || !entries[0].is_dir) {
            let e = entries[0];
            Some((state.hwnd_main, e.path.clone(), e.name.clone(), e.is_dir))
        } else {
            None
        }
    })
    .flatten()
}

pub(super) struct ProgressTotals {
    est_count: usize,
    est_bytes: u64,
    est_bytes_str: String,
}

impl ProgressTotals {
    pub(super) fn from_paths(paths: &[PathBuf], cancel: &std::sync::atomic::AtomicBool) -> Self {
        let (est_count, est_bytes) = fs::estimate_operation_totals(paths, cancel, 100_000);
        Self {
            est_count,
            est_bytes,
            est_bytes_str: fs::format_size(est_bytes),
        }
    }

    pub(super) fn report(
        &self,
        reporter: &ProgressReporter,
        verb: &str,
        item_name: &str,
        done_items: usize,
        done_bytes: u64,
    ) {
        let summary = if self.est_bytes > 0 {
            format!(
                "{done_items} / {} 件 ({} / {})",
                self.est_count.max(done_items),
                fs::format_size(done_bytes.min(self.est_bytes)),
                self.est_bytes_str,
            )
        } else {
            format!("{done_items} / {} 件", self.est_count.max(done_items))
        };
        let cur = if self.est_bytes > 0 {
            done_bytes
        } else {
            done_items as u64
        };
        let tot = if self.est_bytes > 0 {
            self.est_bytes
        } else {
            self.est_count.max(1) as u64
        };
        reporter.update(&format!("{verb}: {item_name}"), &summary, cur, tot);
    }
}

/// 操作によって変更・消滅・上書きされた外部パス群を踏まえ、
/// 反対ペインの再読み込みが必要かを I/O レスの字句比較で判定する。
pub(super) fn should_refresh_opposite_pane(
    active_path: &Path,
    opp_path: &Path,
    active_archive_path: Option<&Path>,
    affected_paths: &[PathBuf],
) -> bool {
    if fs::is_virtual_network_path(opp_path) {
        return false;
    }

    if fs::paths_equal_ignore_case(active_path, opp_path) {
        return true;
    }

    if let Some(active_arc) = active_archive_path {
        if fs::is_same_or_descendant_lexical(active_arc, opp_path) {
            return true;
        }
        if active_arc
            .parent()
            .is_some_and(|p| fs::paths_equal_ignore_case(p, opp_path))
        {
            return true;
        }
    }

    for affected in affected_paths {
        if affected
            .parent()
            .is_some_and(|p| fs::paths_equal_ignore_case(p, opp_path))
        {
            return true;
        }
        if fs::is_same_or_descendant_lexical(affected, opp_path) {
            return true;
        }
    }

    false
}

/// 現在のパスが消滅した場合に、仮想ネットワークへ遡らず最初に読み込み可能な実在親パスを探索する。
fn resolve_fallback_parent_with<T, E, F>(start_path: &Path, mut try_load: F) -> Option<(PathBuf, T)>
where
    F: FnMut(&Path) -> Result<T, E>,
{
    let mut cur = start_path.to_path_buf();
    while let Some(parent) = fs::logical_parent_path(&cur) {
        if fs::paths_equal_ignore_case(&parent, &cur) || fs::is_virtual_network_path(&parent) {
            break;
        }
        if let Ok(loaded) = try_load(&parent) {
            return Some((parent, loaded));
        }
        cur = parent;
    }
    None
}

pub(super) fn refresh_pane_with_parent_fallback(pane: &mut super::pane::Pane) {
    if pane.refresh().is_ok() {
        return;
    }
    if let Some((parent, entries)) =
        resolve_fallback_parent_with(&pane.current_path, fs::list_directory)
    {
        let disk_space = fs::query_disk_space(&parent);
        pane.apply_loaded_directory(&parent, entries, disk_space, false);
    }
}

pub(super) fn refresh_panes_with_affected(
    target_select_name: Option<&str>,
    affected_paths: &[PathBuf],
) {
    with_state_mut(|state| {
        if let Some(target) = target_select_name {
            state.active_pane_mut().last_entered_dir_name = Some(target.to_string());
        }
        let _ = state.active_pane_mut().refresh();

        let active_path = state.active_pane().current_path.clone();
        let opp_path = state.opposite_pane().current_path.clone();
        let active_arc = fs::parse_archive_location(&active_path).map(|loc| loc.archive_path);

        if should_refresh_opposite_pane(
            &active_path,
            &opp_path,
            active_arc.as_deref(),
            affected_paths,
        ) {
            refresh_pane_with_parent_fallback(state.opposite_pane_mut());
        }

        state.update_title_and_status();
    });
}

pub(super) fn refresh_both_if_same(target_select_name: Option<&str>) {
    refresh_panes_with_affected(target_select_name, &[]);
}

#[cfg(test)]
mod tests {
    use super::{resolve_fallback_parent_with, should_refresh_opposite_pane};
    use std::path::{Path, PathBuf};

    #[test]
    fn test_should_refresh_opposite_pane_for_cut_paste_and_related_ops() {
        // 1. 通常の異フォルダ間切り取り貼り付け（親一致・大小文字差・末尾区切り差）
        assert!(should_refresh_opposite_pane(
            Path::new(r"C:\DirB"),
            Path::new(r"c:\dira\"),
            None,
            &[PathBuf::from(r"C:\DirA\file.txt")],
        ));

        // 2. コピー貼り付け（貼り付け先のみ affected に含め、コピー元は無関係のまま更新しない）
        assert!(!should_refresh_opposite_pane(
            Path::new(r"C:\DirB"),
            Path::new(r"C:\DirA"),
            None,
            &[PathBuf::from(r"C:\DirB\file.txt")],
        ));

        // 3. ドライブ直下からの切り取り
        assert!(should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\"),
            None,
            &[PathBuf::from(r"C:\root.txt")],
        ));

        // 4. プレフィックス境界（C:\Work と C:\Work2 の偽陽性防止）
        assert!(!should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\Work2"),
            None,
            &[PathBuf::from(r"C:\Work")],
        ));

        // 5. 移動・削除されたフォルダ自身および配下を反対ペインが開いている場合
        assert!(should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\Work\Sub"),
            None,
            &[PathBuf::from(r"C:\Work\Sub")],
        ));
        assert!(should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\Work\Sub\Deep"),
            None,
            &[PathBuf::from(r"C:\Work\Sub")],
        ));

        // 6. 移動済み書庫・上書き書庫の内部を反対ペインが開いている場合（実ファイル不在でも字句一致）
        assert!(should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\Work\data.zip\docs"),
            None,
            &[PathBuf::from(r"C:\Work\data.zip")],
        ));

        // 7. 書庫内切り取り後の元書庫更新（反対ペインが元書庫内 / 元書庫の親 / 無関係）
        let src_arc = [PathBuf::from(r"C:\Src\pack.zip")];
        assert!(should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\Src\pack.zip"),
            None,
            &src_arc,
        ));
        assert!(should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\Src\pack.zip\inner"),
            None,
            &src_arc,
        ));
        assert!(should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\Src"),
            None,
            &src_arc,
        ));
        assert!(!should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\Other\pack.zip"),
            None,
            &src_arc,
        ));

        // 8. UNC 共有フォルダと小文字 \\?\unc\ 拡張パス・仮想ネットワーク除外
        assert!(should_refresh_opposite_pane(
            Path::new(r"C:\Local"),
            Path::new(r"\\nas\share"),
            None,
            &[PathBuf::from(r"\\?\unc\NAS\Share\doc.txt")],
        ));
        assert!(!should_refresh_opposite_pane(
            Path::new(r"C:\Local"),
            Path::new(r"\\"),
            None,
            &[PathBuf::from(r"\\NAS\Share\doc.txt")],
        ));
        assert!(!should_refresh_opposite_pane(
            Path::new(r"C:\Local"),
            Path::new(r"\\NAS"),
            None,
            &[PathBuf::from(r"\\NAS\Share\doc.txt")],
        ));

        // 9. 複数フォルダ混在（Explorer 検索結果からの切り取り等）
        assert!(should_refresh_opposite_pane(
            Path::new(r"D:\Dest"),
            Path::new(r"C:\Folder2"),
            None,
            &[
                PathBuf::from(r"C:\Folder1\a.txt"),
                PathBuf::from(r"C:\Folder2\b.txt"),
            ],
        ));

        // 10. 任意先への書庫展開（反対ペインが展開先・その親・配下）
        let extract_dst = [PathBuf::from(r"D:\Out\extracted")];
        assert!(should_refresh_opposite_pane(
            Path::new(r"C:\Src"),
            Path::new(r"D:\Out"),
            None,
            &extract_dst,
        ));
        assert!(should_refresh_opposite_pane(
            Path::new(r"C:\Src"),
            Path::new(r"D:\Out\extracted\sub"),
            None,
            &extract_dst,
        ));

        // 11. 既存のアクティブ書庫同期（同一書庫・親フォルダ）
        assert!(should_refresh_opposite_pane(
            Path::new(r"C:\Work\arc.zip\sub1"),
            Path::new(r"C:\Work\arc.zip\sub2"),
            Some(Path::new(r"C:\Work\arc.zip")),
            &[],
        ));
        assert!(should_refresh_opposite_pane(
            Path::new(r"C:\Work\arc.zip\sub1"),
            Path::new(r"C:\Work"),
            Some(Path::new(r"C:\Work\arc.zip")),
            &[],
        ));
    }

    #[test]
    fn test_resolve_fallback_parent_with_local_and_unc_boundary() {
        // 消滅したサブフォルダ・書庫内仮想パスから実在する親フォルダへ復帰する
        let found = resolve_fallback_parent_with(Path::new(r"C:\Work\data.zip\docs\sub"), |p| {
            if p == Path::new(r"C:\Work") {
                Ok("loaded")
            } else {
                Err(())
            }
        });
        assert_eq!(found, Some((PathBuf::from(r"C:\Work"), "loaded")));

        // UNC 共有配下からは共有ルートまでは遡るが、仮想サーバー一覧 (\\NAS) には入らない
        let mut probed = Vec::new();
        let unc_res: Option<(PathBuf, ())> =
            resolve_fallback_parent_with(Path::new(r"\\NAS\Share\Removed\Deep"), |p| {
                probed.push(p.to_path_buf());
                Err::<(), ()>(())
            });
        assert!(unc_res.is_none());
        assert_eq!(
            probed,
            vec![
                PathBuf::from(r"\\NAS\Share\Removed"),
                PathBuf::from(r"\\NAS\Share"),
            ]
        );
    }
}
