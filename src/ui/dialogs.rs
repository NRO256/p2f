use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use crate::fs::{ConflictAction, format_file_brief};

use super::controls::{apply_font_to_controls, create_default_font};
use super::ffi::*;
use super::helpers::{get_window_dpi, get_window_text, set_window_text, to_pcwstr};

const ID_OVERWRITE: usize = 1001;
const ID_OVERWRITE_ALL: usize = 1002;
const ID_SKIP: usize = 1003;
const ID_CLEAR_FILTER: usize = 1004;
const IDC_FILTER_EDIT: usize = 102;

struct FilterDialogState {
    hwnd_label: HWND,
    hwnd_edit: HWND,
    total_count: usize,
    on_change: Box<dyn FnMut(&str) -> usize>,
}

thread_local! {
    static DIALOG_RESULT: RefCell<Option<String>> = const { RefCell::new(None) };
    static DIALOG_EDIT_HWND: RefCell<HWND> = const { RefCell::new(0) };
    static OVERWRITE_RESULT: RefCell<ConflictAction> = const { RefCell::new(ConflictAction::Cancel) };
    static DIALOG_DEF_ID: RefCell<usize> = const { RefCell::new(IDOK) };
    static FILTER_RESULT: RefCell<Option<String>> = const { RefCell::new(None) };
    static FILTER_STATE: RefCell<Option<FilterDialogState>> = const { RefCell::new(None) };
    static PROGRESS_UI_STATE: RefCell<Option<ProgressUiState>> = const { RefCell::new(None) };
    static PROGRESS_IN_WAKEUP: Cell<bool> = const { Cell::new(false) };
    static PROGRESS_DEFERRED_CANCEL: Cell<bool> = const { Cell::new(false) };
}

enum ProgressWorkerEvent {
    Update {
        detail: String,
        summary: String,
        percent_x10: u32,
    },
    ConflictRequest {
        src: PathBuf,
        dst: PathBuf,
        is_move: bool,
        reply_tx: mpsc::Sender<ConflictAction>,
    },
    Finished,
}

struct ProgressUiState {
    hwnd_detail: HWND,
    hwnd_summary: HWND,
    hwnd_progress: HWND,
    hwnd_cancel: HWND,
    cancel_flag: Arc<AtomicBool>,
    wakeup_queued: Arc<AtomicBool>,
    rx: mpsc::Receiver<ProgressWorkerEvent>,
    finished: bool,
    last_text_update: Instant,
    has_drawn_initial_text: bool,
}

#[derive(Clone)]
pub(crate) struct ProgressReporter {
    cancel: Arc<AtomicBool>,
    wakeup_queued: Arc<AtomicBool>,
    tx: mpsc::Sender<ProgressWorkerEvent>,
    hwnd_dlg: HWND,
}

fn coalesce_wakeup_with<F>(wakeup_queued: &AtomicBool, mut post_fn: F) -> bool
where
    F: FnMut() -> bool,
{
    if wakeup_queued.swap(true, Ordering::AcqRel) {
        return false;
    }
    if !post_fn() {
        wakeup_queued.store(false, Ordering::Release);
        return false;
    }
    true
}

fn post_worker_wakeup(hwnd_dlg: HWND, wakeup_queued: &AtomicBool) {
    coalesce_wakeup_with(wakeup_queued, || unsafe {
        PostMessageW(hwnd_dlg, WM_APP_WORKER_WAKEUP, 0, 0) != 0
    });
}

impl ProgressReporter {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub(crate) fn cancel_flag(&self) -> &Arc<AtomicBool> {
        &self.cancel
    }

    pub(crate) fn update(&self, detail: &str, summary: &str, current: u64, total: u64) {
        let percent_x10 = if total > 0 {
            ((current.min(total) as u128 * 1000) / total as u128) as u32
        } else {
            0
        };
        let _ = self.tx.send(ProgressWorkerEvent::Update {
            detail: detail.to_string(),
            summary: summary.to_string(),
            percent_x10,
        });
        post_worker_wakeup(self.hwnd_dlg, &self.wakeup_queued);
    }

