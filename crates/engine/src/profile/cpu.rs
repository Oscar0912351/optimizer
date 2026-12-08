//! Processor: vendor, model, cores, hybrid layout and L3 caches (02 §3.1).

use std::arch::x86_64::{__cpuid, CpuidResult};
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationCache, RelationProcessorCore,
    LOGICAL_PROCESSOR_RELATIONSHIP, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};

use super::{failed, probe, Probe, ProbeResult};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CpuInfo {
    pub vendor: CpuVendor,
    pub brand: Probe<String>,
    pub physical_cores: Probe<u32>,
    pub logical_processors: Probe<u32>,
    /// More than one efficiency class, for example P- and E-cores.
    pub hybrid: Probe<bool>,
    /// Size of each L3 cache in bytes. Two caches of different sizes on an
    /// AMD processor mean an X3D part with two chiplets (04 §5).
    #[cfg_attr(feature = "specta", specta(type = Probe<Vec<specta_typescript::Number>>))]
    pub l3_cache_bytes: Probe<Vec<u64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum CpuVendor {
    Amd,
    Intel,
    Other,
}

fn cpuid(leaf: u32) -> CpuidResult {
    // SAFETY: CPUID exists on every x86-64 processor.
    #[allow(unused_unsafe)]
    unsafe {
        __cpuid(leaf)
    }
}

fn register_text(registers: &[u32]) -> String {
    let bytes: Vec<u8> = registers.iter().flat_map(|r| r.to_le_bytes()).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn vendor() -> CpuVendor {
    let leaf = cpuid(0);
    match register_text(&[leaf.ebx, leaf.edx, leaf.ecx]).as_str() {
        "AuthenticAMD" => CpuVendor::Amd,
        "GenuineIntel" => CpuVendor::Intel,
        _ => CpuVendor::Other,
    }
}

fn brand() -> ProbeResult<String> {
    if cpuid(0x8000_0000).eax < 0x8000_0004 {
        return Err(super::UnknownReason::NotSupported);
    }
    let registers: Vec<u32> = (0x8000_0002..=0x8000_0004)
        .flat_map(|leaf| {
            let r = cpuid(leaf);
            [r.eax, r.ebx, r.ecx, r.edx]
        })
        .collect();
    crate::sys::clean(&register_text(&registers))
        .ok_or_else(|| failed("processor brand string is empty"))
}

/// The hypervisor CPUID leaves: whether one is present and its vendor text.
pub(crate) fn hypervisor() -> Option<String> {
    if cpuid(1).ecx & (1 << 31) == 0 {
        return None;
    }
    let leaf = cpuid(0x4000_0000);
    Some(
        register_text(&[leaf.ebx, leaf.ecx, leaf.edx])
            .trim_matches('\0')
            .to_owned(),
    )
}

/// Every record of one relationship type.
fn processor_records(relation: LOGICAL_PROCESSOR_RELATIONSHIP) -> ProbeResult<Vec<Vec<u8>>> {
    let mut length = 0u32;
    // SAFETY: the first call reports the size; the second fills a buffer of
    // that size. Records are walked by their own Size field within bounds.
    unsafe {
        let _ = GetLogicalProcessorInformationEx(relation, None, &mut length);
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        GetLogicalProcessorInformationEx(relation, Some(buffer.as_mut_ptr().cast()), &mut length)?;
        let bytes = std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), length as usize);
        let mut records = Vec::new();
        let mut offset = 0usize;
        while offset + 8 <= bytes.len() {
            let size = u32::from_le_bytes([
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ]) as usize;
            if size < 8 || offset + size > bytes.len() {
                return Err(failed("processor information record has an invalid size"));
            }
            records.push(bytes[offset..offset + size].to_vec());
            offset += size;
        }
        Ok(records)
    }
}

struct Cores {
    physical: u32,
    logical: u32,
    efficiency_classes: usize,
}

fn cores() -> ProbeResult<Cores> {
    let mut physical = 0u32;
    let mut logical = 0u32;
    let mut classes = BTreeSet::new();
    for record in processor_records(RelationProcessorCore)? {
        let mut aligned = vec![0u64; record.len().div_ceil(8)];
        // SAFETY: copies the record into 8-byte aligned memory and reads the
        // processor relationship and its GroupCount masks within the record.
        unsafe {
            std::ptr::copy_nonoverlapping(
                record.as_ptr(),
                aligned.as_mut_ptr().cast::<u8>(),
                record.len(),
            );
            let info = &*(aligned
                .as_ptr()
                .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>());
            let processor = &info.Anonymous.Processor;
            let masks_offset =
                std::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous)
                    + std::mem::offset_of!(
                        windows::Win32::System::SystemInformation::PROCESSOR_RELATIONSHIP,
                        GroupMask
                    );
            let count = processor.GroupCount as usize;
            let mask_size = size_of::<windows::Win32::System::SystemInformation::GROUP_AFFINITY>();
            if masks_offset + count * mask_size > record.len() {
                return Err(failed(
                    "processor core record is shorter than its group masks",
                ));
            }
            let masks = processor.GroupMask.as_ptr();
            for index in 0..count {
                logical += (*masks.add(index)).Mask.count_ones();
            }
            classes.insert(processor.EfficiencyClass);
        }
        physical += 1;
    }
    if physical == 0 {
        return Err(failed("no processor cores were reported"));
    }
    Ok(Cores {
        physical,
        logical,
        efficiency_classes: classes.len(),
    })
}

fn l3_caches() -> ProbeResult<Vec<u64>> {
    let mut sizes = Vec::new();
    for record in processor_records(RelationCache)? {
        let mut aligned = vec![0u64; record.len().div_ceil(8)];
        // SAFETY: copies the record into aligned memory; the cache fields lie
        // within the fixed part of the record.
        unsafe {
            std::ptr::copy_nonoverlapping(
                record.as_ptr(),
                aligned.as_mut_ptr().cast::<u8>(),
                record.len(),
            );
            let info = &*(aligned
                .as_ptr()
                .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>());
            if info.Anonymous.Cache.Level == 3 {
                sizes.push(u64::from(info.Anonymous.Cache.CacheSize));
            }
        }
    }
    Ok(sizes)
}

pub(crate) fn read() -> CpuInfo {
    let cores = probe("cpu.cores", cores());
    let (physical_cores, logical_processors, hybrid) = match cores {
        Probe::Known(c) => (
            Probe::Known(c.physical),
            Probe::Known(c.logical),
            Probe::Known(c.efficiency_classes > 1),
        ),
        Probe::Unknown(reason) => (
            Probe::Unknown(reason.clone()),
            Probe::Unknown(reason.clone()),
            Probe::Unknown(reason),
        ),
    };
    CpuInfo {
        vendor: vendor(),
        brand: probe("cpu.brand", brand()),
        physical_cores,
        logical_processors,
        hybrid,
        l3_cache_bytes: probe("cpu.l3_cache_bytes", l3_caches()),
    }
}
