use std::collections::BTreeSet;

use crate::error::Unreadable;
use crate::format::{add_names, entries, names, npm_source, tarball_names_another};
use crate::model::{Lock, Pkg, Source, Tri, sri};
use crate::value::{Tree, Value, field, field_scalar, field_text};

pub(crate) fn parse(tree: &Tree, manifest: Option<&Value>) -> Result<Lock, Unreadable> {
    let root = &tree.root;
    let Some(map) = root.map() else {
        return Err(Unreadable::broken_somewhere(
            "the top level is not an object",
        ));
    };
    let version = match map.get("lockfileVersion") {
        Some(Value::Number(number)) => number.clone(),
        Some(_) => return Err(Unreadable::unknown("lockfileVersion is not a number")),
        None => {
            return Err(Unreadable::unknown(
                "no lockfileVersion, so not a format this program knows",
            ));
        }
    };
    if !matches!(version.as_str(), "1" | "2" | "3") {
        return Err(Unreadable::unknown(format!(
            "lockfileVersion {version}, this program reads 1, 2 and 3"
        )));
    }
    let mut lock = Lock {
        oddities: tree.oddities.clone(),
        ..Lock::default()
    };
    lock.checksummed = true;
    let mut wanted = BTreeSet::new();
    let mut have_root = false;
    if version == "1" {
        lock.blind
            .push("install scripts: lockfileVersion 1 does not record them".into());
        read_v1(field(root, "dependencies"), &mut lock, "", 0);
    } else {
        let packages = field(root, "packages");
        if packages.and_then(Value::map).is_none() {
            return Err(Unreadable::broken_somewhere(
                "no packages in a lockfileVersion 2 or 3 file",
            ));
        }
        have_root = read_packages(packages, &mut lock, &mut wanted);
        if version == "2" {
            check_old_half(field(root, "dependencies"), &mut lock);
        }
    }
    if have_root {
        lock.wanted = Some(wanted);
    } else if let Some(manifest) = manifest {
        for key in [
            "dependencies",
            "devDependencies",
            "optionalDependencies",
            "peerDependencies",
        ] {
            add_names(&mut wanted, field(manifest, key));
        }
        if field(manifest, "workspaces").is_some() {
            lock.blind.push(
                "packages that nothing needs: not looked for, the project has workspaces".into(),
            );
        } else {
            lock.wanted = Some(wanted);
        }
    } else {
        lock.blind
            .push("packages that nothing needs: not looked for, no package.json beside it".into());
    }
    Ok(lock)
}

/// npm 6 reads the `dependencies` half of a version 2 file, npm 7 and later the
/// `packages` half. When they disagree, one of them is not what it seems.
fn check_old_half(old: Option<&Value>, lock: &mut Lock) {
    let Some(old) = old.filter(|old| old.map().is_some()) else {
        return;
    };
    let mut other = Lock::default();
    read_v1(Some(old), &mut other, "", 0);
    let known: BTreeSet<(String, String, Vec<crate::model::Hash>, String)> = lock
        .pkgs
        .iter()
        .map(|pkg| {
            (
                pkg.name.clone(),
                pkg.version.clone(),
                pkg.hashes.clone(),
                pkg.source.id.clone(),
            )
        })
        .collect();
    for pkg in other
        .pkgs
        .iter()
        .filter(|pkg| pkg.source.kind == crate::model::Kind::Registry)
    {
        let key = (
            pkg.name.clone(),
            pkg.version.clone(),
            pkg.hashes.clone(),
            pkg.source.id.clone(),
        );
        if !known.contains(&key) {
            lock.contradictions.push((
                pkg.name.clone(),
                pkg.version.clone(),
                pkg.line,
                "the dependencies half of the file says another address or checksum than the packages half".into(),
            ));
        }
    }
    lock.unread.extend(other.unread);
}

fn name_of(key: &str) -> Option<&str> {
    let (_, name) = key.rsplit_once("node_modules/")?;
    (!name.is_empty()).then_some(name)
}

fn read_packages(packages: Option<&Value>, lock: &mut Lock, wanted: &mut BTreeSet<String>) -> bool {
    let mut have_root = false;
    let mut skipped = 0;
    for entry in entries(packages) {
        let value = &entry.value;
        let installed = name_of(&entry.key);
        let Some(installed) = installed else {
            if entry.key.is_empty() {
                have_root = true;
            }
            for key in [
                "dependencies",
                "devDependencies",
                "optionalDependencies",
                "peerDependencies",
            ] {
                add_names(wanted, field(value, key));
            }
            continue;
        };
        let name = field_text(value, "name").unwrap_or(installed).to_owned();
        let link = field(value, "link").is_some_and(Value::is_true);
        let version = field_scalar(value, "version");
        if version.is_none() && !link {
            skipped += 1;
            continue;
        }
        let mut pkg = Pkg::new(name, version.unwrap_or_else(|| "link".into()), entry.line);
        pkg.place.clone_from(&entry.key);
        if link {
            pkg.source = Source::local();
        } else if let Some(resolved) = field_text(value, "resolved") {
            let (source, commit) = npm_source(resolved);
            pkg.source = source;
            pkg.commit = commit;
            pkg.inconsistent = tarball_names_another(&pkg.name, &pkg.version, resolved);
        }
        if let Some(text) = field_text(value, "integrity") {
            pkg.hashes = sri(text);
        }
        pkg.scripts = if field(value, "hasInstallScript").is_some_and(Value::is_true) {
            Tri::Yes
        } else {
            Tri::No
        };
        for key in ["dependencies", "optionalDependencies", "peerDependencies"] {
            pkg.requires.extend(names(field(value, key)));
        }
        lock.pkgs.push(pkg);
    }
    if skipped > 0 {
        lock.unread
            .push(format!("{skipped} entries without a version were not read"));
    }
    have_root
}

fn read_v1(dependencies: Option<&Value>, lock: &mut Lock, parent: &str, depth: usize) {
    for entry in entries(dependencies) {
        let value = &entry.value;
        let Some(version) = field_scalar(value, "version") else {
            lock.unread
                .push(format!("an entry without a version at line {}", entry.line));
            continue;
        };
        let mut pkg = Pkg::new(entry.key.clone(), version.clone(), entry.line);
        let place = format!("{parent}/{}", entry.key);
        pkg.place.clone_from(&place);
        let is_address = version.contains(':') || version.contains('/');
        if is_address {
            let (source, commit) = npm_source(&version);
            pkg.source = source;
            pkg.commit = commit;
        } else if let Some(resolved) = field_text(value, "resolved") {
            let (source, commit) = npm_source(resolved);
            pkg.source = source;
            pkg.commit = commit;
            pkg.inconsistent = tarball_names_another(&pkg.name, &pkg.version, resolved);
        }
        if let Some(text) = field_text(value, "integrity") {
            pkg.hashes = sri(text);
        }
        pkg.requires = names(field(value, "requires"));
        lock.pkgs.push(pkg);
        if depth < 99 {
            read_v1(field(value, "dependencies"), lock, &place, depth + 1);
        }
    }
}
