use std::cell::RefCell;
use std::path::PathBuf;

use super::ffi::*;
use super::helpers::{set_window_text, to_pcwstr};
use super::pane::{Pane, PaneSide};
use crate::config::{AppConfig, Bookmark};
use crate::fs::SortKey;

thread_local! {
    pub(crate) static APP_STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

pub(crate) fn with_state<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&AppState) -> R,
{
    APP_STATE.with(|cell| {
        if let Ok(guard) = cell.try_borrow() {
            guard.as_ref().map(f)
        } else {
            None
        }
    })
}

pub(crate) fn with_state_mut<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&mut AppState) -> R,
{
    APP_STATE.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            guard.as_mut().map(f)
        } else {
            None
        }
    })
}

pub(crate) struct AppState {
    pub hwnd_main: HWND,
    pub hfont: HFONT,
    pub h_drive_menu: HMENU,
    pub h_bookmark_menu: HMENU,
    pub left_pane: Pane,
    pub right_pane: Pane,
    pub active_side: PaneSide,
    pub hwnd_status: HWND,
    pub last_focus: HWND,
    pub clipboard_paths: Vec<PathBuf>,
    pub is_cut_operation: bool,
    pub archive_cut_source: Option<(PathBuf, Vec<String>)>,
    pub status_notice: Option<String>,
    pub bookmarks: Vec<Bookmark>,
    pub show_hidden: bool,
    pub sort_key: SortKey,
    pub sort_asc: bool,
}

impl AppState {
    pub(crate) fn from_config(hwnd_main: HWND, config: &AppConfig) -> Self {
        let mut state = Self {
            hwnd_main,
            hfont: 0,
            h_drive_menu: 0,
            h_bookmark_menu: 0,
            left_pane: Pane::new(config.left_path.clone()),
            right_pane: Pane::new(config.right_path.clone()),
            active_side: PaneSide::Left,
            hwnd_status: 0,
            last_focus: 0,
            clipboard_paths: Vec::new(),
            is_cut_operation: false,
            archive_cut_source: None,
            status_notice: None,
            bookmarks: config.bookmarks.clone(),
            show_hidden: config.show_hidden,
            sort_key: config.sort_key,
            sort_asc: config.sort_asc,
        };
        state.apply_view_settings_to_panes(false);
        state
    }

    pub(crate) fn to_config(&self) -> AppConfig {
        AppConfig {
            left_path: self.left_pane.current_path.clone(),
            right_path: self.right_pane.current_path.clone(),
            bookmarks: self.bookmarks.clone(),
            show_hidden: self.show_hidden,
            sort_key: self.sort_key,
            sort_asc: self.sort_asc,
        }
    }

    pub(crate) fn apply_view_settings_to_panes(&mut self, rebuild: bool) {
        for pane in [&mut self.left_pane, &mut self.right_pane] {
            pane.show_hidden = self.show_hidden;
            pane.sort_key = self.sort_key;
            pane.sort_asc = self.sort_asc;
            if rebuild {
                pane.rebuild_visible_entries();
            }
        }
    }

    pub(crate) fn set_status_notice(&mut self, notice: impl Into<String>) {
        self.status_notice = Some(notice.into());
        self.update_status();
    }

    pub(crate) fn pane(&self, side: PaneSide) -> &Pane {
        match side {
            PaneSide::Left => &self.left_pane,
            PaneSide::Right => &self.right_pane,
        }
    }

    pub(crate) fn pane_mut(&mut self, side: PaneSide) -> &mut Pane {
        match side {
            PaneSide::Left => &mut self.left_pane,
            PaneSide::Right => &mut self.right_pane,
        }
    }

    pub(crate) fn active_pane(&self) -> &Pane {
        self.pane(self.active_side)
    }

    pub(crate) fn active_pane_mut(&mut self) -> &mut Pane {
        self.pane_mut(self.active_side)
    }

    pub(crate) fn opposite_pane(&self) -> &Pane {
        self.pane(self.active_side.opposite())
    }

    pub(crate) fn opposite_pane_mut(&mut self) -> &mut Pane {
        self.pane_mut(self.active_side.opposite())
    }

