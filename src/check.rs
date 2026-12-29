//! Reads both states of every lock file that changed and judges them.

use std::collections::BTreeSet;

use crate::accept::{self, ACCEPT_FILE, Entry};
use crate::compare::compare;
use crate::error::Unreadable;
use crate::finding::{Accepted, Check, Finding, Severity};
use crate::format::{self, cargo, composer, npm, pnpm, python, yarn};
use crate::model::{Format, Lock};
use crate::source::{Fetch, Listing, MAX_FILE, Side};
use crate::value::Value;
use crate::{json, manifest, tomlv, yaml};

const MAX_LOCK_FILES: usize = 5000;
const MAX_TOML: usize = 12 * 1024 * 1024;

pub(crate) struct Report {
    pub(crate) base: String,
    pub(crate) head: String,
    pub(crate) files: Vec<FileReport>,
    pub(crate) unchanged: usize,
    pub(crate) skipped: Vec<String>,
    pub(crate) notes: Vec<String>,
    pub(crate) today: String,
}

pub(crate) struct FileReport {
    pub(crate) path: String,
    pub(crate) format: Option<Format>,
    pub(crate) outcome: Outcome,
    pub(crate) blind: Vec<String>,
    /// What was not read, so that the answer is about part of the file.
    pub(crate) unread: Vec<String>,
}

