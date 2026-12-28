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
                return (Source::registry(&found.host, found.is_plain_http()), None);
            }
            return (Source::archive(&found), commit_of(&found.fragment));
        }
        return (Source::archive(&found), None);
    }
    (Source::unrecorded(), None)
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

pub(crate) fn is_lock_file_name(name: &str) -> bool {
    let file = name.rsplit('/').next().unwrap_or(name);
    format_of(file, "").is_some()
}
