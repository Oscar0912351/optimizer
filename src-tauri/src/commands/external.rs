use windows::core::{Interface, BSTR};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, IServiceProvider,
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows, SID_STopLevelBrowser,
    ShellWindows, CSIDL_DESKTOP, SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

use serde::Deserialize;
use specta::Type;
use tauri::State;

use super::logged;
use crate::error::CommandError;
use crate::state::AppState;

/// What the app may open outside itself. The UI names a place; it never
/// sends an address (01 §1).
#[derive(Debug, Clone, Deserialize, Type)]
#[serde(tag = "target", rename_all = "snake_case")]
pub enum External {
    /// Virus & threat protection settings, for Tamper Protection (B28).
    WindowsSecurity,
    /// One of a tweak's sources in the catalogue.
    Source {
        tweak: String,
        index: u32,
    },
    /// The signed-in user's account at OSSI Central.
    Account,
    /// Central's page for a forgotten password (B55).
    ForgotPassword,
    Terms,
    Privacy,
    /// The app's public repository.
    Repository,
}

/// Opens a page in the user's browser or a Windows settings page. Goes
/// through the desktop shell, so the page opens as the user and not with
/// the app's administrator rights (08 §3.2).
#[tauri::command]
#[specta::specta]
pub fn open_external(state: State<'_, AppState>, target: External) -> Result<(), CommandError> {
    let address = match &target {
        External::WindowsSecurity => Some("windowsdefender://threatsettings".to_owned()),
        External::Source { tweak, index } => state
            .catalog
            .get(tweak)
            .and_then(|t| t.sources.get(*index as usize))
            .filter(|url| url.starts_with("https://"))
            .cloned(),
        External::Account => Some("https://ossidev.dk/dashboard".to_owned()),
        External::ForgotPassword => Some("https://ossidev.dk/forgot-password".to_owned()),
        External::Terms => Some("https://ossidev.dk/legal/terms".to_owned()),
        External::Privacy => Some("https://ossidev.dk/legal/privacy".to_owned()),
        External::Repository => Some(env!("CARGO_PKG_REPOSITORY").to_owned()),
    };
    let result = match address {
        Some(address) => open(&address),
        None => Err(CommandError::Internal {
            message: format!("there is nothing to open for {target:?}"),
        }),
    };
    logged("open_external", result)
}

/// Also used for the sign-in page (08 §3.2). Asks the desktop's own shell to
/// open the address, so the browser starts as the user and not with the
/// app's administrator rights. Explorer's command line can't do this: it
/// opens Documents for any address with a query (`?`).
pub(crate) fn open(address: &str) -> Result<(), CommandError> {
    let owned = address.to_owned();
    // A thread of its own, so COM runs in a fresh apartment.
    let result = std::thread::spawn(move || shell_execute(&owned))
        .join()
        .unwrap_or_else(|_| Err(windows::core::Error::from(E_FAIL)));
    result.map_err(|error| CommandError::Internal {
        message: format!("the desktop shell could not open {address}: {error}"),
    })
}

/// Raymond Chen's route to the shell that runs the desktop: Shell windows →
/// desktop → its folder view → `IShellDispatch2::ShellExecute`.
fn shell_execute(address: &str) -> windows::core::Result<()> {
    // SAFETY: balanced by CoUninitialize below when this call succeeded.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    // SAFETY: plain COM calls on interfaces this function owns.
    let result = unsafe {
        (|| {
            let windows: IShellWindows =
                CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let mut hwnd = 0;
            let desktop = windows.FindWindowSW(
                &VARIANT::from(CSIDL_DESKTOP as i32),
                &VARIANT::default(),
                SWC_DESKTOP,
                &mut hwnd,
                SWFO_NEEDDISPATCH,
            )?;
            let browser: IShellBrowser = desktop
                .cast::<IServiceProvider>()?
                .QueryService(&SID_STopLevelBrowser)?;
            let view: IShellFolderViewDual = browser
                .QueryActiveShellView()?
                .GetItemObject::<IDispatch>(SVGIO_BACKGROUND)?
                .cast()?;
            let shell: IShellDispatch2 = view.Application()?.cast()?;
            // The app was clicked, so it may hand the foreground on: the
            // browser then comes to the front instead of opening behind.
            if let Err(error) = AllowSetForegroundWindow(ASFW_ANY) {
                log::debug!("open: the foreground could not be handed on: {error}");
            }
            let none = VARIANT::default();
            shell.ShellExecute(&BSTR::from(address), &none, &none, &none, &none)
        })()
    };
    // SAFETY: matches the successful CoInitializeEx above.
    unsafe { CoUninitialize() };
    result
}

#[cfg(test)]
mod tests {
    use super::open;

    /// Opens the sign-in page in the real browser; run by hand with
    /// `--ignored` and check that the browser, not Explorer, shows it.
    #[test]
    #[ignore = "opens the browser"]
    fn opens_an_address_with_a_query() {
        let result = open("https://ossidev.dk/authorize?client_id=ossi-optimizer");
        assert!(result.is_ok(), "{result:?}");
    }
}
