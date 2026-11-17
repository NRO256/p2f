use std::ptr::null_mut;

use super::ffi::*;
use super::helpers::{get_window_dpi, to_pcwstr};

pub(crate) const IDC_LEFT_EDIT: usize = 1001;
pub(crate) const IDC_LEFT_LIST: usize = 1002;
pub(crate) const IDC_RIGHT_EDIT: usize = 1003;
pub(crate) const IDC_RIGHT_LIST: usize = 1004;
pub(crate) const IDC_STATUSBAR: usize = 1005;

fn set_logfont_face(lf: &mut LOGFONTW, name: &str) {
    lf.lfFaceName.fill(0);
    for (dst, unit) in lf.lfFaceName[..31].iter_mut().zip(name.encode_utf16()) {
        *dst = unit;
    }
}

pub(crate) fn create_default_font(hwnd: HWND) -> HFONT {
    let dpi = get_window_dpi(hwnd);
    let font_height = -((12 * dpi as i32) / 72);

    let mut lf = LOGFONTW {
        lfHeight: font_height,
        lfWeight: 400,
        lfCharSet: SHIFTJIS_CHARSET,
        lfQuality: CLEARTYPE_QUALITY,
        ..Default::default()
    };

    for font_name in ["BIZ UDゴシック", "Yu Gothic UI"] {
        set_logfont_face(&mut lf, font_name);
        let hfont = unsafe { CreateFontIndirectW(&raw const lf) };
        if hfont != 0 {
            return hfont;
        }
    }
    0
}

pub(crate) fn apply_font_to_controls(controls: &[HWND], hfont: HFONT) {
    for &ctl in controls {
        if ctl != 0 {
            unsafe {
                SendMessageW(ctl, WM_SETFONT, hfont as WPARAM, 1);
            }
        }
    }
}

fn create_zero_sized_child(
    hwnd_parent: HWND,
    class_name: &str,
    style: DWORD,
    id: usize,
    hinstance: HINSTANCE,
) -> HWND {
    let class_w = to_pcwstr(class_name);
    unsafe {
        CreateWindowExW(
            0,
            class_w.as_ptr(),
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

pub(crate) fn create_edit_control(hwnd_parent: HWND, id: usize, hinstance: HINSTANCE) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL;
    create_zero_sized_child(hwnd_parent, "Edit", style, id, hinstance)
}

pub(crate) fn create_listview_control(hwnd_parent: HWND, id: usize, hinstance: HINSTANCE) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | LVS_REPORT | LVS_SHOWSELALWAYS;
    let hwnd = create_zero_sized_child(hwnd_parent, "SysListView32", style, id, hinstance);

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
        SendMessageW(
            hwnd,
            LVM_INSERTCOLUMNW,
            col_idx as WPARAM,
            &raw const col as LPARAM,
        );
    }
}

pub(crate) fn create_statusbar_control(hwnd_parent: HWND, id: usize, hinstance: HINSTANCE) -> HWND {
    create_zero_sized_child(
        hwnd_parent,
        "msctls_statusbar32",
        WS_CHILD | WS_VISIBLE,
        id,
        hinstance,
    )
}
