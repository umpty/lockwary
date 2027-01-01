use std::collections::BTreeSet;

use crate::error::Unreadable;
use crate::format::{add_names, names};
use crate::model::{Kind, Lock, Pin, Pkg, Source, hex_hash};
use crate::url::{self, Url};
use crate::value::{Tree, Value, field, field_text};

pub(crate) fn parse(tree: &Tree, manifest: Option<&Value>) -> Result<Lock, Unreadable> {
    let root = &tree.root;
    let Some(map) = root.map() else {
        return Err(Unreadable::broken_somewhere(
            "the top level is not an object",
        ));
    };
    if map.get("packages").is_none() && map.get("packages-dev").is_none() {
        return Err(Unreadable::unknown(
            "no packages and no packages-dev, so not a composer.lock this program knows",
        ));
    }
    for key in ["packages", "packages-dev"] {
        if map.get(key).is_none() {
            return Err(Unreadable::broken_somewhere(format!(
                "the list {key} is missing, a real composer.lock has both"
            )));
        }
    }
    let mut lock = Lock {
        oddities: tree.oddities.clone(),
        checksummed: true,
        ..Lock::default()
    };
    lock.blind
        .push("install scripts: composer.lock does not record them, plugins are looked at".into());
    let mut skipped = 0_usize;
    for key in ["packages", "packages-dev"] {
        let Some(list) = map.get(key).and_then(Value::list) else {
            if map.get(key).is_some() {
                return Err(Unreadable::broken(
                    format!("{key} is not a list"),
                    map.line_of(key),
                ));
            }
            continue;
        };
        for item in list {
            match package(item) {
                Some(pkg) => lock.pkgs.push(pkg),
                None => skipped += 1,
            }
        }
    }
    if skipped > 0 {
        lock.unread.push(format!(
            "{skipped} entries without a name or a text version were not read"
        ));
    }
    if let Some(manifest) = manifest {
        let mut wanted = BTreeSet::new();
        add_names(&mut wanted, field(manifest, "require"));
        add_names(&mut wanted, field(manifest, "require-dev"));
        lock.wanted = Some(wanted);
    } else {
        lock.blind
            .push("packages that nothing needs: not looked for, no composer.json beside it".into());
    }
    Ok(lock)
}

fn package(item: &Value) -> Option<Pkg> {
    let name = field_text(item, "name")?;
    let version = field_text(item, "version")?;
    let line = item.map().map_or(0, |map| map.line);
    let mut pkg = Pkg::new(name.to_ascii_lowercase(), version, line);
    let dist = field(item, "dist").filter(|value| value.map().is_some());
    let source = field(item, "source").filter(|value| value.map().is_some());
    let dist_url = dist
        .and_then(|dist| field_text(dist, "url"))
        .and_then(url::parse);
    let source_url = source
        .and_then(|source| field_text(source, "url"))
        .and_then(url::parse);
    let dist_id = dist_url.as_ref().map(composer_source);
    let source_id = source_url.as_ref().map(Source::git);
    pkg.source = match (dist_id, source_id) {
        (Some(dist), Some(source)) if dist.id != source.id => Source {
            id: format!("{} and {}", dist.id, source.id),
            ..dist
        },
        (Some(dist), _) => dist,
        (None, Some(source)) => source,
        (None, None) => Source::unrecorded(),
    };
    let by_path = [dist, source]
        .into_iter()
        .flatten()
        .any(|part| field_text(part, "type") == Some("path"));
    if (dist.is_none() && source.is_none()) || by_path {
        pkg.source = Source::local();
        pkg.pin = Pin::Moving;
        return Some(pkg);
    }
    let dist_reference = dist.and_then(|dist| field_text(dist, "reference"));
    let source_reference = source.and_then(|source| field_text(source, "reference"));
    pkg.commit = dist_reference
        .or(source_reference)
        .map(str::to_ascii_lowercase);
    pkg.pin = if version.starts_with("dev-") || version.ends_with("-dev") {
        Pin::Moving
    } else {
        Pin::Fixed
    };
    if let Some(shasum) = dist.and_then(|dist| field_text(dist, "shasum")) {
        pkg.hashes.extend(hex_hash("sha1", shasum));
    }
    pkg.plugin = matches!(
        field_text(item, "type"),
        Some("composer-plugin" | "composer-installer")
    );
    pkg.requires = names(field(item, "require"))
        .into_iter()
        .filter(|name| name != "php" && !name.starts_with("ext-") && !name.starts_with("lib-"))
        .collect();
    pkg.inconsistent = inconsistency(dist_reference, source_reference, dist_url.as_ref());
    Some(pkg)
}

