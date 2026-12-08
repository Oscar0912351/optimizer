//! The tweak catalogue (03): tweaks as data in TOML, one file per area,
//! embedded at compile time (01 §3.2). The engine never loads tweaks from
//! disk or the network.

pub mod condition;
pub(crate) mod fields;
pub mod ops;
mod validate;

use serde::{Deserialize, Serialize};

pub use condition::{Condition, ConditionError, Context, Truth};
pub use ops::{OpRead, OpValue, Operation, Target};
pub use validate::{validate, Build, CatalogError, Released, Rule};

/// Raised whenever a tweak is added, retired or changes its metadata.
pub const VERSION: u32 = 1;

/// The areas in plan order (04 §2: "efter område, derefter id").
pub const AREAS: [&str; 9] = [
    "power",
    "gaming",
    "background",
    "network",
    "security",
    "apps",
    "ui",
    "storage",
    "comfort",
];

const FILES: [(&str, &str); 9] = [
    ("power", include_str!("../../catalog/power.toml")),
    ("gaming", include_str!("../../catalog/gaming.toml")),
    ("background", include_str!("../../catalog/background.toml")),
    ("network", include_str!("../../catalog/network.toml")),
    ("security", include_str!("../../catalog/security.toml")),
    ("apps", include_str!("../../catalog/apps.toml")),
    ("ui", include_str!("../../catalog/ui.toml")),
    ("storage", include_str!("../../catalog/storage.toml")),
    ("comfort", include_str!("../../catalog/comfort.toml")),
];