    pub(crate) fn ask_overwrite(
        &self,
        src: PathBuf,
        dst: PathBuf,
        is_move: bool,
    ) -> ConflictAction {
        let (reply_tx, reply_rx) = mpsc::channel();
        if self
            .tx
            .send(ProgressWorkerEvent::ConflictRequest {
                src,
                dst,
                is_move,
                reply_tx,
            })
            .is_err()
        {
            return ConflictAction::Cancel;
        }
        post_worker_wakeup(self.hwnd_dlg, &self.wakeup_queued);
        reply_rx.recv().unwrap_or(ConflictAction::Cancel)
    }
}

struct WorkerFinishGuard {
    tx: mpsc::Sender<ProgressWorkerEvent>,
    wakeup_queued: Arc<AtomicBool>,
    hwnd_dlg: HWND,
}

impl Drop for WorkerFinishGuard {
    fn drop(&mut self) {
        let _ = self.tx.send(ProgressWorkerEvent::Finished);
        self.wakeup_queued.store(false, Ordering::Release);
        for _ in 0..5 {
            if unsafe { IsWindow(self.hwnd_dlg) == 0 } {
                break;
            }
            if unsafe { PostMessageW(self.hwnd_dlg, WM_APP_WORKER_WAKEUP, 0, 0) != 0 } {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

pub(crate) fn scale_for_dpi(px: i32, dpi: u32) -> i32 {
    ((px as i64 * dpi as i64 + 48) / 96) as i32
}

fn calc_window_size(client_w: i32, client_h: i32, style: DWORD, dpi: u32) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    let ok = unsafe { AdjustWindowRectExForDpi(&raw mut rc, style, 0, 0, dpi) };
    if ok != 0 {
        (rc.right - rc.left, rc.bottom - rc.top)
    } else {
        (
            client_w + scale_for_dpi(16, dpi),
            client_h + scale_for_dpi(39, dpi),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn create_dialog_child(
    hwnd_parent: HWND,
    class_name: &str,
    text: &str,
    style: DWORD,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
    hinstance: HINSTANCE,
    dpi: u32,
) -> HWND {
    let class_w = to_pcwstr(class_name);
    let text_w = to_pcwstr(text);
    unsafe {
        CreateWindowExW(
            0,
            class_w.as_ptr(),
            text_w.as_ptr(),
            style,
            scale_for_dpi(x, dpi),
            scale_for_dpi(y, dpi),
            scale_for_dpi(w, dpi),
            scale_for_dpi(h, dpi),
            hwnd_parent,
            id as HMENU,
            hinstance,
            null_mut(),
        )
    }
}

fn create_modal_dialog_window(
    hwnd_parent: HWND,
    class_name_str: &str,
    wnd_proc: unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT,
    title: &str,
    base_client_w: i32,
    base_client_h: i32,
) -> Option<(HWND, HINSTANCE, HFONT, u32, HWND)> {
    let hinst = unsafe { GetModuleHandleW(null_mut()) };
    let class_name = to_pcwstr(class_name_str);

    let wnd_class = WNDCLASSEXW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(0, IDC_ARROW as *const u16) },
        hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
        lpszClassName: class_name.as_ptr(),
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&raw const wnd_class);
    }

    let dpi = get_window_dpi(hwnd_parent);
    let style = WS_OVERLAPPEDWINDOW & !(WS_THICKFRAME | WS_MAXIMIZEBOX);
    let client_w = scale_for_dpi(base_client_w, dpi);
    let client_h = scale_for_dpi(base_client_h, dpi);
    let (dlg_w, dlg_h) = calc_window_size(client_w, client_h, style, dpi);

    // 親ウィンドウ中央に配置（スクリーン座標）
    let prev_focus = unsafe { GetFocus() };
    let mut parent_rect = RECT::default();
    let has_parent_rect = unsafe { GetWindowRect(hwnd_parent, &mut parent_rect) != 0 };
    let (px, py) = if has_parent_rect {
        let pw = parent_rect.right - parent_rect.left;
        let ph = parent_rect.bottom - parent_rect.top;
        (
            parent_rect.left + (pw - dlg_w) / 2,
            parent_rect.top + (ph - dlg_h) / 2,
        )
    } else {
        (CW_USEDEFAULT, CW_USEDEFAULT)
    };

    let title_w = to_pcwstr(title);
    let hwnd_dlg = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title_w.as_ptr(),
            style,
            px,
            py,
            dlg_w,
            dlg_h,
            hwnd_parent,
            0,
            hinst,
            null_mut(),
        )
    };

    if hwnd_dlg == 0 {
        return None;
    }

    let hfont = create_default_font(hwnd_dlg);
    Some((hwnd_dlg, hinst, hfont, dpi, prev_focus))
}

fn close_dialog(hwnd: HWND) {
    if hwnd != 0 {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
        }
    }
}

