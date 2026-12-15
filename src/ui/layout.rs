use super::ffi::*;
use super::helpers::get_window_dpi;

pub(crate) fn compute_listview_column_widths(list_client_w: i32, dpi: u32) -> [i32; 4] {
    let scale = |px: i32| ((px as i64 * dpi as i64 + 48) / 96) as i32;
    let size_w = scale(96);
    let date_w = scale(144);
    let attr_w = scale(64);
    let min_name_w = scale(140);
    let pad = scale(6);
    let name_w = (list_client_w - size_w - date_w - attr_w - pad).max(min_name_w);
    [name_w, size_w, date_w, attr_w]
}

pub(crate) fn compute_name_column_width(
    list_client_w: i32,
    other_cols_total: i32,
    dpi: u32,
) -> i32 {
    let scale = |px: i32| ((px as i64 * dpi as i64 + 48) / 96) as i32;
    let min_name_w = scale(140);
    let pad = scale(6);
    (list_client_w - other_cols_total - pad).max(min_name_w)
}

fn update_listview_columns(hwnd_list: HWND, dpi: u32, reset_all: bool) {
    if hwnd_list == 0 {
        return;
    }
    let mut client_rc = RECT::default();
    if unsafe { GetClientRect(hwnd_list, &raw mut client_rc) } == 0 {
        return;
    }
    let client_w = client_rc.right - client_rc.left;
    if reset_all {
        let widths = compute_listview_column_widths(client_w, dpi);
        for (idx, w) in widths.into_iter().enumerate() {
            unsafe {
                SendMessageW(hwnd_list, LVM_SETCOLUMNWIDTH, idx, w as LPARAM);
            }
        }
    } else {
        let mut other_total = 0i32;
        for idx in 1..4 {
            let w = unsafe { SendMessageW(hwnd_list, LVM_GETCOLUMNWIDTH, idx, 0) as i32 };
            other_total += w.max(0);
        }
        let name_w = compute_name_column_width(client_w, other_total, dpi);
        unsafe {
            SendMessageW(hwnd_list, LVM_SETCOLUMNWIDTH, 0, name_w as LPARAM);
        }
    }
}

pub(crate) fn compute_statusbar_parts(total_w: i32, dpi: u32) -> [i32; 3] {
    let scale = |px: i32| ((px as i64 * dpi as i64 + 48) / 96) as i32;
    let max_side = (total_w / 3).max(40);
    let min_side = scale(120).min(max_side);
    let cap_side = scale(180).min(max_side);
    let side_w = (total_w / 4).clamp(min_side, cap_side);
    [side_w, side_w * 2, -1]
}

pub(crate) fn relayout(
    hwnd_main: HWND,
    hwnd_left_edit: HWND,
    hwnd_left_list: HWND,
    hwnd_right_edit: HWND,
    hwnd_right_list: HWND,
    hwnd_status: HWND,
    reset_columns: bool,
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

    let margin = (6.0 * scale) as i32;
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
            update_listview_columns(hwnd_left_list, dpi, reset_columns);
        }

        // 右ペイン
        if hwnd_right_edit != 0 {
            MoveWindow(hwnd_right_edit, right_x, edit_y, half_w, edit_h, 1);
        }
        if hwnd_right_list != 0 {
            MoveWindow(hwnd_right_list, right_x, list_y, half_w, list_h, 1);
            update_listview_columns(hwnd_right_list, dpi, reset_columns);
        }

        // ステータスバー
        if hwnd_status != 0 {
            MoveWindow(hwnd_status, 0, status_y, total_w, status_h, 1);
            // ステータスバーのパーツ設定（左ペイン・右ペイン・詳細通知）
            let part_widths = compute_statusbar_parts(total_w, dpi);
            SendMessageW(
                hwnd_status,
                SB_SETPARTS,
                part_widths.len(),
                part_widths.as_ptr() as LPARAM,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compute_listview_column_widths, compute_name_column_width, compute_statusbar_parts,
    };

    #[test]
    fn test_compute_name_column_width_preserves_manual_other_cols() {
        assert_eq!(compute_name_column_width(600, 350, 96), 600 - 350 - 6);
        assert_eq!(compute_name_column_width(300, 350, 96), 140);
    }

    #[test]
    fn test_compute_listview_column_widths_scaling_and_clamp() {
        let w96 = compute_listview_column_widths(600, 96);
        assert_eq!(w96[1], 96);
        assert_eq!(w96[2], 144);
        assert_eq!(w96[3], 64);
        assert_eq!(w96[0], 600 - 96 - 144 - 64 - 6);

        let w144 = compute_listview_column_widths(900, 144);
        assert_eq!(w144[1], 144);
        assert_eq!(w144[2], 216);
        assert_eq!(w144[3], 96);
        assert!(w144[0] > w96[0]);

        // 狭い幅でも名前列の最小幅を保証する
        let w_narrow = compute_listview_column_widths(200, 96);
        assert_eq!(w_narrow[0], 140);
    }

    #[test]
    fn test_compute_statusbar_parts_leaves_room_for_third_pane() {
        let p900 = compute_statusbar_parts(900, 96);
        assert_eq!(p900, [180, 360, -1]);
        assert!(900 - p900[1] >= 500);

        let p500 = compute_statusbar_parts(500, 96);
        assert_eq!(p500[0], 125);
        assert_eq!(p500[1], 250);
        assert_eq!(p500[2], -1);

        let p300 = compute_statusbar_parts(300, 96);
        assert!(300 - p300[1] >= 100);
    }
}
