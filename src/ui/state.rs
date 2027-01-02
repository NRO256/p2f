use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use super::ffi::*;
use super::helpers::{set_window_text, to_pcwstr};
use super::pane::{Pane, PaneSide};
use crate::config::{AppConfig, Bookmark};

#[derive(Clone, Copy, Default)]
pub(crate) struct UiRenderSnapshot {
    pub active_side: PaneSide,
    pub left_edit: HWND,
    pub left_list: HWND,
    pub right_edit: HWND,
    pub right_list: HWND,
    pub hbr_active_edit: HBRUSH,
    pub hbr_inactive_edit: HBRUSH,
    pub hbr_window_bg: HBRUSH,
    pub hbr_accent_border: HBRUSH,
}

impl UiRenderSnapshot {
    pub(crate) fn active_handles(self) -> (HWND, HWND) {
        match self.active_side {
            PaneSide::Left => (self.left_edit, self.left_list),
            PaneSide::Right => (self.right_edit, self.right_list),
        }
    }

    pub(crate) fn active_edit(self) -> HWND {
        match self.active_side {
            PaneSide::Left => self.left_edit,
            PaneSide::Right => self.right_edit,
        }
    }

    pub(crate) fn inactive_edit(self) -> HWND {
        match self.active_side {
            PaneSide::Left => self.right_edit,
            PaneSide::Right => self.left_edit,
        }
    }
}

thread_local! {
    pub(crate) static APP_STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    static UI_RENDER_SNAPSHOT: Cell<UiRenderSnapshot> = const {
        Cell::new(UiRenderSnapshot {
            active_side: PaneSide::Left,
            left_edit: 0,
            left_list: 0,
            right_edit: 0,
            right_list: 0,
            hbr_active_edit: 0,
            hbr_inactive_edit: 0,
            hbr_window_bg: 0,
            hbr_accent_border: 0,
        })
    };
}

