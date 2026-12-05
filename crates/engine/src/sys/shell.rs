//! Shell helpers: shortcut targets, known folders and environment
//! expansion. The caller holds a COM scope.

use windows::core::{Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::{
    IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT, SLGP_RAWPATH,
};

use super::{clean, from_wide, wide};
use crate::profile::{failed, ProbeResult};

/// Expands `%VARIABLE%` references with the process environment.
pub(crate) fn expand(text: &str) -> String {
    let source = wide(text);
    // SAFETY: the first call reports the length including the null; the
    // second fills a buffer of that length.
    unsafe {
        let length = ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), None);
        if length == 0 {
            return text.to_owned();
        }
        let mut buffer = vec![0u16; length as usize];
        if ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), Some(&mut buffer)) == 0 {
            return text.to_owned();
        }
        from_wide(&buffer)
    }
}

/// The file a `.lnk` shortcut points to, expanded, or `None` when it points
/// to something that is not a file (for example a URL).
pub(crate) fn link_target(path: &str) -> ProbeResult<Option<String>> {
    let path = wide(path);
    // SAFETY: COM calls on a ShellLink object created here; the caller holds
    // COM. The path buffer is passed with its length.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        file.Load(PCWSTR(path.as_ptr()), STGM_READ)?;
        let mut buffer = vec![0u16; 1024];
        link.GetPath(&mut buffer, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        Ok(clean(&from_wide(&buffer)).map(|target| expand(&target)))
    }
}

/// A known folder of the process user, such as `FOLDERID_Startup`.
pub(crate) fn known_folder(id: &GUID) -> ProbeResult<String> {
    // SAFETY: the path is allocated by the shell and freed with CoTaskMemFree.
    unsafe {
        let path: PWSTR = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        text.map_err(|_| failed("folder path is not valid UTF-16"))
    }
}