const RELEASED: &str = include_str!("../../catalog/released.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// In both plans.
    Optimized,
    /// Only in All in.
    Allin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Performance,
    /// Comfort and clean-up: shown on its own, never counted as an
    /// improvement (B21).
    Comfort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Cost {
    Security,
    Feature,
    Power,
    Stability,
    Irreversible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Evidence {
    A,
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Visible in our own measurement (06).
    Measured,
    /// Only documented by the source (03 §2.2).
    Documented,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Reboot {
    #[default]
    None,
    SignOut,
    Required,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    /// Not yet locked (09 fase 6). Only in development builds.
    Candidate,
    Active,
    /// Never planned again, but can still be undone (05 §5.3).
    Retired,
}

/// Something on the machine that stops a tweak until the user acts
/// (04 §11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum BlockReason {
    /// Tamper Protection is on; the user turns it off in Windows Security
    /// (B28).
    TamperProtection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Blocked {
    pub when: Condition,
    pub reason: BlockReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Tweak {
    pub id: String,
    pub area: String,
    pub tier: Tier,
    pub group: Group,
    pub costs: Vec<Cost>,
    pub evidence: Evidence,
    /// Our own test of a level B tweak: `plan/research/<id>.md` (03 §7).
    pub test: Option<String>,
    pub effect: Effect,
    pub applies_when: Option<Condition>,
    pub blocked_when: Option<Blocked>,
    /// How a fresh scan after the restart shows that the change works, not
    /// only that it is written (05 §7.2, §8.3). Only with a restart.
    pub effective_when: Option<Condition>,
    pub requires: Vec<String>,
    pub replaces: Vec<String>,
    pub reboot: Reboot,
    pub lifecycle: Lifecycle,
    pub sources: Vec<String>,
    pub ops: Vec<Operation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Catalog {
    pub version: u32,
    /// In plan order: by area, then id.
    pub tweaks: Vec<Tweak>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    tweak: Vec<RawTweak>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBlocked {
    when: String,
    reason: BlockReason,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTweak {
    id: String,
    tier: Tier,
    group: Group,
    costs: Vec<Cost>,
    evidence: Evidence,
    test: Option<String>,
    effect: Effect,
    applies_when: Option<String>,
    blocked_when: Option<RawBlocked>,
    effective_when: Option<String>,
    #[serde(default)]
    requires: Vec<String>,
    #[serde(default)]
    replaces: Vec<String>,
    reboot: Reboot,
    lifecycle: Lifecycle,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default)]
    op: Vec<Operation>,
}

fn area_rank(area: &str) -> usize {
    AREAS.iter().position(|a| *a == area).unwrap_or(AREAS.len())
}

/// What the UI shows about a tweak beside the plan (07 §5.4): never how it
/// is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TweakInfo {
    pub id: String,
    pub group: Group,
    pub costs: Vec<Cost>,
    pub evidence: Evidence,
    pub effect: Effect,
    pub reboot: Reboot,
    pub requires: Vec<String>,
    pub sources: Vec<String>,
}

impl Catalog {
    /// Every tweak for the UI, in plan order.
    pub fn info(&self) -> Vec<TweakInfo> {
        self.tweaks
            .iter()
            .map(|t| TweakInfo {
                id: t.id.clone(),
                group: t.group,
                costs: t.costs.clone(),
                evidence: t.evidence,
                effect: t.effect,
                reboot: t.reboot,
                requires: t.requires.clone(),
                sources: t.sources.clone(),
            })
            .collect()
    }

    /// Parses catalogue files given as `(area, toml)`. Unknown fields,
    /// unknown operation types and conditions over fields the profile does
    /// not have fail here; the other rules are in `validate`.
    pub fn parse(files: &[(&str, &str)]) -> Result<Self, Vec<CatalogError>> {
        let mut tweaks = Vec::new();
        let mut errors = Vec::new();
        for (area, text) in files {
            let raw: RawFile = match toml::from_str(text) {
                Ok(raw) => raw,
                Err(error) => {
                    errors.push(CatalogError::new(
                        None,
                        Rule::Parse,
                        format!("{area}.toml: {error}"),
                    ));
                    continue;
                }
            };
            for raw in raw.tweak {
                let condition = |source: &str| {
                    Condition::parse(source).map_err(|error| {
                        let rule = match error {
                            ConditionError::UnknownField(_) => Rule::UnknownField,
                            _ => Rule::Condition,
                        };
                        CatalogError::new(Some(&raw.id), rule, error.to_string())
                    })
                };
                let applies_when = raw.applies_when.as_deref().map(condition).transpose();
                let blocked_when = raw
                    .blocked_when
                    .as_ref()
                    .map(|b| {
                        condition(&b.when).map(|when| Blocked {
                            when,
                            reason: b.reason,
                        })
                    })
                    .transpose();
                let effective_when = raw.effective_when.as_deref().map(condition).transpose();
                match (applies_when, blocked_when, effective_when) {
                    (Ok(applies_when), Ok(blocked_when), Ok(effective_when)) => {
                        tweaks.push(Tweak {
                            id: raw.id,
                            area: (*area).to_owned(),
                            tier: raw.tier,
                            group: raw.group,
                            costs: raw.costs,
                            evidence: raw.evidence,
                            test: raw.test,
                            effect: raw.effect,
                            applies_when,
                            blocked_when,
                            effective_when,
                            requires: raw.requires,
                            replaces: raw.replaces,
                            reboot: raw.reboot,
                            lifecycle: raw.lifecycle,
                            sources: raw.sources,
                            ops: raw.op,
                        })
                    }
                    (a, b, c) => errors.extend(a.err().into_iter().chain(b.err()).chain(c.err())),
                }
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        tweaks.sort_by(|a, b| {
            area_rank(&a.area)
                .cmp(&area_rank(&b.area))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(Self {
            version: VERSION,
            tweaks,
        })
    }

    /// The catalogue built into this binary, checked against every rule.
    /// The catalogue test makes sure this never fails in a build that ships.
    pub fn embedded() -> Result<Self, Vec<CatalogError>> {
        let catalog = Self::parse(&FILES)?;
        let released = Released::parse(RELEASED).map_err(|e| vec![e])?;
        validate(&catalog, &released, Build::current())?;
        Ok(catalog)
    }

    pub fn get(&self, id: &str) -> Option<&Tweak> {
        self.tweaks.iter().find(|t| t.id == id)
    }

    /// Tweaks that can be planned: everything but retired ones.
    pub fn plannable(&self) -> impl Iterator<Item = &Tweak> {
        self.tweaks
            .iter()
            .filter(|t| t.lifecycle != Lifecycle::Retired)
    }

    /// The package families the catalogue may remove; the scan checks only
    /// these (02 §7).
    pub fn package_families(&self) -> Vec<String> {
        let mut families: Vec<String> = self
            .plannable()
            .flat_map(|t| &t.ops)
            .filter_map(|op| match op {
                Operation::AppPackage { family, .. } => Some(family.clone()),
                _ => None,
            })
            .collect();
        families.sort();
        families.dedup();
        families
    }
}

#[cfg(test)]
mod tests;
