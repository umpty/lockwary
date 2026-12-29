use std::collections::{BTreeMap, BTreeSet};

use crate::error::Unreadable;
use crate::format::{add_names, entries, names, npm_source, tarball_names_another};
use crate::model::{Kind, Lock, Pkg, Source, Tri, sri};
use crate::url;
use crate::value::{Tree, Value, dump, field, field_scalar, field_text};

const SETTINGS: [&str; 8] = [
    "overrides",
    "patchedDependencies",
    "packageExtensionsChecksum",
    "pnpmfileChecksum",
    "ignoredOptionalDependencies",
    "neverBuiltDependencies",
    "onlyBuiltDependencies",
    "catalogs",
];

pub(crate) fn parse(tree: &Tree) -> Result<Lock, Unreadable> {
    let version = field_scalar(&tree.root, "lockfileVersion").ok_or_else(|| {
        Unreadable::unknown("no lockfileVersion, so not a format this program knows")
    })?;
    if !known(&version) {
        return Err(Unreadable::unknown(format!(
            "lockfileVersion {version}, this program reads 9 and 13"
        )));
    }
    let mut lock = Lock {
        oddities: tree.oddities.clone(),
        checksummed: true,
        ..Lock::default()
    };
    lock.blind
        .push("install scripts: pnpm-lock.yaml does not record them".into());
    let mut wanted = BTreeSet::new();
    for (index, document) in std::iter::once(&tree.root)
        .chain(&tree.documents)
        .enumerate()
    {
        if index > 0 {
            match field_scalar(document, "lockfileVersion") {
                Some(other) if known(&other) => {}
                Some(other) => {
                    return Err(Unreadable::unknown(format!(
                        "document {} of the file has lockfileVersion {other}, this program reads 9 and 13",
                        index + 1
                    )));
                }
                None => {
                    lock.unread.push(format!(
                        "document {} of the file is not a lockfile that this program reads",
                        index + 1
                    ));
                    continue;
                }
            }
        }
        let current = field_scalar(document, "lockfileVersion")
            .is_some_and(|found| found.split('.').next() == Some("13"));
        if current {
            read_current(document, index, &mut lock, &mut wanted);
        } else {
            read_document(document, index, &mut lock, &mut wanted);
        }
    }
    lock.oddities
        .retain(|item| item.what != "a second YAML document");
    lock.wanted = Some(wanted);
    Ok(lock)
}

fn known(version: &str) -> bool {
    matches!(version.split('.').next(), Some("9" | "13"))
}

/// Version 13, which pnpm 12 writes for the project: the projects, and the
/// packages with their checksum and what they need in one entry.
fn read_current(root: &Value, index: usize, lock: &mut Lock, wanted: &mut BTreeSet<String>) {
    for project in entries(field(root, "projects")) {
        for section in entries(Some(&project.value)) {
            add_names(wanted, Some(&section.value));
        }
    }
    let place = format!("document {}", index + 1);
    for entry in entries(field(root, "packages")) {
        let Some((name, version)) = split_id(entry.key.split('(').next().unwrap_or(&entry.key))
        else {
            lock.unread.push(format!(
                "an entry that is not name@version at line {}",
                entry.line
            ));
            continue;
        };
        let value = &entry.value;
        let mut pkg = Pkg::new(name, version, entry.line);
        pkg.place.clone_from(&place);
        if let Some(resolution) = field(value, "resolution")
            && field_text(resolution, "type") == Some("variations")
        {
            apply_variations(&mut pkg, resolution);
            if pkg.hashes.is_empty() {
                lock.unread.push(format!(
                    "a runtime entry without any checksum at line {}",
                    entry.line
                ));
            }
            lock.pkgs.push(pkg);
            continue;
        }
        let integrity = field_text(value, "integrity");
        let tarball = field_text(value, "tarball");
        if integrity.is_none() && tarball.is_none() {
            lock.unread.push(format!(
                "an entry of a form that is not known, without integrity and tarball, at line {}",
                entry.line
            ));
            continue;
        }
        if let Some(text) = integrity {
            pkg.hashes = sri(text);
        }
        pkg.source = Source::registry("registry.npmjs.org", false);
        if let Some(tarball) = tarball {
            let (source, commit) = npm_source(tarball);
            pkg.source = source;
            if pkg.source.kind == Kind::Archive {
                pkg.commit = commit;
            }
            pkg.inconsistent = tarball_names_another(&pkg.name, &pkg.version, tarball);
        }
        for kind in ["dependencies", "optionalDependencies"] {
            pkg.requires.extend(names(field(value, kind)));
        }
        lock.pkgs.push(pkg);
    }
    let settings = field(root, "settings");
    for key in SETTINGS {
        let found = field(root, key).or_else(|| settings.and_then(|settings| field(settings, key)));
        if let Some(value) = found {
            let name = if index == 0 {
                key.to_owned()
            } else {
                format!("{key} (document {})", index + 1)
            };
            lock.settings.push((name, dump(value), 0));
        }
    }
}

