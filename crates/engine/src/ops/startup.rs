//! Startup apps as Windows lists them under Settings > Apps > Startup
//! (04 §9): the Run keys and the Startup folders, with the enabled state
//! Windows keeps under `StartupApproved`. Packaged apps' startup tasks are
//! not read (see DECISIONS, fase 3).
//!
//! Never offered, and therefore not returned: Windows' own entries,
//! security products and programs from the publisher of an installed sound,
//! display or input driver. The recognition is the proposal in 04 §9 (A25),
//! tested in phase 4.

use std::path::Path;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    GUID_DEVCLASS_DISPLAY, GUID_DEVCLASS_HIDCLASS, GUID_DEVCLASS_KEYBOARD, GUID_DEVCLASS_MEDIA,
    GUID_DEVCLASS_MOUSE,
};
use windows::Win32::Devices::Properties::DEVPKEY_Device_DriverProvider;
use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, HKEY_USERS};
use windows::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup};

use crate::catalog::ops::{OpRead, OpValue, StartupEntry, StartupLocation, Target};
use crate::profile::security::SECURITY_CENTER;
use crate::profile::user::InteractiveUser;
use crate::profile::ProbeResult;
use crate::sys::devices::DeviceSet;
use crate::sys::registry::{self, RegValue};
use crate::sys::wmi::Wmi;
use crate::sys::{shell, signature};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

/// What makes an entry one that is never turned off.
struct Exceptions {
    windows_dir: String,
    security_dirs: Vec<String>,
    driver_publishers: Vec<String>,
}

fn lower(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

/// A company name without punctuation and legal suffixes, so that
/// `NVIDIA Corporation` and `NVIDIA` compare equal.
pub(crate) fn company(name: &str) -> String {
    const SUFFIXES: [&str; 13] = [
        "corporation",
        "corp",
        "incorporated",
        "inc",
        "limited",
        "ltd",
        "co",
        "llc",
        "gmbh",
        "ag",
        "sa",
        "bv",
        "plc",
    ];
    let cleaned: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let mut words: Vec<&str> = cleaned.split_whitespace().collect();
    while words.len() > 1 && words.last().is_some_and(|w| SUFFIXES.contains(w)) {
        words.pop();
    }
    words.join(" ")
}

fn parent(path: &str) -> Option<String> {
    Path::new(path)
        .parent()
        .and_then(Path::to_str)
        .filter(|p| !p.is_empty())
        .map(|p| format!("{}\\", lower(p).trim_end_matches('\\')))
}

impl Exceptions {
    fn read(wmi: Option<&Wmi>) -> Self {
        let windows_dir = format!(
            "{}\\",
            lower(&shell::expand("%SystemRoot%")).trim_end_matches('\\')
        );
        let security_dirs = wmi
            .map(|wmi| {
                wmi.query(
                    SECURITY_CENTER,
                    "SELECT pathToSignedProductExe, pathToSignedReportingExe FROM AntiVirusProduct",
                )
                .unwrap_or_else(|reason| {
                    log::warn!("scan: security products could not be read: {reason}");
                    Vec::new()
                })
            })
            .unwrap_or_default()
            .iter()
            .flat_map(|row| {
                ["pathToSignedProductExe", "pathToSignedReportingExe"]
                    .into_iter()
                    .filter_map(|name| row.string(name).ok().flatten())
                    .collect::<Vec<_>>()
            })
            .filter(|path| !path.to_lowercase().starts_with("windowsdefender://"))
            .filter_map(|path| parent(&shell::expand(&path)))
            .collect();
        let mut driver_publishers = Vec::new();
        for class in [
            GUID_DEVCLASS_MEDIA,
            GUID_DEVCLASS_DISPLAY,
            GUID_DEVCLASS_HIDCLASS,
            GUID_DEVCLASS_MOUSE,
            GUID_DEVCLASS_KEYBOARD,
        ] {
            let Ok(set) = DeviceSet::class(&class) else {
                continue;
            };
            for device in set.devices().unwrap_or_default() {
                for provider in device
                    .strings(&DEVPKEY_Device_DriverProvider)
                    .unwrap_or_default()
                {
                    let name = company(&provider);
                    // Windows' in-box drivers would match every Microsoft app.
                    if !name.is_empty() && !name.starts_with("microsoft") {
                        driver_publishers.push(name);
                    }
                }
            }
        }
        driver_publishers.sort();
        driver_publishers.dedup();
        Self {
            windows_dir,
            security_dirs,
            driver_publishers,
        }
    }

    fn keeps(&self, program: Option<&str>, publisher: Option<&str>) -> bool {
        if publisher == Some("Microsoft Windows") {
            return true;
        }
        if let Some(program) = program.map(lower) {
            if program.starts_with(&self.windows_dir)
                || self.security_dirs.iter().any(|d| program.starts_with(d))
            {
                return true;
            }
        }
        publisher.is_some_and(|p| self.driver_publishers.contains(&company(p)))
    }
}

/// The program a Run command starts: the quoted part, or everything up to
/// and including `.exe`, or the first word.
pub(crate) fn program(command: &str) -> Option<String> {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return rest
            .split('"')
            .next()
            .map(str::to_owned)
            .filter(|p| !p.is_empty());
    }
    let lowered = command.to_lowercase();
    if let Some(end) = lowered.find(".exe") {
        return Some(command[..end + 4].to_owned());
    }
    command.split_whitespace().next().map(str::to_owned)
}

