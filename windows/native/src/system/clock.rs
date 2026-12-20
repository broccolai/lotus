use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

pub fn local_time(use_24_hour_time: bool) -> String {
    let local = unsafe { GetLocalTime() };
    format_time(&local, use_24_hour_time)
}

/// Format the date and time from one local clock observation, including at midnight.
pub fn local_date_time(use_24_hour_time: bool) -> (String, String) {
    let local = unsafe { GetLocalTime() };
    (
        format!("{:02}/{:02}/{}", local.wDay, local.wMonth, local.wYear),
        format_time(&local, use_24_hour_time),
    )
}

fn format_time(local: &SYSTEMTIME, use_24_hour_time: bool) -> String {
    if use_24_hour_time {
        return format!("{:02}:{:02}", local.wHour, local.wMinute);
    }

    let period = if local.wHour < 12 {
        "AM"
    } else {
        "PM"
    };
    let hour = match local.wHour % 12 {
        0 => 12,
        hour => hour,
    };
    format!("{hour}:{:02} {period}", local.wMinute)
}
