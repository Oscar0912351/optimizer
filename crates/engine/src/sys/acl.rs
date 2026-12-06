//! The data folder's own access list (05 §11, 01 §4): created for SYSTEM and
//! Administrators only, without inheritance, and checked before every use.

use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    GetAce, GetSecurityDescriptorControl, IsWellKnownSid, WinBuiltinAdministratorsSid,
    WinLocalSystemSid, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION,
    OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SE_DACL_PROTECTED,
};
use windows::Win32::Storage::FileSystem::{
    CreateDirectoryW, GetFileAttributesW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    INVALID_FILE_ATTRIBUTES,
};

use super::wide;

/// Owner Administrators; full access for SYSTEM and Administrators, passed
/// on to files and folders inside; nothing inherited from `ProgramData`.
const SDDL: &str = "O:BAG:SYD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;

/// A security descriptor allocated by Windows, freed on drop.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            // SAFETY: the descriptor was allocated by Windows with LocalAlloc.
            let _ = unsafe { LocalFree(Some(HLOCAL(self.0 .0))) };
        }
    }
}

/// Creates the folder with the access list above. Returns `false` when it
/// already existed; the caller then checks it with `check`.
pub(crate) fn create_private_dir(path: &str) -> windows::core::Result<bool> {
    let sddl = wide(SDDL);
    let mut descriptor = Descriptor(PSECURITY_DESCRIPTOR::default());
    // SAFETY: the SDDL string is null-terminated; the descriptor is freed by
    // `Descriptor`.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor.0,
            None,
        )?;
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0 .0,
        bInheritHandle: false.into(),
    };
    let path = wide(path);
    // SAFETY: the path is null-terminated; the attributes live for the call.
    match unsafe { CreateDirectoryW(PCWSTR(path.as_ptr()), Some(&attributes)) } {
        Ok(()) => Ok(true),
        Err(error)
            if error.code() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS.to_hresult() =>
        {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

/// Whether a SID is SYSTEM or Administrators.
///
/// # Safety
/// `sid` must point to a valid SID.
unsafe fn trusted(sid: PSID) -> bool {
    // SAFETY: the caller guarantees the SID.
    unsafe {
        IsWellKnownSid(sid, WinLocalSystemSid).as_bool()
            || IsWellKnownSid(sid, WinBuiltinAdministratorsSid).as_bool()
    }
}

/// Checks that the folder is ours (05 §11): a real folder and not a link,
/// owned by Administrators or SYSTEM, with a protected access list that only
/// allows SYSTEM and Administrators. The error says what is wrong.
pub(crate) fn check_private_dir(path: &str) -> Result<(), String> {
    let wide_path = wide(path);
    // SAFETY: the path is null-terminated.
    let attributes = unsafe { GetFileAttributesW(PCWSTR(wide_path.as_ptr())) };
    if attributes == INVALID_FILE_ATTRIBUTES {
        return Err("the folder does not exist or cannot be read".into());
    }
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err("the folder is a link to another place".into());
    }
    if attributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0 {
        return Err("the path is not a folder".into());
    }
    let mut owner = PSID::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor = Descriptor(PSECURITY_DESCRIPTOR::default());
    // SAFETY: owner and DACL point into the descriptor, which `Descriptor`
    // frees after the checks below.
    unsafe {
        let status = GetNamedSecurityInfoW(
            PCWSTR(wide_path.as_ptr()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut dacl),
            None,
            &mut descriptor.0,
        );
        if status != ERROR_SUCCESS {
            return Err(format!(
                "the access list cannot be read ({:#010x})",
                status.to_hresult().0
            ));
        }
        if owner.is_invalid() || !trusted(owner) {
            return Err("the folder is not owned by Administrators or SYSTEM".into());
        }
        let mut control = 0u16;
        let mut revision = 0u32;
        GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision)
            .map_err(|e| format!("the access list cannot be read: {e}"))?;
        if control & SE_DACL_PROTECTED.0 == 0 {
            return Err("the access list inherits from its parent".into());
        }
        if dacl.is_null() {
            return Err("the folder has no access list, so everyone has access".into());
        }
        for index in 0..u32::from((*dacl).AceCount) {
            let mut ace: *mut c_void = std::ptr::null_mut();
            GetAce(dacl, index, &mut ace).map_err(|e| format!("an entry cannot be read: {e}"))?;
            let header = &*(ace as *const ACE_HEADER);
            if header.AceType != ACCESS_ALLOWED_ACE_TYPE {
                return Err("the access list has an entry that is not ours".into());
            }
            let allowed = ace as *const ACCESS_ALLOWED_ACE;
            let sid = PSID((&raw const (*allowed).SidStart).cast_mut().cast());
            if !trusted(sid) {
                return Err("someone other than SYSTEM and Administrators has access".into());
            }
        }
    }
    Ok(())
}

