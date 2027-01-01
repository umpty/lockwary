//! Two states of one lock file in, the changes that an ordinary update does
//! not explain out.

use std::collections::{BTreeMap, BTreeSet};

use crate::finding::{Check, Finding, Severity};
use crate::model::{Kind, Lock, Pin, Pkg, Tri, short};
use crate::value::Oddity;

const MASS_MOVE_LEAST: usize = 3;
const MAX_SPECS: usize = 2000;

pub(crate) struct Outcome {
    pub(crate) findings: Vec<Finding>,
    /// Names that changed in an ordinary way, with what happened to them.
    pub(crate) ordinary: Vec<String>,
    pub(crate) blind: Vec<String>,
}

type Key<'a> = (&'a str, &'a str, &'a str);

fn key(pkg: &Pkg) -> Key<'_> {
    (&pkg.name, &pkg.version, pkg.patch.as_deref().unwrap_or(""))
}

fn group<'a>(lock: &'a Lock) -> BTreeMap<Key<'a>, Vec<&'a Pkg>> {
    let mut groups: BTreeMap<Key<'a>, Vec<&Pkg>> = BTreeMap::new();
    for pkg in lock.pkgs.iter().filter(|pkg| !pkg.own) {
        groups.entry(key(pkg)).or_default().push(pkg);
    }
    groups
}

struct Move<'a> {
    pkg: &'a Pkg,
    from: std::rc::Rc<str>,
    to: String,
    look: bool,
}

/// What the earlier state says about a name, or about one version of it.
/// Made once, so that a lock file with thousands of copies stays linear.
#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "flags of what the earlier state held"
)]
struct Earlier<'a> {
    versions: BTreeSet<&'a str>,
    recorded: Vec<&'a Pkg>,
    ids: BTreeSet<&'a str>,
    hosts: BTreeSet<&'a str>,
    only_kind: Option<Kind>,
    mixed_kinds: bool,
    plain_http: bool,
    commits: BTreeSet<&'a str>,
    plugin: bool,
    all_scripts_off: bool,
    hashes: BTreeMap<&'a str, BTreeSet<&'a str>>,
    first_hash: Option<&'a crate::model::Hash>,
    first_by_algo: BTreeMap<&'a str, &'a crate::model::Hash>,
    placed: BTreeMap<&'a str, (&'a crate::model::Hash, &'a str)>,
    files: BTreeMap<&'a str, Option<&'a crate::model::Hash>>,
    inconsistent: BTreeSet<&'a str>,
    places: BTreeSet<&'a str>,
    requires: BTreeSet<&'a str>,
    proven: bool,
    strength: u8,
    any: bool,
}

fn earlier<'a>(pkgs: &[&'a Pkg]) -> Earlier<'a> {
    let mut out = Earlier {
        all_scripts_off: true,
        any: !pkgs.is_empty(),
        ..Earlier::default()
    };
    for pkg in pkgs {
        out.versions.insert(&pkg.version);
        if pkg.source.kind != Kind::Unrecorded {
            if out.ids.insert(&pkg.source.id) {
                out.recorded.push(pkg);
            }
            out.hosts.insert(&pkg.source.host);
            match out.only_kind {
                None => out.only_kind = Some(pkg.source.kind),
                Some(kind) if kind != pkg.source.kind => out.mixed_kinds = true,
                Some(_) => {}
            }
        }
        out.plain_http |= pkg.source.plain_http;
        if let Some(commit) = pkg.commit.as_deref() {
            out.commits.insert(commit);
        }
        out.plugin |= pkg.plugin;
        out.all_scripts_off &= pkg.scripts == Tri::No;
        for hash in &pkg.hashes {
            out.hashes.entry(&hash.algo).or_default().insert(&hash.hex);
            out.first_hash.get_or_insert(hash);
            out.first_by_algo.entry(&hash.algo).or_insert(hash);
        }
        if let Some(hash) = pkg.hashes.first() {
            out.placed
                .entry(&pkg.place)
                .or_insert((hash, &pkg.source.id));
        }
        for file in &pkg.files {
            out.files.insert(&file.name, file.hash.as_ref());
        }
        if let Some(why) = &pkg.inconsistent {
            out.inconsistent.insert(why);
        }
        out.proven |= pkg.hashed();
        out.strength = out.strength.max(pkg.strength());
        out.places.insert(&pkg.place);
        out.requires.extend(pkg.requires.iter().map(String::as_str));
    }
    out
}