/// Windows keeps a 12-byte value per disabled or re-enabled entry; an odd
/// first byte means disabled. No value means enabled.
pub(crate) fn approved(value: Option<&RegValue>) -> bool {
    match value {
        Some(RegValue::Binary(bytes)) => bytes.first().is_none_or(|b| b % 2 == 0),
        _ => true,
    }
}

struct Source {
    location: StartupLocation,
    approved_root: HKEY,
    approved_key: String,
}

fn approvals(source: &Source) -> Vec<(String, RegValue)> {
    registry::values(source.approved_root, &source.approved_key)
        .unwrap_or_else(|reason| {
            log::warn!("scan: startup approvals could not be read: {reason}");
            None
        })
        .unwrap_or_default()
}

fn entry(
    source: &Source,
    approvals: &[(String, RegValue)],
    name: &str,
    display: &str,
    program: Option<String>,
    exceptions: &Exceptions,
) -> Option<OpRead> {
    let publisher = program
        .as_deref()
        .filter(|p| Path::new(p).is_file())
        .and_then(signature::signer);
    if exceptions.keeps(program.as_deref(), publisher.as_deref()) {
        return None;
    }
    let state = approvals
        .iter()
        .find(|(value, _)| value.eq_ignore_ascii_case(name))
        .map(|(_, v)| v);
    Some(OpRead {
        target: Target::StartupEntry(StartupEntry {
            id: format!("{}:{name}", source.location.code()),
            name: display.to_owned(),
            location: source.location,
            publisher,
        }),
        current: OpValue::Bool(approved(state)),
        default: None,
    })
}

fn run_entries(
    root: HKEY,
    key: &str,
    source: &Source,
    exceptions: &Exceptions,
) -> ProbeResult<Vec<OpRead>> {
    let approvals = approvals(source);
    let values = registry::values(root, key)?.unwrap_or_default();
    Ok(values
        .into_iter()
        .filter_map(|(name, value)| {
            let command = match value {
                RegValue::String(c) => c,
                RegValue::ExpandString(c) => shell::expand(&c),
                _ => return None,
            };
            entry(
                source,
                &approvals,
                &name,
                &name,
                program(&command),
                exceptions,
            )
        })
        .collect())
}

fn folder_entries(folder: &str, source: &Source, exceptions: &Exceptions) -> Vec<OpRead> {
    let approvals = approvals(source);
    let Ok(files) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    files
        .flatten()
        .filter_map(|file| {
            let path = file.path();
            let name = path.file_name()?.to_str()?.to_owned();
            if name.eq_ignore_ascii_case("desktop.ini") || !path.is_file() {
                return None;
            }
            let full = path.to_str()?.to_owned();
            let is_link = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
            let target = if is_link {
                shell::link_target(&full).ok().flatten()
            } else {
                Some(full)
            };
            let display = path.file_stem()?.to_str()?.to_owned();
            entry(source, &approvals, &name, &display, target, exceptions)
        })
        .collect()
}