fn run_modal_message_loop(
    hwnd_dlg: HWND,
    hwnd_parent: HWND,
    hfont: HFONT,
    initial_focus: HWND,
    prev_focus: HWND,
) {
    unsafe {
        SetWindowLongPtrW(hwnd_dlg, GWLP_USERDATA, 0);
        EnableWindow(hwnd_parent, 0);
        ShowWindow(hwnd_dlg, SW_SHOW);
        UpdateWindow(hwnd_dlg);
        if initial_focus != 0 {
            SetFocus(initial_focus);
        }
    }

    let is_open =
        |dlg: HWND| unsafe { IsWindow(dlg) != 0 && GetWindowLongPtrW(dlg, GWLP_USERDATA) == 0 };

    let mut msg = MSG::default();
    while is_open(hwnd_dlg) && unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
        if unsafe { IsDialogMessageW(hwnd_dlg, &raw const msg) } != 0 {
            if !is_open(hwnd_dlg) {
                break;
            }
            continue;
        }

        unsafe {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }

        if !is_open(hwnd_dlg) {
            break;
        }
    }

    unsafe {
        EnableWindow(hwnd_parent, 1);
        if IsWindow(hwnd_dlg) != 0 {
            SetWindowLongPtrW(hwnd_dlg, GWLP_USERDATA, 0);
            DestroyWindow(hwnd_dlg);
        }
        if hfont != 0 {
            DeleteObject(hfont);
        }
        if hwnd_parent != 0 {
            SetForegroundWindow(hwnd_parent);
        }
        if prev_focus != 0 && IsWindow(prev_focus) != 0 {
            SetFocus(prev_focus);
        } else if hwnd_parent != 0 {
            SetFocus(hwnd_parent);
        }
    }
}

fn handle_common_dialog_msg(hwnd: HWND, msg: UINT, wparam: WPARAM) -> Option<LRESULT> {
    match msg {
        DM_GETDEFID => {
            let def_id = DIALOG_DEF_ID.with(|d| *d.borrow());
            Some((((DC_HASDEFID << 16) | (def_id & 0xFFFF)) as isize) as LRESULT)
        }
        DM_SETDEFID => {
            DIALOG_DEF_ID.with(|d| *d.borrow_mut() = wparam & 0xFFFF);
            Some(1)
        }
        WM_CLOSE => {
            close_dialog(hwnd);
            Some(0)
        }
        _ => None,
    }
}

