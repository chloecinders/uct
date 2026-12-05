use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use super::LineKind;

pub struct LogOutput {
    index: u64,
    last_ms: i64,
}

impl Default for LogOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl LogOutput {
    pub fn new() -> Self {
        Self {
            index: 0,
            last_ms: 0,
        }
    }

    pub fn last_ms(&self) -> i64 {
        self.last_ms
    }

    pub fn save(&self, builder: uct_shared::record::Record) -> uct_shared::record::Record {
        builder.u64(self.index).u64(self.last_ms as u64)
    }

    pub fn restore(reader: &mut uct_shared::record::Reader) -> Self {
        Self {
            index: reader.u64(),
            last_ms: reader.u64() as i64,
        }
    }

    pub fn line(&mut self, kind: LineKind, time_ms: i64, text: &str) -> String {
        let time_ms = if time_ms == 0 {
            if self.last_ms == 0 {
                self.last_ms = uct_shared::time::now_ms();
            }

            self.last_ms
        } else {
            self.last_ms = time_ms;
            time_ms
        };

        let mut line = format!(
            "{:02}|{}|{}",
            kind as u16,
            round_trip_local(time_ms),
            text.replace('\0', " ")
        );

        if matches!(kind, LineKind::Version | LineKind::ChangeZone) {
            self.index = 0;
        }

        self.index += 1;
        let index = self.index;
        let hash = hash(&format!("{line}|{index}"));

        line.push('|');
        line.push_str(&hash);
        line
    }
}

pub fn rehash(lines: &[String]) -> Vec<String> {
    let mut index = 0u64;

    lines
        .iter()
        .map(|line| {
            let body = line
                .rsplit_once('|')
                .map_or(line.as_str(), |(body, _)| body);

            let kind: u16 = body
                .split('|')
                .next()
                .and_then(|kind| kind.parse().ok())
                .unwrap_or(0);

            if kind == LineKind::Version as u16 || kind == LineKind::ChangeZone as u16 {
                index = 0;
            }

            index += 1;
            format!("{body}|{}", hash(&format!("{body}|{index}")))
        })
        .collect()
}

fn hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn round_trip_local(ms: i64) -> String {
    let utc = to_system_time(ms);
    let mut local = SYSTEMTIME::default();
    let ok = unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) }.is_ok();

    if !ok {
        local = utc;
    }

    let offset_minutes = (to_ms(&local) - to_ms(&utc)) / 60000;
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let off = offset_minutes.abs();

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}0000{sign}{:02}:{:02}",
        local.wYear,
        local.wMonth,
        local.wDay,
        local.wHour,
        local.wMinute,
        local.wSecond,
        local.wMilliseconds,
        off / 60,
        off % 60
    )
}

fn to_system_time(ms: i64) -> SYSTEMTIME {
    let ticks = ((ms + 11644473600000) * 10000) as u64;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };

    let mut st = SYSTEMTIME::default();
    let _ = unsafe { FileTimeToSystemTime(&ft, &mut st) };
    st
}

fn to_ms(st: &SYSTEMTIME) -> i64 {
    let days = uct_shared::time::days_from_civil(st.wYear as i64, st.wMonth as u32, st.wDay as u32);
    ((days * 24 + st.wHour as i64) * 60 + st.wMinute as i64) * 60000
        + st.wSecond as i64 * 1000
        + st.wMilliseconds as i64
}