#[expect(
    clippy::too_many_lines,
    reason = "one pass over the groups, in the order of the checks"
)]
pub(crate) fn compare(file: &str, base: &Lock, head: &Lock) -> Outcome {
    let mut run = Run {
        file,
        findings: Vec::new(),
        moves: Vec::new(),
        flagged: BTreeSet::new(),
        not_compared: BTreeMap::new(),
        unrecorded: 0,
        explained: BTreeSet::new(),
        explained_moves: Vec::new(),
        sources_changed: false,
        new_hosts: BTreeMap::new(),
        with_hashes: 0,
        algo_changes: Vec::new(),
        checksum_names: BTreeSet::new(),
        base_names: base.pkgs.iter().map(|pkg| pkg.name.clone()).collect(),
        declared: head.declared.clone().unwrap_or_default(),
        changed_specs: Vec::new(),
        new_specs: Vec::new(),
        old_specs: Vec::new(),
        sources_old: String::new(),
        sources_new: String::new(),
        expects_hashes: head.checksummed,
        hashed_hosts: head
            .pkgs
            .iter()
            .filter(|pkg| matches!(pkg.source.kind, Kind::Registry | Kind::Archive) && pkg.proven())
            .map(|pkg| crate::url::canonical_host(&pkg.source.host).to_owned())
            .collect(),
        unhashed_hosts: base
            .pkgs
            .iter()
            .filter(|pkg| {
                matches!(pkg.source.kind, Kind::Registry | Kind::Archive)
                    && !pkg.own
                    && !pkg.hash_optional
                    && !pkg.proven()
            })
            .map(|pkg| crate::url::canonical_host(&pkg.source.host).to_owned())
            .collect(),
        base_ids: base
            .pkgs
            .iter()
            .filter(|pkg| !pkg.own)
            .map(|pkg| pkg.source.id.clone())
            .collect(),
        named_specs: BTreeMap::new(),
        replaced_specs: BTreeMap::new(),
        strong_file: head.pkgs.iter().any(|pkg| !pkg.own && pkg.strength() == 2),
        sources_all: head
            .declared
            .as_ref()
            .and_then(|map| map.get(crate::manifest::SOURCES))
            .map_or_else(String::new, |text| text.to_lowercase()),
        base_file_hosts: base
            .pkgs
            .iter()
            .flat_map(|pkg| &pkg.files)
            .filter(|file| !file.host.is_empty())
            .map(|file| crate::url::canonical_host(&file.host).to_owned())
            .collect(),
        base_http: base.pkgs.iter().any(|pkg| pkg.source.plain_http),
        base_file_http: base
            .pkgs
            .iter()
            .flat_map(|pkg| &pkg.files)
            .any(|file| file.plain_http),
    };
    run.explain(base, head);
    let base_hosts: BTreeSet<&str> = base
        .pkgs
        .iter()
        .filter(|pkg| matches!(pkg.source.kind, Kind::Registry | Kind::Archive | Kind::Git))
        .map(|pkg| crate::url::canonical_host(&pkg.source.host))
        .collect();
    let base_groups = group(base);
    let head_groups = group(head);
    let mut base_by_name: BTreeMap<&str, Vec<&Pkg>> = BTreeMap::new();
    for pkg in base.pkgs.iter().filter(|pkg| !pkg.own) {
        base_by_name.entry(&pkg.name).or_default().push(pkg);
    }
    let base_names: BTreeMap<&str, Earlier<'_>> = base_by_name
        .iter()
        .map(|(name, pkgs)| (*name, earlier(pkgs)))
        .collect();
    let nothing = Earlier::default();
    let needed_by = needed_by(head);
    let mut unneeded = Vec::new();
    let mut lookalikes = Vec::new();
    let skeletons = skeletons(base, head);
    for (found, now) in &head_groups {
        let before = earlier(base_groups.get(found).map_or_default(Vec::as_slice));
        let same_name = base_names.get(found.0).unwrap_or(&nothing);
        run.internal(now, &before);
        if before.any {
            run.same_version(now, &before);
        } else {
            run.two_hashes(now);
            if same_name.any {
                run.new_version(now, same_name);
            } else {
                run.fresh(now, &needed_by);
                if now[0].source.kind != Kind::Local {
                    run.new_host(now[0], &base_hosts);
                    if let Some(other) = lookalike(&skeletons, found.0) {
                        lookalikes.push((now[0], other));
                    }
                    if let Some(wanted) = &head.wanted {
                        let asked = wanted.contains(found.0) || needed_by.contains_key(found.0);
                        if !asked {
                            unneeded.push(now[0]);
                        }
                    }
                }
            }
        }
    }
    run.contradictions(&base.contradictions, &head.contradictions);
    run.mass_moves(base);
    for (pkg, other) in lookalikes {
        run.add(
            Check::Lookalike,
            Severity::Look,
            pkg,
            format!("new, and its name looks like {other}"),
            String::new(),
            other,
        );
    }
    run.new_hosts();
    run.unneeded(&unneeded);
    run.settings(base, head);
    run.oddities(&base.oddities, &head.oddities);
    run.finish(base, head)
}

#[expect(clippy::struct_excessive_bools, reason = "what the two states hold")]
struct Run<'a> {
    file: &'a str,
    findings: Vec<Finding>,
    moves: Vec<Move<'a>>,
    flagged: BTreeSet<String>,
    not_compared: BTreeMap<(String, String), usize>,
    unrecorded: usize,
    explained: BTreeSet<String>,
    explained_moves: Vec<String>,
    sources_changed: bool,
    new_hosts: BTreeMap<String, Vec<&'a Pkg>>,
    with_hashes: usize,
    algo_changes: Vec<(&'a Pkg, String, String)>,
    checksum_names: BTreeSet<String>,
    base_names: BTreeSet<String>,
    declared: BTreeMap<String, String>,
    changed_specs: Vec<String>,
    new_specs: Vec<String>,
    old_specs: Vec<String>,
    sources_old: String,
    sources_new: String,
    expects_hashes: bool,
    hashed_hosts: BTreeSet<String>,
    unhashed_hosts: BTreeSet<String>,
    base_ids: BTreeSet<String>,
    named_specs: BTreeMap<String, String>,
    replaced_specs: BTreeMap<String, String>,
    strong_file: bool,
    sources_all: String,
    base_file_hosts: BTreeSet<String>,
    base_file_http: bool,
    base_http: bool,
}

impl<'a> Run<'a> {
    /// A source that moved is explained when the manifest changed what it
    /// asks for, or where it looks.
    fn explain(&mut self, base: &Lock, head: &Lock) {
        let (Some(before), Some(after)) = (&base.declared, &head.declared) else {
            return;
        };
        let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
        for name in names {
            if before.get(name) == after.get(name) {
                continue;
            }
            if name == crate::manifest::SOURCES {
                self.sources_changed = true;
                self.sources_old = before
                    .get(name)
                    .map_or_else(String::new, |t| t.to_lowercase());
                self.sources_new = after
                    .get(name)
                    .map_or_else(String::new, |t| t.to_lowercase());
            } else {
                if let Some(spec) = before.get(name)
                    && self.old_specs.len() < MAX_SPECS
                {
                    self.old_specs.push(spec.to_lowercase());
                    self.replaced_specs
                        .insert(name.to_lowercase(), spec.to_lowercase());
                }
                self.explained.insert(name.clone());
                for spec in [before.get(name), after.get(name)].into_iter().flatten() {
                    if self.changed_specs.len() < MAX_SPECS {
                        self.changed_specs.push(spec.to_lowercase());
                    }
                }
                if let Some(spec) = after.get(name)
                    && self.new_specs.len() < MAX_SPECS
                {
                    self.new_specs.push(spec.to_lowercase());
                    self.named_specs
                        .insert(name.to_lowercase(), spec.to_lowercase());
                }
            }
        }
    }