pub(crate) fn prompt_input(
    hwnd_parent: HWND,
    title: &str,
    label: &str,
    default_text: &str,
    select_name_only: bool,
) -> Option<String> {
    DIALOG_RESULT.with(|r| *r.borrow_mut() = None);
    DIALOG_EDIT_HWND.with(|e| *e.borrow_mut() = 0);
    DIALOG_DEF_ID.with(|d| *d.borrow_mut() = IDOK);

    let (hwnd_dlg, hinst, hfont, dpi, prev_focus) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_PromptDialogClass",
        prompt_wnd_proc,
        title,
        420,
        128,
    )?;

    let h_label = create_dialog_child(
        hwnd_dlg,
        "Static",
        label,
        WS_CHILD | WS_VISIBLE,
        16,
        14,
        388,
        22,
        0,
        hinst,
        dpi,
    );
    let h_edit = create_dialog_child(
        hwnd_dlg,
        "Edit",
        default_text,
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
        16,
        42,
        388,
        28,
        101,
        hinst,
        dpi,
    );
    DIALOG_EDIT_HWND.with(|e| *e.borrow_mut() = h_edit);

    let h_ok = create_dialog_child(
        hwnd_dlg,
        "Button",
        "OK",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
        214,
        84,
        90,
        30,
        IDOK,
        hinst,
        dpi,
    );
    let h_cancel = create_dialog_child(
        hwnd_dlg,
        "Button",
        "キャンセル",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP,
        314,
        84,
        90,
        30,
        IDCANCEL,
        hinst,
        dpi,
    );

    apply_font_to_controls(&[h_label, h_edit, h_ok, h_cancel], hfont);

    // 選択範囲の設定（EM_SETSEL は UTF-16 コード単位の文字数を要求）
    let sel_end: LPARAM = if select_name_only && !default_text.is_empty() {
        let stem = match default_text.rfind('.') {
            Some(dot_idx) if dot_idx > 0 => &default_text[..dot_idx],
            _ => default_text,
        };
        stem.encode_utf16().count() as LPARAM
    } else {
        -1
    };
    unsafe {
        SendMessageW(h_edit, EM_SETSEL, 0, sel_end);
    }

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_edit, prev_focus);
    DIALOG_RESULT.with(|r| r.borrow_mut().take())
}

pub(crate) fn prompt_overwrite_confirm(
    hwnd_parent: HWND,
    src: &Path,
    dst: &Path,
    is_move: bool,
) -> ConflictAction {
    OVERWRITE_RESULT.with(|r| *r.borrow_mut() = ConflictAction::Cancel);
    DIALOG_DEF_ID.with(|d| *d.borrow_mut() = ID_SKIP);

    let Some((hwnd_dlg, hinst, hfont, dpi, prev_focus)) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_OverwriteDialogClass",
        overwrite_wnd_proc,
        "ファイルの上書き確認",
        480,
        182,
    ) else {
        return ConflictAction::Cancel;
    };

    let op_label = if is_move { "移動" } else { "コピー" };
    let file_name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let src_info = format_file_brief(src);
    let dst_info = format_file_brief(dst);
    let msg = format!(
        "{op_label}先に同名のファイルが既に存在します。\n\n\
        ファイル名: {file_name}\n\
        {op_label}元: {src_info}\n\
        {op_label}先: {dst_info}\n\n\
        上書きしますか？"
    );

    let h_label = create_dialog_child(
        hwnd_dlg,
        "Static",
        &msg,
        WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
        16,
        14,
        448,
        112,
        0,
        hinst,
        dpi,
    );
    let h_overwrite = create_dialog_child(
        hwnd_dlg,
        "Button",
        "上書き(&O)",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP,
        16,
        138,
        102,
        30,
        ID_OVERWRITE,
        hinst,
        dpi,
    );
    let h_overwrite_all = create_dialog_child(
        hwnd_dlg,
        "Button",
        "すべて上書き(&A)",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP,
        126,
        138,
        122,
        30,
        ID_OVERWRITE_ALL,
        hinst,
        dpi,
    );
    let h_skip = create_dialog_child(
        hwnd_dlg,
        "Button",
        "スキップ(&S)",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
        256,
        138,
        104,
        30,
        ID_SKIP,
        hinst,
        dpi,
    );
    let h_cancel = create_dialog_child(
        hwnd_dlg,
        "Button",
        "キャンセル",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP,
        368,
        138,
        96,
        30,
        IDCANCEL,
        hinst,
        dpi,
    );

    apply_font_to_controls(
        &[h_label, h_overwrite, h_overwrite_all, h_skip, h_cancel],
        hfont,
    );

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_skip, prev_focus);
    OVERWRITE_RESULT.with(|r| *r.borrow())
}

fn format_filter_label(matched: usize, total: usize) -> String {
    format!("絞り込みキーワード(&F)（一致: {matched} / {total} 件、空で解除）:")
}

