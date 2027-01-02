use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use crate::fs::ConflictAction;

use super::super::controls::apply_font_to_controls;
use super::super::ffi::*;
use super::super::helpers::set_window_text;
use super::overwrite::prompt_overwrite_confirm;
use super::{
    DialogChildSpec, cleanup_unshown_modal_dialog, close_dialog, create_dialog_child,
    create_modal_dialog_window, guard_wnd_proc, handle_common_dialog_msg, push_dialog_def_id,
    run_modal_message_loop,
};

thread_local! {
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

const TIMER_PROGRESS_FLUSH: usize = 1;
const PROGRESS_TEXT_THROTTLE_MS: u64 = 120;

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
    deferred_text: Option<(String, String)>,
    timer_armed: bool,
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

struct ProgressDialogControls {
    detail: HWND,
    summary: HWND,
    progress: HWND,
    cancel: HWND,
}

fn create_progress_dialog_controls(
    hwnd_dlg: HWND,
    hinst: HINSTANCE,
    hfont: HFONT,
    dpi: u32,
    initial_detail: &str,
) -> ProgressDialogControls {
    let h_detail = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: initial_detail,
            style: WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
            x: 16,
            y: 14,
            w: 428,
            h: 24,
            id: 0,
        },
    );
    let h_summary = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Static",
            text: "準備中...",
            style: WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
            x: 16,
            y: 42,
            w: 428,
            h: 22,
            id: 0,
        },
    );
    let h_progress = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "msctls_progress32",
            text: "",
            style: WS_CHILD | WS_VISIBLE,
            x: 16,
            y: 72,
            w: 428,
            h: 24,
            id: 0,
        },
    );
    let h_cancel = create_dialog_child(
        hwnd_dlg,
        hinst,
        dpi,
        &DialogChildSpec {
            class_name: "Button",
            text: "キャンセル",
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            x: 344,
            y: 110,
            w: 100,
            h: 30,
            id: IDCANCEL,
        },
    );

    apply_font_to_controls(&[h_detail, h_summary, h_cancel], hfont);
    unsafe {
        SendMessageW(h_progress, PBM_SETRANGE32, 0, 1000);
        SendMessageW(h_progress, PBM_SETPOS, 0, 0);
    }

    ProgressDialogControls {
        detail: h_detail,
        summary: h_summary,
        progress: h_progress,
        cancel: h_cancel,
    }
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
    let _def_id_guard = push_dialog_def_id(IDCANCEL);

    let (hwnd_dlg, hinst, hfont, dpi, prev_focus) = create_modal_dialog_window(
        hwnd_parent,
        "P2F_ProgressDialogClass",
        progress_wnd_proc,
        title,
        460,
        154,
    )?;

    let controls = create_progress_dialog_controls(hwnd_dlg, hinst, hfont, dpi, initial_detail);

    let cancel_flag = Arc::new(AtomicBool::new(false));
    let wakeup_queued = Arc::new(AtomicBool::new(false));
    let (ev_tx, ev_rx) = mpsc::channel();
    let (res_tx, res_rx) = mpsc::channel();

    PROGRESS_IN_WAKEUP.with(|w| w.set(false));
    PROGRESS_DEFERRED_CANCEL.with(|c| c.set(false));
    PROGRESS_UI_STATE.with(|s| {
        *s.borrow_mut() = Some(ProgressUiState {
            hwnd_detail: controls.detail,
            hwnd_summary: controls.summary,
            hwnd_progress: controls.progress,
            hwnd_cancel: controls.cancel,
            cancel_flag: Arc::clone(&cancel_flag),
            wakeup_queued: Arc::clone(&wakeup_queued),
            rx: ev_rx,
            finished: false,
            last_text_update: Instant::now(),
            has_drawn_initial_text: false,
            deferred_text: None,
            timer_armed: false,
        });
    });

    let reporter = ProgressReporter {
        cancel: Arc::clone(&cancel_flag),
        wakeup_queued: Arc::clone(&wakeup_queued),
        tx: ev_tx.clone(),
        hwnd_dlg,
    };

    let Ok(join_handle) = std::thread::Builder::new()
        .name("p2f-progress-worker".to_string())
        .spawn(move || {
            let _finish_guard = WorkerFinishGuard {
                tx: ev_tx,
                wakeup_queued,
                hwnd_dlg,
            };
            let value = worker_fn(reporter);
            let _ = res_tx.send(value);
        })
    else {
        cancel_flag.store(true, Ordering::Release);
        PROGRESS_UI_STATE.with(|s| *s.borrow_mut() = None);
        cleanup_unshown_modal_dialog(hwnd_dlg, hfont);
        return None;
    };

    run_modal_message_loop(hwnd_dlg, hwnd_parent, hfont, controls.cancel, prev_focus);
    cancel_flag.store(true, Ordering::Release);
    PROGRESS_UI_STATE.with(|s| *s.borrow_mut() = None);

    let _ = join_handle.join();
    res_rx.try_recv().ok()
}

