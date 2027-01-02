use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::super::entry::FileEntry;
use super::path::{
    DirectoryLoadError, NETWORK_ROOT_STR, classify_win32_network_error, is_disk_share_type,
    is_hidden_share, is_safe_share_name, merge_unique_server_names, network_server_name,
};
use crate::win32_common::{CoTaskMemFree, ComStaGuard, to_wide_null, wide_ptr_to_string};

// =========================================================================
// Win32 ネットワーク FFI / COM (netapi32 / mpr / shell32)
// =========================================================================

#[repr(C)]
#[allow(non_snake_case)]
struct NetGuid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

static FOLDERID_NETWORK_FOLDER: NetGuid = NetGuid {
    data1: 0xD20B_EEC4,
    data2: 0x5CA8,
    data3: 0x4905,
    data4: [0xAE, 0x3B, 0xBF, 0x25, 0x1E, 0xA0, 0x9B, 0x53],
};

static IID_ISHELL_ITEM: NetGuid = NetGuid {
    data1: 0x4382_6D1E,
    data2: 0xE718,
    data3: 0x42EE,
    data4: [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
};

static BHID_ENUM_ITEMS: NetGuid = NetGuid {
    data1: 0x94F6_0519,
    data2: 0x2850,
    data3: 0x4924,
    data4: [0xAA, 0x5A, 0xD1, 0x5E, 0x84, 0x86, 0x80, 0x39],
};

static IID_IENUM_SHELL_ITEMS: NetGuid = NetGuid {
    data1: 0x7062_9033,
    data2: 0xE363,
    data3: 0x4A28,
    data4: [0xA5, 0x67, 0x0D, 0xB7, 0x80, 0x06, 0xE6, 0xD7],
};

#[repr(C)]
#[allow(non_snake_case)]
struct IShellItem {
    lpVtbl: *const IShellItemVtbl,
}

#[repr(C)]
#[allow(non_snake_case, dead_code)]
struct IShellItemVtbl {
    QueryInterface: unsafe extern "system" fn(
        this: *mut c_void,
        riid: *const NetGuid,
        ppv: *mut *mut c_void,
    ) -> i32,
    AddRef: unsafe extern "system" fn(this: *mut c_void) -> u32,
    Release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    BindToHandler: unsafe extern "system" fn(
        this: *mut c_void,
        pbc: *mut c_void,
        bhid: *const NetGuid,
        riid: *const NetGuid,
        ppv: *mut *mut c_void,
    ) -> i32,
    GetParent: unsafe extern "system" fn(this: *mut c_void, ppsi: *mut *mut IShellItem) -> i32,
    GetDisplayName: unsafe extern "system" fn(
        this: *mut c_void,
        sigdnName: u32,
        ppszName: *mut *mut u16,
    ) -> i32,
    GetAttributes: unsafe extern "system" fn(
        this: *mut c_void,
        sfgaoMask: u32,
        psfgaoAttribs: *mut u32,
    ) -> i32,
    Compare: unsafe extern "system" fn(
        this: *mut c_void,
        psi: *mut IShellItem,
        hint: u32,
        piOrder: *mut i32,
    ) -> i32,
}

#[repr(C)]
#[allow(non_snake_case)]
struct IEnumShellItems {
    lpVtbl: *const IEnumShellItemsVtbl,
}

#[repr(C)]
#[allow(non_snake_case, dead_code)]
struct IEnumShellItemsVtbl {
    QueryInterface: unsafe extern "system" fn(
        this: *mut c_void,
        riid: *const NetGuid,
        ppv: *mut *mut c_void,
    ) -> i32,
    AddRef: unsafe extern "system" fn(this: *mut c_void) -> u32,
    Release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    Next: unsafe extern "system" fn(
        this: *mut c_void,
        celt: u32,
        rgelt: *mut *mut IShellItem,
        pceltFetched: *mut u32,
    ) -> i32,
    Skip: unsafe extern "system" fn(this: *mut c_void, celt: u32) -> i32,
    Reset: unsafe extern "system" fn(this: *mut c_void) -> i32,
    Clone: unsafe extern "system" fn(this: *mut c_void, ppenum: *mut *mut IEnumShellItems) -> i32,
}

#[repr(C)]
#[allow(non_snake_case)]
struct SHARE_INFO_1 {
    shi1_netname: *mut u16,
    shi1_type: u32,
    shi1_remark: *mut u16,
}

#[repr(C)]
#[allow(non_snake_case, clippy::upper_case_acronyms)]
struct NETRESOURCEW {
    dwScope: u32,
    dwType: u32,
    dwDisplayType: u32,
    dwUsage: u32,
    lpLocalName: *mut u16,
    lpRemoteName: *mut u16,
    lpComment: *mut u16,
    lpProvider: *mut u16,
}

#[link(name = "netapi32")]
unsafe extern "system" {
    fn NetShareEnum(
        servername: *const u16,
        level: u32,
        bufptr: *mut *mut u8,
        prefmaxlen: u32,
        entriesread: *mut u32,
        totalentries: *mut u32,
        resume_handle: *mut u32,
    ) -> u32;
    fn NetApiBufferFree(buffer: *mut c_void) -> u32;
}

#[link(name = "mpr")]
unsafe extern "system" {
    fn WNetOpenEnumW(
        dwScope: u32,
        dwType: u32,
        dwUsage: u32,
        lpNetResource: *const NETRESOURCEW,
        lphEnum: *mut isize,
    ) -> u32;
    fn WNetEnumResourceW(
        hEnum: isize,
        lpcCount: *mut u32,
        lpBuffer: *mut c_void,
        lpBufferSize: *mut u32,
    ) -> u32;
    fn WNetCloseEnum(hEnum: isize) -> u32;
    fn WNetAddConnection3W(
        hwndOwner: isize,
        lpNetResource: *const NETRESOURCEW,
        lpPassword: *const u16,
        lpUserName: *const u16,
        dwFlags: u32,
    ) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetKnownFolderItem(
        rfid: *const NetGuid,
        flags: u32,
        hToken: isize,
        riid: *const NetGuid,
        ppv: *mut *mut c_void,
    ) -> i32;
}

struct NetApiBufferGuard(*mut u8);

impl Drop for NetApiBufferGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                NetApiBufferFree(self.0.cast());
            }
        }
    }
}

