use std::collections::{BTreeMap, BTreeSet};

use crate::error::Unreadable;
use crate::format::{add_names, entries, names, npm_source};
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
    let root = &tree.root;
    let Some(map) = root.map() else {
        return Err(Unreadable::broken_somewhere("the top level is not a map"));
    };
    let version = field_scalar(root, "lockfileVersion").ok_or_else(|| {
        Unreadable::unknown("no lockfileVersion, so not a format this program knows")
    })?;
    let major = version.split('.').next().unwrap_or("");
    if major != "9" {
        return Err(Unreadable::unknown(format!(
            "lockfileVersion {version}, this program reads 9"
        )));
    }
    let mut lock = Lock {
        oddities: tree.oddities.clone(),
        ..Lock::default()
    };
    lock.blind
        .push("install scripts: pnpm-lock.yaml does not record them".into());
    let mut wanted = BTreeSet::new();
    let importers = field(root, "importers");
    for importer in entries(importers) {
        for kind in ["dependencies", "devDependencies", "optionalDependencies"] {
            add_names(&mut wanted, field(&importer.value, kind));
        }
    }
    for kind in ["dependencies", "devDependencies", "optionalDependencies"] {
        add_names(&mut wanted, map.get(kind));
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
    for entry in entries(field(root, "packages")) {
        let id = entry.key.split('(').next().unwrap_or(&entry.key);
        let Some((name, version)) = split_id(id) else {
            continue;
        };
        let mut pkg = Pkg::new(name, version, entry.line);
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
            lock.settings
                .push((key.to_owned(), dump(value), map.line_of(key)));
        }
    }
    lock.wanted = Some(wanted);
    Ok(lock)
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
    } else {
        pkg.source = Source::registry("registry.npmjs.org", false);
    }
}