pub(crate) enum Outcome {
    Compared {
        findings: Vec<Finding>,
        ordinary: Vec<String>,
    },
    New {
        packages: usize,
        findings: Vec<Finding>,
    },
    Removed {
        packages: usize,
    },
    Unreadable(Vec<(&'static str, Unreadable)>),
    Failed(String),
}

impl Report {
    pub(crate) fn findings(&self) -> impl Iterator<Item = &Finding> {
        self.files.iter().flat_map(|file| match &file.outcome {
            Outcome::Compared { findings, .. } | Outcome::New { findings, .. } => {
                findings.as_slice()
            }
            _ => &[],
        })
    }

    pub(crate) fn count(&self, severity: Severity) -> usize {
        self.findings()
            .filter(|finding| finding.severity == severity && finding.accepted.is_none())
            .count()
    }

    pub(crate) fn ordinary(&self) -> usize {
        self.files
            .iter()
            .map(|file| match &file.outcome {
                Outcome::Compared { ordinary, .. } => ordinary.len(),
                _ => 0,
            })
            .sum()
    }

    pub(crate) fn unknown_format(&self) -> bool {
        self.files.iter().any(|file| {
            matches!(&file.outcome, Outcome::Unreadable(list) if list.iter().any(|(_, error)| matches!(error, Unreadable::Unknown { .. })))
        })
    }

    pub(crate) fn partial(&self) -> bool {
        self.files.iter().any(|file| !file.unread.is_empty())
    }

    pub(crate) fn over_limit(&self) -> bool {
        self.files.iter().any(|file| {
            matches!(&file.outcome, Outcome::Unreadable(list) if list.iter().any(|(_, error)| matches!(error, Unreadable::Limit { .. })))
        })
    }

    pub(crate) fn broken(&self) -> bool {
        self.files.iter().any(|file| match &file.outcome {
            Outcome::Unreadable(list) => list
                .iter()
                .any(|(_, error)| matches!(error, Unreadable::Broken { .. })),
            Outcome::Failed(_) => true,
            _ => false,
        })
    }
}

pub(crate) struct Setup {
    pub(crate) base: Side,
    pub(crate) head: Side,
    pub(crate) base_label: String,
    pub(crate) head_label: String,
    pub(crate) accept_file: Option<std::path::PathBuf>,
    pub(crate) only: Vec<String>,
    pub(crate) today: String,
    pub(crate) listing: Listing,
}

pub(crate) fn judge(setup: &Setup) -> Result<Report, String> {
    let mut paths: BTreeSet<String> = setup.base.lock_files().into_iter().collect();
    paths.extend(setup.head.lock_files());
    let mut skipped = setup.listing.skipped.clone();
    if !setup.only.is_empty() {
        let only: Vec<&str> = setup
            .only
            .iter()
            .map(|path| path.strip_prefix("./").unwrap_or(path))
            .collect();
        for wanted in &only {
            if !paths.contains(*wanted) {
                return Err(format!(
                    "{wanted} is no lock file on either side, so nothing was looked at"
                ));
            }
        }
        paths.retain(|path| only.contains(&path.as_str()));
    }
    if paths.len() > MAX_LOCK_FILES {
        skipped.push(format!(
            "{} lock files found, only the first {MAX_LOCK_FILES} were looked at",
            paths.len()
        ));
    }
    let (accepts, accept_bytes) = load_accepts(setup)?;
    let mut files = Vec::new();
    let mut unchanged = 0;
    for path in paths.iter().take(MAX_LOCK_FILES) {
        let before = setup.base.object(path);
        let after = setup.head.object(path);
        if before.is_some() && before == after {
            unchanged += 1;
            continue;
        }
        match file_report(setup, path) {
            Some(report) => files.push(report),
            None => unchanged += 1,
        }
    }
    pair_moved(setup, &mut files);
    let mut notes = Vec::new();
    apply_accepts(&mut files, &accepts, &setup.today, &mut notes);
    accept_changed(setup, accept_bytes.as_deref(), &mut files);
    Ok(Report {
        base: setup.base_label.clone(),
        head: setup.head_label.clone(),
        files,
        unchanged,
        skipped,
        notes,
        today: setup.today.clone(),
    })
}

/// A lock file that goes away while another of the same kind appears in the
/// same change is one that was moved: compare the two. Git's own rename
/// information and the contents say which belongs to which; when that is not
/// certain, every candidate is compared and the answer says so.
fn pair_moved(setup: &Setup, files: &mut Vec<FileReport>) {
    let kind = |path: &str| format::format_of(path.rsplit('/').next().unwrap_or(path), "");
    let removed: Vec<usize> = (0..files.len())
        .filter(|at| matches!(files[*at].outcome, Outcome::Removed { .. }))
        .collect();
    if removed.is_empty() {
        return;
    }
    let renames = setup.base.renames(&setup.head);
    let mut taken = Vec::new();
    let mut extra = Vec::new();
    for gone in &removed {
        let gone = *gone;
        let Some(kind_gone) = kind(&files[gone].path) else {
            continue;
        };
        let candidates: Vec<usize> = (0..files.len())
            .filter(|at| {
                matches!(files[*at].outcome, Outcome::New { .. })
                    && kind(&files[*at].path) == Some(kind_gone)
            })
            .collect();
        if candidates.is_empty() {
            continue;
        }
        let base_path = files[gone].path.clone();
        let rivals = removed
            .iter()
            .filter(|at| kind(&files[**at].path) == Some(kind_gone))
            .count();
        let mut scored: Vec<(usize, usize)> = candidates
            .iter()
            .map(|at| {
                let shared = if removed.len() * candidates.len() > 400 {
                    0
                } else {
                    overlap(setup, &base_path, &files[*at].path)
                };
                (shared, *at)
            })
            .collect();
        scored.sort_by(|a, b| b.cmp(a));
        let hinted = scored.iter().find(|(_, at)| {
            renames
                .iter()
                .any(|(from, to)| *from == base_path && *to == files[*at].path)
        });
        let best = scored[0];
        let sure = match hinted {
            Some(hint) => hint.1 == best.1 && scored.get(1).is_none_or(|next| next.0 < best.0),
            None => candidates.len() == 1 && rivals == 1,
        };
        let chosen: Vec<usize> = if sure {
            vec![best.1]
        } else {
            scored.iter().take(4).map(|(_, at)| *at).collect()
        };
        let mut first = true;
        for at in chosen {
            let head_path = files[at].path.clone();
            let Some(mut report) = file_report_pair(setup, &base_path, &head_path) else {
                continue;
            };
            report.blind.push(format!(
                "the lock file moved from {base_path} to {head_path}"
            ));
            if !sure {
                report.unread.push(format!(
                    "{base_path} could have moved to {head_path} or to another lock file: every pair was compared, none is certain"
                ));
            }
            if first && !taken.contains(&at) {
                files[at] = report;
                taken.push(at);
            } else {
                extra.push(report);
            }
            first = false;
        }
        taken.push(gone);
    }
    taken.sort_unstable();
    taken.dedup();
    for at in taken.into_iter().rev() {
        if matches!(files[at].outcome, Outcome::Removed { .. }) {
            files.remove(at);
        }
    }
    files.extend(extra);
}

/// How many distinct lines two lock files share.
fn overlap(setup: &Setup, base_path: &str, head_path: &str) -> usize {
    let (Fetch::Found(old), Fetch::Found(new)) =
        (setup.base.read(base_path), setup.head.read(head_path))
    else {
        return 0;
    };
    let lines = |bytes: &[u8]| -> BTreeSet<String> {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(|line| line.trim().to_owned())
            .filter(|line| line.len() > 2)
            .collect()
    };
    lines(&old).intersection(&lines(&new)).count()
}

fn load_accepts(setup: &Setup) -> Result<(Vec<Entry>, Option<Vec<u8>>), String> {
    let bytes = match &setup.accept_file {
        Some(path) => match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                return Err(format!(
                    "cannot read the accept file {}: {error}",
                    path.display()
                ));
            }
        },
        None => match setup.base.read(ACCEPT_FILE) {
            Fetch::Found(bytes) => Some(bytes),
            Fetch::Missing => None,
            Fetch::Failed(why) | Fetch::TooBig(why) => return Err(why),
        },
    };
    let Some(bytes) = bytes else {
        return Ok((Vec::new(), None));
    };
    let text =
        String::from_utf8(bytes.clone()).map_err(|_| format!("{ACCEPT_FILE} is not UTF-8"))?;
    let entries =
        accept::parse(&text).map_err(|why| format!("{ACCEPT_FILE} on the base: {why}"))?;
    Ok((entries, Some(bytes)))
}

