//! A release build fails while any tweak in the catalogue is still a
//! candidate (09 fase 3). Development builds include candidates.

use std::fs;
use std::path::Path;

fn main() {
    println!("cargo::rerun-if-changed=catalog");
    if std::env::var("PROFILE").as_deref() != Ok("release") {
        return;
    }
    let mut candidates = Vec::new();
    let entries = match fs::read_dir(Path::new("catalog")) {
        Ok(entries) => entries,
        Err(error) => panic!("the catalogue folder could not be read: {error}"),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => panic!("{} could not be read: {error}", path.display()),
        };
        let mut id = String::new();
        for line in text.lines().map(str::trim) {
            if let Some(value) = line.strip_prefix("id =") {
                id = value.trim().trim_matches('"').to_owned();
            }
            let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
            if compact == "lifecycle=\"candidate\"" {
                candidates.push(id.clone());
            }
        }
    }
    if !candidates.is_empty() {
        panic!(
            "a release build cannot contain candidate tweaks; lock or remove them first (09 fase 6): {}",
            candidates.join(", ")
        );
    }
}
