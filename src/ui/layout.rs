use super::ffi::*;
use super::helpers::get_window_dpi;

pub(crate) fn relayout(
    hwnd_main: HWND,
    hwnd_left_edit: HWND,
    hwnd_left_list: HWND,
    hwnd_right_edit: HWND,
    hwnd_right_list: HWND,
    hwnd_status: HWND,
) {
    if hwnd_main == 0 {
        return;
    }

    let mut rect = RECT::default();
    unsafe {
        GetClientRect(hwnd_main, &mut rect);
    }

    let total_w = rect.right - rect.left;
    let total_h = rect.bottom - rect.top;

    if total_w <= 0 || total_h <= 0 {
        return;
    }

    let dpi = get_window_dpi(hwnd_main);
    let scale = (dpi as f32) / 96.0;

    let margin = (4.0 * scale) as i32;
    let edit_h = (26.0 * scale) as i32;
    let status_h = (24.0 * scale) as i32;

    let content_h = total_h - status_h - margin * 3;
    let list_h = if content_h > edit_h {
        content_h - edit_h
    } else {
        10
    };

    let half_w = (total_w - margin * 3) / 2;
    let left_x = margin;
    let right_x = margin * 2 + half_w;

    let edit_y = margin;
    let list_y = edit_y + edit_h + margin;
    let status_y = total_h - status_h;

    unsafe {
        // 左ペイン
        if hwnd_left_edit != 0 {
            MoveWindow(hwnd_left_edit, left_x, edit_y, half_w, edit_h, 1);
        }
        if hwnd_left_list != 0 {
            MoveWindow(hwnd_left_list, left_x, list_y, half_w, list_h, 1);
        }

        // 右ペイン
        if hwnd_right_edit != 0 {
            MoveWindow(hwnd_right_edit, right_x, edit_y, half_w, edit_h, 1);
        }
        if hwnd_right_list != 0 {
            MoveWindow(hwnd_right_list, right_x, list_y, half_w, list_h, 1);
        }

        // ステータスバー
        if hwnd_status != 0 {
            MoveWindow(hwnd_status, 0, status_y, total_w, status_h, 1);
            // ステータスバーのパーツ設定（左右ペインと全体）
            let part_widths = [half_w, half_w * 2, -1];
            SendMessageW(
                hwnd_status,
                SB_SETPARTS,
                part_widths.len(),
                part_widths.as_ptr() as LPARAM,
            );
        }
    }
}
