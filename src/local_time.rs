//! The system's time zone, through the C library on every system: a moment's broken-down local time, and a local
//! date's instant. Unix has `localtime_r` and `mktime`; Windows' CRT names them `localtime_s` (its arguments the
//! other way round) and `_mktime64`, which the libc crate doesn't declare.

/// A moment, in seconds since the epoch, as this device's clock and time zone show it.
pub fn local_tm(secs: i64) -> libc::tm {
    let t = secs as libc::time_t;
    // SAFETY: the call writes the broken-down time into `tm`, which lives on this stack frame.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    #[cfg(unix)]
    unsafe {
        libc::localtime_r(&t, &mut tm);
    }
    #[cfg(windows)]
    unsafe {
        libc::localtime_s(&mut tm, &t);
    }
    tm
}

#[cfg(windows)]
unsafe extern "C" {
    #[link_name = "_mktime64"]
    fn mktime64(tm: *mut libc::tm) -> i64;
}

/// The instant of a local broken-down time, normalized as `new Date(y, m, d, …)` does.
pub fn local_instant(tm: &mut libc::tm) -> i64 {
    // SAFETY: mktime reads and normalizes `tm`, which the caller owns for the call.
    #[cfg(unix)]
    unsafe {
        libc::mktime(tm) as i64
    }
    #[cfg(windows)]
    unsafe {
        mktime64(tm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_moment_round_trips() {
        let mut tm = local_tm(1_780_000_000);
        assert_eq!(local_instant(&mut tm), 1_780_000_000);
    }
}