    pub(crate) fn invalidate_panes(&self) {
        unsafe {
            if self.hwnd_main != 0 {
                InvalidateRect(self.hwnd_main, std::ptr::null(), 1);
            }
            if self.left_pane.hwnd_list != 0 {
                InvalidateRect(self.left_pane.hwnd_list, std::ptr::null(), 0);
            }
            if self.right_pane.hwnd_list != 0 {
                InvalidateRect(self.right_pane.hwnd_list, std::ptr::null(), 0);
            }
        }
    }

    pub(crate) fn switch_to_side(&mut self, side: PaneSide) {
        self.active_side = side;
        self.status_notice = None;
        self.update_title_and_status();
        self.invalidate_panes();
        let pane = self.active_pane();
        pane.set_focus();
        if !pane.entries.is_empty() {
            pane.select_item(pane.cursor_idx);
        }
    }

    pub(crate) fn toggle_active_pane(&mut self) {
        self.switch_to_side(self.active_side.opposite());
    }

    pub(crate) fn update_title(&self) {
        if self.hwnd_main == 0 {
            return;
        }

        let active = self.active_pane();
        let path_str = active.current_path.to_string_lossy();
        let side_str = self.active_side.name_ja();
        let archive_tag = if active.is_in_archive() {
            " (書庫)"
        } else {
            ""
        };

        // ウィンドウタイトル更新: "P2F - [左ペイン] C:\Users\..."
        let title = format!("P2F - [{side_str}{archive_tag}] {path_str}");
        set_window_text(self.hwnd_main, &title);
    }

    pub(crate) fn update_status(&self) {
        if self.hwnd_status == 0 {
            return;
        }

        let active = self.active_pane();
        let side_str = self.active_side.name_ja();
        let archive_tag = if active.is_in_archive() {
            " (書庫)"
        } else {
            ""
        };

        let format_pane_count = |label: &str, pane: &Pane| -> String {
            if pane.is_filtered() {
                format!(
                    "{label}: {}/{} 項目",
                    pane.entries.len(),
                    pane.total_actionable_count()
                )
            } else {
                format!("{label}: {} 項目", pane.entries.len())
            }
        };

        let left_info = format_pane_count("左", &self.left_pane);
        let right_info = format_pane_count("右", &self.right_pane);

        let current_info = if let Some(notice) = &self.status_notice {
            format!("[{side_str}{archive_tag}] {notice}")
        } else {
            let count_info = if let Some(query) = &active.filter_query {
                format!(
                    "絞込 \"{query}\": {} / {} 件",
                    active.entries.len(),
                    active.total_actionable_count()
                )
            } else {
                format!("{} 項目", active.entries.len())
            };

            let sel_text = match active.selected_count() {
                0 => "選択なし".to_string(),
                1 => match active.first_selected_entry() {
                    Some(entry) => format!("選択: {}", entry.name),
                    None => "選択: 1 件".to_string(),
                },
                n => {
                    let (files, dirs, bytes) = active.selected_summary();
                    let size_str = crate::fs::format_size(bytes);
                    let breakdown = match (files, dirs) {
                        (f, 0) => format!("ファイル {f} / {size_str}"),
                        (0, d) => format!("フォルダ {d}"),
                        (f, d) => format!("ファイル {f}, フォルダ {d} / {size_str}"),
                    };
                    match active.get_selected_entry() {
                        Some(focused) => {
                            format!("選択: {n} 件 ({breakdown}) (フォーカス: {})", focused.name)
                        }
                        None => format!("選択: {n} 件 ({breakdown})"),
                    }
                }
            };

            format!("[{side_str}{archive_tag}] {count_info} | {sel_text}")
        };

        let left_w = to_pcwstr(&left_info);
        let right_w = to_pcwstr(&right_info);
        let cur_w = to_pcwstr(&current_info);

        unsafe {
            SendMessageW(self.hwnd_status, SB_SETTEXTW, 0, left_w.as_ptr() as LPARAM);
            SendMessageW(self.hwnd_status, SB_SETTEXTW, 1, right_w.as_ptr() as LPARAM);
            SendMessageW(self.hwnd_status, SB_SETTEXTW, 2, cur_w.as_ptr() as LPARAM);
        }
    }

    pub(crate) fn update_title_and_status(&self) {
        self.update_title();
        self.update_status();
    }
}
