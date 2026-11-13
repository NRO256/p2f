use std::cell::RefCell;
use std::path::{Path, PathBuf};

use super::ffi::*;
use super::helpers::to_pcwstr;
use super::pane::{Pane, PaneSide};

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

pub struct AppState {
    pub hwnd_main: HWND,
    pub hfont: HFONT,
    pub h_drive_menu: HMENU,
    pub left_pane: Pane,
    pub right_pane: Pane,
    pub active_side: PaneSide,
    pub hwnd_status: HWND,
    pub last_focus: HWND,
    pub clipboard_paths: Vec<PathBuf>,
    pub is_cut_operation: bool,
}

impl AppState {
    pub fn new(hwnd_main: HWND, left_dir: &Path, right_dir: &Path) -> Self {
        let left = Pane::new(PaneSide::Left, left_dir.to_path_buf());
        let right = Pane::new(PaneSide::Right, right_dir.to_path_buf());

        Self {
            hwnd_main,
            hfont: 0,
            h_drive_menu: 0,
            left_pane: left,
            right_pane: right,
            active_side: PaneSide::Left,
            hwnd_status: 0,
            last_focus: 0,
            clipboard_paths: Vec::new(),
            is_cut_operation: false,
        }
    }

    pub fn active_pane(&self) -> &Pane {
        match self.active_side {
            PaneSide::Left => &self.left_pane,
            PaneSide::Right => &self.right_pane,
        }
    }

    pub fn active_pane_mut(&mut self) -> &mut Pane {
        match self.active_side {
            PaneSide::Left => &mut self.left_pane,
            PaneSide::Right => &mut self.right_pane,
        }
    }

    pub fn opposite_pane(&self) -> &Pane {
        match self.active_side {
            PaneSide::Left => &self.right_pane,
            PaneSide::Right => &self.left_pane,
        }
    }

    pub fn opposite_pane_mut(&mut self) -> &mut Pane {
        match self.active_side {
            PaneSide::Left => &mut self.right_pane,
            PaneSide::Right => &mut self.left_pane,
        }
    }

    pub fn switch_to_side(&mut self, side: PaneSide) {
        self.active_side = side;
        self.update_title_and_status();
        let pane = self.active_pane();
        pane.set_focus();
        if !pane.entries.is_empty() {
            pane.select_item(pane.cursor_idx);
        }
    }

    pub fn toggle_active_pane(&mut self) {
        let next_side = match self.active_side {
            PaneSide::Left => PaneSide::Right,
            PaneSide::Right => PaneSide::Left,
        };
        self.switch_to_side(next_side);
    }

    pub fn update_title(&self) {
        if self.hwnd_main == 0 {
            return;
        }

        let active = self.active_pane();
        let path_str = active.current_path.to_string_lossy();
        let side_str = self.active_side.name_ja();

        // ウィンドウタイトル更新: "P2F - [左ペイン] C:\Users\..."
        let title = format!("P2F - [{side_str}] {path_str}");
        let title_w = to_pcwstr(&title);
        unsafe {
            SetWindowTextW(self.hwnd_main, title_w.as_ptr());
        }
    }

    pub fn update_status(&self) {
        if self.hwnd_status == 0 {
            return;
        }

        let active = self.active_pane();
        let side_str = self.active_side.name_ja();
        let count = active.entries.len();
        let selected = active.get_selected_entries();
        let sel_text = match selected.len() {
            0 => "選択なし".to_string(),
            1 => format!("選択: {}", selected[0].name),
            n => {
                if let Some(focused) = active.get_selected_entry() {
                    format!("選択: {n} 件 (フォーカス: {})", focused.name)
                } else {
                    format!("選択: {n} 件")
                }
            }
        };

        let left_info = format!("左: {} 項目", self.left_pane.entries.len());
        let right_info = format!("右: {} 項目", self.right_pane.entries.len());
        let current_info = format!("[{side_str}] {count} 項目 | {sel_text}");

        let left_w = to_pcwstr(&left_info);
        let right_w = to_pcwstr(&right_info);
        let cur_w = to_pcwstr(&current_info);

        unsafe {
            SendMessageW(self.hwnd_status, SB_SETTEXTW, 0, left_w.as_ptr() as LPARAM);
            SendMessageW(self.hwnd_status, SB_SETTEXTW, 1, right_w.as_ptr() as LPARAM);
            SendMessageW(self.hwnd_status, SB_SETTEXTW, 2, cur_w.as_ptr() as LPARAM);
        }
    }

    pub fn update_title_and_status(&self) {
        self.update_title();
        self.update_status();
    }
}