const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
const ACCESS_ALLOWED_CALLBACK_ACE_TYPE: u8 = 9;
const DENIED_ACE_TYPES: [u8; 3] = [1, 6, 10];
const INHERIT_ONLY_ACE: u8 = 0x08;
/// `FILE_WRITE_DATA`, or `FILE_ADD_FILE` on a folder.
const WRITE_OR_ADD_FILE: u32 = 0x0002;
/// `FILE_APPEND_DATA`, or `FILE_ADD_SUBDIRECTORY` on a folder.
const APPEND_OR_ADD_FOLDER: u32 = 0x0004;
const DELETE_CHILD: u32 = 0x0040;
/// `DELETE | WRITE_DAC | WRITE_OWNER | GENERIC_ALL | GENERIC_WRITE`.
const TAKE_OVER: u32 = 0x0001_0000 | 0x0004_0000 | 0x0008_0000 | 0x1000_0000 | 0x4000_0000;

/// What a step of the path must not let others do.
#[derive(Clone, Copy)]
enum Step {
    /// The file: change or replace it.
    File,
    /// Its folder: also add files beside it, such as a DLL it would load.
    Folder,
    /// Folders further up: rename or delete what is below them.
    Ancestor,
}

impl Step {
    fn forbidden(self) -> u32 {
        match self {
            Step::File => TAKE_OVER | WRITE_OR_ADD_FILE | APPEND_OR_ADD_FOLDER,
            Step::Folder => TAKE_OVER | WRITE_OR_ADD_FILE | APPEND_OR_ADD_FOLDER | DELETE_CHILD,
            Step::Ancestor => TAKE_OVER | DELETE_CHILD,
        }
    }
}

/// Whether a SID is SYSTEM, Administrators or TrustedInstaller.
///
/// # Safety
/// `sid` must point to a valid SID.
unsafe fn trusted_system(sid: PSID) -> bool {
    // SAFETY: the caller guarantees the SID.
    unsafe {
        trusted(sid) || super::token::sid_to_string(sid).is_ok_and(|text| text == TRUSTED_INSTALLER)
    }
}

/// Checks one step of the path: owned by SYSTEM, Administrators or
/// TrustedInstaller, and no one else is allowed what `step` forbids.
/// Entries that only pass on to new files and folders are not about this
/// one and are skipped.
fn check_step(path: &str, step: Step) -> Result<(), String> {
    let wide_path = wide(path);
    let mut owner = PSID::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor = Descriptor(PSECURITY_DESCRIPTOR::default());
    // SAFETY: owner and DACL point into the descriptor, which `Descriptor`
    // frees after the checks below.
    unsafe {
        let status = GetNamedSecurityInfoW(
            PCWSTR(wide_path.as_ptr()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut dacl),
            None,
            &mut descriptor.0,
        );
        if status != ERROR_SUCCESS {
            return Err(format!(
                "the access list of {path} cannot be read ({:#010x})",
                status.to_hresult().0
            ));
        }
        if owner.is_invalid() || !trusted_system(owner) {
            return Err(format!(
                "{path} is not owned by SYSTEM, Administrators or TrustedInstaller"
            ));
        }
        if dacl.is_null() {
            return Err(format!("{path} has no access list, so everyone has access"));
        }
        for index in 0..u32::from((*dacl).AceCount) {
            let mut ace: *mut c_void = std::ptr::null_mut();
            GetAce(dacl, index, &mut ace)
                .map_err(|e| format!("an entry of {path} cannot be read: {e}"))?;
            let header = &*(ace as *const ACE_HEADER);
            if header.AceFlags & INHERIT_ONLY_ACE != 0 || DENIED_ACE_TYPES.contains(&header.AceType)
            {
                continue;
            }
            if header.AceType != ACCESS_ALLOWED_ACE_TYPE
                && header.AceType != ACCESS_ALLOWED_CALLBACK_ACE_TYPE
            {
                return Err(format!(
                    "{path} has an entry of type {} the check does not know",
                    header.AceType
                ));
            }
            // A callback entry starts like an allowed entry.
            let allowed = ace as *const ACCESS_ALLOWED_ACE;
            if (*allowed).Mask & step.forbidden() == 0 {
                continue;
            }
            let sid = PSID((&raw const (*allowed).SidStart).cast_mut().cast());
            if !trusted_system(sid) {
                let who = super::token::sid_to_string(sid).unwrap_or_else(|_| "?".into());
                return Err(format!(
                    "{who} can change {path} (rights {:#010x})",
                    (*allowed).Mask
                ));
            }
        }
    }
    Ok(())
}

/// Checks that only SYSTEM, Administrators and TrustedInstaller can change
/// a program file: the file itself, add files to its folder, or rename a
/// folder above it (05 §8.2). A task that starts the file elevated is only
/// created when this holds. `path` should be canonical, so links are
/// already resolved. The error says what is wrong.
pub(crate) fn check_protected_file(path: &std::path::Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    if text.starts_with(r"\\?\UNC\") || (text.starts_with(r"\\") && !text.starts_with(r"\\?\")) {
        return Err("the file is on a network share".into());
    }
    let local = std::path::PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
    if !local.is_file() {
        return Err(format!("{} is not a file", local.display()));
    }
    for (depth, step) in local.ancestors().enumerate() {
        let kind = match depth {
            0 => Step::File,
            1 => Step::Folder,
            _ => Step::Ancestor,
        };
        check_step(&step.to_string_lossy(), kind)?;
    }
    Ok(())
}