pub(crate) fn prompt_filter_keyword(
    hwnd_parent: HWND,
    initial_query: Option<&str>,
    initial_matched: usize,
    total_count: usize,
    on_change: Box<dyn FnMut(&str) -> usize>,
) -> Option<String> {
    FILTER_RESULT.with(|r| *r.borrow_mut() = None);
    FILTER_STATE.with(|s| *s.borrow_mut() = None);
    DIALOG_DEF_ID.with(|d| *d.borrow_mut() = IDOK);

    let (hwnd_dlg, hinst, hfont, dpi, prev_focus) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_FilterDialogClass",
        filter_wnd_proc,
        "フォルダ内検索・絞り込み",
        440,
        132,
    )?;

    let initial_text = initial_query.unwrap_or("");
    let label_text = format_filter_label(initial_matched, total_count);

    let h_label = create_dialog_child(
        hwnd_dlg,
        "Static",
        &label_text,
        WS_CHILD | WS_VISIBLE,
        16,
        14,
        408,
        22,
        0,
        hinst,
        dpi,
    );
    let h_edit = create_dialog_child(
        hwnd_dlg,
        "Edit",
        initial_text,
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
        16,
        42,
        408,
        28,
        IDC_FILTER_EDIT,
        hinst,
        dpi,
    );

    let h_ok = create_dialog_child(
        hwnd_dlg,
        "Button",
        "OK",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
        134,
        86,
        90,
        30,
        IDOK,
        hinst,
        dpi,
    );
    let h_clear = create_dialog_child(
        hwnd_dlg,
        "Button",
        "解除(&R)",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP,
        234,
        86,
        90,
        30,
        ID_CLEAR_FILTER,
        hinst,
        dpi,
    );
    let h_cancel = create_dialog_child(
        hwnd_dlg,
        "Button",
        "キャンセル",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP,
        334,
        86,
        90,
        30,
        IDCANCEL,
        hinst,
        dpi,
    );

    apply_font_to_controls(&[h_label, h_edit, h_ok, h_clear, h_cancel], hfont);

    unsafe {
        SendMessageW(h_edit, EM_SETSEL, 0, -1);
    }

    FILTER_STATE.with(|s| {
        *s.borrow_mut() = Some(FilterDialogState {
            hwnd_label: h_label,
            hwnd_edit: h_edit,
            total_count,
            on_change,
        });
    });

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_edit, prev_focus);
    FILTER_STATE.with(|s| *s.borrow_mut() = None);
    FILTER_RESULT.with(|r| r.borrow_mut().take())
}

fn confirm_dialog(h_edit: HWND, hwnd_dlg: HWND) {
    let text = get_window_text(h_edit);
    let trimmed = text.trim();
    if !trimmed.is_empty() {
        DIALOG_RESULT.with(|r| *r.borrow_mut() = Some(trimmed.to_string()));
    }
    close_dialog(hwnd_dlg);
}

