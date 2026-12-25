const WINDOWS_TO_UNIX_EPOCH_SECS: u64 = 11_644_473_600;
const TICKS_PER_SEC: u64 = 10_000_000;
const TICKS_PER_MS: u64 = 10_000;

#[repr(C)]
#[derive(Default, Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
struct FILETIME {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
struct SYSTEMTIME {
    w_year: u16,
    w_month: u16,
    w_day_of_week: u16,
    w_day: u16,
    w_hour: u16,
    w_minute: u16,
    w_second: u16,
    w_milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToSystemTime(lpFileTime: *const FILETIME, lpSystemTime: *mut SYSTEMTIME) -> i32;
    fn SystemTimeToFileTime(lpSystemTime: *const SYSTEMTIME, lpFileTime: *mut FILETIME) -> i32;
    fn SystemTimeToTzSpecificLocalTime(
        lpTimeZoneInformation: *const std::ffi::c_void,
        lpUniversalTime: *const SYSTEMTIME,
        lpLocalTime: *mut SYSTEMTIME,
    ) -> i32;
    fn TzSpecificLocalTimeToSystemTime(
        lpTimeZoneInformation: *const std::ffi::c_void,
        lpLocalTime: *const SYSTEMTIME,
        lpUniversalTime: *mut SYSTEMTIME,
    ) -> i32;
}

pub(crate) fn format_filetime_ticks(ticks: u64) -> String {
    if ticks == 0 {
        return String::new();
    }
    let ft = FILETIME {
        dw_low_date_time: (ticks & 0xFFFF_FFFF) as u32,
        dw_high_date_time: (ticks >> 32) as u32,
    };
    let mut utc_st = SYSTEMTIME::default();
    let mut local_st = SYSTEMTIME::default();
    let ok = unsafe {
        FileTimeToSystemTime(&raw const ft, &raw mut utc_st) != 0
            && SystemTimeToTzSpecificLocalTime(
                std::ptr::null(),
                &raw const utc_st,
                &raw mut local_st,
            ) != 0
    };
    if !ok {
        return String::new();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        local_st.w_year, local_st.w_month, local_st.w_day, local_st.w_hour, local_st.w_minute
    )
}

pub(crate) fn filetime_ticks_to_unix_ms(ticks: u64) -> u64 {
    let epoch_ticks = WINDOWS_TO_UNIX_EPOCH_SECS * TICKS_PER_SEC;
    ticks.saturating_sub(epoch_ticks) / TICKS_PER_MS
}

#[cfg(test)]
fn format_unix_secs(secs: u64) -> String {
    let Some(ticks) = secs
        .checked_add(WINDOWS_TO_UNIX_EPOCH_SECS)
        .and_then(|s| s.checked_mul(TICKS_PER_SEC))
    else {
        return String::new();
    };
    format_filetime_ticks(ticks)
}

pub(crate) fn local_ymdhms_to_unix_ms(
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
) -> u64 {
    let local_st = SYSTEMTIME {
        w_year: year,
        w_month: month,
        w_day_of_week: 0,
        w_day: day,
        w_hour: hour,
        w_minute: minute,
        w_second: second,
        w_milliseconds: 0,
    };
    let mut utc_st = SYSTEMTIME::default();
    let mut ft = FILETIME::default();
    let ok = unsafe {
        TzSpecificLocalTimeToSystemTime(std::ptr::null(), &raw const local_st, &raw mut utc_st) != 0
            && SystemTimeToFileTime(&raw const utc_st, &raw mut ft) != 0
    };
    if !ok {
        return 0;
    }
    let ticks = ((ft.dw_high_date_time as u64) << 32) | (ft.dw_low_date_time as u64);
    let epoch_ticks = WINDOWS_TO_UNIX_EPOCH_SECS * TICKS_PER_SEC;
    ticks.saturating_sub(epoch_ticks) / TICKS_PER_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_local_timezone_roundtrip() {
        // うるう日や任意日時を含めて Win32 ローカルTZ変換の往復整合を検証
        for &unix_secs in &[
            86_400u64,        // 1970-01-02 UTC
            951_825_600u64,   // 2000-02-29 12:00 UTC
            1_709_208_000u64, // 2024-02-29 12:00 UTC
            1_795_003_200u64, // 2026-11-18 12:00 UTC
        ] {
            let formatted = format_unix_secs(unix_secs);
            assert_eq!(formatted.len(), 16);
            let y: u16 = formatted[0..4].parse().unwrap();
            let m: u16 = formatted[5..7].parse().unwrap();
            let d: u16 = formatted[8..10].parse().unwrap();
            let hh: u16 = formatted[11..13].parse().unwrap();
            let mm: u16 = formatted[14..16].parse().unwrap();
            let roundtrip_ms = local_ymdhms_to_unix_ms(y, m, d, hh, mm, 0);
            let expected_minute_ms = (unix_secs - (unix_secs % 60)) * 1000;
            assert_eq!(roundtrip_ms, expected_minute_ms);
        }

        // 1970 年以前（例: 1969-12-31 00:00 UTC）も FILETIME ticks 直接変換で空にならず書式化できる
        let ticks_1969 = (WINDOWS_TO_UNIX_EPOCH_SECS - 86_400) * TICKS_PER_SEC;
        let pre_epoch = format_filetime_ticks(ticks_1969);
        assert_eq!(pre_epoch.len(), 16);
        assert!(pre_epoch.starts_with("1969-"));
        assert_eq!(filetime_ticks_to_unix_ms(ticks_1969), 0);
    }
}
