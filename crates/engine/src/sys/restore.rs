//! System restore points (05 §4) through `SRSetRestorePointW`.

use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};
use windows::Win32::Foundation::WIN32_ERROR;
use windows::Win32::System::Restore::{
    SRSetRestorePointW, BEGIN_SYSTEM_CHANGE, END_SYSTEM_CHANGE, MODIFY_SETTINGS, RESTOREPOINTINFOW,
    STATEMGRSTATUS,
};

use super::wmi::Wmi;
use crate::profile::ProbeResult;

const RESTORE: &str = r"ROOT\default";

/// Starts a restore point. Returns Windows' status and the sequence number.
pub(crate) fn begin(description: &str) -> (WIN32_ERROR, i64) {
    let mut text = [0u16; 256];
    for (slot, unit) in text.iter_mut().zip(description.encode_utf16().take(255)) {
        *slot = unit;
    }
    let info = RESTOREPOINTINFOW {
        dwEventType: BEGIN_SYSTEM_CHANGE,
        dwRestorePtType: MODIFY_SETTINGS,
        llSequenceNumber: 0,
        szDescription: text,
    };
    let mut status = STATEMGRSTATUS::default();
    // SAFETY: both structures are initialised and live for the call.
    let _ = unsafe { SRSetRestorePointW(&info, &mut status) };
    (status.nStatus, status.llSequenceNumber)
}

/// Closes a restore point started by `begin`.
pub(crate) fn end(sequence: i64) -> WIN32_ERROR {
    let info = RESTOREPOINTINFOW {
        dwEventType: END_SYSTEM_CHANGE,
        dwRestorePtType: MODIFY_SETTINGS,
        llSequenceNumber: sequence,
        szDescription: [0; 256],
    };
    let mut status = STATEMGRSTATUS::default();
    // SAFETY: as above.
    let _ = unsafe { SRSetRestorePointW(&info, &mut status) };
    status.nStatus
}

/// The newest restore point: its sequence number and creation time.
pub(crate) fn newest(wmi: &Wmi) -> ProbeResult<Option<(i64, Option<OffsetDateTime>)>> {
    let rows = wmi.query(
        RESTORE,
        "SELECT SequenceNumber, CreationTime FROM SystemRestore",
    )?;
    let mut newest: Option<(i64, Option<OffsetDateTime>)> = None;
    for row in rows {
        let Some(sequence) = row.u32("SequenceNumber")? else {
            continue;
        };
        let created = row.string("CreationTime")?.as_deref().and_then(cim_time);
        if newest.is_none_or(|(n, _)| i64::from(sequence) > n) {
            newest = Some((i64::from(sequence), created));
        }
    }
    Ok(newest)
}

/// A CIM datetime, `yyyymmddHHMMSS.mmmmmm+UUU` (offset in minutes).
pub(crate) fn cim_time(text: &str) -> Option<OffsetDateTime> {
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i32>().ok();
    let date = Date::from_calendar_date(
        number(0..4)?,
        Month::try_from(u8::try_from(number(4..6)?).ok()?).ok()?,
        u8::try_from(number(6..8)?).ok()?,
    )
    .ok()?;
    let time = Time::from_hms(
        u8::try_from(number(8..10)?).ok()?,
        u8::try_from(number(10..12)?).ok()?,
        u8::try_from(number(12..14)?).ok()?,
    )
    .ok()?;
    let sign = match text.get(21..22)? {
        "-" => -1,
        _ => 1,
    };
    let offset = UtcOffset::from_whole_seconds(sign * number(22..25)? * 60).ok()?;
    Some(PrimitiveDateTime::new(date, time).assume_offset(offset))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_cim_time_is_read_with_its_offset() {
        let time = super::cim_time("20261205143000.123456+060").map(|t| t.unix_timestamp());
        assert_eq!(time, Some(1_796_477_400));
        assert_eq!(super::cim_time("not a time"), None);
    }
}
