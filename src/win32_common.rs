use std::ffi::c_void;
use std::ptr::null_mut;

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const RPC_E_CHANGED_MODE: i32 = -2147417850; // 0x8001_0106

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> i32;
    fn CoUninitialize();
    pub(crate) fn CoTaskMemFree(pv: *mut c_void);
}

/// COM STA スレッド初期化 RAII ガード。
///
/// 利用側で確保した COM オブジェクトは必ず本ガードより後に宣言し、
/// COM オブジェクト解放後に `CoUninitialize` が呼ばれる Drop 順序を維持すること。
/// なお、メイン UI スレッドの `OleInitialize` / `OleUninitialize`（`OleGuard`）は対象外。
pub(crate) struct ComStaGuard {
    should_uninit: bool,
}

impl ComStaGuard {
    /// 失敗時も処理を続行するベストエフォート STA 初期化（`S_OK` / `S_FALSE` のみ解放）。
    pub(crate) fn init_best_effort() -> Self {
        let hr = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED) };
        Self {
            should_uninit: hr == 0 || hr == 1,
        }
    }

    /// `RPC_E_CHANGED_MODE` を許容し、その他の初期化失敗時は `None` を返す厳密 STA 初期化。
    pub(crate) fn init_strict() -> Option<Self> {
        let hr = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED) };
        if hr >= 0 {
            Some(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Some(Self {
                should_uninit: false,
            })
        } else {
            None
        }
    }
}

impl Drop for ComStaGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// UTF-8 文字列を null 終端 UTF-16 ベクタへ変換する。
pub(crate) fn to_wide_null(s: &str) -> Vec<u16> {
    let mut v = Vec::with_capacity(s.len() + 1);
    v.extend(s.encode_utf16());
    v.push(0);
    v
}

/// null 終端 UTF-16 ポインタから UTF-8 `String` を生成する（null の場合は空文字列）。
///
/// # Safety
/// `ptr` は null であるか、有効な null 終端 UTF-16 文字列を指している必要がある。
pub(crate) unsafe fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

/// スタックバッファ優先で UTF-8 文字列を null 終端 UTF-16 ポインタへ変換しクロージャへ渡す。
/// 259 UTF-16 コード単位を超える場合のみヒープへフォールバックする。
pub(crate) fn with_wide_null<F, R>(s: &str, f: F) -> R
where
    F: FnOnce(*const u16) -> R,
{
    let mut stack_buf = [0u16; 260];
    let mut len = 0usize;
    for unit in s.encode_utf16() {
        if len + 1 >= stack_buf.len() {
            let heap_buf = to_wide_null(s);
            return f(heap_buf.as_ptr());
        }
        stack_buf[len] = unit;
        len += 1;
    }
    stack_buf[len] = 0;
    f(stack_buf.as_ptr())
}