fn apply_accepts(
    files: &mut [FileReport],
    accepts: &[Entry],
    today: &str,
    notes: &mut Vec<String>,
) {
    let now = accept::days(today).unwrap_or(0);
    let mut used = vec![false; accepts.len()];
    let mut by_key: std::collections::HashMap<
        (String, String, String, String, String),
        Vec<usize>,
    > = std::collections::HashMap::new();
    for (index, entry) in accepts.iter().enumerate() {
        by_key
            .entry((
                entry.file.clone(),
                entry.check.id().to_owned(),
                entry.package.clone(),
                entry.version.clone(),
                entry.after.clone(),
            ))
            .or_default()
            .push(index);
    }
    for file in files.iter_mut() {
        let (Outcome::Compared { findings, .. } | Outcome::New { findings, .. }) =
            &mut file.outcome
        else {
            continue;
        };
        for finding in findings.iter_mut() {
            let Some(matching) = by_key.get(&finding.key()) else {
                continue;
            };
            for &index in matching {
                let entry = &accepts[index];
                used[index] = true;
                if accept::days(&entry.until).is_some_and(|until| until >= now) {
                    finding.accepted = Some(Accepted {
                        reason: entry.reason.clone(),
                        until: entry.until.clone(),
                    });
                } else {
                    notes.push(format!(
                        "accepted until {} for {} {} in {} has ended, so the finding counts again",
                        entry.until, entry.package, entry.version, entry.file
                    ));
                }
            }
        }
    }
    for (entry, used) in accepts.iter().zip(used) {
        if !used {
            notes.push(format!(
                "accepted finding {} for {} in {} matches nothing in this change",
                entry.check, entry.package, entry.file
            ));
        }
    }
}

fn accept_changed(setup: &Setup, base_bytes: Option<&[u8]>, files: &mut Vec<FileReport>) {
    if setup.accept_file.is_some() {
        return;
    }
    let head_bytes = match setup.head.read(ACCEPT_FILE) {
        Fetch::Found(bytes) => Some(bytes),
        _ => None,
    };
    if head_bytes.as_deref() == base_bytes {
        return;
    }
    files.push(FileReport {
        path: ACCEPT_FILE.to_owned(),
        format: None,
        outcome: Outcome::Compared {
            findings: vec![Finding {
                check: Check::AcceptChanged,
                severity: Severity::Look,
                file: ACCEPT_FILE.to_owned(),
                package: String::new(),
                version: String::new(),
                line: 0,
                message: "this change edits the list of accepted findings, only the list on the base counts".into(),
                before: String::new(),
                after: String::new(),
                accepted: None,
            }],
            ordinary: Vec::new(),
        },
        blind: Vec::new(),
        unread: Vec::new(),
    });
}

struct Read {
    format: Format,
    lock: Lock,
}

fn file_report(setup: &Setup, path: &str) -> Option<FileReport> {
    file_report_pair(setup, path, path)
}

