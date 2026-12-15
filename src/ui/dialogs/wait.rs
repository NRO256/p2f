use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use super::super::controls::apply_font_to_controls;
use super::super::ffi::*;
use super::{
    DialogChildSpec, close_dialog, create_dialog_child, create_modal_dialog_window, guard_wnd_proc,
    handle_common_dialog_msg, run_modal_message_loop, set_dialog_def_id,
};

struct WaitDialogState {
    closed: Arc<AtomicBool>,
    done_flag: Arc<AtomicBool>,
    cancelled: bool,
}

thread_local! {
    static WAIT_DLG_STATE: RefCell<Option<WaitDialogState>> = const { RefCell::new(None) };
}

unsafe extern "system" fn wait_dlg_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guard_wnd_proc(hwnd, msg, wparam, lparam, || match msg {
        WM_APP_WORKER_WAKEUP => {
            let done = WAIT_DLG_STATE.with(|s| {
                s.borrow()
                    .as_ref()
                    .is_some_and(|st| st.done_flag.load(Ordering::Acquire))
            });
            if done {
                WAIT_DLG_STATE.with(|s| {
                    if let Some(st) = s.borrow().as_ref() {
                        st.closed.store(true, Ordering::Release);
                    }
                });
                close_dialog(hwnd);
            }
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            if id == IDCANCEL {
                WAIT_DLG_STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.cancelled = true;
                        st.closed.store(true, Ordering::Release);
                    }
                });
                close_dialog(hwnd);
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            WAIT_DLG_STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.cancelled = true;
                    st.closed.store(true, Ordering::Release);
                }
            });
            close_dialog(hwnd);
            0
        }
        WM_DESTROY => {
            WAIT_DLG_STATE.with(|s| {
                if let Some(st) = s.borrow().as_ref() {
                    st.closed.store(true, Ordering::Release);
                }
            });
            0
        }
        _ => handle_common_dialog_msg(hwnd, msg, wparam)
            .unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }),
    })
}

/// キャンセル時にワーカースレッドの終了を待たず（デタッチして）即座に UI を返すモーダル待機ダイアログ。
/// 完了時は `Some(T)`、ユーザーによるキャンセル時は `None` を返す。
pub(crate) fn run_cancellable_wait_dialog<T, F>(
    hwnd_parent: HWND,
    title: &str,
    message: &str,
    worker: F,
) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(&AtomicBool) -> T + Send + 'static,
{
    let Some((hwnd_dlg, hinst, hfont, dpi, prev_focus)) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_WaitDialogClass",
        wait_dlg_wnd_proc,
        title,
        420,
        112,
    ) else {
        let cancel = AtomicBool::new(false);
        return Some(worker(&cancel));
    };

    let h_msg = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "STATIC",
            text: message,
            style: WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
            x: 16,
            y: 14,
            w: 388,
            h: 40,
            id: 0,
        },
    );
    let h_cancel = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "BUTTON",
            text: "キャンセル",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            x: 314,
            y: 66,
            w: 90,
            h: 30,
            id: IDCANCEL,
        },
    );

    if hfont != 0 {
        apply_font_to_controls(&[h_msg, h_cancel], hfont);
    }

    let closed = Arc::new(AtomicBool::new(false));
    let done_flag = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<T>();

    WAIT_DLG_STATE.with(|s| {
        *s.borrow_mut() = Some(WaitDialogState {
            closed: Arc::clone(&closed),
            done_flag: Arc::clone(&done_flag),
            cancelled: false,
        });
    });

    let worker_closed = Arc::clone(&closed);
    let worker_done = Arc::clone(&done_flag);
    std::thread::spawn(move || {
        let result = worker(&worker_closed);
        if !worker_closed.load(Ordering::Acquire) {
            let _ = tx.send(result);
            worker_done.store(true, Ordering::Release);
            if !worker_closed.load(Ordering::Acquire) {
                unsafe {
                    PostMessageW(hwnd_dlg, WM_APP_WORKER_WAKEUP, 0, 0);
                }
            }
        }
    });

    set_dialog_def_id(IDCANCEL);
    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, h_cancel, prev_focus);

    let cancelled = WAIT_DLG_STATE.with(|s| s.borrow_mut().take().is_some_and(|st| st.cancelled));

    if cancelled { None } else { rx.try_recv().ok() }
}