fn inconsistency(
    dist: Option<&str>,
    source: Option<&str>,
    address: Option<&Url>,
) -> Option<String> {
    if let (Some(dist), Some(source)) = (dist, source)
        && !dist.eq_ignore_ascii_case(source)
    {
        return Some(format!(
            "dist reference {} is not the source reference {}",
            crate::model::short(dist),
            crate::model::short(source)
        ));
    }
    let reference = dist.or(source)?;
    let address = address?;
    let forge = url::canonical_host(&address.host) == "github.com"
        || address.host == "bitbucket.org"
        || address.host.contains("gitlab");
    if !forge {
        return None;
    }
    let last = address.path.rsplit('/').next().unwrap_or("");
    let last = [".tar.gz", ".tgz", ".zip"]
        .iter()
        .find_map(|ending| last.strip_suffix(ending))
        .unwrap_or(last);
    let last = if address.host.contains("gitlab") && address.path.contains("/repository/archive") {
        let Some(sha) = address
            .query
            .split('&')
            .find_map(|pair| pair.strip_prefix("sha="))
        else {
            return Some(
                "the dist address names no reference, so it gives the newest state".into(),
            );
        };
        sha
    } else {
        last
    };
    (!last.is_empty() && !last.eq_ignore_ascii_case(reference)).then(|| {
        format!(
            "the dist address ends in {}, not in the reference {}",
            crate::model::short(last),
            crate::model::short(reference)
        )
    })
}

/// A dist address: the repository for the forges, which show it in other
/// places, and the host for anything else.
fn composer_source(address: &Url) -> Source {
    let host = url::canonical_host(&address.host);
    let mut parts = address.path.split('/').filter(|part| !part.is_empty());
    let id = if host == "github.com" {
        let first = parts.next().unwrap_or("");
        let (owner, name) = if first == "repos" {
            (parts.next().unwrap_or(""), parts.next().unwrap_or(""))
        } else {
            (first, parts.next().unwrap_or(""))
        };
        format!(
            "github.com/{}/{}",
            owner.to_ascii_lowercase(),
            name.trim_end_matches(".git").to_ascii_lowercase()
        )
    } else if address.host.contains("gitlab") && address.path.contains("/api/v4/projects/") {
        let project = address
            .path
            .split("/api/v4/projects/")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .unwrap_or("")
            .replace("%2F", "/")
            .replace("%2f", "/")
            .to_ascii_lowercase();
        format!("{}/{project}", address.host)
    } else if address.host == "bitbucket.org" || address.host.contains("gitlab") {
        address.repository()
    } else {
        address.host.clone()
    };
    Source {
        kind: Kind::Archive,
        id,
        host: address.host.clone(),
        plain_http: address.is_plain_http(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(json: &str) -> Pkg {
        let tree = crate::json::parse(json).unwrap();
        package(&tree.root).unwrap()
    }

    #[test]
    fn github_zip_addresses_name_one_repository() {
        let a = pkg(
            r#"{"name":"A/b","version":"1.0.0","dist":{"type":"zip","url":"https://api.github.com/repos/Acme/log/zipball/abc","reference":"abc","shasum":""},"source":{"type":"git","url":"https://github.com/acme/log.git","reference":"abc"}}"#,
        );
        assert_eq!(a.source.id, "github.com/acme/log");
        assert_eq!(a.hashes, []);
        assert_eq!(a.commit.as_deref(), Some("abc"));
    }

    #[test]
    fn a_dist_that_is_not_the_source_is_noted() {
        let sha = "a".repeat(40);
        let other = "b".repeat(40);
        let json = format!(
            r#"{{"name":"a/b","version":"1.0.0","dist":{{"url":"https://api.github.com/repos/a/b/zipball/{other}","reference":"{sha}"}},"source":{{"url":"https://github.com/a/b.git","reference":"{sha}"}}}}"#
        );
        assert!(pkg(&json).inconsistent.is_some());
    }
}