struct WNetEnumGuard(isize);

impl Drop for WNetEnumGuard {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                WNetCloseEnum(self.0);
            }
        }
    }
}

struct ShellItemGuard(*mut IShellItem);

impl Drop for ShellItemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ((*(*self.0).lpVtbl).Release)(self.0.cast());
            }
        }
    }
}

struct EnumShellItemsGuard(*mut IEnumShellItems);

impl Drop for EnumShellItemsGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ((*(*self.0).lpVtbl).Release)(self.0.cast());
            }
        }
    }
}

fn collect_wnet_servers_for_scope(scope: u32, cancel: &AtomicBool, out: &mut Vec<String>) {
    const RESOURCETYPE_DISK: u32 = 0x0000_0001;
    const NO_ERROR: u32 = 0;
    const ERROR_MORE_DATA: u32 = 234;
    const MAX_WNET_BUF_BYTES: usize = 4 * 1024 * 1024;
    const MAX_WNET_ITERS: usize = 1024;
    const WORD_SIZE: usize = std::mem::size_of::<u64>();
    const NR_SIZE: usize = std::mem::size_of::<NETRESOURCEW>();
    const _: () = assert!(std::mem::align_of::<u64>() >= std::mem::align_of::<NETRESOURCEW>());

    if cancel.load(Ordering::Acquire) {
        return;
    }

    let mut h_enum: isize = 0;
    let open_ret = unsafe { WNetOpenEnumW(scope, RESOURCETYPE_DISK, 0, null(), &raw mut h_enum) };
    if open_ret != NO_ERROR || h_enum == 0 {
        return;
    }
    let _guard = WNetEnumGuard(h_enum);

    // NETRESOURCEW (8バイト整列) のアライメント要件を満たすため u64 スライスをバッファに使用
    let mut buf = vec![0u64; (16 * 1024) / WORD_SIZE];
    for _ in 0..MAX_WNET_ITERS {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        let cur_byte_len = buf.len() * WORD_SIZE;
        let mut count: u32 = u32::MAX;
        let mut buf_size: u32 = cur_byte_len as u32;
        let ret = unsafe {
            WNetEnumResourceW(
                h_enum,
                &raw mut count,
                buf.as_mut_ptr().cast(),
                &raw mut buf_size,
            )
        };
        if ret == ERROR_MORE_DATA {
            let req_bytes = buf_size as usize;
            if req_bytes <= cur_byte_len || req_bytes > MAX_WNET_BUF_BYTES {
                break;
            }
            buf.resize(req_bytes.div_ceil(WORD_SIZE), 0);
            continue;
        }
        if ret != NO_ERROR || count == 0 {
            break;
        }
        let max_items = cur_byte_len / NR_SIZE;
        let item_count = (count as usize).min(max_items);
        let items_ptr = buf.as_ptr().cast::<NETRESOURCEW>();
        for i in 0..item_count {
            let item = unsafe { &*items_ptr.add(i) };
            let remote = unsafe { wide_ptr_to_string(item.lpRemoteName) };
            if let Some(server) = network_server_name(Path::new(&remote)) {
                out.push(server);
            }
        }
    }
}

