use std::collections::BTreeSet;

use crate::error::Unreadable;
use crate::model::{Lock, Pin, Pkg, Source, hex_hash};
use crate::url;
use crate::value::{Tree, Value, field, field_scalar, field_text};

pub(crate) fn parse(tree: &Tree) -> Result<Lock, Unreadable> {
    let root = &tree.root;
    let version = field_scalar(root, "version");
    match version.as_deref() {
        Some("3" | "4") => {}
        None if field(root, "metadata").is_none() => {}
        other => {
            return Err(Unreadable::unknown(format!(
                "Cargo.lock {}, this program reads versions 2 to 4",
                other.map_or("version 1".to_owned(), |number| format!("version {number}"))
            )));
        }
    }
    let mut lock = Lock {
        checksummed: true,
        ..Lock::default()
    };
    let mut skipped = 0_usize;
    lock.blind
        .push("build scripts: Cargo.lock does not record them".into());
    let mut wanted = BTreeSet::new();
    for item in field(root, "package")
        .and_then(Value::list)
        .unwrap_or_default()
    {
        let (Some(name), Some(version)) = (field_text(item, "name"), field_scalar(item, "version"))
        else {
            skipped += 1;
            continue;
        };
        let line = item.map().map_or(0, |map| map.line);
        let mut pkg = Pkg::new(name, version, line);
        let (source, commit, pin) = source_of(field_text(item, "source"));
        pkg.source = source;
        pkg.commit = commit;
        pkg.pin = pin;
        let local = field_text(item, "source").is_none();
        if let Some(hash) = field_text(item, "checksum").and_then(|text| hex_hash("sha256", text)) {
            pkg.hashes.push(hash);
        }
        for dependency in field(item, "dependencies")
            .and_then(Value::list)
            .unwrap_or_default()
        {
            if let Some(text) = dependency.text() {
                let name = text.split(' ').next().unwrap_or(text).to_owned();
                if local {
                    wanted.insert(name.clone());
                }
                pkg.requires.push(name);
            }
        }
        lock.pkgs.push(pkg);
    }
    lock.wanted = Some(wanted);
    if skipped > 0 {
        lock.unread.push(format!(
            "{skipped} packages without a name or a version were not read"
        ));
    }
    if field(root, "package").is_none() {
        lock.unread
            .push("there is no list of packages (package)".into());
    }
    Ok(lock)
}

/// A revision that is a commit id, or a tag, cannot move. `rev = "main"`
/// names a branch.
pub(crate) fn pin_of(query: &str) -> Pin {
    for part in query.split('&') {
        match part.split_once('=') {
            Some(("tag", _)) => return Pin::Fixed,
            Some(("rev", value)) => {
                let hex = value.len() >= 7 && value.chars().all(|c| c.is_ascii_hexdigit());
                return if hex { Pin::Fixed } else { Pin::Moving };
            }
            _ => {}
        }
    }
    Pin::Moving
}

fn source_of(source: Option<&str>) -> (Source, Option<String>, Pin) {
    let Some(source) = source else {
        return (Source::local(), None, Pin::Unknown);
    };
    if let Some(index) = source
        .strip_prefix("registry+")
        .or_else(|| source.strip_prefix("sparse+"))
    {
        if index == "https://github.com/rust-lang/crates.io-index"
            || index == "https://index.crates.io/"
        {
            return (Source::registry("crates.io", false), None, Pin::Unknown);
        }
        return match url::parse(index) {
            Some(found) => {
                let mut source = Source::registry(&found.host, found.is_plain_http());
                source.id = format!("{}{}", found.host, found.path.trim_end_matches('/'));
                (source, None, Pin::Unknown)
            }
            None => (Source::unrecorded(), None, Pin::Unknown),
        };
    }
    if let Some(address) = source.strip_prefix("git+").and_then(url::parse) {
        let pin = pin_of(&address.query);
        let commit = (!address.fragment.is_empty()).then(|| address.fragment.clone());
        return (Source::git(&address), commit, pin);
    }
    (Source::unrecorded(), None, Pin::Unknown)
}
