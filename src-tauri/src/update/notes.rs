//! Release notes for "What's new": collected from `changes/*.md` by
//! `scripts/build-release.mjs` into `latest.json`. They are not covered by
//! the signature, so they are trimmed here and only ever shown as plain text.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;

const MAX_RELEASES: usize = 10;
const MAX_CHANGES_PER_RELEASE: usize = 30;
const MAX_CHANGE_CHARS: usize = 400;
const MAX_VERSION_CHARS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    New,
    Improved,
    Fixed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ReleaseChange {
    pub kind: ChangeKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ReleaseEntry {
    pub version: String,
    #[specta(type = specta_typescript::Number)]
    pub build_id: i64,
    #[serde(default, deserialize_with = "lenient_vec")]
    #[specta(type = Vec<ReleaseChange>)]
    pub changes: Vec<ReleaseChange>,
}

/// What came since the build the user had, shown once after an update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct WhatsNew {
    #[specta(type = specta_typescript::Number)]
    pub from_build_id: i64,
    #[specta(type = specta_typescript::Number)]
    pub to_build_id: i64,
    pub version: String,
    pub releases: Vec<ReleaseEntry>,
}

/// An unknown or broken entry (say a new kind from a later build) never
/// breaks the manifest and with it the update; it is skipped.
pub fn lenient_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let serde_json::Value::Array(items) = serde_json::Value::deserialize(deserializer)? else {
        return Ok(Vec::new());
    };
    Ok(items
        .into_iter()
        .filter_map(|item| match serde_json::from_value(item) {
            Ok(value) => Some(value),
            Err(error) => {
                log::warn!("update: an invalid release note is skipped: {error}");
                None
            }
        })
        .collect())
}

/// Newest first, one entry per build, no empty lines, and hard limits on
/// count and length.
pub fn sanitize(releases: Vec<ReleaseEntry>) -> Vec<ReleaseEntry> {
    let mut out: Vec<ReleaseEntry> = Vec::new();
    for mut entry in releases {
        if entry.build_id <= 0 || out.iter().any(|e| e.build_id == entry.build_id) {
            continue;
        }
        entry.version = entry
            .version
            .trim()
            .chars()
            .take(MAX_VERSION_CHARS)
            .collect();
        entry.changes = entry
            .changes
            .into_iter()
            .filter_map(|change| {
                let text: String = change
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(MAX_CHANGE_CHARS)
                    .collect();
                (!text.is_empty()).then_some(ReleaseChange {
                    kind: change.kind,
                    text,
                })
            })
            .take(MAX_CHANGES_PER_RELEASE)
            .collect();
        if !entry.changes.is_empty() {
            out.push(entry);
        }
    }
    out.sort_by_key(|entry| std::cmp::Reverse(entry.build_id));
    out.truncate(MAX_RELEASES);
    out
}

/// Builds newer than `after` and at most `up_to`, newest first.
pub fn between(releases: &[ReleaseEntry], after: i64, up_to: i64) -> Vec<ReleaseEntry> {
    releases
        .iter()
        .filter(|entry| entry.build_id > after && entry.build_id <= up_to)
        .cloned()
        .collect()
}

fn path() -> Result<PathBuf, String> {
    Ok(crate::prefs::local_dir()?.join("whats-new.json"))
}

/// Keeps the notes of the build being installed, so it can show them after
/// the restart. A failure here never stops the update.
pub fn persist(from: i64, to: i64, version: &str, releases: &[ReleaseEntry]) {
    let releases = between(releases, from, to);
    let result = path().and_then(|file| {
        if releases.is_empty() {
            return match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let record = WhatsNew {
            from_build_id: from,
            to_build_id: to,
            version: version.to_owned(),
            releases,
        };
        let dir = file.parent().ok_or("no folder for whats-new.json")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?;
        let temp = file.with_extension("json.tmp");
        std::fs::write(&temp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&temp, &file).map_err(|e| e.to_string())
    });
    if let Err(error) = result {
        log::warn!("update: the release notes could not be kept for after the update: {error}");
    }
}

/// The notes of the update that just finished, if not seen yet. While the
/// old build still runs (the install failed), nothing is shown.
pub fn read(current: i64) -> Option<WhatsNew> {
    let file = path().ok()?;
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            log::warn!("update: {} cannot be read: {e}", file.display());
            return None;
        }
    };
    let mut record: WhatsNew = match serde_json::from_str(&text) {
        Ok(record) => record,
        Err(e) => {
            log::warn!("update: {} is damaged and is removed: {e}", file.display());
            let _ = std::fs::remove_file(&file);
            return None;
        }
    };
    if current < record.to_build_id {
        return None;
    }
    record.releases = sanitize(between(&record.releases, record.from_build_id, current));
    (!record.releases.is_empty()).then_some(record)
}

pub fn dismiss() -> Result<(), String> {
    match std::fs::remove_file(path()?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("whats-new.json could not be removed: {e}"))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    fn entry(build_id: i64, texts: &[&str]) -> ReleaseEntry {
        ReleaseEntry {
            version: "0.1.0".into(),
            build_id,
            changes: texts
                .iter()
                .map(|text| ReleaseChange {
                    kind: ChangeKind::Fixed,
                    text: (*text).into(),
                })
                .collect(),
        }
    }

    #[test]
    fn sanitize_sorts_dedupes_and_trims() {
        let long = "x".repeat(MAX_CHANGE_CHARS + 50);
        let out = sanitize(vec![
            entry(10, &["  older \n  line "]),
            entry(30, &["", long.as_str()]),
            entry(30, &["duplicate"]),
            entry(20, &["   "]),
            entry(0, &["invalid build"]),
        ]);
        assert_eq!(
            out.iter().map(|e| e.build_id).collect::<Vec<_>>(),
            vec![30, 10]
        );
        assert_eq!(out[0].changes.len(), 1);
        assert_eq!(out[0].changes[0].text.chars().count(), MAX_CHANGE_CHARS);
        assert_eq!(out[1].changes[0].text, "older line");
    }

    #[test]
    fn between_takes_only_the_skipped_builds() {
        let all = vec![
            entry(40, &["a"]),
            entry(30, &["b"]),
            entry(20, &["c"]),
            entry(10, &["d"]),
        ];
        let ids: Vec<i64> = between(&all, 15, 30).iter().map(|e| e.build_id).collect();
        assert_eq!(ids, vec![30, 20]);
        assert!(between(&all, 40, 50).is_empty());
    }

    #[test]
    fn an_unknown_kind_loses_only_that_line() {
        let entry: ReleaseEntry = serde_json::from_str(
            r#"{"version":"0.2.0","build_id":5,"changes":[
                {"kind":"new","text":"ok"},{"kind":"future","text":"skipped"},42]}"#,
        )
        .unwrap();
        assert_eq!(
            entry.changes,
            vec![ReleaseChange {
                kind: ChangeKind::New,
                text: "ok".into()
            }]
        );
    }
}