const SHELL_POLL_INTERVAL: Duration = Duration::from_millis(250);
const SHELL_CANCEL_CHECK_STEP: Duration = Duration::from_millis(50);
const SHELL_EMPTY_TIMEOUT: Duration = Duration::from_millis(4_000);
const SHELL_SETTLE_AFTER_DISCOVERY: Duration = Duration::from_millis(750);
const SHELL_MAX_TOTAL_DURATION: Duration = Duration::from_millis(5_000);

#[derive(Debug, Clone, Copy)]
struct ShellDiscoveryTiming {
    poll_interval: Duration,
    cancel_check_step: Duration,
    empty_timeout: Duration,
    settle_after_discovery: Duration,
    max_total_duration: Duration,
}

impl Default for ShellDiscoveryTiming {
    fn default() -> Self {
        Self {
            poll_interval: SHELL_POLL_INTERVAL,
            cancel_check_step: SHELL_CANCEL_CHECK_STEP,
            empty_timeout: SHELL_EMPTY_TIMEOUT,
            settle_after_discovery: SHELL_SETTLE_AFTER_DISCOVERY,
            max_total_duration: SHELL_MAX_TOTAL_DURATION,
        }
    }
}

fn sleep_cancellable(duration: Duration, step: Duration, cancel: &AtomicBool) -> bool {
    let start = Instant::now();
    let step = if step.is_zero() {
        Duration::from_millis(1)
    } else {
        step
    };
    while start.elapsed() < duration {
        if cancel.load(Ordering::Acquire) {
            return true;
        }
        let remaining = duration.saturating_sub(start.elapsed());
        std::thread::sleep(remaining.min(step));
    }
    cancel.load(Ordering::Acquire)
}

fn poll_shell_network_computers<F>(
    cancel: &AtomicBool,
    timing: ShellDiscoveryTiming,
    mut poll_once: F,
) -> Vec<String>
where
    F: FnMut() -> Vec<String>,
{
    let start = Instant::now();
    let mut seen: HashSet<String> = HashSet::new();
    let mut discovered: Vec<String> = Vec::new();
    let mut last_new_at: Option<Instant> = None;

    loop {
        if cancel.load(Ordering::Acquire) {
            break;
        }

        let mut added_any = false;
        for server in poll_once() {
            let trimmed = server
                .trim()
                .trim_start_matches('\\')
                .trim_end_matches('\\');
            if trimmed.is_empty() || trimmed.contains('\\') || trimmed.contains('/') {
                continue;
            }
            if seen.insert(trimmed.to_ascii_lowercase()) {
                discovered.push(trimmed.to_string());
                added_any = true;
            }
        }
        if added_any {
            last_new_at = Some(Instant::now());
        }

        let elapsed = start.elapsed();
        if elapsed >= timing.max_total_duration {
            break;
        }
        match last_new_at {
            Some(last_new) => {
                if last_new.elapsed() >= timing.settle_after_discovery {
                    break;
                }
            }
            None => {
                if elapsed >= timing.empty_timeout {
                    break;
                }
            }
        }

        if sleep_cancellable(timing.poll_interval, timing.cancel_check_step, cancel) {
            break;
        }
    }

    discovered
}