fn guard_wnd_proc<F>(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM, f: F) -> LRESULT
where
    F: FnOnce() -> LRESULT,
{
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(res) => res,
        Err(_) => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn prompt_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || {
        if let Some(res) = handle_common_dialog_msg(hwnd, msg, wparam) {
            return res;
        }

        match msg {
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                if id == IDOK {
                    let h_edit = DIALOG_EDIT_HWND.with(|e| *e.borrow());
                    confirm_dialog(h_edit, hwnd);
                    0
                } else if id == IDCANCEL {
                    close_dialog(hwnd);
                    0
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    })
}

unsafe extern "system" fn overwrite_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || {
        if let Some(res) = handle_common_dialog_msg(hwnd, msg, wparam) {
            return res;
        }

        match msg {
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                let action = match id {
                    ID_OVERWRITE => Some(ConflictAction::Overwrite),
                    ID_OVERWRITE_ALL => Some(ConflictAction::OverwriteAll),
                    ID_SKIP => Some(ConflictAction::Skip),
                    IDCANCEL => Some(ConflictAction::Cancel),
                    _ => None,
                };
                if let Some(act) = action {
                    OVERWRITE_RESULT.with(|r| *r.borrow_mut() = act);
                    close_dialog(hwnd);
                    0
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    })
}

unsafe extern "system" fn filter_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || {
        if let Some(res) = handle_common_dialog_msg(hwnd, msg, wparam) {
            return res;
        }

        match msg {
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                let code = (wparam >> 16) & 0xFFFF;
                if id == IDC_FILTER_EDIT && code == EN_CHANGE {
                    if let Some(mut state) = FILTER_STATE.with(|s| s.borrow_mut().take()) {
                        let query = get_window_text(state.hwnd_edit);
                        let matched = (state.on_change)(&query);
                        let label = format_filter_label(matched, state.total_count);
                        set_window_text(state.hwnd_label, &label);
                        FILTER_STATE.with(|s| *s.borrow_mut() = Some(state));
                    }
                    return 0;
                }
                if id == IDOK {
                    let query = FILTER_STATE
                        .with(|s| {
                            s.borrow()
                                .as_ref()
                                .map(|st| get_window_text(st.hwnd_edit).trim().to_string())
                        })
                        .unwrap_or_default();
                    FILTER_RESULT.with(|r| *r.borrow_mut() = Some(query));
                    close_dialog(hwnd);
                    0
                } else if id == ID_CLEAR_FILTER {
                    FILTER_RESULT.with(|r| *r.borrow_mut() = Some(String::new()));
                    close_dialog(hwnd);
                    0
                } else if id == IDCANCEL {
                    close_dialog(hwnd);
                    0
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    })
}

pub(crate) fn run_with_progress_dialog<T, F>(
    hwnd_parent: HWND,
    title: &str,
    initial_detail: &str,
    worker_fn: F,
) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(ProgressReporter) -> T + Send + 'static,
{
    PROGRESS_UI_STATE.with(|s| *s.borrow_mut() = None);

    let (hwnd_dlg, hinst, hfont, dpi, prev_focus) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_ProgressDialogClass",
        progress_wnd_proc,
        title,
        460,
        154,
    )?;

    let h_detail = create_dialog_child(
        hwnd_dlg,
        "Static",
        initial_detail,
        WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
        16,
        14,
        428,
        24,
        0,
        hinst,
        dpi,
    );
    let h_summary = create_dialog_child(
        hwnd_dlg,
        "Static",
        "準備中...",
        WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
        16,
        42,
        428,
        22,
        0,
        hinst,
        dpi,
    );
    let h_progress = create_dialog_child(
        hwnd_dlg,
        "msctls_progress32",
        "",
        WS_CHILD | WS_VISIBLE,
        16,
        72,
        428,
        24,
        0,
        hinst,
        dpi,
    );
    let h_cancel = create_dialog_child(
        hwnd_dlg,
        "Button",
        "キャンセル",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
        344,
        110,
        100,
        30,
        IDCANCEL,
        hinst,
        dpi,
    );

    apply_font_to_controls(&[h_detail, h_summary, h_cancel], hfont);
    unsafe {
        SendMessageW(h_progress, PBM_SETRANGE32, 0, 1000);
        SendMessageW(h_progress, PBM_SETPOS, 0, 0);
    }

    let cancel_flag = Arc::new(AtomicBool::new(false));
    let wakeup_queued = Arc::new(AtomicBool::new(false));
    let (ev_tx, ev_rx) = mpsc::channel();
    let (res_tx, res_rx) = mpsc::channel();

    PROGRESS_IN_WAKEUP.with(|w| w.set(false));
    PROGRESS_DEFERRED_CANCEL.with(|c| c.set(false));
    PROGRESS_UI_STATE.with(|s| {
        *s.borrow_mut() = Some(ProgressUiState {
            hwnd_detail: h_detail,
            hwnd_summary: h_summary,
            hwnd_progress: h_progress,
            hwnd_cancel: h_cancel,
            cancel_flag: Arc::clone(&cancel_flag),
            wakeup_queued: Arc::clone(&wakeup_queued),
            rx: ev_rx,
            finished: false,
            last_text_update: Instant::now(),
            has_drawn_initial_text: false,
        });
    });

    let reporter = ProgressReporter {
        cancel: Arc::clone(&cancel_flag),
        wakeup_queued: Arc::clone(&wakeup_queued),
        tx: ev_tx.clone(),
        hwnd_dlg,
    };

    let join_handle = std::thread::spawn(move || {
        let _finish_guard = WorkerFinishGuard {
            tx: ev_tx,
            wakeup_queued,
            hwnd_dlg,
        };
        let value = worker_fn(reporter);
        let _ = res_tx.send(value);
    });

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_cancel, prev_focus);
    PROGRESS_UI_STATE.with(|s| *s.borrow_mut() = None);

    let _ = join_handle.join();
    res_rx.try_recv().ok()
}

