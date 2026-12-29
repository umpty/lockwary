use std::collections::BTreeSet;

use crate::error::Unreadable;
use crate::format::{add_names, entries, names};
use crate::model::{FileHash, Hash, Lock, Pin, Pkg, Source, hex_hash};
use crate::url::{self, Url};
use crate::value::{Tree, Value, field, field_scalar, field_text};

/// PEP 503: runs of `-`, `_` and `.` are one dash, and case does not count.
pub(crate) fn normalize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut dash = false;
    for character in name.chars() {
        if matches!(character, '-' | '_' | '.') {
            dash = true;
            continue;
        }
        if dash && !out.is_empty() {
            out.push('-');
        }
        dash = false;
        out.extend(character.to_lowercase());
    }
    out
}

fn pypi() -> Source {
    Source::registry("pypi.org", false)
}

fn hash_of(text: &str) -> Option<Hash> {
    let (algo, hex) = text.split_once(':')?;
    hex_hash(algo, hex)
}

fn file_name(address: &str) -> String {
    let path = address.split(['?', '#']).next().unwrap_or(address);
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn line_of(value: &Value) -> u32 {
    value.map().map_or(0, |map| map.line)
}

pub(crate) fn parse_poetry(tree: &Tree, manifest: Option<&Value>) -> Result<Lock, Unreadable> {
    let root = &tree.root;
    let metadata = field(root, "metadata");
    let version = metadata
        .and_then(|metadata| field_text(metadata, "lock-version"))
        .ok_or_else(|| Unreadable::unknown("no lock-version in [metadata]"))?;
    let major = version.split('.').next().unwrap_or("");
    if !matches!(major, "1" | "2") {
        return Err(Unreadable::unknown(format!(
            "lock-version {version}, this program reads 1 and 2"
        )));
    }
    let mut lock = Lock {
        checksummed: true,
        ..Lock::default()
    };
    lock.blind
        .push("install scripts: poetry.lock does not record them".into());
    let old_files = metadata.and_then(|metadata| field(metadata, "files"));
    let mut unread = 0_usize;
    for item in field(root, "package")
        .and_then(Value::list)
        .unwrap_or_default()
    {
        let (Some(name), Some(version)) = (field_text(item, "name"), field_scalar(item, "version"))
        else {
            unread += 1;
            continue;
        };
        let mut pkg = Pkg::new(normalize(name), version, line_of(item));
        pkg.source = poetry_source(item, &mut pkg.commit);
        let files = field(item, "files").or_else(|| old_files.and_then(|files| field(files, name)));
        for file in files.and_then(Value::list).unwrap_or_default() {
            if let Some(file_name) = field_text(file, "file") {
                pkg.files.push(FileHash::new(
                    file_name.to_owned(),
                    field_text(file, "hash").and_then(hash_of),
                    None,
                ));
            }
        }
        pkg.requires = names(field(item, "dependencies"))
            .iter()
            .map(|name| normalize(name))
            .collect();
        lock.pkgs.push(pkg);
    }
    lock.wanted = wanted_from_pyproject(manifest, &mut lock.blind);
    left_out(&mut lock, unread);
    Ok(lock)
}

fn poetry_source(item: &Value, commit: &mut Option<String>) -> Source {
    let Some(source) = field(item, "source") else {
        return pypi();
    };
    let address = field_text(source, "url").and_then(url::parse);
    match (field_text(source, "type"), address) {
        (Some("git"), Some(address)) => {
            *commit = field_text(source, "resolved_reference").map(str::to_owned);
            Source::git(&address)
        }
        (Some("legacy"), Some(address)) => Source::registry(&address.host, address.is_plain_http()),
        (Some("url"), Some(address)) => Source::archive(&address),
        (Some("directory" | "file"), _) => Source::local(),
        _ => Source::unrecorded(),
    }
}

pub(crate) fn parse_uv(tree: &Tree) -> Result<Lock, Unreadable> {
    let root = &tree.root;
    let version = field_scalar(root, "version")
        .ok_or_else(|| Unreadable::unknown("no version, so not a uv.lock this program knows"))?;
    if version != "1" {
        return Err(Unreadable::unknown(format!(
            "uv.lock version {version}, this program reads 1"
        )));
    }
    let mut lock = Lock {
        checksummed: true,
        ..Lock::default()
    };
    let mut unread = 0_usize;
    lock.blind
        .push("install scripts: uv.lock does not record them".into());
    let mut wanted = BTreeSet::new();
    for item in field(root, "package")
        .and_then(Value::list)
        .unwrap_or_default()
    {
        let Some(name) = field_text(item, "name") else {
            unread += 1;
            continue;
        };
        let source = field(item, "source");
        let version = field_scalar(item, "version").unwrap_or_default();
        let mut pkg = Pkg::new(normalize(name), version, line_of(item));
        pkg.source = uv_source(source, &mut pkg.commit, &mut pkg.pin);
        pkg.own = source.is_some_and(|source| {
            field(source, "editable").is_some() || field(source, "virtual").is_some()
        });
        for piece in std::iter::once(field(item, "sdist")).chain(
            field(item, "wheels")
                .and_then(Value::list)
                .unwrap_or_default()
                .iter()
                .map(Some),
        ) {
            let Some(piece) = piece else { continue };
            let Some(address) = field_text(piece, "url").or_else(|| field_text(piece, "path"))
            else {
                continue;
            };
            pkg.files.push(FileHash::new(
                file_name(address),
                field_text(piece, "hash").and_then(hash_of),
                Some(address),
            ));
        }
        let mut required = names_of_dependencies(field(item, "dependencies"));
        for group in ["optional-dependencies", "dev-dependencies"] {
            for entry in entries(field(item, group)) {
                required.extend(names_of_dependencies(Some(&entry.value)));
            }
        }
        if pkg.own {
            wanted.extend(required.iter().cloned());
        }
        pkg.requires = required;
        lock.pkgs.push(pkg);
    }
    lock.wanted = Some(wanted);
    if field(root, "package").is_none() {
        lock.unread
            .push("there is no list of packages (package)".into());
    }
    left_out(&mut lock, unread);
    Ok(lock)
}

fn left_out(lock: &mut Lock, count: usize) {
    if count > 0 {
        lock.unread.push(format!(
            "{count} entries without a name or version were not read"
        ));
    }
}

fn names_of_dependencies(list: Option<&Value>) -> Vec<String> {
    list.and_then(Value::list)
        .unwrap_or_default()
        .iter()
        .filter_map(|item| field_text(item, "name").map(normalize))
        .collect()
}

fn uv_source(source: Option<&Value>, commit: &mut Option<String>, pin: &mut Pin) -> Source {
    let Some(source) = source else {
        return Source::unrecorded();
    };
    if let Some(index) = field_text(source, "registry") {
        return url::parse(index).map_or_else(Source::unrecorded, |found| {
            Source::registry(&found.host, found.is_plain_http())
        });
    }
    if let Some(address) = field_text(source, "git").and_then(url::parse) {
        *commit = (!address.fragment.is_empty()).then(|| address.fragment.clone());
        *pin = if address.query.contains("branch=") {
            Pin::Moving
        } else if address.query.contains("rev=") || address.query.contains("tag=") {
            crate::format::cargo::pin_of(&address.query)
        } else {
            Pin::Unknown
        };
        return Source::git(&address);
    }
    if let Some(address) = field_text(source, "url").and_then(url::parse) {
        return Source::archive(&address);
    }
    if ["editable", "virtual", "directory", "path"]
        .iter()
        .any(|key| field(source, key).is_some())
    {
        return Source::local();
    }
    Source::unrecorded()
}

pub(crate) fn parse_pylock(tree: &Tree, manifest: Option<&Value>) -> Result<Lock, Unreadable> {
    let root = &tree.root;
    let version = field_text(root, "lock-version").ok_or_else(|| {
        Unreadable::unknown("no lock-version, so not a pylock.toml this program knows")
    })?;
    if version.split('.').next() != Some("1") {
        return Err(Unreadable::unknown(format!(
            "lock-version {version}, this program reads 1"
        )));
    }
    let mut lock = Lock {
        checksummed: true,
        ..Lock::default()
    };
    let mut unread = 0_usize;
    if field(root, "packages").is_none() {
        lock.unread
            .push("there is no list of packages (packages)".into());
    }
    lock.blind
        .push("install scripts: pylock.toml does not record them".into());
    for item in field(root, "packages")
        .and_then(Value::list)
        .unwrap_or_default()
    {
        let Some(name) = field_text(item, "name") else {
            unread += 1;
            continue;
        };
        let version = field_scalar(item, "version").unwrap_or_default();
        let mut pkg = Pkg::new(normalize(name), version, line_of(item));
        pkg.source = pylock_source(item, &mut pkg.commit);
        let sdist = field(item, "sdist");
        let archive = field(item, "archive");
        let wheels = field(item, "wheels")
            .and_then(Value::list)
            .unwrap_or_default();
        for piece in sdist.into_iter().chain(archive).chain(wheels) {
            let name = field_text(piece, "name")
                .map(str::to_owned)
                .or_else(|| field_text(piece, "url").map(file_name))
                .or_else(|| field_text(piece, "path").map(file_name));
            let Some(name) = name else {
                unread += 1;
                continue;
            };
            let address = field_text(piece, "url");
            let hash = field(piece, "hashes").and_then(Value::map).and_then(|map| {
                map.entries
                    .iter()
                    .find_map(|entry| hex_hash(&entry.key, entry.value.text()?))
            });
            pkg.files.push(FileHash::new(name, hash, address));
        }
        pkg.requires = names_of_dependencies(field(item, "dependencies"));
        lock.pkgs.push(pkg);
    }
    lock.wanted = wanted_from_pyproject(manifest, &mut lock.blind);
    left_out(&mut lock, unread);
    Ok(lock)
}

fn pylock_source(item: &Value, commit: &mut Option<String>) -> Source {
    if let Some(vcs) = field(item, "vcs") {
        *commit = field_text(vcs, "commit-id").map(str::to_owned);
        if let Some(address) = field_text(vcs, "url").and_then(url::parse) {
            return Source::git(&address);
        }
    }
    if field(item, "directory").is_some() {
        return Source::local();
    }
    if let Some(index) = field_text(item, "index").and_then(url::parse) {
        return Source::registry(&index.host, index.is_plain_http());
    }
    let first = field(item, "sdist")
        .into_iter()
        .chain(
            field(item, "wheels")
                .and_then(Value::list)
                .unwrap_or_default(),
        )
        .chain(field(item, "archive"))
        .find_map(|piece| field_text(piece, "url").and_then(url::parse));
    first.map_or_else(Source::unrecorded, |address: Url| {
        Source::registry(&address.host, address.is_plain_http())
    })
}

/// Names the project asks for in `pyproject.toml`.
pub(crate) fn wanted_from_pyproject(
    manifest: Option<&Value>,
    blind: &mut Vec<String>,
) -> Option<BTreeSet<String>> {
    let Some(manifest) = manifest else {
        blind.push(
            "packages that nothing needs: not looked for, no pyproject.toml beside it".into(),
        );
        return None;
    };
    let mut wanted = BTreeSet::new();
    let mut add_specs = |value: Option<&Value>| {
        for spec in value.and_then(Value::list).unwrap_or_default() {
            if let Some(text) = spec.text() {
                wanted.insert(normalize(requirement_name(text)));
            }
        }
    };
    let project = field(manifest, "project");
    add_specs(project.and_then(|project| field(project, "dependencies")));
    for entry in entries(project.and_then(|project| field(project, "optional-dependencies"))) {
        add_specs(Some(&entry.value));
    }
    for entry in entries(field(manifest, "dependency-groups")) {
        add_specs(Some(&entry.value));
    }
    let poetry = field(manifest, "tool").and_then(|tool| field(tool, "poetry"));
    let mut poetry_names = BTreeSet::new();
    if let Some(poetry) = poetry {
        add_names(&mut poetry_names, field(poetry, "dependencies"));
        add_names(&mut poetry_names, field(poetry, "dev-dependencies"));
        for group in entries(field(poetry, "group")) {
            add_names(&mut poetry_names, field(&group.value, "dependencies"));
        }
    }
    wanted.extend(poetry_names.iter().map(|name| normalize(name)));
    Some(wanted)
}

fn requirement_name(spec: &str) -> &str {
    let end = spec
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(spec.len());
    spec[..end].trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_alike_by_pep_503() {
        assert_eq!(normalize("Foo_Bar.baz"), "foo-bar-baz");
        assert_eq!(normalize("a--b"), "a-b");
    }

    #[test]
    fn takes_the_name_from_a_requirement() {
        assert_eq!(
            requirement_name("requests[security]>=2.0; python_version>'3'"),
            "requests"
        );
        assert_eq!(requirement_name("Foo_Bar @ https://x"), "Foo_Bar");
    }
}
