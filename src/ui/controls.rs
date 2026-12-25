use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use super::dialogs::scale_for_dpi;
use super::ffi::*;
use super::helpers::{
    current_pane_theme_colors, get_window_dpi, is_dark_mode, is_high_contrast, to_pcwstr,
};

thread_local! {
    static LISTVIEW_SUBCLASS_PROCS: RefCell<HashMap<HWND, isize>> = RefCell::new(HashMap::new());
    static STATUSBAR_SUBCLASS_PROCS: RefCell<HashMap<HWND, isize>> = RefCell::new(HashMap::new());
}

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
        lfCharSet: DEFAULT_CHARSET,
        lfQuality: CLEARTYPE_QUALITY,
        ..Default::default()
    };

    // Windows GDI の CreateFontIndirectW は未導入フォント名でもフォントマッパー経由で
    // 非 0 ハンドルを返すため、Windows 11 標準搭載の「BIZ UDゴシック」を単一指定する。
    set_logfont_face(&mut lf, "BIZ UDゴシック");
    unsafe { CreateFontIndirectW(&raw const lf) }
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

            let old_proc = SetWindowLongPtrW(
                hwnd,
                GWLP_WNDPROC,
                listview_header_theme_proc as *const () as isize,
            );
            if old_proc != 0 {
                LISTVIEW_SUBCLASS_PROCS.with(|m| {
                    m.borrow_mut().insert(hwnd, old_proc);
                });
            }
        }
    }
    hwnd
}

fn fill_solid_rect(hdc: HDC, rc: &RECT, color: COLORREF) {
    let hbr = unsafe { CreateSolidBrush(color) };
    if hbr != 0 {
        unsafe {
            FillRect(hdc, rc, hbr);
            DeleteObject(hbr);
        }
    }
}

fn draw_sort_arrow(hdc: HDC, cx: i32, cy: i32, dpi: u32, ascending: bool, color: COLORREF) {
    let half_w = scale_for_dpi(4, dpi).max(3);
    let half_h = scale_for_dpi(2, dpi).max(2);
    let pts = if ascending {
        [
            POINT {
                x: cx,
                y: cy - half_h,
            },
            POINT {
                x: cx - half_w,
                y: cy + half_h,
            },
            POINT {
                x: cx + half_w,
                y: cy + half_h,
            },
        ]
    } else {
        [
            POINT {
                x: cx - half_w,
                y: cy - half_h,
            },
            POINT {
                x: cx + half_w,
                y: cy - half_h,
            },
            POINT {
                x: cx,
                y: cy + half_h,
            },
        ]
    };
    let hbr = unsafe { CreateSolidBrush(color) };
    let hpen = unsafe { CreatePen(PS_SOLID, 1, color) };
    if hbr != 0 && hpen != 0 {
        unsafe {
            let old_br = SelectObject(hdc, hbr);
            let old_pen = SelectObject(hdc, hpen);
            Polygon(hdc, pts.as_ptr(), 3);
            SelectObject(hdc, old_br);
            SelectObject(hdc, old_pen);
        }
    }
    if hbr != 0 {
        unsafe {
            DeleteObject(hbr);
        }
    }
    if hpen != 0 {
        unsafe {
            DeleteObject(hpen);
        }
    }
}

