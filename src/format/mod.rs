use std::collections::BTreeSet;

use crate::model::{Format, Kind, Source};
use crate::url;
use crate::value::{Map, Value};

pub(crate) mod cargo;
pub(crate) mod composer;
pub(crate) mod npm;
pub(crate) mod pnpm;
pub(crate) mod python;
pub(crate) mod yarn;

/// The keys of a map, or nothing when it is not one.
pub(crate) fn names(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::map)
        .map_or_default(|map| map.entries.iter().map(|entry| entry.key.clone()).collect())
}

pub(crate) fn add_names(set: &mut BTreeSet<String>, value: Option<&Value>) {
    set.extend(names(value));
}

pub(crate) fn kind_of_registry_url(address: &url::Url) -> bool {
    address.path.contains("/-/")
        && std::path::Path::new(&address.path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("tgz"))
}

pub(crate) fn entries(value: Option<&Value>) -> &[crate::value::Entry] {
    value
        .and_then(Value::map)
        .map_or(&[], |map: &Map| &map.entries)
}

/// A package address of the npm family: a registry tarball, a git address
/// or something else on the web.
pub(crate) fn npm_source(address: &str) -> (Source, Option<String>) {
    let address = address.trim();
    if address.starts_with("file:") || address.starts_with("link:") || address.starts_with("./") {
        return (Source::local(), None);
    }
    for (prefix, host) in [
        ("github:", "github.com"),
        ("gitlab:", "gitlab.com"),
        ("bitbucket:", "bitbucket.org"),
    ] {
        if let Some(rest) = address.strip_prefix(prefix) {
            let (repository, commit) = rest.split_once('#').unwrap_or((rest, ""));
            let source = Source {
                kind: Kind::Git,
                id: format!(
                    "{host}/{}",
                    repository.trim_end_matches(".git").to_ascii_lowercase()
                ),
                host: host.into(),
                plain_http: false,
            };
            return (source, commit_of(commit));
        }
    }
    let plain = address.strip_prefix("git+").unwrap_or(address);
    if let Some(found) = url::parse(plain) {
        if address.starts_with("git+") || found.scheme == "git" || found.scheme == "ssh" {
            return (Source::git(&found), commit_of(&found.fragment));
        }
        if found.scheme == "http" || found.scheme == "https" {
            if kind_of_registry_url(&found) {
                let source = Source::registry_at(
                    &found.host,
                    feed_prefix(&found.path),
                    found.is_plain_http(),
                );
                return (source, None);
            }
            let commit = commit_of(&found.fragment).or_else(|| commit_in_path(&found.path));
            return (Source::archive(&found), commit);
        }
        return (Source::archive(&found), None);
    }
    (Source::unrecorded(), None)
}

/// The path in front of the package name in the address of a tarball.
fn feed_prefix(path: &str) -> &str {
    let Some(at) = path.rfind("/-/") else {
        return "";
    };
    let before = &path[..at];
    let Some((rest, _)) = before.rsplit_once('/') else {
        return "";
    };
    match rest.rsplit_once('/') {
        Some((more, scope)) if scope.starts_with('@') => more,
        _ => rest,
    }
}

/// A commit that stands as the last part of an address, as GitHub writes it.
fn commit_in_path(path: &str) -> Option<String> {
    let last = path.rsplit('/').next()?;
    let last = ["tar.gz", "tgz", "zip"]
        .iter()
        .find_map(|ending| last.strip_suffix(&format!(".{ending}")))
        .unwrap_or(last);
    (last.len() >= 40 && last.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| last.to_ascii_lowercase())
}

/// What lockfile-lint checks, and more: the address of a registry tarball has
/// to name the package and the version that the entry says it is.
pub(crate) fn tarball_names_another(name: &str, version: &str, resolved: &str) -> Option<String> {
    let found = url::parse(resolved.split('#').next().unwrap_or(resolved))?;
    if !kind_of_registry_url(&found) {
        return None;
    }
    let base = name.rsplit('/').next().unwrap_or(name);
    let wanted = format!("/{name}/-/{base}-{version}.tgz");
    if found
        .path
        .to_ascii_lowercase()
        .ends_with(&wanted.to_ascii_lowercase())
    {
        return None;
    }
    let tail: String = found
        .path
        .rsplit('/')
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("/");
    Some(format!(
        "the address names another package or version than {name} {version}: .../{tail}"
    ))
}

fn commit_of(fragment: &str) -> Option<String> {
    let fragment = fragment.strip_prefix("commit=").unwrap_or(fragment);
    (fragment.len() >= 7 && fragment.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| fragment.to_ascii_lowercase())
}

pub(crate) fn format_of(name: &str, text: &str) -> Option<Format> {
    let file = name.rsplit('/').next().unwrap_or(name);
    match file {
        "package-lock.json" | "npm-shrinkwrap.json" => Some(Format::Npm),
        "pnpm-lock.yaml" => Some(Format::Pnpm),
        "yarn.lock" => Some(if text.lines().any(|line| line == "__metadata:") {
            Format::YarnBerry
        } else {
            Format::YarnClassic
        }),
        "composer.lock" => Some(Format::Composer),
        "poetry.lock" => Some(Format::Poetry),
        "uv.lock" => Some(Format::Uv),
        "Cargo.lock" => Some(Format::Cargo),
        other
            if other == "pylock.toml"
                || (other.starts_with("pylock.")
                    && std::path::Path::new(other)
                        .extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"))) =>
        {
            Some(Format::Pylock)
        }
        _ => None,
    }
}

/// Lock files of other tools. They are named, because a change in one is a
/// change that this program did not look at.
const UNSUPPORTED: [&str; 12] = [
    "bun.lock",
    "bun.lockb",
    "Pipfile.lock",
    "pdm.lock",
    "go.sum",
    "go.work.sum",
    "Gemfile.lock",
    "deno.lock",
    "gradle.lockfile",
    "Package.resolved",
    "packages.lock.json",
    "pubspec.lock",
];

pub(crate) fn unsupported(path: &str) -> Option<&'static str> {
    let file = path.rsplit('/').next().unwrap_or(path);
    UNSUPPORTED.iter().find(|name| **name == file).copied()
}

pub(crate) fn is_lock_file_name(name: &str) -> bool {
    let file = name.rsplit('/').next().unwrap_or(name);
    format_of(file, "").is_some() || unsupported(file).is_some()
}
