//! Graphics kernel queries (D3DKMT in gdi32): whether an adapter and its
//! driver support hardware-accelerated GPU scheduling (03 §4.2).

use windows::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMT_CLOSEADAPTER,
    D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, D3DKMT_WDDM_2_7_CAPS,
    KMTQAITYPE_WDDM_2_7_CAPS,
};
use windows::Win32::Foundation::{LUID, NTSTATUS, STATUS_NOT_SUPPORTED};

use crate::profile::{failed, ProbeResult};

fn check(status: NTSTATUS, what: &str) -> ProbeResult<()> {
    if status.is_ok() {
        Ok(())
    } else {
        Err(failed(&format!("{what} failed ({:#010x})", status.0)))
    }
}

/// Bit 0 of `D3DKMT_WDDM_2_7_CAPS` is `HwSchSupported`.
fn supported(caps: u32) -> bool {
    caps & 1 != 0
}

/// Whether the adapter's driver supports hardware-accelerated GPU
/// scheduling. A driver older than WDDM 2.7 does not know the query and
/// therefore does not support it.
pub(crate) fn hags_supported(luid: LUID) -> ProbeResult<bool> {
    let mut open = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: luid,
        hAdapter: 0,
    };
    // SAFETY: plain in/out structure.
    check(
        unsafe { D3DKMTOpenAdapterFromLuid(&mut open) },
        "opening the adapter",
    )?;
    let mut caps = D3DKMT_WDDM_2_7_CAPS::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_WDDM_2_7_CAPS,
        pPrivateDriverData: (&raw mut caps).cast(),
        PrivateDriverDataSize: size_of::<D3DKMT_WDDM_2_7_CAPS>() as u32,
    };
    // SAFETY: the output buffer is the structure the query type names; the
    // adapter handle is closed right after.
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    let close = D3DKMT_CLOSEADAPTER {
        hAdapter: open.hAdapter,
    };
    // SAFETY: the handle was opened above.
    let _ = unsafe { D3DKMTCloseAdapter(&close) };
    if status == STATUS_NOT_SUPPORTED {
        return Ok(false);
    }
    check(status, "querying the WDDM 2.7 capabilities")?;
    // SAFETY: every bit pattern of the union is a valid u32.
    Ok(supported(unsafe { caps.Anonymous.Value }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_first_bit_means_supported() {
        assert!(super::supported(0b0001));
        assert!(super::supported(0b0111));
        assert!(!super::supported(0b0110));
    }
}