fn paint_dark_header_item(hwnd_header: HWND, nmcd: &NMCUSTOMDRAW) {
    let colors = current_pane_theme_colors();
    let rc = nmcd.rc;
    fill_solid_rect(nmcd.hdc, &rc, colors.header_bg);

    // 右端と下端の境界線
    let right_line = RECT {
        left: (rc.right - 1).max(rc.left),
        top: rc.top,
        right: rc.right,
        bottom: rc.bottom,
    };
    let bottom_line = RECT {
        left: rc.left,
        top: (rc.bottom - 1).max(rc.top),
        right: rc.right,
        bottom: rc.bottom,
    };
    fill_solid_rect(nmcd.hdc, &right_line, colors.header_border);
    fill_solid_rect(nmcd.hdc, &bottom_line, colors.header_border);

    let mut text_buf = [0u16; 128];
    let mut hdi = HDITEMW {
        mask: HDI_TEXT | HDI_FORMAT,
        pszText: text_buf.as_mut_ptr(),
        cchTextMax: text_buf.len() as i32,
        ..Default::default()
    };
    let got_item = unsafe {
        SendMessageW(
            hwnd_header,
            HDM_GETITEMW,
            nmcd.dwItemSpec,
            &raw mut hdi as LPARAM,
        ) != 0
    };
    if !got_item {
        return;
    }

    let dpi = get_window_dpi(hwnd_header);
    let pad_x = scale_for_dpi(8, dpi);
    let has_sort_up = (hdi.fmt & HDF_SORTUP) != 0;
    let has_sort_down = (hdi.fmt & HDF_SORTDOWN) != 0;
    let has_sort = has_sort_up || has_sort_down;
    let arrow_space = if has_sort { scale_for_dpi(16, dpi) } else { 0 };

    if has_sort && rc.right - rc.left > arrow_space + pad_x {
        let arrow_cx = rc.right - scale_for_dpi(10, dpi);
        let arrow_cy = (rc.top + rc.bottom) / 2;
        draw_sort_arrow(
            nmcd.hdc,
            arrow_cx,
            arrow_cy,
            dpi,
            has_sort_up,
            colors.header_fg,
        );
    }

    let text_len = text_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(text_buf.len()) as i32;
    let mut text_rc = RECT {
        left: rc.left + pad_x,
        top: rc.top,
        right: (rc.right - pad_x - arrow_space).max(rc.left + pad_x),
        bottom: (rc.bottom - 1).max(rc.top),
    };
    let align = if (hdi.fmt & HDF_RIGHT) != 0 {
        DT_RIGHT
    } else {
        DT_LEFT
    };

    unsafe {
        let hfont = SendMessageW(hwnd_header, WM_GETFONT, 0, 0) as HFONT;
        let old_font = if hfont != 0 {
            SelectObject(nmcd.hdc, hfont)
        } else {
            0
        };
        SetBkMode(nmcd.hdc, TRANSPARENT);
        SetTextColor(nmcd.hdc, colors.header_fg);
        DrawTextW(
            nmcd.hdc,
            text_buf.as_ptr(),
            text_len,
            &raw mut text_rc,
            align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        if old_font != 0 {
            SelectObject(nmcd.hdc, old_font);
        }
    }
}

unsafe extern "system" fn listview_header_theme_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let old_proc = LISTVIEW_SUBCLASS_PROCS.with(|m| m.borrow().get(&hwnd).copied().unwrap_or(0));
    let call_old = || {
        if old_proc != 0 {
            unsafe { CallWindowProcW(old_proc, hwnd, msg, wparam, lparam) }
        } else {
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    };

    catch_unwind(AssertUnwindSafe(|| {
        if msg == WM_NCDESTROY {
            LISTVIEW_SUBCLASS_PROCS.with(|m| {
                m.borrow_mut().remove(&hwnd);
            });
            return call_old();
        }
        if msg == WM_NOTIFY && lparam != 0 && !is_high_contrast() && is_dark_mode() {
            let nmhdr = unsafe { &*(lparam as *const NMHDR) };
            let h_header = unsafe { SendMessageW(hwnd, LVM_GETHEADER, 0, 0) as HWND };
            if h_header != 0 && nmhdr.hwndFrom == h_header && nmhdr.code == NM_CUSTOMDRAW {
                let nmcd = unsafe { &*(lparam as *const NMCUSTOMDRAW) };
                match nmcd.dwDrawStage {
                    CDDS_PREPAINT => {
                        let colors = current_pane_theme_colors();
                        let mut hrc = RECT::default();
                        if unsafe { GetClientRect(h_header, &raw mut hrc) } != 0 {
                            fill_solid_rect(nmcd.hdc, &hrc, colors.header_bg);
                            let bottom_line = RECT {
                                left: hrc.left,
                                top: (hrc.bottom - 1).max(hrc.top),
                                right: hrc.right,
                                bottom: hrc.bottom,
                            };
                            fill_solid_rect(nmcd.hdc, &bottom_line, colors.header_border);
                        }
                        return CDRF_NOTIFYITEMDRAW;
                    }
                    CDDS_ITEMPREPAINT => {
                        paint_dark_header_item(h_header, nmcd);
                        return CDRF_SKIPDEFAULT;
                    }
                    _ => {}
                }
            }
        }
        call_old()
    }))
    .unwrap_or_else(|_| call_old())
}

fn paint_dark_statusbar(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &raw mut ps) };
    if hdc == 0 {
        return;
    }

    let colors = current_pane_theme_colors();
    let mut rc = RECT::default();
    if unsafe { GetClientRect(hwnd, &raw mut rc) } != 0 {
        fill_solid_rect(hdc, &rc, colors.status_bg);
        let top_line = RECT {
            left: rc.left,
            top: rc.top,
            right: rc.right,
            bottom: (rc.top + 1).min(rc.bottom),
        };
        fill_solid_rect(hdc, &top_line, colors.status_border);

        let mut parts = [0i32; 8];
        let raw_count =
            unsafe { SendMessageW(hwnd, SB_GETPARTS, parts.len(), parts.as_mut_ptr() as LPARAM) }
                as usize;
        let part_count = raw_count.min(parts.len());

        let dpi = get_window_dpi(hwnd);
        let pad_x = scale_for_dpi(6, dpi);
        let hfont = unsafe { SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT };
        let old_font = if hfont != 0 {
            unsafe { SelectObject(hdc, hfont) }
        } else {
            0
        };
        unsafe {
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, colors.status_fg);
        }

        let mut left = rc.left;
        for (idx, &right_raw) in parts.iter().take(part_count).enumerate() {
            let right = if right_raw < 0 || right_raw > rc.right {
                rc.right
            } else {
                right_raw
            };
            let len_raw = unsafe { SendMessageW(hwnd, SB_GETTEXTLENGTHW, idx, 0) } as usize;
            let char_len = len_raw & 0xFFFF;
            if char_len > 0 {
                let mut buf = vec![0u16; char_len + 2];
                let copied =
                    unsafe { SendMessageW(hwnd, SB_GETTEXTW, idx, buf.as_mut_ptr() as LPARAM) }
                        as usize;
                let actual_len = (copied & 0xFFFF).min(buf.len());
                let mut text_rc = RECT {
                    left: left + pad_x,
                    top: rc.top + 1,
                    right: (right - pad_x).max(left + pad_x),
                    bottom: rc.bottom,
                };
                unsafe {
                    DrawTextW(
                        hdc,
                        buf.as_ptr(),
                        actual_len as i32,
                        &raw mut text_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
            }
            if idx + 1 < part_count && right > left && right < rc.right {
                let sep = RECT {
                    left: right - 1,
                    top: rc.top + scale_for_dpi(3, dpi),
                    right,
                    bottom: (rc.bottom - scale_for_dpi(3, dpi)).max(rc.top + 1),
                };
                fill_solid_rect(hdc, &sep, colors.status_border);
            }
            left = right;
        }

        if old_font != 0 {
            unsafe {
                SelectObject(hdc, old_font);
            }
        }
    }

    unsafe {
        EndPaint(hwnd, &raw const ps);
    }
}