    fn new_host(&mut self, pkg: &'a Pkg, known: &BTreeSet<&str>) {
        if known.is_empty()
            || !matches!(pkg.source.kind, Kind::Registry | Kind::Archive | Kind::Git)
            || if pkg.source.kind == Kind::Git {
                self.base_ids.contains(&pkg.source.id)
            } else {
                known.contains(crate::url::canonical_host(&pkg.source.host))
            }
            || self.source_stands(pkg)
            || self.index_named(pkg)
        {
            return;
        }
        self.new_hosts
            .entry(pkg.source.describe())
            .or_default()
            .push(pkg);
    }

    fn add(
        &mut self,
        check: Check,
        severity: Severity,
        pkg: &Pkg,
        message: String,
        before: String,
        after: String,
    ) {
        self.flagged.insert(pkg.name.clone());
        self.findings.push(Finding {
            check,
            severity,
            file: self.file.to_owned(),
            package: pkg.name.clone(),
            version: pkg.version.clone(),
            line: pkg.line,
            message,
            before,
            after,
            accepted: None,
        });
    }

    fn internal(&mut self, now: &[&Pkg], before: &Earlier<'_>) {
        for pkg in now {
            let Some(why) = &pkg.inconsistent else {
                continue;
            };
            if before.inconsistent.contains(why.as_str()) {
                continue;
            }
            self.add(
                Check::Mismatch,
                Severity::Strong,
                pkg,
                why.clone(),
                String::new(),
                why.clone(),
            );
        }
    }

    fn two_hashes(&mut self, now: &[&Pkg]) {
        let mut seen: BTreeMap<(&str, &str), (&str, &Pkg)> = BTreeMap::new();
        let mut found = None;
        for pkg in now.iter().filter(|pkg| !pkg.variants) {
            for hash in &pkg.hashes {
                let entry = seen
                    .entry((&hash.algo, &pkg.source.id))
                    .or_insert((&hash.hex, pkg));
                if entry.0 != hash.hex {
                    found = Some((
                        *pkg,
                        entry
                            .1
                            .hashes
                            .iter()
                            .find(|old| old.algo == hash.algo)
                            .map(super::model::Hash::short),
                        hash.short(),
                    ));
                }
            }
        }
        if let Some((pkg, old, new)) = found {
            let old = old.unwrap_or_default();
            self.add(
                Check::ChecksumChanged,
                Severity::Strong,
                pkg,
                format!("two checksums for one version: {old} and {new}"),
                old,
                new,
            );
        }
    }

