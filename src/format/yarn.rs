use std::collections::BTreeSet;

use crate::error::Unreadable;
use crate::format::{add_names, entries, names, npm_source, tarball_names_another};
use crate::model::{Hash, Kind, Lock, Pkg, Source, hex_hash, sri};
use crate::url;
use crate::value::{Oddity, Tree, Value, field, field_scalar, field_text};

const MAX_FIELDS: usize = 64;
const KNOWN: [u32; 3] = [8, 9, 10];

pub(crate) fn parse_classic(text: &str, manifest: Option<&Value>) -> Result<Lock, Unreadable> {
    if !text
        .lines()
        .take(5)
        .any(|line| line.trim() == "# yarn lockfile v1")
    {
        return Err(Unreadable::unknown(
            "no \"# yarn lockfile v1\" line at the top",
        ));
    }
    let mut lock = Lock {
        checksummed: true,
        ..Lock::default()
    };
    lock.blind
        .push("install scripts: yarn.lock does not record them".into());
    let mut current: Option<Entry> = None;
    let mut block: Option<String> = None;
    for (index, line) in text.lines().enumerate() {
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let body = line.trim();
        if line.contains('\t') {
            return Err(Unreadable::broken("a tab where spaces belong", number));
        }
        match indent {
            0 => {
                finish(&mut lock, current.take());
                block = None;
                let Some(header) = body.strip_suffix(':') else {
                    return Err(Unreadable::broken("an entry without a colon", number));
                };
                current = Some(Entry::new(header, number));
            }
            2 => {
                let Some(entry) = current.as_mut() else {
                    return Err(Unreadable::broken("a field outside an entry", number));
                };
                block = None;
                if let Some(name) = body.strip_suffix(':') {
                    block = Some(name.to_owned());
                    continue;
                }
                let (key, value) = body.split_once(' ').unwrap_or((body, ""));
                let value = unquote(value);
                if entry.fields.len() >= MAX_FIELDS {
                    return Err(Unreadable::limit("an entry with more than 64 fields"));
                }
                if entry.fields.iter().any(|(known, _)| known == key) {
                    lock.oddities.push(Oddity {
                        what: format!("key \"{key}\" twice"),
                        line: number,
                    });
                }
                entry.fields.push((key.to_owned(), value));
            }
            4 => {
                let Some(entry) = current.as_mut() else {
                    return Err(Unreadable::broken("a field outside an entry", number));
                };
                if matches!(
                    block.as_deref(),
                    Some("dependencies" | "optionalDependencies")
                ) {
                    let name = body.split_once(' ').map_or(body, |(name, _)| name);
                    entry.requires.push(unquote(name));
                }
            }
            _ => return Err(Unreadable::broken("an unexpected indent", number)),
        }
    }
    finish(&mut lock, current.take());
    if lock.pkgs.is_empty() && !text.lines().any(|line| line.trim_end().ends_with(':')) {
        return Ok(lock);
    }
    wanted_from_manifest(&mut lock, manifest);
    Ok(lock)
}

fn wanted_from_manifest(lock: &mut Lock, manifest: Option<&Value>) {
    let Some(manifest) = manifest else {
        lock.blind
            .push("packages that nothing needs: not looked for, no package.json beside it".into());
        return;
    };
    if field(manifest, "workspaces").is_some() {
        lock.blind
            .push("packages that nothing needs: not looked for, the project has workspaces".into());
        return;
    }
    let mut wanted = BTreeSet::new();
    for key in [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ] {
        add_names(&mut wanted, field(manifest, key));
    }
    lock.wanted = Some(wanted);
}

struct Entry {
    descriptors: Vec<String>,
    line: u32,
    fields: Vec<(String, String)>,
    requires: Vec<String>,
}

impl Entry {
    fn new(header: &str, line: u32) -> Self {
        let descriptors = header
            .split(',')
            .map(|part| unquote(part.trim()))
            .filter(|part| !part.is_empty())
            .collect();
        Entry {
            descriptors,
            line,
            fields: Vec::new(),
            requires: Vec::new(),
        }
    }