/// A runtime such as Node, with one download for each system.
fn apply_variations(pkg: &mut Pkg, resolution: &Value) {
    pkg.variants = true;
    for variant in field(resolution, "variants")
        .and_then(Value::list)
        .unwrap_or_default()
    {
        if let Some(text) = field_text(variant, "integrity") {
            pkg.hashes.extend(sri(text));
        }
        if pkg.source.kind == Kind::Unrecorded
            && let Some(address) = variant
                .map()
                .and_then(|_| field(variant, "resolution"))
                .and_then(|inner| field_text(inner, "url"))
                .and_then(url::parse)
        {
            pkg.source = Source::archive(&address);
        }
    }
    pkg.hashes.sort();
    pkg.hashes.dedup();
}

fn read_document(root: &Value, index: usize, lock: &mut Lock, wanted: &mut BTreeSet<String>) {
    let Some(map) = root.map() else {
        return;
    };
    for importer in entries(field(root, "importers")) {
        for section in entries(Some(&importer.value)) {
            add_names(wanted, Some(&section.value));
        }
    }
    for kind in ["dependencies", "devDependencies", "optionalDependencies"] {
        add_names(wanted, map.get(kind));
    }
    let mut needs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for snapshot in entries(field(root, "snapshots")) {
        let id = snapshot
            .key
            .split('(')
            .next()
            .unwrap_or(&snapshot.key)
            .to_owned();
        let set = needs.entry(id).or_default();
        for kind in ["dependencies", "optionalDependencies"] {
            set.extend(names(field(&snapshot.value, kind)));
        }
    }
    let place = format!("document {}", index + 1);
    for entry in entries(field(root, "packages")) {
        let id = entry.key.split('(').next().unwrap_or(&entry.key);
        let Some((name, version)) = split_id(id) else {
            lock.unread.push(format!(
                "an entry that is not name@version at line {}",
                entry.line
            ));
            continue;
        };
        let mut pkg = Pkg::new(name, version, entry.line);
        pkg.place.clone_from(&place);
        apply_resolution(&mut pkg, field(&entry.value, "resolution"));
        if field(&entry.value, "requiresBuild").is_some_and(Value::is_true) {
            pkg.scripts = Tri::Yes;
        }
        pkg.requires = needs
            .get(id)
            .map_or_default(|set| set.iter().cloned().collect());
        lock.pkgs.push(pkg);
    }
    for key in SETTINGS {
        if let Some(value) = map.get(key) {
            let name = if index == 0 {
                key.to_owned()
            } else {
                format!("{key} (document {})", index + 1)
            };
            lock.settings.push((name, dump(value), map.line_of(key)));
        }
    }
}

fn split_id(id: &str) -> Option<(&str, &str)> {
    let from = usize::from(id.starts_with('@'));
    let at = id[from..].find('@')? + from;
    (at > 0).then(|| (&id[..at], &id[at + 1..]))
}

fn apply_resolution(pkg: &mut Pkg, resolution: Option<&Value>) {
    let Some(resolution) = resolution else {
        return;
    };
    if let Some(text) = field_text(resolution, "integrity") {
        pkg.hashes = sri(text);
    }
    if field_text(resolution, "directory").is_some() {
        pkg.source = Source::local();
        pkg.own = true;
    } else if field_text(resolution, "type") == Some("git") {
        if let Some(repo) = field_text(resolution, "repo").and_then(url::parse) {
            pkg.source = Source::git(&repo);
        } else if let Some(repo) = field_text(resolution, "repo") {
            let (source, _) = npm_source(repo);
            pkg.source = source;
        }
        pkg.commit = field_text(resolution, "commit").map(str::to_owned);
    } else if let Some(tarball) = field_text(resolution, "tarball") {
        let (source, commit) = npm_source(tarball);
        pkg.source = source;
        if pkg.source.kind == Kind::Archive {
            pkg.commit = commit;
        }
        pkg.inconsistent = tarball_names_another(&pkg.name, &pkg.version, tarball);
    } else {
        pkg.source = Source::registry("registry.npmjs.org", false);
    }
}