    fn fresh(&mut self, now: &[&'a Pkg], needed_by: &BTreeMap<String, Vec<String>>) {
        let pkg = now[0];
        if now.iter().any(|pkg| pkg.scripts == Tri::Yes) {
            let by = needed_by
                .get(&pkg.name)
                .map_or_default(|list| list.join(", "));
            let tail = if by.is_empty() {
                String::new()
            } else {
                format!(", needed by: {by}")
            };
            self.add(
                Check::InstallScript,
                Severity::Look,
                pkg,
                format!("new, runs a script at installation{tail}"),
                String::new(),
                "new".into(),
            );
        }
        if now.iter().any(|pkg| pkg.plugin) {
            self.add(
                Check::Plugin,
                Severity::Look,
                pkg,
                "new, runs code inside the package manager".into(),
                String::new(),
                "new".into(),
            );
        }
        self.fresh_source(now, false);
        self.weaker(now, None);
    }

    /// Checks that apply to every package that is new, or new in this version:
    /// plain http, no checksum where the rest has one, files from another host.
    fn fresh_source(&mut self, now: &[&'a Pkg], earlier_proven: bool) {
        for pkg in now {
            if pkg.source.plain_http && !self.base_http {
                self.add(
                    Check::Insecure,
                    Severity::Strong,
                    pkg,
                    format!(
                        "new, and fetched over plain http from {}",
                        pkg.source.describe()
                    ),
                    String::new(),
                    pkg.source.describe(),
                );
            }
            let wants = self.needs_hash(pkg)
                || (earlier_proven
                    && self.expects_hashes
                    && !pkg.hash_optional
                    && matches!(
                        pkg.source.kind,
                        Kind::Registry | Kind::Archive | Kind::Unrecorded
                    ));
            let partly = !pkg.files.is_empty() && pkg.files.iter().any(|file| file.hash.is_none());
            if wants && (!pkg.proven() || partly) {
                self.checksum_names.insert(pkg.name.clone());
                self.add(
                    Check::ChecksumRemoved,
                    Severity::Strong,
                    pkg,
                    "new, and it has no checksum while the others have one".into(),
                    String::new(),
                    "none".into(),
                );
            }
            self.file_hosts(pkg, &pkg.files.iter().collect::<Vec<_>>());
        }
    }

    fn needs_hash(&self, pkg: &Pkg) -> bool {
        self.expects_hashes
            && !pkg.hash_optional
            && matches!(pkg.source.kind, Kind::Registry | Kind::Archive)
            && !self.hashed_hosts.is_empty()
            && !self
                .unhashed_hosts
                .contains(crate::url::canonical_host(&pkg.source.host))
    }

    /// The entry of this package changed and names an index or a registry
    /// that stands in the project file, in a place that did not change.
    fn index_named(&self, pkg: &Pkg) -> bool {
        let marker = marker(&pkg.source);
        !marker.is_empty()
            && self.sources_all.contains(&marker)
            && self.named_specs.get(&pkg.name).is_some_and(|spec| {
                ["index", "registry", "source"]
                    .iter()
                    .any(|word| spec.contains(word))
            })
    }

    /// The entry names a registry or index whose address is kept somewhere
    /// else, as for Cargo.
    fn registry_named_elsewhere(&self, pkg: &Pkg) -> bool {
        self.named_specs
            .get(&pkg.name)
            .is_some_and(|spec| spec.contains("registry"))
            && !self.sources_all.contains(&marker(&pkg.source))
    }

    /// The new source stands in the manifest: its address, repository or
    /// index. A changed range of versions says nothing about a server.
    fn source_stands(&self, pkg: &Pkg) -> bool {
        if pkg.source.kind == Kind::Local {
            let words = ["path", "file:", "link:", "workspace", "portal:"];
            return self
                .new_specs
                .iter()
                .chain(std::iter::once(&self.sources_new))
                .any(|spec| words.iter().any(|word| spec.contains(word)));
        }
        let marker = marker(&pkg.source);
        !marker.is_empty()
            && (self.new_specs.iter().any(|spec| spec.contains(&marker))
                || self.sources_new.contains(&marker))
    }

    /// The manifest asked for the new source, or the old one stood in it and
    /// went away.
    fn source_asked(&self, pkg: &Pkg, earlier: &Earlier<'_>) -> bool {
        if self.source_stands(pkg) || self.index_named(pkg) {
            return true;
        }
        let usual = usual_source(pkg);
        if !usual && !self.base_ids.contains(&pkg.source.id) {
            return false;
        }
        if usual && self.entry_dropped(pkg, earlier) {
            return true;
        }
        earlier.recorded.iter().any(|old| {
            let marker = marker(&old.source);
            old.source.kind != Kind::Local
                && !marker.is_empty()
                && (self.old_specs.iter().any(|spec| spec.contains(&marker))
                    || self.sources_old.contains(&marker))
                && !(self.new_specs.iter().any(|spec| spec.contains(&marker))
                    || self.sources_new.contains(&marker))
        })
    }

    /// The entry of the project file for this name named a registry or a
    /// local path that it does not name any more.
    fn entry_dropped(&self, pkg: &Pkg, earlier: &Earlier<'_>) -> bool {
        let name = crate::manifest::key(&pkg.name);
        let Some(was) = self.replaced_specs.get(&name) else {
            return false;
        };
        let now = self.named_specs.get(&name).map_or("", String::as_str);
        let dropped = |words: &[&str]| {
            words
                .iter()
                .any(|word| was.contains(word) && !now.contains(word))
        };
        earlier.recorded.iter().any(|old| match old.source.kind {
            Kind::Registry => !usual_source(old) && dropped(&["registry", "index", "source"]),
            Kind::Local => {
                dropped(&["path", "file:", "link:", "workspace", "portal:"])
                    || (self.sources_old.contains("path") && !self.sources_new.contains("path"))
            }
            _ => false,
        })
    }

    /// A new entry with only a weaker kind of checksum than was there.
    fn weaker(&mut self, now: &[&'a Pkg], earlier: Option<u8>) {
        let pkg = now[0];
        let best = now.iter().map(|pkg| pkg.strength()).max().unwrap_or(0);
        let was_strong = earlier.map_or(self.strong_file, |strength| strength == 2);
        if best == 1 && was_strong && pkg.source.kind != Kind::Local {
            self.add(
                Check::ChecksumChanged,
                Severity::Look,
                pkg,
                "has only a weaker kind of checksum".into(),
                "strong".into(),
                "weaker".into(),
            );
        }
    }

    fn file_hosts(&mut self, pkg: &'a Pkg, files: &[&crate::model::FileHash]) {
        for file in files {
            if file.plain_http && !self.base_file_http {
                self.add(
                    Check::Insecure,
                    Severity::Strong,
                    pkg,
                    format!(
                        "the file {} is fetched over plain http from {}",
                        file.name, file.host
                    ),
                    String::new(),
                    file.host.clone(),
                );
                break;
            }
        }
        if self.base_file_hosts.is_empty() {
            return;
        }
        for file in files {
            let host = crate::url::canonical_host(&file.host);
            let asked = host == crate::url::canonical_host(&pkg.source.host)
                && (self.source_stands(pkg) || self.index_named(pkg));
            if !host.is_empty() && !self.base_file_hosts.contains(host) && !asked {
                self.new_hosts.entry(host.to_owned()).or_default().push(pkg);
                break;
            }
        }
    }

    fn new_version(&mut self, now: &[&'a Pkg], same_name: &Earlier<'_>) {
        let pkg = now[0];
        if same_name.versions.contains(pkg.version.as_str()) {
            self.add(
                Check::PatchChanged,
                Severity::Look,
                pkg,
                "the patch applied to this version changed, so its contents did".into(),
                String::new(),
                pkg.patch.clone().unwrap_or_default(),
            );
            return;
        }
        self.moved(now, same_name, true);
        self.fresh_source(now, same_name.strength > 0);
        self.weaker(now, Some(same_name.strength));
        if older_than_all(&pkg.version, &same_name.versions) {
            self.add(
                Check::Downgrade,
                Severity::Look,
                pkg,
                "an older version than any that was there before".into(),
                String::new(),
                pkg.version.clone(),
            );
        }
        if now.iter().any(|pkg| pkg.scripts == Tri::Yes) && same_name.all_scripts_off {
            self.add(
                Check::InstallScript,
                Severity::Look,
                pkg,
                "now runs a script at installation, the earlier version did not".into(),
                "none".into(),
                "script".into(),
            );
        }
        if now.iter().any(|pkg| pkg.plugin) && !same_name.plugin {
            self.add(
                Check::Plugin,
                Severity::Look,
                pkg,
                "now runs code inside the package manager, the earlier version did not".into(),
                "none".into(),
                "plugin".into(),
            );
        }
    }

    fn moved(&mut self, now: &[&'a Pkg], earlier: &Earlier<'_>, version_changed: bool) {
        let from: std::rc::Rc<str> = {
            let mut names: Vec<String> = earlier
                .recorded
                .iter()
                .take(3)
                .map(|old| old.source.describe())
                .collect();
            if earlier.recorded.len() > 3 {
                names.push(format!("{} more", earlier.recorded.len() - 3));
            }
            names.join(" and ").into()
        };
        let mut seen = BTreeSet::new();
        for pkg in now {
            if pkg.source.kind == Kind::Unrecorded {
                self.unrecorded += 1;
                continue;
            }
            if pkg.source.plain_http && !earlier.plain_http && !version_changed {
                self.add(
                    Check::Insecure,
                    Severity::Strong,
                    pkg,
                    format!("now fetched over plain http from {}", pkg.source.describe()),
                    String::new(),
                    pkg.source.describe(),
                );
            }
            if earlier.ids.is_empty() || earlier.ids.contains(pkg.source.id.as_str()) {
                continue;
            }
            if !seen.insert(pkg.source.id.clone()) {
                continue;
            }
            if !self.source_asked(pkg, earlier) && self.registry_named_elsewhere(pkg) {
                self.add(
                    Check::SourceMoved,
                    Severity::Look,
                    pkg,
                    format!(
                        "now from {}, was {}; the project file names a registry for it, and its address is not there",
                        pkg.source.describe(),
                        from
                    ),
                    from.to_string(),
                    pkg.source.describe(),
                );
                continue;
            }
            if self.source_asked(pkg, earlier) {
                if pkg.source.kind == Kind::Local && earlier.strength > 0 {
                    self.add(
                        Check::SourceMoved,
                        Severity::Look,
                        pkg,
                        format!(
                            "now from a local path, was {from}; the project file asks for it, and no checksum is kept there"
                        ),
                        from.to_string(),
                        pkg.source.describe(),
                    );
                    continue;
                }
                self.explained_moves.push(format!(
                    "{} {} now from {}, was {} (the manifest asks for it)",
                    pkg.name,
                    pkg.version,
                    pkg.source.describe(),
                    from
                ));
                continue;
            }
            let same_host = earlier.hosts.contains(pkg.source.host.as_str())
                && matches!(pkg.source.kind, Kind::Git | Kind::Archive)
                && earlier.only_kind == Some(pkg.source.kind)
                && !earlier.mixed_kinds;
            let same_commit = pkg
                .commit
                .as_deref()
                .is_some_and(|commit| earlier.commits.contains(commit));
            let owner_only = same_host && (version_changed || same_commit);
            self.moves.push(Move {
                pkg,
                from: std::rc::Rc::clone(&from),
                to: pkg.source.describe(),
                look: pkg.source.kind == Kind::Local
                    || owner_only
                    || (earlier.only_kind == Some(Kind::Local) && usual_source(pkg)),
            });
        }
    }

    fn same_version(&mut self, now: &[&'a Pkg], before: &Earlier<'_>) {
        self.moved(now, before, false);
        let pkg = now[0];
        self.checksums(now, before);
        self.commits(now, before);
        self.files(now, before);
        self.dependencies(now, before);
        if now.iter().any(|pkg| pkg.scripts == Tri::Yes) && before.all_scripts_off {
            self.add(
                Check::InstallScript,
                Severity::Strong,
                pkg,
                "same version, now runs a script at installation".into(),
                "none".into(),
                "script".into(),
            );
        }
        if now.iter().any(|pkg| pkg.plugin) && !before.plugin {
            self.add(
                Check::Plugin,
                Severity::Strong,
                pkg,
                "same version, now runs code inside the package manager".into(),
                "none".into(),
                "plugin".into(),
            );
        }
    }

    /// The dependencies of a published version cannot change. A new package
    /// that only a changed entry asks for is how one is brought in.
    fn dependencies(&mut self, now: &[&Pkg], before: &Earlier<'_>) {
        if now[0].source.kind == Kind::Local || now[0].source.kind == Kind::Git {
            return;
        }
        let mut added: BTreeSet<&str> = BTreeSet::new();
        for name in now.iter().flat_map(|pkg| &pkg.requires) {
            if !before.requires.contains(name.as_str()) && !self.base_names.contains(name) {
                added.insert(name);
            }
        }
        if added.is_empty() {
            return;
        }
        let list: Vec<&str> = added.iter().take(3).copied().collect();
        self.add(
            Check::Dependencies,
            Severity::Look,
            now[0],
            format!(
                "same version, and now it needs a package that is new: {}",
                list.join(", ")
            ),
            String::new(),
            added.iter().copied().collect::<Vec<_>>().join(","),
        );
    }

    fn checksums(&mut self, now: &[&'a Pkg], before: &Earlier<'_>) {
        let pkg = now[0];
        if !before.first_by_algo.is_empty() {
            let lost = now.iter().find(|pkg| {
                pkg.hashes.is_empty()
                    && !pkg.hash_optional
                    && ((self.expects_hashes
                        && !matches!(pkg.source.kind, Kind::Local | Kind::Git)
                        && before.placed.contains_key(pkg.place.as_str()))
                        || (self.expects_hashes
                            && matches!(pkg.source.kind, Kind::Registry | Kind::Archive)
                            && !before.places.contains(pkg.place.as_str())))
            });
            if let Some(pkg) = lost {
                let was = before
                    .placed
                    .get(pkg.place.as_str())
                    .map(|(hash, _)| *hash)
                    .or(before.first_hash)
                    .map_or_default(crate::model::Hash::short);
                self.checksum_names.insert(pkg.name.clone());
                self.add(
                    Check::ChecksumRemoved,
                    Severity::Strong,
                    pkg,
                    format!("same version, the checksum {was} is gone"),
                    was,
                    "none".into(),
                );
                return;
            }
        }
        let mut comparable = false;
        let mut new_best: Option<&crate::model::Hash> = None;
        let mut reported = false;
        for hash in now.iter().flat_map(|pkg| &pkg.hashes) {
            if new_best.is_none_or(|best| rank(&hash.algo) > rank(&best.algo)) {
                new_best = Some(hash);
            }
            let Some(known) = before.hashes.get(hash.algo.as_str()) else {
                continue;
            };
            comparable = true;
            if !known.contains(hash.hex.as_str()) && !reported {
                reported = true;
                let was = before
                    .first_by_algo
                    .get(hash.algo.as_str())
                    .map_or_default(|first| first.short());
                self.checksum_names.insert(pkg.name.clone());
                self.add(
                    Check::ChecksumChanged,
                    Severity::Strong,
                    pkg,
                    format!("same version, other checksum: {was} -> {}", hash.short()),
                    was,
                    format!("{}:{}", hash.algo, hash.hex),
                );
            }
        }
        let left = now.iter().map(|pkg| pkg.strength()).max().unwrap_or(0);
        let fetched = now
            .iter()
            .all(|pkg| matches!(pkg.source.kind, Kind::Registry | Kind::Archive));
        // Files that went away altogether are said with the files.
        let files_gone = !before.files.is_empty() && now.iter().all(|pkg| pkg.files.is_empty());
        if !reported
            && !pkg.hash_optional
            && fetched
            && !files_gone
            && before.strength == 2
            && left < 2
        {
            let algorithm_change = !comparable && left > 0 && !before.first_by_algo.is_empty();
            if !algorithm_change {
                self.checksum_names.insert(pkg.name.clone());
                self.add(
                    Check::ChecksumRemoved,
                    Severity::Strong,
                    pkg,
                    "same version, the strong checksum or full commit is gone".into(),
                    "strong".into(),
                    if left == 0 { "none" } else { "weaker" }.into(),
                );
            }
        }
        let old_best = before
            .first_by_algo
            .values()
            .max_by_key(|hash| rank(&hash.algo))
            .copied();
        if let (Some(old), Some(new)) = (old_best, new_best) {
            self.with_hashes += 1;
            if !comparable {
                self.checksum_names.insert(pkg.name.clone());
                self.algo_changes
                    .push((pkg, old.algo.clone(), new.algo.clone()));
            }
        }
    }

    fn commits(&mut self, now: &[&Pkg], before: &Earlier<'_>) {
        if before.commits.is_empty() {
            return;
        }
        for pkg in now {
            let Some(commit) = pkg.commit.as_deref() else {
                continue;
            };
            if before.commits.contains(commit) {
                continue;
            }
            if pkg.pin == Pin::Moving && !self.revision_asked(pkg, commit) {
                self.explained_moves.push(format!(
                    "{} {} now at {}, a branch",
                    pkg.name,
                    pkg.version,
                    short(commit)
                ));
                continue;
            }
            if self.revision_asked(pkg, commit) {
                self.explained_moves.push(format!(
                    "{} {} now at {}, the manifest asks for that revision",
                    pkg.name,
                    pkg.version,
                    short(commit)
                ));
                return;
            }
            let was = short(before.commits.iter().next().copied().unwrap_or(""));
            let severity = if pkg.pin == Pin::Fixed {
                Severity::Strong
            } else {
                Severity::Look
            };
            self.add(
                Check::CommitChanged,
                severity,
                pkg,
                format!("same version, other commit: {was} -> {}", short(commit)),
                was,
                commit.to_owned(),
            );
            return;
        }
    }

    /// The manifest changed what it asks for from the repository that this
    /// package comes from: all the packages of that repository follow.
    fn repository_asked(&self, pkg: &Pkg) -> bool {
        let path = repository_path(pkg);
        pkg.source.kind == Kind::Git
            && !path.is_empty()
            && self.changed_specs.iter().any(|spec| spec.contains(path))
    }

    /// The project file raised the revision itself: its entry for this name
    /// changed in this comparison, and names no other revision than this one.
    fn revision_asked(&self, pkg: &Pkg, commit: &str) -> bool {
        let name = crate::manifest::key(&pkg.name);
        let specs: Vec<&String> = if self.explained.contains(&name) {
            self.declared.get(&name).into_iter().collect()
        } else if self.repository_asked(pkg) {
            self.new_specs
                .iter()
                .filter(|spec| spec.contains(repository_path(pkg)))
                .collect()
        } else {
            return false;
        };
        let ids: Vec<&str> = specs
            .iter()
            .flat_map(|spec| spec.split(|c: char| !c.is_ascii_alphanumeric()))
            .filter(|word| word.len() >= 7 && word.chars().all(|c| c.is_ascii_hexdigit()))
            .collect();
        ids.is_empty()
            || ids
                .iter()
                .any(|id| commit.starts_with(&id.to_ascii_lowercase()))
    }

    fn files(&mut self, now: &[&'a Pkg], before: &Earlier<'_>) {
        let pkg = now[0];
        if before.files.is_empty() {
            return;
        }
        if now.iter().all(|pkg| pkg.files.is_empty()) {
            if now
                .iter()
                .all(|pkg| pkg.source.kind == Kind::Git && pkg.strength() == 2)
            {
                return;
            }
            self.add(
                Check::ChecksumRemoved,
                Severity::Strong,
                pkg,
                "same version, and all its files are gone from the entry".into(),
                String::new(),
                "none".into(),
            );
            return;
        }
        let mut added = Vec::new();
        let mut added_files = Vec::new();
        for file in now.iter().flat_map(|pkg| &pkg.files) {
            match before.files.get(file.name.as_str()) {
                None => {
                    added.push(file.name.clone());
                    added_files.push(file);
                }
                Some(Some(was)) => match &file.hash {
                    Some(hash) if hash != *was => self.add(
                        Check::FileChanged,
                        Severity::Strong,
                        pkg,
                        format!(
                            "same file {}, other checksum: {} -> {}",
                            file.name,
                            was.short(),
                            hash.short()
                        ),
                        was.short(),
                        format!("{} {}:{}", file.name, hash.algo, hash.hex),
                    ),
                    Some(_) => {}
                    None => self.add(
                        Check::ChecksumRemoved,
                        Severity::Strong,
                        pkg,
                        format!("same file {}, and its checksum is gone", file.name),
                        was.short(),
                        file.name.clone(),
                    ),
                },
                Some(None) => {}
            }
        }
        if !added.is_empty() {
            let count = added.len();
            let shown: Vec<String> = added.iter().take(3).cloned().collect();
            let more = if count > 3 {
                format!(" and {} more", count - 3)
            } else {
                String::new()
            };
            self.add(
                Check::FileAdded,
                Severity::Look,
                pkg,
                format!(
                    "{count} new file{} under an old version: {}{more}",
                    if count == 1 { "" } else { "s" },
                    shown.join(", ")
                ),
                String::new(),
                added.join(","),
            );
            self.file_hosts(pkg, &added_files);
        }
    }

    fn contradictions(
        &mut self,
        base: &[(String, String, u32, String)],
        head: &[(String, String, u32, String)],
    ) {
        for (name, version, line, why) in head {
            if base
                .iter()
                .any(|(n, v, _, w)| n == name && v == version && w == why)
            {
                continue;
            }
            self.flagged.insert(name.clone());
            self.findings.push(Finding {
                check: Check::Mismatch,
                severity: Severity::Strong,
                file: self.file.to_owned(),
                package: name.clone(),
                version: version.clone(),
                line: *line,
                message: why.clone(),
                before: String::new(),
                after: why.clone(),
                accepted: None,
            });
        }
    }

    fn mass_moves(&mut self, base: &Lock) {
        let mut by_pair: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
        for (index, found) in self.moves.iter().enumerate() {
            let from = found.from.to_string();
            by_pair
                .entry((from, found.to.clone()))
                .or_default()
                .push(index);
        }
        let mut sizes: BTreeMap<String, usize> = BTreeMap::new();
        for pkg in base.pkgs.iter().filter(|pkg| !pkg.own) {
            *sizes.entry(pkg.source.describe()).or_default() += 1;
        }
        let mut grouped = BTreeSet::new();
        for ((from, to), indexes) in &by_pair {
            let same: Vec<usize> = indexes
                .iter()
                .copied()
                .filter(|index| !self.checksum_names.contains(&self.moves[*index].pkg.name))
                .collect();
            let had = sizes.get(from).copied().unwrap_or(0).max(1);
            if same.len() >= MASS_MOVE_LEAST && same.len() * 5 >= had * 4 {
                grouped.extend(same.iter().copied());
                let first = self.moves[same[0]].pkg;
                let message = format!(
                    "{} packages moved from {from} to {to}, every checksum the same",
                    same.len()
                );
                self.findings.push(Finding {
                    check: Check::SourceMovedMany,
                    severity: Severity::Look,
                    file: self.file.to_owned(),
                    package: format!("{} packages", same.len()),
                    version: String::new(),
                    line: first.line,
                    message,
                    before: from.clone(),
                    after: to.clone(),
                    accepted: None,
                });
                for index in &same {
                    self.flagged.insert(self.moves[*index].pkg.name.clone());
                }
            }
        }
        let moves = std::mem::take(&mut self.moves);
        for (index, found) in moves.iter().enumerate() {
            if grouped.contains(&index) {
                continue;
            }
            let severity = if found.look {
                Severity::Look
            } else {
                Severity::Strong
            };
            let from = found.from.to_string();
            self.add(
                Check::SourceMoved,
                severity,
                found.pkg,
                format!("now from {}, was {from}", found.to),
                from,
                found.to.clone(),
            );
        }
    }

    fn new_hosts(&mut self) {
        let hosts = std::mem::take(&mut self.new_hosts);
        for (host, found) in hosts {
            let mut names: Vec<&str> = found.iter().map(|pkg| pkg.name.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            let count = names.len();
            let shown: Vec<&str> = names.iter().take(3).copied().collect();
            let more = if count > 3 {
                format!(" and {} more", count - 3)
            } else {
                String::new()
            };
            let first = found[0];
            for name in &names {
                self.flagged.insert((*name).to_owned());
            }
            self.findings.push(Finding {
                check: Check::NewHost,
                severity: Severity::Look,
                file: self.file.to_owned(),
                package: names.join(", "),
                version: String::new(),
                line: first.line,
                message: format!("{count} new package{} from {host}, which nothing else in this file uses: {}{more}", if count == 1 { "" } else { "s" }, shown.join(", ")),
                before: String::new(),
                after: host,
                accepted: None,
            });
        }
    }

    fn unneeded(&mut self, found: &[&Pkg]) {
        if found.is_empty() {
            return;
        }
        let mut names: Vec<String> = found.iter().map(|pkg| pkg.name.clone()).collect();
        names.sort();
        names.dedup();
        let count = names.len();
        let shown: Vec<String> = names.iter().take(5).cloned().collect();
        let more = if count > 5 {
            format!(" and {} more", count - 5)
        } else {
            String::new()
        };
        let first = found[0];
        for name in &names {
            self.flagged.insert(name.clone());
        }
        self.findings.push(Finding {
            check: Check::Unneeded,
            severity: Severity::Look,
            file: self.file.to_owned(),
            package: names.join(", "),
            version: String::new(),
            line: first.line,
            message: format!(
                "{count} new package{} that nothing asks for: {}{more}",
                if count == 1 { "" } else { "s" },
                shown.join(", ")
            ),
            before: String::new(),
            after: names.join(","),
            accepted: None,
        });
    }

    fn settings(&mut self, base: &Lock, head: &Lock) {
        let old: BTreeMap<&str, &str> = base
            .settings
            .iter()
            .map(|(key, value, _)| (key.as_str(), value.as_str()))
            .collect();
        let new: BTreeMap<&str, (&str, u32)> = head
            .settings
            .iter()
            .map(|(key, value, line)| (key.as_str(), (value.as_str(), *line)))
            .collect();
        let keys: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
        for key in keys {
            let was = old.get(key).copied();
            let now = new.get(key).map(|(value, _)| *value);
            if was == now {
                continue;
            }
            let line = new.get(key).map_or(0, |(_, line)| *line);
            self.findings.push(Finding {
                check: Check::SettingChanged,
                severity: Severity::Look,
                file: self.file.to_owned(),
                package: key.to_owned(),
                version: String::new(),
                line,
                message: match (was, now) {
                    (None, _) => format!("{key} was added"),
                    (_, None) => format!("{key} was removed"),
                    _ => format!("{key} changed"),
                },
                before: was.unwrap_or_default().to_owned(),
                after: now.unwrap_or_default().to_owned(),
                accepted: None,
            });
        }
    }

    fn oddities(&mut self, base: &[Oddity], head: &[Oddity]) {
        let mut known: BTreeMap<&str, usize> = BTreeMap::new();
        for item in base {
            *known.entry(item.what.as_str()).or_default() += 1;
        }
        for item in head {
            let seen = known.entry(item.what.as_str()).or_default();
            if *seen > 0 {
                *seen -= 1;
                continue;
            }
            self.findings.push(Finding {
                check: Check::Ambiguous,
                severity: Severity::Strong,
                file: self.file.to_owned(),
                package: String::new(),
                version: String::new(),
                line: item.line,
                message: format!(
                    "{} appears, a package manager may read it another way than this program",
                    item.what
                ),
                before: String::new(),
                after: item.what.clone(),
                accepted: None,
            });
        }
    }

    /// Another kind of checksum for every package, and none weaker, is the
    /// file as a whole that was made again. For some packages only, or a
    /// weaker one, it is a way to switch the comparison off.
    fn algorithms(&mut self) {
        let changes = std::mem::take(&mut self.algo_changes);
        if changes.is_empty() {
            return;
        }
        let whole = changes.len() == self.with_hashes
            && changes.iter().all(|(_, from, to)| rank(to) >= rank(from));
        if whole {
            let mut pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
            for (_, from, to) in &changes {
                *pairs.entry((from.clone(), to.clone())).or_default() += 1;
            }
            self.not_compared = pairs;
            return;
        }
        for (pkg, from, to) in changes {
            let how = if rank(&to) < rank(&from) {
                "a weaker"
            } else {
                "another"
            };
            self.add(
                Check::ChecksumChanged,
                Severity::Strong,
                pkg,
                format!("same version, and {how} kind of checksum: {from} -> {to}"),
                from,
                to.clone(),
            );
        }
    }

    fn finish(mut self, base: &Lock, head: &Lock) -> Outcome {
        self.algorithms();
        let mut ordinary = Vec::new();
        let old = versions(base);
        let new = versions(head);
        let names: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
        for name in names {
            let before = old.get(name).cloned().unwrap_or_default();
            let after = new.get(name).cloned().unwrap_or_default();
            if before == after || self.flagged.contains(name) {
                continue;
            }
            let mut line = describe(name, &before, &after);
            if self.explained.contains(&crate::manifest::key(name)) {
                line.push_str(" (the manifest changed too)");
            }
            ordinary.push(line);
        }
        ordinary.append(&mut self.explained_moves);
        let mut blind = Vec::new();
        for ((from, to), count) in &self.not_compared {
            blind.push(format!(
                "{count} checksums not compared, the algorithm changed from {from} to {to}"
            ));
        }
        if self.unrecorded > 0 {
            blind.push(format!(
                "{} packages no longer record an address, so their source was not compared",
                self.unrecorded
            ));
        }
        self.findings.sort_by(|a, b| {
            b.severity
                .cmp(&a.severity)
                .then(a.check.cmp(&b.check))
                .then(a.package.cmp(&b.package))
                .then(a.version.cmp(&b.version))
        });
        Outcome {
            findings: self.findings,
            ordinary,
            blind,
        }
    }
}

fn versions(lock: &Lock) -> BTreeMap<&str, BTreeSet<String>> {
    let mut map: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for pkg in lock.pkgs.iter().filter(|pkg| !pkg.own) {
        map.entry(&pkg.name)
            .or_default()
            .insert(pkg.version.clone());
    }
    map
}

fn describe(name: &str, before: &BTreeSet<String>, after: &BTreeSet<String>) -> String {
    let join = |set: &BTreeSet<String>| set.iter().cloned().collect::<Vec<_>>().join(", ");
    match (before.is_empty(), after.is_empty()) {
        (true, _) => format!("{name} added {}", join(after)),
        (_, true) => format!("{name} removed {}", join(before)),
        _ => format!("{name} {} -> {}", join(before), join(after)),
    }
}

fn needed_by(lock: &Lock) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for pkg in &lock.pkgs {
        for name in &pkg.requires {
            map.entry(name.clone())
                .or_default()
                .insert(pkg.name.clone());
        }
    }
    map.into_iter()
        .map(|(name, by)| {
            let mut list: Vec<String> = by.into_iter().take(3).collect();
            list.sort();
            (name, list)
        })
        .collect()
}

fn skeleton(name: &str) -> String {
    let lower = name.to_lowercase().replace("rn", "m").replace("vv", "w");
    lower
        .chars()
        .map(|c| match c {
            '1' | 'i' => 'l',
            '0' => 'o',
            other => other,
        })
        .collect()
}

fn skeletons(base: &Lock, head: &Lock) -> BTreeMap<String, BTreeSet<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for pkg in base.pkgs.iter().chain(&head.pkgs) {
        map.entry(skeleton(&pkg.name))
            .or_default()
            .insert(pkg.name.clone());
    }
    map
}

fn lookalike(skeletons: &BTreeMap<String, BTreeSet<String>>, name: &str) -> Option<String> {
    skeletons
        .get(&skeleton(name))?
        .iter()
        .find(|other| other.as_str() != name)
        .cloned()
}

/// How strong a checksum is. Checksums of Yarn are made with a cache key and
/// are of the strongest kind.
fn rank(algo: &str) -> u8 {
    match algo {
        "sha512" => 5,
        "sha384" => 4,
        "sha256" => 3,
        "sha1" => 1,
        other if other.starts_with("yarn") => 5,
        _ => 0,
    }
}

/// Version numbers like 1.2.3, compared as numbers. Other forms are never
/// called older.
fn older_than_all(version: &str, versions: &BTreeSet<&str>) -> bool {
    fn numbers(text: &str) -> Option<Vec<u64>> {
        let core = text.split(['-', '+']).next()?;
        core.split('.').map(|part| part.parse().ok()).collect()
    }
    let Some(mine) = numbers(version) else {
        return false;
    };
    !versions.is_empty()
        && versions.iter().all(|other| {
            numbers(other).is_some_and(|other| {
                let width = mine.len().max(other.len());
                let pad = |list: &[u64]| -> Vec<u64> {
                    let mut list = list.to_vec();
                    list.resize(width, 0);
                    list
                };
                pad(&mine) < pad(&other)
            })
        })
}

/// What of a source stands in a manifest that asks for it.
/// The registry a format takes packages from when nothing else is said. For
/// Composer that is the repository that carries the name of the package.
fn usual_source(pkg: &Pkg) -> bool {
    match pkg.source.kind {
        Kind::Registry => matches!(
            pkg.source.id.as_str(),
            "registry.npmjs.org" | "pypi.org" | "crates.io"
        ),
        Kind::Archive => pkg.source.id == format!("github.com/{}", pkg.name),
        _ => false,
    }
}

fn marker(source: &crate::model::Source) -> String {
    match source.kind {
        Kind::Git | Kind::Archive => source
            .id
            .split_once('/')
            .map_or_else(|| source.host.clone(), |(_, path)| path.to_owned()),
        Kind::Registry => source.id.clone(),
        Kind::Local | Kind::Unrecorded => String::new(),
    }
}

fn repository_path(pkg: &Pkg) -> &str {
    pkg.source.id.split_once('/').map_or("", |(_, path)| path)
}
