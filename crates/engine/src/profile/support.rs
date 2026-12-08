//! Which systems the app supports (02 §2, B14, B15).

use serde::{Deserialize, Serialize};

use super::os::{Arch, OsInfo, ProductType};

/// Windows 11 24H2.
pub const MIN_BUILD: u32 = 26100;

/// Why the machine is not supported. The scan stops when any applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Unsupported {
    BuildTooOld { build: u32, minimum: u32 },
    NotX64 { arch: Arch },
    Server,
}

pub fn check(os: &OsInfo) -> Result<(), Vec<Unsupported>> {
    let mut reasons = Vec::new();
    if os.build < MIN_BUILD {
        reasons.push(Unsupported::BuildTooOld {
            build: os.build,
            minimum: MIN_BUILD,
        });
    }
    if os.arch != Arch::X64 {
        reasons.push(Unsupported::NotX64 { arch: os.arch });
    }
    if os.product_type != ProductType::Workstation {
        reasons.push(Unsupported::Server);
    }
    if reasons.is_empty() {
        Ok(())
    } else {
        Err(reasons)
    }
}
