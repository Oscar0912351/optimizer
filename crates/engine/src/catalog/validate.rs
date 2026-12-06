//! The rules the catalogue must keep (09 fase 3). The catalogue test runs
//! them on the embedded catalogue, so breaking one fails the build; each
//! rule also has a test with a wrong tweak that proves it fails.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::Deserialize;

use super::ops::{Operation, Place};
use super::{Catalog, Cost, Evidence, Lifecycle, Tier, Tweak};

/// Which kind of build the catalogue is checked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Build {
    /// Candidates are allowed (09 fase 3).
    Development,
    /// A release fails while any tweak is still a candidate.
    Release,
}

impl Build {
    pub fn current() -> Self {
        if cfg!(debug_assertions) {
            Build::Development
        } else {
            Build::Release
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// Not valid TOML, an unknown key or an unknown operation type.
    Parse,
    /// A condition that does not parse.
    Condition,
    /// A condition over a field the profile does not have (03 §3).
    UnknownField,
    DuplicateId,
    /// The id is not `<area>.<name>` in lower case, or its area is not the
    /// file it is in.
    BadId,
    /// No source, or a source that is not an https address (03 §3).
    MissingSource,
    /// Level B without a reference to our own test (03 §3, §7).
    UntestedB,
    /// `optimized` with security, feature, stability or irreversible (04 §8).
    OptimizedCost,
    /// An operation that cannot be undone on a tweak without `irreversible`
    /// (01 §3.2).
    IrreversibleUnmarked,
    /// A desired value the operation type cannot write.
    Unsupported,
    NoOperations,
    /// `requires` or `replaces` names a tweak that does not exist.
    UnknownRelation,
    /// Two tweaks write the same place without one replacing the other
    /// (04 §6).
    Conflict,
    /// Touches WebView2 or Edge's update services (08 §6.1).
    Protected,
    /// Touches Windows Update (B8).
    WindowsUpdate,
    /// Other operations than in the previous release under the same id
    /// (05 §5.3).
    ChangedOps,
    /// An id from the previous release is gone instead of retired (05 §5.3).
    RemovedReleased,
    /// A candidate in a release build (09 fase 3).
    Candidate,
    /// `effective_when` on a tweak that needs no restart: its read-back is
    /// already the confirmation (05 §7.2).
    EffectWithoutRestart,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogError {
    pub tweak: Option<String>,
    pub rule: Rule,
    pub detail: String,
}

impl CatalogError {
    pub(crate) fn new(tweak: Option<&str>, rule: Rule, detail: String) -> Self {
        Self {
            tweak: tweak.map(str::to_owned),
            rule,
            detail,
        }
    }
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.tweak {
            Some(id) => write!(f, "{id}: {:?}: {}", self.rule, self.detail),
            None => write!(f, "{:?}: {}", self.rule, self.detail),
        }
    }
}

/// The fingerprint of the previous release: every tweak id with its
/// operations as JSON (`catalog/released.json`, 05 §5.3).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Released {
    /// The catalogue version of the previous release; 0 before the first.
    pub catalog_version: u32,
    pub tweaks: BTreeMap<String, serde_json::Value>,
}

impl Released {
    pub fn parse(text: &str) -> Result<Self, CatalogError> {
        serde_json::from_str(text).map_err(|error| {
            CatalogError::new(None, Rule::Parse, format!("released.json: {error}"))
        })
    }
}

fn valid_id(tweak: &Tweak) -> bool {
    let segments: Vec<&str> = tweak.id.split('.').collect();
    segments.len() >= 2
        && segments[0] == tweak.area
        && segments.iter().all(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// A registry key or task path with `/` for `\` and in lower case, so the
/// protected places can be matched without escaping.
fn normal(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

const WINDOWS_UPDATE_KEYS: [&str; 6] = [
    "/windowsupdate",
    "/waasmedic",
    "/services/wuauserv",
    "/services/usosvc",
    "/services/waasmedicsvc",
    "/services/bits",
];
const WINDOWS_UPDATE_TASKS: [&str; 3] = [
    "/microsoft/windows/windowsupdate/",
    "/microsoft/windows/updateorchestrator/",
    "/microsoft/windows/waasmedic/",
];
const PROTECTED_KEYS: [&str; 4] = [
    "edgeupdate",
    "edgewebview",
    "/edge/webview2",
    "microsoftedgeelevationservice",
];

/// Whether an operation touches Windows Update or WebView2 and Edge's update
/// services.
fn protected(op: &Operation) -> Option<Rule> {
    let key = match op {
        Operation::RegistryValue { key, name, .. }
        | Operation::RegistryStringField { key, name, .. } => {
            Some(normal(&format!("{key}/{name}")))
        }
        _ => None,
    };
    if let Some(key) = key {
        let key = format!("/{key}");
        if WINDOWS_UPDATE_KEYS.iter().any(|k| key.contains(k)) {
            return Some(Rule::WindowsUpdate);
        }
        if PROTECTED_KEYS.iter().any(|k| key.contains(k)) {
            return Some(Rule::Protected);
        }
    }
    match op {
        Operation::ScheduledTask { path, .. } => {
            let path = normal(path);
            if WINDOWS_UPDATE_TASKS.iter().any(|t| path.starts_with(t)) {
                Some(Rule::WindowsUpdate)
            } else if path.contains("microsoftedgeupdate") {
                Some(Rule::Protected)
            } else {
                None
            }
        }
        Operation::AppPackage { family, .. } if normal(family).contains("webview") => {
            Some(Rule::Protected)
        }
        _ => None,
    }
}

fn check_tweak(tweak: &Tweak, build: Build, errors: &mut Vec<CatalogError>) {
    let mut fail = |rule: Rule, detail: String| {
        errors.push(CatalogError::new(Some(&tweak.id), rule, detail));
    };
    if !valid_id(tweak) {
        fail(
            Rule::BadId,
            format!("the id must be `{}.<name>` in lower case", tweak.area),
        );
    }
    if tweak.sources.is_empty() || tweak.sources.iter().any(|s| !s.starts_with("https://")) {
        fail(
            Rule::MissingSource,
            "every tweak needs at least one https source".into(),
        );
    }
    let test = format!("plan/research/{}.md", tweak.id);
    let tested = tweak.test.as_deref() == Some(test.as_str());
    if tweak.test.is_some() && !tested {
        fail(Rule::UntestedB, format!("the test must be `{test}`"));
    }
    if tweak.evidence == Evidence::B && tweak.lifecycle != Lifecycle::Candidate && !tested {
        fail(
            Rule::UntestedB,
            format!("level B needs our own test in `{test}`"),
        );
    }
    if build == Build::Release && tweak.lifecycle == Lifecycle::Candidate {
        fail(
            Rule::Candidate,
            "candidates are not allowed in a release build".into(),
        );
    }
    if tweak.tier == Tier::Optimized {
        let forbidden = [
            Cost::Security,
            Cost::Feature,
            Cost::Stability,
            Cost::Irreversible,
        ];
        if let Some(cost) = tweak.costs.iter().find(|c| forbidden.contains(c)) {
            fail(
                Rule::OptimizedCost,
                format!("optimized may only cost power, not {cost:?}"),
            );
        }
    }
    if tweak.effective_when.is_some() && tweak.reboot != super::Reboot::Required {
        fail(
            Rule::EffectWithoutRestart,
            "effective_when is only for tweaks that need a restart".into(),
        );
    }
    if tweak.ops.is_empty() {
        fail(
            Rule::NoOperations,
            "a tweak needs at least one operation".into(),
        );
    }
    for op in &tweak.ops {
        if op.is_irreversible() && !tweak.costs.contains(&Cost::Irreversible) {
            fail(
                Rule::IrreversibleUnmarked,
                format!("{} cannot be undone and needs `irreversible`", op.kind()),
            );
        }
        if !op.supported() {
            fail(
                Rule::Unsupported,
                format!("{} cannot write that value", op.kind()),
            );
        }
        if let Some(rule) = protected(op) {
            fail(rule, format!("{} touches a protected place", op.kind()));
        }
    }
}

/// Checks every rule. Returns all violations, not only the first.
pub fn validate(
    catalog: &Catalog,
    released: &Released,
    build: Build,
) -> Result<(), Vec<CatalogError>> {
    let mut errors = Vec::new();
    let mut seen = HashSet::new();
    for tweak in &catalog.tweaks {
        if !seen.insert(tweak.id.as_str()) {
            errors.push(CatalogError::new(
                Some(&tweak.id),
                Rule::DuplicateId,
                "the id is used twice".into(),
            ));
        }
        check_tweak(tweak, build, &mut errors);
        for other in tweak.requires.iter().chain(&tweak.replaces) {
            if other == &tweak.id || catalog.get(other).is_none() {
                errors.push(CatalogError::new(
                    Some(&tweak.id),
                    Rule::UnknownRelation,
                    format!("`{other}` is not another tweak in the catalogue"),
                ));
            }
        }
    }

    let plannable: Vec<&Tweak> = catalog.plannable().collect();
    for (i, a) in plannable.iter().enumerate() {
        let places: Vec<Place> = a.ops.iter().map(Operation::place).collect();
        for (x, place) in places.iter().enumerate() {
            if places[x + 1..].iter().any(|p| p.overlaps(place)) {
                errors.push(CatalogError::new(
                    Some(&a.id),
                    Rule::Conflict,
                    format!("two operations write the same place: {place:?}"),
                ));
            }
        }
        for b in &plannable[i + 1..] {
            let replaced = a.replaces.contains(&b.id) || b.replaces.contains(&a.id);
            let clash = b
                .ops
                .iter()
                .map(Operation::place)
                .find(|p| places.iter().any(|q| q.overlaps(p)));
            if let (Some(place), false) = (clash, replaced) {
                errors.push(CatalogError::new(
                    Some(&a.id),
                    Rule::Conflict,
                    format!(
                        "writes the same place as `{}` without replacing it: {place:?}",
                        b.id
                    ),
                ));
            }
        }
    }

    for (id, ops) in &released.tweaks {
        match catalog.get(id) {
            None => errors.push(CatalogError::new(
                Some(id),
                Rule::RemovedReleased,
                "was released and must stay in the catalogue as retired".into(),
            )),
            Some(tweak) => {
                if serde_json::to_value(&tweak.ops).ok().as_ref() != Some(ops) {
                    errors.push(CatalogError::new(
                        Some(id),
                        Rule::ChangedOps,
                        "the operations differ from the previous release; use a new id".into(),
                    ));
                }
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}
