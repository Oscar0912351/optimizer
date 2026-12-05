//! Reads values from the Windows event log (`wevtapi`).

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS};
use windows::Win32::System::EventLog::{
    EvtClose, EvtCreateRenderContext, EvtNext, EvtQuery, EvtQueryChannelPath,
    EvtQueryForwardDirection, EvtQueryReverseDirection, EvtRender, EvtRenderContextValues,
    EvtRenderEventValues, EvtVarTypeFileTime, EvtVarTypeHexInt32, EvtVarTypeNull, EvtVarTypeUInt32,
    EVT_HANDLE, EVT_VARIANT,
};

use windows::Win32::System::Threading::INFINITE;

use super::wide;
use crate::profile::ProbeResult;

/// A rendered value. Only the types the measurement reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Value {
    Missing,
    UInt(u32),
    /// 100 ns intervals since 1601-01-01 UTC.
    FileTime(u64),
    Other(u32),
}

struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and closed only here.
        if let Err(error) = unsafe { EvtClose(self.0) } {
            log::warn!("event log: handle could not be closed: {error}");
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Oldest,
    Newest,
}

/// Events in `channel` matching the XPath `query`, rendered as the values at
/// `paths` (e.g. `Event/EventData/Data[@Name='BootTime']`). `visit` gets the
/// values of one event at a time and returns `false` to stop.
pub(crate) fn query(
    channel: &str,
    query: &str,
    direction: Direction,
    paths: &[&str],
    mut visit: impl FnMut(&[Value]) -> bool,
) -> ProbeResult<()> {
    let channel_w = wide(channel);
    let query_w = wide(query);
    let paths_w: Vec<Vec<u16>> = paths.iter().map(|path| wide(path)).collect();
    let path_ptrs: Vec<PCWSTR> = paths_w.iter().map(|path| PCWSTR(path.as_ptr())).collect();
    let flags = EvtQueryChannelPath.0
        | match direction {
            Direction::Oldest => EvtQueryForwardDirection.0,
            Direction::Newest => EvtQueryReverseDirection.0,
        };
    // SAFETY: all strings are null-terminated and outlive the calls; handles
    // are closed by `Handle`.
    let (results, context) = unsafe {
        let results = Handle(EvtQuery(
            None,
            PCWSTR(channel_w.as_ptr()),
            PCWSTR(query_w.as_ptr()),
            flags,
        )?);
        let context = Handle(EvtCreateRenderContext(
            Some(&path_ptrs),
            EvtRenderContextValues.0,
        )?);
        (results, context)
    };

    // EVT_VARIANT needs 8-byte alignment.
    let mut buffer: Vec<u64> = vec![0; 256];
    loop {
        let mut events = [0isize; 16];
        let mut returned = 0u32;
        // SAFETY: the array receives up to its length of event handles.
        if let Err(error) = unsafe { EvtNext(results.0, &mut events, INFINITE, 0, &mut returned) } {
            if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() {
                return Ok(());
            }
            return Err(error.into());
        }
        let events: Vec<Handle> = events[..returned as usize]
            .iter()
            .map(|&event| Handle(EVT_HANDLE(event)))
            .collect();
        for event in &events {
            let values = render(&context, event, &mut buffer, paths.len())?;
            if !visit(&values) {
                return Ok(());
            }
        }
    }
}

fn render(
    context: &Handle,
    event: &Handle,
    buffer: &mut Vec<u64>,
    count: usize,
) -> ProbeResult<Vec<Value>> {
    loop {
        let size = u32::try_from(buffer.len() * 8).unwrap_or(u32::MAX);
        let mut used = 0u32;
        let mut properties = 0u32;
        // SAFETY: the buffer is `size` bytes, 8-byte aligned, and receives
        // an array of EVT_VARIANT followed by their data.
        let result = unsafe {
            EvtRender(
                Some(context.0),
                event.0,
                EvtRenderEventValues.0,
                size,
                Some(buffer.as_mut_ptr().cast()),
                &mut used,
                &mut properties,
            )
        };
        match result {
            Ok(()) => {
                let properties = (properties as usize).min(count);
                // SAFETY: EvtRender wrote `properties` variants at the start
                // of the buffer.
                let variants = unsafe {
                    std::slice::from_raw_parts(buffer.as_ptr().cast::<EVT_VARIANT>(), properties)
                };
                let mut values: Vec<Value> = variants.iter().map(value).collect();
                values.resize(count, Value::Missing);
                return Ok(values);
            }
            Err(error) if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {
                buffer.resize((used as usize).div_ceil(8), 0);
            }
            Err(error) => return Err(error.into()),
        }
    }
}

fn value(variant: &EVT_VARIANT) -> Value {
    // SAFETY: the union member read matches the variant's type.
    unsafe {
        match variant.Type {
            t if t == EvtVarTypeNull.0 as u32 => Value::Missing,
            t if t == EvtVarTypeUInt32.0 as u32 || t == EvtVarTypeHexInt32.0 as u32 => {
                Value::UInt(variant.Anonymous.UInt32Val)
            }
            t if t == EvtVarTypeFileTime.0 as u32 => Value::FileTime(variant.Anonymous.FileTimeVal),
            other => Value::Other(other),
        }
    }
}
