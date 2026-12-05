//! Packaged (Store) apps installed for the user the process runs as.

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows::Win32::Storage::Packaging::Appx::{
    FindPackagesByPackageFamily, PACKAGE_FILTER_DIRECT, PACKAGE_FILTER_HEAD,
};

use super::{wide, win32};
use crate::profile::{failed, ProbeResult};

const FILTER: u32 = PACKAGE_FILTER_HEAD | PACKAGE_FILTER_DIRECT;

/// The full name of the installed package of a family, for example
/// `Clipchamp.Clipchamp_4.4.10520.0_x64__yxz26nhyzhsrt`, or `None` when it
/// is not installed.
pub(crate) fn installed(family: &str) -> ProbeResult<Option<String>> {
    let family = wide(family);
    let mut count = 0u32;
    let mut length = 0u32;
    // SAFETY: the first call only reports the count and the buffer length.
    let status = unsafe {
        FindPackagesByPackageFamily(
            PCWSTR(family.as_ptr()),
            FILTER,
            &mut count,
            None,
            &mut length,
            None,
            None,
        )
    };
    match status {
        ERROR_SUCCESS => return Ok(None),
        ERROR_INSUFFICIENT_BUFFER => {}
        status => return Err(win32(status)),
    }
    if count == 0 {
        return Ok(None);
    }
    let mut names = vec![PWSTR::null(); count as usize];
    let mut buffer = vec![0u16; length as usize];
    // SAFETY: both buffers have the sizes the first call reported; the name
    // pointers point into `buffer`, which outlives their use.
    unsafe {
        let status = FindPackagesByPackageFamily(
            PCWSTR(family.as_ptr()),
            FILTER,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut length,
            Some(PWSTR(buffer.as_mut_ptr())),
            None,
        );
        if status != ERROR_SUCCESS {
            return Err(win32(status));
        }
        match names.first() {
            Some(name) if !name.is_null() => name
                .to_string()
                .map(Some)
                .map_err(|_| failed("package name is not valid UTF-16")),
            _ => Ok(None),
        }
    }
}

/// Removes a package for the user the process runs as (05 §9 `AppPackage`).
pub(crate) fn remove(full_name: &str) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Management::Deployment::PackageManager;
    let manager = PackageManager::new()?;
    let result = manager
        .RemovePackageAsync(&HSTRING::from(full_name))?
        .join()?;
    let code = result.ExtendedErrorCode()?;
    if code.is_err() {
        return Err(windows::core::Error::new(
            code,
            result.ErrorText()?.to_string(),
        ));
    }
    Ok(())
}