fn enum_shell_network_computers_once(folder: *mut IShellItem, cancel: &AtomicBool) -> Vec<String> {
    const SIGDN_DESKTOPABSOLUTEPARSING: u32 = 0x8002_8000;
    const MAX_SHELL_ITEMS: usize = 512;

    let mut found: Vec<String> = Vec::new();
    if cancel.load(Ordering::Acquire) {
        return found;
    }
    let mut enum_raw: *mut c_void = null_mut();
    let hr = unsafe {
        ((*(*folder).lpVtbl).BindToHandler)(
            folder.cast(),
            null_mut(),
            &raw const BHID_ENUM_ITEMS,
            &raw const IID_IENUM_SHELL_ITEMS,
            &raw mut enum_raw,
        )
    };
    if hr < 0 || enum_raw.is_null() {
        return found;
    }
    let enumerator = EnumShellItemsGuard(enum_raw.cast::<IEnumShellItems>());

    for _ in 0..MAX_SHELL_ITEMS {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        let mut item_ptr: *mut IShellItem = null_mut();
        let mut fetched: u32 = 0;
        let hr = unsafe {
            ((*(*enumerator.0).lpVtbl).Next)(
                enumerator.0.cast(),
                1,
                &raw mut item_ptr,
                &raw mut fetched,
            )
        };
        if hr != 0 || fetched == 0 || item_ptr.is_null() {
            break;
        }
        let item = ShellItemGuard(item_ptr);

        let mut name_ptr: *mut u16 = null_mut();
        let name_hr = unsafe {
            ((*(*item.0).lpVtbl).GetDisplayName)(
                item.0.cast(),
                SIGDN_DESKTOPABSOLUTEPARSING,
                &raw mut name_ptr,
            )
        };
        if name_hr >= 0 && !name_ptr.is_null() {
            let parsing_name = unsafe { wide_ptr_to_string(name_ptr) };
            unsafe {
                CoTaskMemFree(name_ptr.cast());
            }
            if let Some(server) = network_server_name(Path::new(&parsing_name)) {
                found.push(server);
            }
        }
    }
    found
}

fn collect_shell_network_computers(cancel: &AtomicBool, out: &mut Vec<String>) {
    if cancel.load(Ordering::Acquire) {
        return;
    }

    let _com_guard = ComStaGuard::init_best_effort();

    let mut folder_raw: *mut c_void = null_mut();
    let hr = unsafe {
        SHGetKnownFolderItem(
            &raw const FOLDERID_NETWORK_FOLDER,
            0,
            0,
            &raw const IID_ISHELL_ITEM,
            &raw mut folder_raw,
        )
    };
    if hr < 0 || folder_raw.is_null() {
        return;
    }
    let folder = ShellItemGuard(folder_raw.cast::<IShellItem>());

    // Windows の FOLDERID_NetworkFolder は初回アクセス時に非同期探索 (WS-Discovery /
    // Function Discovery 等) を開始し、1 回目の列挙では空キャッシュを即座に返す。
    // folder を保持したまま一定間隔でポーリングし、発見後の安定化またはタイムアウトまで待機する。
    let discovered = poll_shell_network_computers(cancel, ShellDiscoveryTiming::default(), || {
        enum_shell_network_computers_once(folder.0, cancel)
    });
    out.extend(discovered);
}

pub fn list_network_computers_cancellable(
    cancel: &AtomicBool,
) -> Result<Vec<FileEntry>, DirectoryLoadError> {
    const RESOURCE_CONNECTED: u32 = 0x0000_0001;
    const RESOURCE_REMEMBERED: u32 = 0x0000_0003;

    if cancel.load(Ordering::Acquire) {
        return Err(DirectoryLoadError::Cancelled);
    }

    let mut raw_servers: Vec<String> = Vec::new();
    collect_wnet_servers_for_scope(RESOURCE_CONNECTED, cancel, &mut raw_servers);
    if cancel.load(Ordering::Acquire) {
        return Err(DirectoryLoadError::Cancelled);
    }
    collect_wnet_servers_for_scope(RESOURCE_REMEMBERED, cancel, &mut raw_servers);
    if cancel.load(Ordering::Acquire) {
        return Err(DirectoryLoadError::Cancelled);
    }
    collect_shell_network_computers(cancel, &mut raw_servers);
    if cancel.load(Ordering::Acquire) {
        return Err(DirectoryLoadError::Cancelled);
    }

    let servers = merge_unique_server_names(raw_servers);
    let entries = servers
        .into_iter()
        .map(|name| FileEntry {
            path: PathBuf::from(format!(r"\\{name}")),
            name,
            is_dir: true,
            size: 0,
            modified_str: String::new(),
            modified_ms: 0,
            ext_lower: String::new(),
            is_hidden: false,
            attr_str: "<PC>".to_string(),
        })
        .collect();
    Ok(entries)
}