/// Every startup entry the user may turn off, sorted by id.
pub(crate) fn read(user: &InteractiveUser, wmi: Option<&Wmi>) -> ProbeResult<Vec<OpRead>> {
    let exceptions = Exceptions::read(wmi);
    let user_approved = |kind: &str| format!(r"{}\{APPROVED}\{kind}", user.sid);
    let machine_approved = |kind: &str| format!(r"{APPROVED}\{kind}");
    let source = |location, root, key: String| Source {
        location,
        approved_root: root,
        approved_key: key,
    };

    let mut reads = run_entries(
        HKEY_USERS,
        &format!(r"{}\{RUN}", user.sid),
        &source(StartupLocation::RunUser, HKEY_USERS, user_approved("Run")),
        &exceptions,
    )?;
    reads.extend(run_entries(
        HKEY_LOCAL_MACHINE,
        RUN,
        &source(
            StartupLocation::RunMachine,
            HKEY_LOCAL_MACHINE,
            machine_approved("Run"),
        ),
        &exceptions,
    )?);
    reads.extend(run_entries(
        HKEY_LOCAL_MACHINE,
        RUN32,
        &source(
            StartupLocation::RunMachine32,
            HKEY_LOCAL_MACHINE,
            machine_approved("Run32"),
        ),
        &exceptions,
    )?);
    let user_folder = shell::known_folder(&FOLDERID_Startup)?;
    reads.extend(folder_entries(
        &user_folder,
        &source(
            StartupLocation::FolderUser,
            HKEY_USERS,
            user_approved("StartupFolder"),
        ),
        &exceptions,
    ));
    let common_folder = shell::known_folder(&FOLDERID_CommonStartup)?;
    reads.extend(folder_entries(
        &common_folder,
        &source(
            StartupLocation::FolderCommon,
            HKEY_LOCAL_MACHINE,
            machine_approved("StartupFolder"),
        ),
        &exceptions,
    ));
    reads.sort_by(|a, b| match (&a.target, &b.target) {
        (Target::StartupEntry(a), Target::StartupEntry(b)) => a.id.cmp(&b.id),
        _ => std::cmp::Ordering::Equal,
    });
    Ok(reads)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_found_in_a_run_command() {
        assert_eq!(
            program(r#""C:\Program Files\Steam\steam.exe" -silent"#).as_deref(),
            Some(r"C:\Program Files\Steam\steam.exe")
        );
        assert_eq!(
            program(r"C:\Program Files\App\app.exe --tray").as_deref(),
            Some(r"C:\Program Files\App\app.exe")
        );
        assert_eq!(program("rundll32 shell32.dll").as_deref(), Some("rundll32"));
        assert_eq!(program("  "), None);
    }

    #[test]
    fn an_odd_first_byte_means_disabled() {
        assert!(approved(None));
        assert!(approved(Some(&RegValue::Binary(vec![2, 0, 0]))));
        assert!(approved(Some(&RegValue::Binary(vec![6, 0, 0]))));
        assert!(!approved(Some(&RegValue::Binary(vec![3, 0, 0]))));
        assert!(!approved(Some(&RegValue::Binary(vec![7, 0, 0]))));
    }

    #[test]
    fn company_names_compare_without_legal_suffixes() {
        assert_eq!(company("NVIDIA Corporation"), company("NVIDIA"));
        assert_eq!(
            company("Realtek Semiconductor Corp."),
            "realtek semiconductor"
        );
        assert_eq!(company("Logitech Inc"), company("Logitech"));
        assert_eq!(
            company("Advanced Micro Devices, Inc."),
            "advanced micro devices"
        );
        assert_ne!(company("Valve Corp."), company("NVIDIA"));
    }
}
