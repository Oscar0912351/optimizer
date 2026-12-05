//! Performance counters through PDH. Paths are English and added with
//! `PdhAddEnglishCounterW`, so they work on every display language (06 §3.4).

use windows::core::{HRESULT, PCWSTR};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
    PdhOpenQueryW, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE,
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};

use super::wide;
use crate::profile::{ProbeResult, UnknownReason};

/// `ERROR_SUCCESS` as PDH returns it.
const OK: u32 = 0;

fn status(context: &str, code: u32) -> UnknownReason {
    let error = windows::core::Error::from(HRESULT(code as i32));
    let message = error.message();
    let message = message.trim();
    if message.is_empty() {
        UnknownReason::Failed(format!("{context}: PDH status {code:#010x}"))
    } else {
        UnknownReason::Failed(format!("{context}: {message} ({code:#010x})"))
    }
}

/// An open PDH query. Closed on drop.
pub(crate) struct Query(PDH_HQUERY);

/// A counter in a `Query`. Only valid while the query lives.
#[derive(Clone, Copy)]
pub(crate) struct Counter(PDH_HCOUNTER);

impl Query {
    pub(crate) fn open() -> ProbeResult<Query> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: a real-time query (no data source); the handle is closed on drop.
        let code = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if code != OK {
            return Err(status("PdhOpenQueryW", code));
        }
        Ok(Query(query))
    }

    /// Adds a counter by its English path, e.g. `\System\Processes`.
    pub(crate) fn add(&self, path: &str) -> ProbeResult<Counter> {
        let path_w = wide(path);
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: the path is null-terminated and outlives the call.
        let code =
            unsafe { PdhAddEnglishCounterW(self.0, PCWSTR(path_w.as_ptr()), 0, &mut counter) };
        if code != OK {
            return Err(status(path, code));
        }
        Ok(Counter(counter))
    }

    /// Takes one sample of every counter in the query.
    pub(crate) fn collect(&self) -> ProbeResult<()> {
        // SAFETY: the query handle is open.
        let code = unsafe { PdhCollectQueryData(self.0) };
        if code != OK {
            return Err(status("PdhCollectQueryData", code));
        }
        Ok(())
    }

    /// The counter's value from the last collection. Rate counters need two
    /// collections before they have a value.
    pub(crate) fn value(&self, counter: Counter, path: &str) -> ProbeResult<f64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: the counter belongs to this open query; the value is an
        // output structure.
        let code =
            unsafe { PdhGetFormattedCounterValue(counter.0, PDH_FMT_DOUBLE, None, &mut value) };
        if code != OK {
            return Err(status(path, code));
        }
        if value.CStatus != PDH_CSTATUS_VALID_DATA && value.CStatus != PDH_CSTATUS_NEW_DATA {
            return Err(status(path, value.CStatus));
        }
        // SAFETY: PDH_FMT_DOUBLE fills the double member.
        let number = unsafe { value.Anonymous.doubleValue };
        if number.is_finite() {
            Ok(number)
        } else {
            Err(UnknownReason::Failed(format!("{path}: not a number")))
        }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the handle is open and closed only here.
        let code = unsafe { PdhCloseQuery(self.0) };
        if code != OK {
            log::warn!("{}", status("PdhCloseQuery", code));
        }
    }
}
