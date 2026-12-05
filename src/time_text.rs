use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::theme::clock;

pub fn offset(secs: i64) -> String {
    if secs < 0 {
        format!("-{}", clock(secs.unsigned_abs()))
    } else {
        clock(secs as u64)
    }
}

pub fn seconds(secs: f64) -> String {
    if secs < 60. {
        format!("{secs:.1}s")
    } else {
        clock(secs as u64)
    }
}

pub fn today() -> i64 {
    let local_time = unsafe { GetLocalTime() };

    uct_shared::time::days_from_civil(
        local_time.wYear as i64,
        local_time.wMonth as u32,
        local_time.wDay as u32,
    )
}

pub fn day_label(date: &str, today: i64) -> String {
    let num =
        |range: std::ops::Range<usize>| date.get(range).and_then(|text| text.parse::<i64>().ok());
    let (Some(year), Some(month), Some(day)) = (num(0..4), num(5..7), num(8..10)) else {
        return date.to_string();
    };

    let days = uct_shared::time::days_from_civil(year, month as u32, day as u32);

    match today - days {
        0 => return "Today".to_string(),
        1 => return "Yesterday".to_string(),
        _ => {}
    }

    let weekday =
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][(days + 4).rem_euclid(7) as usize];

    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(month as usize).clamp(1, 12) - 1];

    let this_year = uct_shared::time::civil_from_days(today).0;

    if year == this_year {
        format!("{weekday} {day} {month}")
    } else {
        format!("{weekday} {day} {month} {year}")
    }
}