pub fn list_server_shares(
    server: &str,
    cancel: &AtomicBool,
) -> Result<Vec<FileEntry>, DirectoryLoadError> {
    const NERR_SUCCESS: u32 = 0;
    const ERROR_MORE_DATA: u32 = 234;
    const MAX_PREFERRED_LENGTH: u32 = u32::MAX;
    const MAX_SHARE_ENUM_ITERS: usize = 1024;

    let server_unc = format!(r"\\{server}");
    let server_w = to_wide_null(&server_unc);

    let mut entries: Vec<FileEntry> =
        vec![FileEntry::new_parent_dir(PathBuf::from(NETWORK_ROOT_STR))];
    let mut resume_handle: u32 = 0;

    for _ in 0..MAX_SHARE_ENUM_ITERS {
        if cancel.load(Ordering::Acquire) {
            return Err(DirectoryLoadError::Cancelled);
        }

        let prev_resume = resume_handle;
        let mut buf_ptr: *mut u8 = null_mut();
        let mut entries_read: u32 = 0;
        let mut total_entries: u32 = 0;

        let ret = unsafe {
            NetShareEnum(
                server_w.as_ptr(),
                1,
                &raw mut buf_ptr,
                MAX_PREFERRED_LENGTH,
                &raw mut entries_read,
                &raw mut total_entries,
                &raw mut resume_handle,
            )
        };
        let _guard = NetApiBufferGuard(buf_ptr);

        if ret != NERR_SUCCESS && ret != ERROR_MORE_DATA {
            let msg = format!(
                "{server_unc} の共有フォルダ一覧を取得できませんでした (エラーコード: {ret})"
            );
            return Err(classify_win32_network_error(&server_unc, ret, msg));
        }

        if !buf_ptr.is_null() && entries_read > 0 {
            let infos = buf_ptr as *const SHARE_INFO_1;
            for i in 0..(entries_read as usize) {
                let info = unsafe { &*infos.add(i) };
                if !is_disk_share_type(info.shi1_type) {
                    continue;
                }
                let share_name = unsafe { wide_ptr_to_string(info.shi1_netname) };
                if !is_safe_share_name(&share_name) {
                    continue;
                }
                let hidden = is_hidden_share(&share_name, info.shi1_type);
                entries.push(FileEntry {
                    path: PathBuf::from(format!(r"\\{server}\{share_name}")),
                    name: share_name,
                    is_dir: true,
                    size: 0,
                    modified_str: String::new(),
                    modified_ms: 0,
                    ext_lower: String::new(),
                    is_hidden: hidden,
                    attr_str: "<共有>".to_string(),
                });
            }
        }

        if ret != ERROR_MORE_DATA {
            break;
        }
        if entries_read == 0 && resume_handle == prev_resume {
            break;
        }
    }

    Ok(entries)
}