fn apply_progress_text_update(ui: &ProgressUiState, detail: &str, summary: &str) {
    set_window_text(ui.hwnd_detail, detail);
    set_window_text(ui.hwnd_summary, summary);
}

fn request_progress_cancel(hwnd_dlg: HWND, ui: &ProgressUiState) {
    ui.cancel_flag.store(true, Ordering::Release);
    unsafe {
        if GetFocus() == ui.hwnd_cancel {
            SetFocus(hwnd_dlg);
        }
        EnableWindow(ui.hwnd_cancel, 0);
    }
    set_window_text(ui.hwnd_summary, "キャンセルしています...");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProgressCloseAction {
    CloseNow,
    RequestCancel,
    DeferCancel,
}

fn decide_progress_close_action(ui_finished: Option<bool>, in_wakeup: bool) -> ProgressCloseAction {
    match (ui_finished, in_wakeup) {
        (Some(true), _) | (None, false) => ProgressCloseAction::CloseNow,
        (Some(false), _) => ProgressCloseAction::RequestCancel,
        (None, true) => ProgressCloseAction::DeferCancel,
    }
}

struct WakeupScopeGuard;

impl WakeupScopeGuard {
    fn enter() -> Self {
        PROGRESS_IN_WAKEUP.with(|w| w.set(true));
        Self
    }
}

impl Drop for WakeupScopeGuard {
    fn drop(&mut self) {
        PROGRESS_IN_WAKEUP.with(|w| w.set(false));
    }
}

fn handle_progress_cancel_or_close(hwnd: HWND) {
    let in_wakeup = PROGRESS_IN_WAKEUP.with(Cell::get);
    let action = PROGRESS_UI_STATE.with(|s| {
        let ui_finished = s
            .try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|u| u.finished));
        let act = decide_progress_close_action(ui_finished, in_wakeup);
        if act == ProgressCloseAction::RequestCancel
            && let Ok(guard) = s.try_borrow()
            && let Some(ui) = guard.as_ref()
        {
            request_progress_cancel(hwnd, ui);
        }
        act
    });
    match action {
        ProgressCloseAction::CloseNow => close_dialog(hwnd),
        ProgressCloseAction::RequestCancel => {}
        ProgressCloseAction::DeferCancel => {
            PROGRESS_DEFERRED_CANCEL.with(|c| c.set(true));
        }
    }
}

