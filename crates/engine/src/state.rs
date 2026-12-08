//! Tweak state (02 §4): how each tweak in the catalogue stands on this
//! machine right now. Computed only by the engine; reads only.

use serde::{Deserialize, Serialize};

use crate::catalog::{Catalog, Context, OpValue, Target, Truth, Tweak};
use crate::ops::OpReader;
use crate::profile::{SystemProfile, UnknownReason};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum TweakState {
    /// Every operation already stands as wanted.
    Applied,
    /// None does.
    NotApplied,
    /// Some do.
    Partial,
    /// `applies_when` is not met, or there is nothing to change on this
    /// machine (for example no startup apps).
    NotApplicable,
    /// An operation could not be read, or the condition rests on an
    /// unknown field.
    Unknown(UnknownReason),
}

/// One expanded operation: where, what is there, what is wanted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct OpStatus {
    pub target: Target,
    pub current: OpValue,
    pub desired: OpValue,
    pub matches: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TweakStatus {
    pub tweak: String,
    pub state: TweakState,
    /// Empty unless the operations were read.
    pub ops: Vec<OpStatus>,
}

/// The state of one tweak. Operations are only read when the condition is
/// met.
pub fn evaluate(context: &Context, tweak: &Tweak, reader: &mut impl OpReader) -> TweakStatus {
    let status = |state, ops| TweakStatus {
        tweak: tweak.id.clone(),
        state,
        ops,
    };
    match tweak
        .applies_when
        .as_ref()
        .map_or(Truth::True, |c| c.eval(context))
    {
        Truth::False => return status(TweakState::NotApplicable, Vec::new()),
        Truth::Unknown(reason) => {
            log::info!(
                "scan: {} is unknown: its condition rests on an unknown field: {reason}",
                tweak.id
            );
            return status(TweakState::Unknown(reason), Vec::new());
        }
        Truth::True => {}
    }
    let mut ops = Vec::new();
    for op in &tweak.ops {
        match reader.read(op) {
            Ok(reads) => ops.extend(reads.into_iter().map(|read| OpStatus {
                matches: op.matches(&read),
                desired: op.desired(),
                target: read.target,
                current: read.current,
            })),
            Err(reason) => {
                match &reason {
                    UnknownReason::Failed(message) => {
                        log::warn!("scan: {} could not be read: {message}", tweak.id);
                    }
                    other => log::info!("scan: {} could not be read: {other}", tweak.id),
                }
                return status(TweakState::Unknown(reason), Vec::new());
            }
        }
    }
    let matching = ops.iter().filter(|op| op.matches).count();
    let state = if ops.is_empty() {
        TweakState::NotApplicable
    } else if matching == ops.len() {
        TweakState::Applied
    } else if matching == 0 {
        TweakState::NotApplied
    } else {
        TweakState::Partial
    };
    status(state, ops)
}

/// The state of every tweak that can be planned, in catalogue order.
pub fn tweak_states(
    profile: &SystemProfile,
    catalog: &Catalog,
    reader: &mut impl OpReader,
) -> Vec<TweakStatus> {
    let context = Context::new(profile);
    catalog
        .plannable()
        .map(|tweak| evaluate(&context, tweak, reader))
        .collect()
}