#[expect(
    clippy::too_many_lines,
    reason = "every outcome of reading the two sides"
)]
fn file_report_pair(setup: &Setup, base_path: &str, path: &str) -> Option<FileReport> {
    let before = setup.base.read(base_path);
    let after = setup.head.read(path);
    if let (Fetch::Found(old), Fetch::Found(new)) = (&before, &after)
        && old == new
    {
        return None;
    }
    for (label, fetch) in [("base", &before), ("head", &after)] {
        if let Fetch::TooBig(why) = fetch {
            return Some(FileReport {
                path: path.to_owned(),
                format: None,
                outcome: Outcome::Unreadable(vec![(label, Unreadable::limit(why.clone()))]),
                blind: Vec::new(),
                unread: Vec::new(),
            });
        }
    }
    let failed = |label: &str, fetch: &Fetch| match fetch {
        Fetch::Failed(why) => Some(format!("{label}: {why}")),
        _ => None,
    };
    if let Some(why) = failed("base", &before).or_else(|| failed("head", &after)) {
        return Some(FileReport {
            path: path.to_owned(),
            format: None,
            outcome: Outcome::Failed(why),
            blind: Vec::new(),
            unread: Vec::new(),
        });
    }
    let old = match &before {
        Fetch::Found(bytes) => Some(read_lock(&setup.base, base_path, bytes)),
        _ => None,
    };
    let new = match &after {
        Fetch::Found(bytes) => Some(read_lock(&setup.head, path, bytes)),
        _ => None,
    };
    let format = new
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .or_else(|| old.as_ref().and_then(|result| result.as_ref().ok()))
        .map(|read| read.format);
    let outcome = match (old, new) {
        (Some(Ok(old)), Some(Ok(new))) => {
            let result = compare(path, &old.lock, &new.lock);
            return Some(FileReport {
                path: path.to_owned(),
                format,
                unread: unread_of(&old.lock, &new.lock),
                blind: merge_blind(&new.lock, result.blind),
                outcome: Outcome::Compared {
                    findings: result.findings,
                    ordinary: result.ordinary,
                },
            });
        }
        (None, Some(Ok(new))) => {
            let empty = Lock::default();
            let findings = compare(path, &empty, &new.lock)
                .findings
                .into_iter()
                .filter(|finding| matches!(finding.check, Check::Ambiguous | Check::Mismatch))
                .collect();
            return Some(FileReport {
                path: path.to_owned(),
                format,
                unread: unread_of(&Lock::default(), &new.lock),
                blind: merge_blind(
                    &new.lock,
                    vec!["a new lock file: its packages have nothing to be compared with".into()],
                ),
                outcome: Outcome::New {
                    packages: new.lock.pkgs.len(),
                    findings,
                },
            });
        }
        (Some(Ok(old)), None) => Outcome::Removed {
            packages: old.lock.pkgs.len(),
        },
        (None, None) => Outcome::Failed("the file is on neither side".into()),
        (old, new) => {
            let mut errors = Vec::new();
            if let Some(Err(error)) = old {
                errors.push(("base", error));
            }
            if let Some(Err(error)) = new {
                errors.push(("head", error));
            }
            Outcome::Unreadable(errors)
        }
    };
    Some(FileReport {
        path: path.to_owned(),
        format,
        outcome,
        blind: Vec::new(),
        unread: Vec::new(),
    })
}

fn unread_of(base: &Lock, head: &Lock) -> Vec<String> {
    let mut out = Vec::new();
    for (label, lock) in [("base", base), ("head", head)] {
        for item in &lock.unread {
            out.push(format!("{label}: {item}"));
        }
        for item in &lock.oddities {
            out.push(format!("{label}: {} at line {}", item.what, item.line));
        }
    }
    out.truncate(20);
    out
}

fn merge_blind(lock: &Lock, mut more: Vec<String>) -> Vec<String> {
    let mut all = lock.blind.clone();
    all.append(&mut more);
    all
}

enum Manifest {
    Found(Value),
    Missing,
    Unreadable(String),
}

fn manifest_of(side: &Side, lock_path: &str, name: &str) -> Manifest {
    let directory = lock_path
        .rsplit_once('/')
        .map_or("", |(directory, _)| directory);
    let path = if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    };
    let bytes = match side.read(&path) {
        Fetch::Found(bytes) => bytes,
        Fetch::Missing => return Manifest::Missing,
        Fetch::Failed(why) | Fetch::TooBig(why) => return Manifest::Unreadable(why),
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Manifest::Unreadable(format!("{path} is not UTF-8"));
    };
    let is_toml = std::path::Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"));
    let tree = if is_toml {
        tomlv::parse(&text)
    } else {
        json::parse(&text)
    };
    match tree {
        Ok(tree) => Manifest::Found(tree.root),
        Err(_) => Manifest::Unreadable(format!("{path} is not valid")),
    }
}