unsafe extern "system" fn progress_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || match msg {
        DM_GETDEFID => (((DC_HASDEFID << 16) | (IDCANCEL & 0xFFFF)) as isize) as LRESULT,
        WM_CLOSE => {
            handle_progress_cancel_or_close(hwnd);
            0
        }
        WM_COMMAND => {
            if (wparam & 0xFFFF) == IDCANCEL {
                handle_progress_cancel_or_close(hwnd);
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_APP_WORKER_WAKEUP => {
            let Some(mut ui) = PROGRESS_UI_STATE.with(|s| s.borrow_mut().take()) else {
                return 0;
            };
            let _wakeup_guard = WakeupScopeGuard::enter();
            ui.wakeup_queued.store(false, Ordering::Release);

            let mut pending_update: Option<(String, String, u32)> = None;
            loop {
                match ui.rx.try_recv() {
                    Ok(ProgressWorkerEvent::Update {
                        detail,
                        summary,
                        percent_x10,
                    }) => {
                        pending_update = Some((detail, summary, percent_x10));
                    }
                    Ok(ProgressWorkerEvent::ConflictRequest {
                        src,
                        dst,
                        is_move,
                        reply_tx,
                    }) => {
                        if let Some((d, sum, px)) = pending_update.take() {
                            unsafe {
                                SendMessageW(ui.hwnd_progress, PBM_SETPOS, px as WPARAM, 0);
                            }
                            apply_progress_text_update(&ui, &d, &sum);
                            ui.last_text_update = Instant::now();
                            ui.has_drawn_initial_text = true;
                        }
                        let act = prompt_overwrite_confirm(hwnd, &src, &dst, is_move);
                        if act == ConflictAction::Cancel {
                            request_progress_cancel(hwnd, &ui);
                        }
                        let _ = reply_tx.send(act);
                    }
                    Ok(ProgressWorkerEvent::Finished) | Err(mpsc::TryRecvError::Disconnected) => {
                        ui.finished = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }

            if PROGRESS_DEFERRED_CANCEL.with(|c| c.replace(false)) && !ui.finished {
                request_progress_cancel(hwnd, &ui);
            }

            if let Some((detail, summary, percent_x10)) = pending_update {
                unsafe {
                    SendMessageW(ui.hwnd_progress, PBM_SETPOS, percent_x10 as WPARAM, 0);
                }
                let now = Instant::now();
                if !ui.has_drawn_initial_text
                    || now.duration_since(ui.last_text_update) >= Duration::from_millis(120)
                {
                    apply_progress_text_update(&ui, &detail, &summary);
                    ui.last_text_update = now;
                    ui.has_drawn_initial_text = true;
                }
            }

            let should_destroy = ui.finished;
            PROGRESS_UI_STATE.with(|s| *s.borrow_mut() = Some(ui));

            if should_destroy {
                close_dialog(hwnd);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    })
}

#[cfg(test)]
mod tests {
    use super::super::ffi::{WS_MAXIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_THICKFRAME};
    use super::{calc_window_size, scale_for_dpi};

    #[test]
    fn test_scale_for_dpi() {
        assert_eq!(scale_for_dpi(100, 96), 100);
        assert_eq!(scale_for_dpi(100, 144), 150);
        assert_eq!(scale_for_dpi(100, 192), 200);
        assert_eq!(scale_for_dpi(90, 144), 135);
    }

    #[test]
    fn test_calc_window_size_scales_with_dpi() {
        let style = WS_OVERLAPPEDWINDOW & !(WS_THICKFRAME | WS_MAXIMIZEBOX);
        let (w96, h96) = calc_window_size(420, 128, style, 96);
        let (w144, h144) =
            calc_window_size(scale_for_dpi(420, 144), scale_for_dpi(128, 144), style, 144);
        assert!(w96 >= 420);
        assert!(h96 > 128);
        assert!(w144 > w96);
        assert!(h144 > h96);
    }

    #[test]
    fn test_wakeup_coalescing_and_progress_close_decision() {
        use super::{ProgressCloseAction, coalesce_wakeup_with, decide_progress_close_action};
        use std::sync::atomic::{AtomicBool, Ordering};

        let queued = AtomicBool::new(false);
        let mut post_count = 0usize;
        assert!(coalesce_wakeup_with(&queued, || {
            post_count += 1;
            true
        }));
        // 既にキュー済みならPostMessage相当を抑制する
        assert!(!coalesce_wakeup_with(&queued, || {
            post_count += 1;
            true
        }));
        assert_eq!(post_count, 1);

        // クリア後は再送信でき、送信失敗時はフラグを戻す
        queued.store(false, Ordering::Release);
        assert!(!coalesce_wakeup_with(&queued, || false));
        assert!(!queued.load(Ordering::Acquire));

        assert_eq!(
            decide_progress_close_action(Some(true), false),
            ProgressCloseAction::CloseNow
        );
        assert_eq!(
            decide_progress_close_action(Some(false), false),
            ProgressCloseAction::RequestCancel
        );
        assert_eq!(
            decide_progress_close_action(None, true),
            ProgressCloseAction::DeferCancel
        );
        assert_eq!(
            decide_progress_close_action(None, false),
            ProgressCloseAction::CloseNow
        );
    }
}
