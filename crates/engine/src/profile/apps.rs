//! The apps the catalogue asks about, and nothing else (02 §7).

use serde::{Deserialize, Serialize};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

use super::{probe, EnvInfo, Probe, ProbeResult, UnknownReason};
use crate::sys::{packages, registry};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AppsInfo {
    /// Microsoft Edge is installed for the machine.
    pub edge_installed: Probe<bool>,
    /// The package families from the catalogue that are installed for the
    /// signed-in user, sorted.
    pub packages: Probe<Vec<String>>,
}

const EDGE_APP_PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\msedge.exe";

/// Packages are per user and can only be listed for the user the process
/// runs as.
pub(crate) fn same_user(environment: &EnvInfo) -> ProbeResult<()> {
    match &environment.process_is_interactive_user {
        Probe::Known(true) => Ok(()),
        Probe::Known(false) => Err(UnknownReason::OtherUser),
        Probe::Unknown(reason) => Err(reason.clone()),
    }
}

fn installed_packages(families: &[String], environment: &EnvInfo) -> ProbeResult<Vec<String>> {
    same_user(environment)?;
    let mut found = Vec::new();
    for family in families {
        if packages::installed(family)?.is_some() {
            found.push(family.clone());
        }
    }
    found.sort();
    found.dedup();
    Ok(found)
}

pub(crate) fn read(families: &[String], environment: &EnvInfo) -> AppsInfo {
    AppsInfo {
        edge_installed: probe(
            "apps.edge_installed",
            registry::key_exists(HKEY_LOCAL_MACHINE, EDGE_APP_PATH),
        ),
        packages: probe("apps.packages", installed_packages(families, environment)),
    }
}