/// The `Cargo.toml` of the members of a workspace ask for dependencies too.
fn add_members(side: &Side, lock_path: &str, lock: &mut Lock) {
    let directory = lock_path
        .rsplit_once('/')
        .map_or("", |(directory, _)| directory);
    let root = if directory.is_empty() {
        "Cargo.toml".to_owned()
    } else {
        format!("{directory}/Cargo.toml")
    };
    let Some(declared) = lock.declared.as_mut() else {
        return;
    };
    let mut unread = 0_usize;
    for member in side
        .named_below(directory, "Cargo.toml")
        .into_iter()
        .filter(|path| *path != root)
        .take(200)
    {
        let tree = match side.read(&member) {
            Fetch::Found(bytes) => String::from_utf8(bytes)
                .ok()
                .and_then(|text| tomlv::parse(&text).ok()),
            _ => None,
        };
        let Some(tree) = tree else {
            unread += 1;
            continue;
        };
        for (name, spec) in manifest::declared(Format::Cargo, &tree.root) {
            let slot = declared.entry(name).or_default();
            if !slot.is_empty() {
                slot.push_str(" | ");
            }
            slot.push_str(&spec);
        }
    }
    if unread > 0 {
        lock.blind.push(format!(
            "{unread} manifests of workspace members could not be read, so revisions and sources that they ask for were not known"
        ));
    }
}

fn read_lock(side: &Side, path: &str, bytes: &[u8]) -> Result<Read, Unreadable> {
    if let Some(name) = format::unsupported(path) {
        return Err(Unreadable::unknown(format!(
            "{name} is a lock file that this program does not support"
        )));
    }
    if bytes.len() as u64 > MAX_FILE {
        return Err(Unreadable::limit("larger than the limit of 64 MiB"));
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(Unreadable::broken_somewhere("not UTF-8 text"));
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if bytes.contains(&0) {
        return Err(Unreadable::broken_somewhere("a zero byte in the text"));
    }
    for (index, line) in text.lines().enumerate() {
        if line.starts_with("<<<<<<< ")
            || line.starts_with(">>>>>>> ")
            || line == "======="
            || line == "<<<<<<<"
            || line == ">>>>>>>"
        {
            return Err(Unreadable::broken(
                "a merge conflict is left in the file",
                u32::try_from(index + 1).unwrap_or(u32::MAX),
            ));
        }
    }
    let Some(kind) = format::format_of(path, text) else {
        return Err(Unreadable::unknown(
            "not a lock file name this program knows",
        ));
    };
    if matches!(
        kind,
        Format::Poetry | Format::Uv | Format::Pylock | Format::Cargo
    ) && bytes.len() > MAX_TOML
    {
        return Err(Unreadable::limit(
            "larger than the limit of 12 MiB for TOML",
        ));
    }
    let (manifest, unreadable) = match manifest_of(side, path, manifest::file_name(kind)) {
        Manifest::Found(value) => (Some(value), None),
        Manifest::Missing => (None, None),
        Manifest::Unreadable(why) => (None, Some(why)),
    };
    let manifest = manifest.as_ref();
    let mut lock = match kind {
        Format::Npm => npm::parse(&json::parse(text)?, manifest)?,
        Format::Composer => composer::parse(&json::parse(text)?, manifest)?,
        Format::Pnpm => pnpm::parse(&yaml::parse(text)?)?,
        Format::YarnClassic => yarn::parse_classic(text, manifest)?,
        Format::YarnBerry => yarn::parse_berry(&yaml::parse(text)?)?,
        Format::Poetry => python::parse_poetry(&tomlv::parse(text)?, manifest)?,
        Format::Pylock => python::parse_pylock(&tomlv::parse(text)?, manifest)?,
        Format::Uv => python::parse_uv(&tomlv::parse(text)?)?,
        Format::Cargo => cargo::parse(&tomlv::parse(text)?)?,
    };
    lock.declared = manifest.map(|manifest| manifest::declared(kind, manifest));
    if kind == Format::Cargo {
        add_members(side, path, &mut lock);
    }
    if let Some(why) = unreadable {
        lock.blind.retain(|item| !item.contains("beside it"));
        lock.blind.push(format!(
            "the manifest could not be read ({why}): packages that nothing needs, and moves that the manifest explains, were not judged"
        ));
    }
    Ok(Read { format: kind, lock })
}
