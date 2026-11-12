use std::ptr::null_mut;

use super::ffi::*;
use super::helpers::to_pcwstr;

pub const IDC_LEFT_EDIT: usize = 1001;
pub const IDC_LEFT_LIST: usize = 1002;
pub const IDC_RIGHT_EDIT: usize = 1003;
pub const IDC_RIGHT_LIST: usize = 1004;
pub const IDC_STATUSBAR: usize = 1005;

pub fn create_default_font(hwnd: HWND) -> HFONT {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let font_height = -((12 * dpi as i32) / 72);

    let font_name = to_pcwstr("BIZ UDゴシック");
    let mut lf = LOGFONTW {
        lfHeight: font_height,
        lfWidth: 0,
        lfEscapement: 0,
        lfOrientation: 0,
        lfWeight: 400,
        lfItalic: 0,
        lfUnderline: 0,
        lfStrikeOut: 0,
        lfCharSet: 128, // SHIFTJIS_CHARSET
        lfOutPrecision: 0,
        lfClipPrecision: 0,
        lfQuality: 5, // CLEARTYPE_QUALITY
        lfPitchAndFamily: 0,
        lfFaceName: [0; 32],
    };

    for (i, &ch) in font_name.iter().take(31).enumerate() {
        lf.lfFaceName[i] = ch;
    }

    let hfont = unsafe { CreateFontIndirectW(&raw const lf) };
    if hfont != 0 {
        hfont
    } else {
        // フォールバック: Yu Gothic UI
        let alt_name = to_pcwstr("Yu Gothic UI");
        for (i, &ch) in alt_name.iter().take(31).enumerate() {
            lf.lfFaceName[i] = ch;
        }
        unsafe { CreateFontIndirectW(&raw const lf) }
    }
}

pub fn create_edit_control(hwnd_parent: HWND, id: usize, hinstance: HINSTANCE) -> HWND {
    let class_name = to_pcwstr("Edit");
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL;
    unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            null_mut(),
            style,
            0,
            0,
            0,
            0,
            hwnd_parent,
            id as HMENU,
            hinstance,
            null_mut(),
        )
    }
}

pub fn create_listview_control(hwnd_parent: HWND, id: usize, hinstance: HINSTANCE) -> HWND {
    let class_name = to_pcwstr("SysListView32");
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS;
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            null_mut(),
            style,
            0,
            0,
            0,
            0,
            hwnd_parent,
            id as HMENU,
            hinstance,
            null_mut(),
        )
    };

    if hwnd != 0 {
        unsafe {
            // 拡張スタイル: 全行選択、グリッド線、ダブルバッファ
            let ex_style = LVS_EX_FULLROWSELECT | LVS_EX_GRIDLINES | LVS_EX_DOUBLEBUFFER;
            SendMessageW(hwnd, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, ex_style as LPARAM);

            // カラム追加
            add_listview_column(hwnd, 0, "名前", 220, LVCFMT_LEFT);
            add_listview_column(hwnd, 1, "サイズ", 100, LVCFMT_RIGHT);
            add_listview_column(hwnd, 2, "更新日時", 150, LVCFMT_LEFT);
            add_listview_column(hwnd, 3, "属性", 70, LVCFMT_LEFT);
        }
    }
    hwnd
}

fn add_listview_column(hwnd: HWND, col_idx: i32, text: &str, width: i32, fmt: i32) {
    let text_w = to_pcwstr(text);
    let col = LVCOLUMNW {
        mask: LVCF_FMT | LVCF_WIDTH | LVCF_TEXT | LVCF_SUBITEM,
        fmt,
        cx: width,
        pszText: text_w.as_ptr() as *mut u16,
        iSubItem: col_idx,
        ..Default::default()
    };
    unsafe {
        SendMessageW(hwnd, LVM_INSERTCOLUMNW, col_idx as WPARAM, &raw const col as LPARAM);
    }
}

pub fn create_statusbar_control(hwnd_parent: HWND, id: usize, hinstance: HINSTANCE) -> HWND {
    let class_name = to_pcwstr("msctls_statusbar32");
    let style = WS_CHILD | WS_VISIBLE;
    unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            null_mut(),
            style,
            0,
            0,
            0,
            0,
            hwnd_parent,
            id as HMENU,
            hinstance,
            null_mut(),
        )
    }
}
