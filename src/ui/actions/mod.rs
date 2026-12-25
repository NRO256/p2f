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

pub(super) fn refresh_both_if_same(target_select_name: Option<&str>) {
    with_state_mut(|state| {
        if let Some(target) = target_select_name {
            state.active_pane_mut().last_entered_dir_name = Some(target.to_string());
        }
        let _ = state.active_pane_mut().refresh();

        let active_path = state.active_pane().current_path.clone();
        let opp_path = state.opposite_pane().current_path.clone();
        let same_dir = fs::paths_equal_ignore_case(&active_path, &opp_path);
        let same_archive = matches!(
            (
                fs::parse_archive_location(&active_path),
                fs::parse_archive_location(&opp_path)
            ),
            (Some(a), Some(b)) if fs::paths_equal_ignore_case(&a.archive_path, &b.archive_path)
        );
        let opp_holds_archive = fs::parse_archive_location(&active_path)
            .and_then(|a| a.archive_path.parent().map(Path::to_path_buf))
            .is_some_and(|p| fs::paths_equal_ignore_case(&p, &opp_path));

        if same_dir || same_archive || opp_holds_archive {
            let _ = state.opposite_pane_mut().refresh();
        }

        state.update_title_and_status();
    });
}