fn apply_progress_text_update(ui: &ProgressUiState, detail: &str, summary: &str) {
    set_window_text(ui.hwnd_detail, detail);
    set_window_text(ui.hwnd_summary, summary);
}

fn disarm_progress_flush_timer(hwnd: HWND, ui: &mut ProgressUiState) {
    if ui.timer_armed {
        unsafe {
            KillTimer(hwnd, TIMER_PROGRESS_FLUSH);
        }
        ui.timer_armed = false;
    }
}

fn flush_progress_text(hwnd: HWND, ui: &mut ProgressUiState, detail: &str, summary: &str) {
    disarm_progress_flush_timer(hwnd, ui);
    ui.deferred_text = None;
    apply_progress_text_update(ui, detail, summary);
    ui.last_text_update = Instant::now();
    ui.has_drawn_initial_text = true;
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

fn handle_progress_flush_timer(hwnd: HWND) {
    PROGRESS_UI_STATE.with(|s| {
        if let Ok(mut guard) = s.try_borrow_mut()
            && let Some(ui) = guard.as_mut()
        {
            disarm_progress_flush_timer(hwnd, ui);
            if let Some((detail, summary)) = ui.deferred_text.take() {
                apply_progress_text_update(ui, &detail, &summary);
                ui.last_text_update = Instant::now();
                ui.has_drawn_initial_text = true;
            }
        }
    });
}

fn drain_progress_worker_events(
    hwnd: HWND,
    ui: &mut ProgressUiState,
) -> Option<(String, String, u32)> {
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
                    flush_progress_text(hwnd, ui, &d, &sum);
                } else if let Some((d, sum)) = ui.deferred_text.take() {
                    flush_progress_text(hwnd, ui, &d, &sum);
                }
                let act = prompt_overwrite_confirm(hwnd, &src, &dst, is_move);
                if act == ConflictAction::Cancel {
                    request_progress_cancel(hwnd, ui);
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
    pending_update
}

fn apply_throttled_progress_update(
    hwnd: HWND,
    ui: &mut ProgressUiState,
    pending_update: Option<(String, String, u32)>,
) {
    if let Some((detail, summary, percent_x10)) = pending_update {
        unsafe {
            SendMessageW(ui.hwnd_progress, PBM_SETPOS, percent_x10 as WPARAM, 0);
        }
        let now = Instant::now();
        if ui.finished
            || !ui.has_drawn_initial_text
            || now.duration_since(ui.last_text_update)
                >= Duration::from_millis(PROGRESS_TEXT_THROTTLE_MS)
        {
            flush_progress_text(hwnd, ui, &detail, &summary);
        } else {
            ui.deferred_text = Some((detail, summary));
            if !ui.timer_armed {
                let armed = unsafe {
                    SetTimer(
                        hwnd,
                        TIMER_PROGRESS_FLUSH,
                        PROGRESS_TEXT_THROTTLE_MS as UINT,
                        std::ptr::null_mut(),
                    )
                };
                ui.timer_armed = armed != 0;
            }
        }
    } else if ui.finished
        && let Some((detail, summary)) = ui.deferred_text.take()
    {
        flush_progress_text(hwnd, ui, &detail, &summary);
    }
}

fn handle_progress_worker_wakeup(hwnd: HWND) {
    let Some(mut ui) = PROGRESS_UI_STATE.with(|s| s.borrow_mut().take()) else {
        return;
    };
    let _wakeup_guard = WakeupScopeGuard::enter();
    ui.wakeup_queued.store(false, Ordering::Release);

    let pending_update = drain_progress_worker_events(hwnd, &mut ui);

    if PROGRESS_DEFERRED_CANCEL.with(|c| c.replace(false)) && !ui.finished {
        request_progress_cancel(hwnd, &ui);
    }

    apply_throttled_progress_update(hwnd, &mut ui, pending_update);

    let should_destroy = ui.finished;
    PROGRESS_UI_STATE.with(|s| *s.borrow_mut() = Some(ui));

    if should_destroy {
        close_dialog(hwnd);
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
        WM_TIMER => {
            if wparam == TIMER_PROGRESS_FLUSH {
                handle_progress_flush_timer(hwnd);
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DESTROY => {
            PROGRESS_UI_STATE.with(|s| {
                if let Ok(mut guard) = s.try_borrow_mut()
                    && let Some(ui) = guard.as_mut()
                {
                    disarm_progress_flush_timer(hwnd, ui);
                }
            });
            0
        }
        WM_APP_WORKER_WAKEUP => {
            handle_progress_worker_wakeup(hwnd);
            0
        }
        _ => handle_common_dialog_msg(hwnd, msg, wparam, lparam)
            .unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }),
    })
}

#[cfg(test)]
mod tests {
    use super::{ProgressCloseAction, coalesce_wakeup_with, decide_progress_close_action};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn test_wakeup_coalescing_and_progress_close_decision() {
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