unsafe extern "system" fn statusbar_dark_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let old_proc = STATUSBAR_SUBCLASS_PROCS.with(|m| m.borrow().get(&hwnd).copied().unwrap_or(0));
    let call_old = || {
        if old_proc != 0 {
            unsafe { CallWindowProcW(old_proc, hwnd, msg, wparam, lparam) }
        } else {
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    };

    catch_unwind(AssertUnwindSafe(|| {
        if msg == WM_NCDESTROY {
            STATUSBAR_SUBCLASS_PROCS.with(|m| {
                m.borrow_mut().remove(&hwnd);
            });
            return call_old();
        }
        if !is_high_contrast() && is_dark_mode() {
            if msg == WM_ERASEBKGND {
                return 1;
            }
            if msg == WM_PAINT {
                paint_dark_statusbar(hwnd);
                return 0;
            }
        }
        call_old()
    }))
    .unwrap_or_else(|_| call_old())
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
    let hwnd = create_zero_sized_child(
        hwnd_parent,
        "msctls_statusbar32",
        WS_CHILD | WS_VISIBLE,
        id,
        hinstance,
    );
    if hwnd != 0 {
        let old_proc = unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWLP_WNDPROC,
                statusbar_dark_proc as *const () as isize,
            )
        };
        if old_proc != 0 {
            STATUSBAR_SUBCLASS_PROCS.with(|m| {
                m.borrow_mut().insert(hwnd, old_proc);
            });
        }
    }
    hwnd
}