/// Windows 標準の資格情報ダイアログを表示して非永続接続を確立する。
/// 戻り値: `Ok(true)` = 認証成功、`Ok(false)` = ユーザーキャンセル、`Err` = 接続失敗。
pub fn prompt_network_credentials(hwnd_owner: isize, remote_path: &str) -> Result<bool, String> {
    const RESOURCETYPE_DISK: u32 = 0x0000_0001;
    const CONNECT_INTERACTIVE: u32 = 0x0000_0008;
    const CONNECT_PROMPT: u32 = 0x0000_0010;
    const NO_ERROR: u32 = 0;
    const ERROR_CANCELLED: u32 = 1223;
    const ERROR_SESSION_CREDENTIAL_CONFLICT: u32 = 1219;

    let mut remote_w = to_wide_null(remote_path);
    let nr = NETRESOURCEW {
        dwScope: 0,
        dwType: RESOURCETYPE_DISK,
        dwDisplayType: 0,
        dwUsage: 0,
        lpLocalName: null_mut(),
        lpRemoteName: remote_w.as_mut_ptr(),
        lpComment: null_mut(),
        lpProvider: null_mut(),
    };

    // ポータブル原則維持のため CONNECT_UPDATE_PROFILE は絶対に渡さない
    let ret = unsafe {
        WNetAddConnection3W(
            hwnd_owner,
            &raw const nr,
            null(),
            null(),
            CONNECT_INTERACTIVE | CONNECT_PROMPT,
        )
    };

    match ret {
        NO_ERROR => Ok(true),
        ERROR_CANCELLED => Ok(false),
        ERROR_SESSION_CREDENTIAL_CONFLICT => Err(format!(
            "{remote_path} には既に別のユーザー名で接続されています（エラーコード: 1219）。\n既存の接続を切断してから再試行してください。"
        )),
        other => Err(format!(
            "{remote_path} への認証・接続に失敗しました (エラーコード: {other})"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ffi_struct_layouts_x64() {
        assert_eq!(std::mem::size_of::<NetGuid>(), 16);
        assert_eq!(std::mem::size_of::<SHARE_INFO_1>(), 24);
        assert_eq!(std::mem::size_of::<NETRESOURCEW>(), 48);
        assert_eq!(std::mem::size_of::<IShellItemVtbl>(), 64); // 8 slots * 8 bytes
        assert_eq!(std::mem::size_of::<IEnumShellItemsVtbl>(), 56); // 7 slots * 8 bytes
    }

    #[test]
    fn test_poll_shell_network_computers_waits_for_delayed_discovery() {
        let cancel = AtomicBool::new(false);
        let timing = ShellDiscoveryTiming {
            poll_interval: Duration::from_millis(5),
            cancel_check_step: Duration::from_millis(2),
            empty_timeout: Duration::from_millis(200),
            settle_after_discovery: Duration::from_millis(20),
            max_total_duration: Duration::from_millis(300),
        };
        let mut calls = 0usize;
        let result = poll_shell_network_computers(&cancel, timing, || {
            calls += 1;
            match calls {
                1 | 2 => Vec::new(),
                3 => vec!["PC-R".to_string()],
                _ => vec!["pc-r".to_string(), "NAS01".to_string()],
            }
        });
        assert!(calls >= 4);
        assert_eq!(result, vec!["PC-R", "NAS01"]);
    }

    #[test]
    fn test_poll_shell_network_computers_respects_cancel() {
        let cancel = AtomicBool::new(false);
        let timing = ShellDiscoveryTiming {
            poll_interval: Duration::from_millis(50),
            cancel_check_step: Duration::from_millis(5),
            empty_timeout: Duration::from_secs(5),
            settle_after_discovery: Duration::from_secs(1),
            max_total_duration: Duration::from_secs(5),
        };
        let mut calls = 0usize;
        let start = Instant::now();
        let result = poll_shell_network_computers(&cancel, timing, || {
            calls += 1;
            if calls == 2 {
                cancel.store(true, Ordering::Release);
            }
            Vec::new()
        });
        assert_eq!(calls, 2);
        assert!(result.is_empty());
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn test_poll_shell_network_computers_empty_timeout() {
        let cancel = AtomicBool::new(false);
        let timing = ShellDiscoveryTiming {
            poll_interval: Duration::from_millis(5),
            cancel_check_step: Duration::from_millis(2),
            empty_timeout: Duration::from_millis(25),
            settle_after_discovery: Duration::from_millis(15),
            max_total_duration: Duration::from_millis(200),
        };
        let mut calls = 0usize;
        let result = poll_shell_network_computers(&cancel, timing, || {
            calls += 1;
            Vec::new()
        });
        assert!(calls >= 2);
        assert!(result.is_empty());
    }

    #[test]
    fn test_list_network_computers_cancellable_returns_cancelled() {
        let cancel = AtomicBool::new(true);
        let res = list_network_computers_cancellable(&cancel);
        assert!(matches!(res, Err(DirectoryLoadError::Cancelled)));
    }
}