pub(crate) fn ui_render_snapshot() -> UiRenderSnapshot {
    UI_RENDER_SNAPSHOT.with(Cell::get)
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

#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowGeometry {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

/// メインウィンドウが所有する GDI / アイコンリソース。
///
/// DPI 変更時の「新リソース適用後に旧リソース破棄」順序・終了時の二重解放防止・
/// ブラシ解放直後の `sync_render_snapshot()` 同期を維持するため、`Drop` は実装せず明示管理する。
#[derive(Default)]
pub(crate) struct UiResources {
    pub hfont: HFONT,
    pub hicon_big: HICON,
    pub hicon_small: HICON,
    pub hbr_active_edit: HBRUSH,
    pub hbr_inactive_edit: HBRUSH,
    pub hbr_window_bg: HBRUSH,
    pub hbr_accent_border: HBRUSH,
}

impl UiResources {
    pub(crate) fn release_theme_brushes(&mut self) {
        for hbr in [
            &mut self.hbr_active_edit,
            &mut self.hbr_inactive_edit,
            &mut self.hbr_window_bg,
            &mut self.hbr_accent_border,
        ] {
            if *hbr != 0 {
                unsafe {
                    DeleteObject(*hbr);
                }
                *hbr = 0;
            }
        }
    }

    pub(crate) fn release_font_and_icons(&mut self) {
        if self.hfont != 0 {
            unsafe {
                DeleteObject(self.hfont);
            }
            self.hfont = 0;
        }
        for hicon in [&mut self.hicon_big, &mut self.hicon_small] {
            if *hicon != 0 {
                unsafe {
                    DestroyIcon(*hicon);
                }
                *hicon = 0;
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct ClipboardState {
    pub paths: Vec<PathBuf>,
    pub archive_cut_source: Option<(PathBuf, Vec<String>)>,
}

pub(crate) struct AppState {
    pub hwnd_main: HWND,
    pub resources: UiResources,
    pub h_drive_menu: HMENU,
    pub h_bookmark_menu: HMENU,
    pub left_pane: Pane,
    pub right_pane: Pane,
    pub active_side: PaneSide,
    pub hwnd_status: HWND,
    pub last_focus: HWND,
    pub clipboard: ClipboardState,
    pub status_notice: Option<String>,
    pub bookmarks: Vec<Bookmark>,
    pub show_hidden: bool,
    pub confirm_transfer: bool,
    pub completion_sound: bool,
    pub window: WindowGeometry,
}

impl AppState {
    pub(crate) fn from_config(hwnd_main: HWND, config: &AppConfig) -> Self {
        let mut left_pane = Pane::new(config.left_path.clone());
        left_pane.sort_key = config.left_sort_key;
        left_pane.sort_asc = config.left_sort_asc;

        let mut right_pane = Pane::new(config.right_path.clone());
        right_pane.sort_key = config.right_sort_key;
        right_pane.sort_asc = config.right_sort_asc;

        let mut state = Self {
            hwnd_main,
            resources: UiResources::default(),
            h_drive_menu: 0,
            h_bookmark_menu: 0,
            left_pane,
            right_pane,
            active_side: PaneSide::Left,
            hwnd_status: 0,
            last_focus: 0,
            clipboard: ClipboardState::default(),
            status_notice: None,
            bookmarks: config.bookmarks.clone(),
            show_hidden: config.show_hidden,
            confirm_transfer: config.confirm_transfer,
            completion_sound: config.completion_sound,
            window: WindowGeometry {
                x: config.window_x,
                y: config.window_y,
                width: config.window_width,
                height: config.window_height,
                maximized: config.window_maximized,
            },
        };
        state.apply_show_hidden_to_panes(false);
        state
    }

    pub(crate) fn to_config(&self) -> AppConfig {
        AppConfig {
            left_path: self.left_pane.current_path.clone(),
            right_path: self.right_pane.current_path.clone(),
            bookmarks: self.bookmarks.clone(),
            show_hidden: self.show_hidden,
            left_sort_key: self.left_pane.sort_key,
            left_sort_asc: self.left_pane.sort_asc,
            right_sort_key: self.right_pane.sort_key,
            right_sort_asc: self.right_pane.sort_asc,
            confirm_transfer: self.confirm_transfer,
            completion_sound: self.completion_sound,
            window_x: self.window.x,
            window_y: self.window.y,
            window_width: self.window.width,
            window_height: self.window.height,
            window_maximized: self.window.maximized,
        }
    }

    pub(crate) fn apply_show_hidden_to_panes(&mut self, rebuild: bool) {
        for pane in [&mut self.left_pane, &mut self.right_pane] {
            pane.show_hidden = self.show_hidden;
            if rebuild {
                pane.rebuild_visible_entries();
            }
        }
    }

    pub(crate) fn set_status_notice(&mut self, notice: impl Into<String>) {
        let msg = notice.into();
        self.status_notice = Some(msg.clone());
        self.update_status();
        super::a11y::notify_screen_reader(self.hwnd_main, &msg);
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

    pub(crate) fn sync_render_snapshot(&self) {
        UI_RENDER_SNAPSHOT.with(|cell| {
            cell.set(UiRenderSnapshot {
                active_side: self.active_side,
                left_edit: self.left_pane.hwnd_edit,
                left_list: self.left_pane.hwnd_list,
                right_edit: self.right_pane.hwnd_edit,
                right_list: self.right_pane.hwnd_list,
                hbr_active_edit: self.resources.hbr_active_edit,
                hbr_inactive_edit: self.resources.hbr_inactive_edit,
                hbr_window_bg: self.resources.hbr_window_bg,
                hbr_accent_border: self.resources.hbr_accent_border,
            });
        });
    }

    pub(crate) fn release_theme_brushes(&mut self) {
        self.resources.release_theme_brushes();
    }

    pub(crate) fn refresh_theme_resources(&mut self) {
        self.release_theme_brushes();
        let high_contrast = super::helpers::is_high_contrast();
        let dark = if high_contrast {
            false
        } else {
            let colors = super::helpers::current_pane_theme_colors();
            self.resources.hbr_active_edit = unsafe { CreateSolidBrush(colors.active_bg) };
            self.resources.hbr_inactive_edit = unsafe { CreateSolidBrush(colors.inactive_bg) };
            self.resources.hbr_window_bg = unsafe { CreateSolidBrush(colors.window_bg) };
            self.resources.hbr_accent_border = unsafe { CreateSolidBrush(colors.accent_border) };
            colors.is_dark
        };
        super::helpers::apply_window_dark_mode(self.hwnd_main, dark);
        for hwnd in [
            self.left_pane.hwnd_edit,
            self.left_pane.hwnd_list,
            self.right_pane.hwnd_edit,
            self.right_pane.hwnd_list,
            self.hwnd_status,
        ] {
            super::helpers::apply_control_theme(hwnd, dark);
        }
        for list_hwnd in [self.left_pane.hwnd_list, self.right_pane.hwnd_list] {
            if list_hwnd != 0 {
                let gridlines = if dark { 0 } else { LVS_EX_GRIDLINES };
                unsafe {
                    SendMessageW(
                        list_hwnd,
                        LVM_SETEXTENDEDLISTVIEWSTYLE,
                        LVS_EX_GRIDLINES as WPARAM,
                        gridlines as LPARAM,
                    );
                }
                let h_header = unsafe { SendMessageW(list_hwnd, LVM_GETHEADER, 0, 0) as HWND };
                if h_header != 0 {
                    super::helpers::apply_control_theme(h_header, dark);
                }
            }
        }
        self.sync_render_snapshot();
        self.sync_pane_visual_states();
    }

    pub(crate) fn sync_pane_visual_states(&self) {
        self.sync_render_snapshot();
        let (active_bg, active_fg, inactive_bg, inactive_fg) = if super::helpers::is_high_contrast()
        {
            let bg = unsafe { GetSysColor(COLOR_WINDOW) };
            let fg = unsafe { GetSysColor(COLOR_WINDOWTEXT) };
            (bg, fg, bg, fg)
        } else {
            let colors = super::helpers::current_pane_theme_colors();
            (
                colors.active_bg,
                colors.active_fg,
                colors.inactive_bg,
                colors.inactive_fg,
            )
        };

        for side in [PaneSide::Left, PaneSide::Right] {
            let hwnd_list = self.pane(side).hwnd_list;
            if hwnd_list == 0 {
                continue;
            }
            let (bg, fg) = if side == self.active_side {
                (active_bg, active_fg)
            } else {
                (inactive_bg, inactive_fg)
            };
            unsafe {
                SendMessageW(hwnd_list, LVM_SETBKCOLOR, 0, bg as LPARAM);
                SendMessageW(hwnd_list, LVM_SETTEXTBKCOLOR, 0, bg as LPARAM);
                SendMessageW(hwnd_list, LVM_SETTEXTCOLOR, 0, fg as LPARAM);
            }
        }
    }

    pub(crate) fn invalidate_panes(&self) {
        self.sync_pane_visual_states();
        unsafe {
            for hwnd in [
                self.hwnd_main,
                self.left_pane.hwnd_edit,
                self.right_pane.hwnd_edit,
                self.left_pane.hwnd_list,
                self.right_pane.hwnd_list,
                self.hwnd_status,
            ] {
                if hwnd != 0 {
                    InvalidateRect(hwnd, std::ptr::null(), 1);
                }
            }
            for list_hwnd in [self.left_pane.hwnd_list, self.right_pane.hwnd_list] {
                if list_hwnd != 0 {
                    let h_header = SendMessageW(list_hwnd, LVM_GETHEADER, 0, 0) as HWND;
                    if h_header != 0 {
                        InvalidateRect(h_header, std::ptr::null(), 1);
                    }
                }
            }
        }
    }

    pub(crate) fn set_active_side_without_list_focus(&mut self, side: PaneSide) {
        if self.active_side != side {
            self.active_side = side;
            self.sync_render_snapshot();
            self.status_notice = None;
            self.update_title_and_status();
            self.invalidate_panes();
        }
    }

    pub(crate) fn switch_to_side(&mut self, side: PaneSide) {
        self.active_side = side;
        self.sync_render_snapshot();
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
        } else if active.is_virtual_network() {
            " (ネットワーク)"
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
        } else if active.is_virtual_network() {
            " (ネットワーク)"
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

            let (files, dirs, bytes) = active.selected_summary();
            let actionable_count = files + dirs;
            let raw_selected_count = active.selected_count();
            let single_name = if actionable_count == 1 {
                active
                    .get_actionable_selected_entries()
                    .first()
                    .map(|e| e.name.as_str())
            } else if raw_selected_count == 1 {
                active.first_selected_entry().map(|e| e.name.as_str())
            } else {
                None
            };
            let focused_name = active.get_selected_entry().map(|e| e.name.as_str());
            let sel_text = format_selection_status(
                raw_selected_count,
                files,
                dirs,
                bytes,
                single_name,
                focused_name,
            );

            let disk_info = match active.cached_disk_space {
                Some((free_bytes, _)) => {
                    format!(" | 空き: {}", crate::fs::format_size(free_bytes))
                }
                None => String::new(),
            };

            format!("[{side_str}{archive_tag}] {count_info} | {sel_text}{disk_info}")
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

fn format_selection_status(
    raw_selected_count: usize,
    files: usize,
    dirs: usize,
    bytes: u64,
    single_name: Option<&str>,
    focused_name: Option<&str>,
) -> String {
    let actionable_count = files + dirs;
    match actionable_count {
        0 => {
            if raw_selected_count > 0 {
                match single_name {
                    Some(name) => format!("選択: {name}"),
                    None => "選択: ..".to_string(),
                }
            } else {
                "選択なし".to_string()
            }
        }
        1 => match single_name {
            Some(name) => format!("選択: {name}"),
            None => "選択: 1 件".to_string(),
        },
        n => {
            let size_str = crate::fs::format_size(bytes);
            let breakdown = match (files, dirs) {
                (f, 0) => format!("ファイル {f} / {size_str}"),
                (0, d) => format!("フォルダ {d}"),
                (f, d) => format!("ファイル {f}, フォルダ {d} / {size_str}"),
            };
            match focused_name {
                Some(focused) => {
                    format!("選択: {n} 件 ({breakdown}) (フォーカス: {focused})")
                }
                None => format!("選択: {n} 件 ({breakdown})"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_snapshot_readable_during_mut_borrow() {
        let cfg = AppConfig::default();
        APP_STATE.with(|cell| {
            *cell.borrow_mut() = Some(AppState::from_config(0, &cfg));
        });

        with_state_mut(|state| {
            // 可変借用中は with_state が None になる
            assert!(with_state(|s| s.active_side).is_none());

            state.set_active_side_without_list_focus(PaneSide::Right);
            // スナップショットからは借用競合なしで最新のアクティブペインを取得できる
            assert_eq!(ui_render_snapshot().active_side, PaneSide::Right);

            state.set_active_side_without_list_focus(PaneSide::Left);
            assert_eq!(ui_render_snapshot().active_side, PaneSide::Left);
        });

        APP_STATE.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }

    #[test]
    fn test_independent_pane_sort_and_show_hidden_preserves_sort() {
        let cfg = AppConfig {
            left_sort_key: crate::fs::SortKey::Name,
            left_sort_asc: true,
            right_sort_key: crate::fs::SortKey::Modified,
            right_sort_asc: false,
            confirm_transfer: false,
            completion_sound: true,
            ..AppConfig::default()
        };

        let mut state = AppState::from_config(0, &cfg);
        assert_eq!(state.left_pane.sort_key, crate::fs::SortKey::Name);
        assert!(state.left_pane.sort_asc);
        assert_eq!(state.right_pane.sort_key, crate::fs::SortKey::Modified);
        assert!(!state.right_pane.sort_asc);
        assert!(!state.confirm_transfer);
        assert!(state.completion_sound);

        state.show_hidden = false;
        state.apply_show_hidden_to_panes(false);
        state.left_pane.sort_key = crate::fs::SortKey::Size;
        state.left_pane.sort_asc = false;

        let out = state.to_config();
        assert!(!out.show_hidden);
        assert_eq!(out.left_sort_key, crate::fs::SortKey::Size);
        assert!(!out.left_sort_asc);
        assert_eq!(out.right_sort_key, crate::fs::SortKey::Modified);
        assert!(!out.right_sort_asc);
        assert!(!out.confirm_transfer);
        assert!(out.completion_sound);
    }

    #[test]
    fn test_format_selection_status_excludes_parent_dotdot_mismatch() {
        assert_eq!(format_selection_status(0, 0, 0, 0, None, None), "選択なし");
        assert_eq!(
            format_selection_status(1, 0, 0, 0, Some(".."), Some("..")),
            "選択: .."
        );
        // ".." と 1 ファイルを選択した場合、件数と内訳の食い違いが起きず単一ファイル名表示になる
        assert_eq!(
            format_selection_status(2, 1, 0, 1024, Some("readme.txt"), Some("readme.txt")),
            "選択: readme.txt"
        );
        // ".." + 1 ファイル + 1 フォルダ → 件数は実体 2 件で内訳 (ファイル 1, フォルダ 1) と一致
        let s = format_selection_status(3, 1, 1, 2048, None, Some("sub"));
        assert!(s.starts_with("選択: 2 件 (ファイル 1, フォルダ 1 / "));
        assert!(s.ends_with("(フォーカス: sub)"));
    }
}