    fn field(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    text.strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(text)
        .replace("\\\"", "\"")
}

/// For an alias such as `vite-8@npm:vite@8` the name in the registry.
fn real_name(descriptor: &str, alias: &str) -> String {
    let Some((_, target)) = descriptor.split_once("@npm:") else {
        return alias.to_owned();
    };
    let from = usize::from(target.starts_with('@'));
    match target[from..].find('@') {
        Some(at) => target[..at + from].to_owned(),
        None => target.to_owned(),
    }
}

fn descriptor_name(descriptor: &str) -> &str {
    let from = usize::from(descriptor.starts_with('@'));
    descriptor[from..]
        .find('@')
        .map_or(descriptor, |at| &descriptor[..at + from])
}

fn finish(lock: &mut Lock, entry: Option<Entry>) {
    let Some(entry) = entry else {
        return;
    };
    let Some(first) = entry.descriptors.first() else {
        lock.unread
            .push(format!("an entry without a name at line {}", entry.line));
        return;
    };
    let name = descriptor_name(first).to_owned();
    let Some(version) = entry.field("version") else {
        lock.unread
            .push(format!("an entry without a version at line {}", entry.line));
        return;
    };
    let mut pkg = Pkg::new(name, version, entry.line);
    if let Some(resolved) = entry.field("resolved") {
        let fragment = resolved
            .split_once('#')
            .map_or("", |(_, fragment)| fragment);
        let (source, commit) = npm_source(resolved);
        pkg.source = source;
        pkg.commit = commit;
        if pkg.source.kind != Kind::Git
            && let Some(hash) = hex_hash("sha1", fragment)
        {
            pkg.hashes.push(hash);
        }
        let real = real_name(first, &pkg.name);
        pkg.inconsistent = tarball_names_another(&real, &pkg.version, resolved);
    }
    let local = ["@file:", "@link:", "@portal:"]
        .iter()
        .any(|word| first.contains(word));
    if local && entry.field("resolved").is_none() {
        pkg.source = Source::local();
    }
    if let Some(text) = entry.field("integrity") {
        pkg.hashes.extend(sri(text));
    }
    pkg.requires = entry.requires;
    lock.pkgs.push(pkg);
}

pub(crate) fn parse_berry(tree: &Tree) -> Result<Lock, Unreadable> {
    let root = &tree.root;
    let Some(metadata) = field(root, "__metadata") else {
        return Err(Unreadable::unknown("no __metadata in a yarn.lock"));
    };
    let version = field_scalar(metadata, "version")
        .and_then(|text| text.parse::<u32>().ok())
        .ok_or_else(|| Unreadable::unknown("__metadata has no readable version"))?;
    if !KNOWN.contains(&version) {
        return Err(Unreadable::unknown(format!(
            "yarn.lock __metadata version {version}, this program reads 8, 9 and 10"
        )));
    }
    let mut lock = Lock {
        oddities: tree.oddities.clone(),
        checksummed: true,
        ..Lock::default()
    };
    lock.blind
        .push("install scripts: yarn.lock does not record them".into());
    let cache_key = field_scalar(metadata, "cacheKey").unwrap_or_default();
    let mut wanted = BTreeSet::new();
    let mut skipped = 0_usize;
    for entry in entries(Some(root)) {
        if entry.key == "__metadata" {
            continue;
        }
        let value = &entry.value;
        let (Some(resolution), Some(version)) = (
            field_text(value, "resolution"),
            field_scalar(value, "version"),
        ) else {
            skipped += 1;
            continue;
        };
        let (name, locator) = split_resolution(resolution);
        let mut pkg = Pkg::new(name, version, entry.line);
        let required = names(field(value, "dependencies"));
        if locator.starts_with("workspace:") {
            pkg.own = true;
            pkg.source = Source::local();
            wanted.extend(required.iter().cloned());
        } else {
            apply_locator(&mut pkg, locator);
        }
        if let Some(text) = field_text(value, "checksum") {
            let (key, hex) = text.split_once('/').unwrap_or(("", text));
            if !key.is_empty() && key != cache_key {
                lock.contradictions.push((
                    pkg.name.clone(),
                    pkg.version.clone(),
                    entry.line,
                    "the checksum has another cache key than __metadata".into(),
                ));
            }
            let algo = format!("yarn{key}");
            if let Some(hash) = hex_hash(&algo, hex) {
                pkg.hashes.push(Hash { algo, ..hash });
            }
        }
        pkg.hash_optional = field(value, "conditions").is_some();
        pkg.requires = required;
        lock.pkgs.push(pkg);
    }
    lock.wanted = Some(wanted);
    if skipped > 0 {
        lock.unread.push(format!(
            "{skipped} entries without a resolution or a version were not read"
        ));
    }
    Ok(lock)
}

fn split_resolution(resolution: &str) -> (String, &str) {
    let from = usize::from(resolution.starts_with('@'));
    match resolution[from..].find('@') {
        Some(at) => (
            resolution[..at + from].to_owned(),
            &resolution[at + from + 1..],
        ),
        None => (resolution.to_owned(), ""),
    }
}

fn apply_locator(pkg: &mut Pkg, locator: &str) {
    let (protocol, rest) = locator.split_once(':').unwrap_or(("", locator));
    match protocol {
        "npm" => {
            pkg.source = match rest.split_once("::__archiveUrl=") {
                Some((_, address)) => {
                    let address = address.replace("%3A", ":").replace("%2F", "/");
                    url::parse(&address).map_or_else(Source::unrecorded, |found| {
                        Source::registry(&found.host, found.is_plain_http())
                    })
                }
                None => Source::registry("registry.npmjs.org", false),
            };
        }
        "patch" => {
            let hash = rest
                .split("hash=")
                .nth(1)
                .and_then(|tail| tail.split(['&', ':']).next());
            pkg.patch = Some(hash.unwrap_or(rest).to_owned());
            pkg.source = Source::registry("registry.npmjs.org", false);
        }
        "workspace" | "portal" | "link" | "file" | "exec" => pkg.source = Source::local(),
        _ => {
            let address = percent_decoded(locator);
            if let Some((repository, commit)) = address.split_once("#commit=")
                && let Some(found) = url::parse(repository)
            {
                pkg.source = Source::git(&found);
                pkg.commit = Some(commit.split('&').next().unwrap_or(commit).to_owned());
                return;
            }
            let (source, commit) = npm_source(&address);
            pkg.source = source;
            pkg.commit = commit;
        }
    }
}

fn percent_decoded(text: &str) -> String {
    text.replace("%3A", ":")
        .replace("%2F", "/")
        .replace("%40", "@")
}
