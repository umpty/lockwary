//! The table of `docs/brief.md`, "Where a package comes from", run cell by
//! cell for every format on generated files.

use std::fmt::Write as _;

use crate::compare::compare;
use crate::finding::Severity;
use crate::format::{cargo, composer, npm, pnpm, python, yarn};
use crate::model::{Format, Lock};
use crate::{json, manifest, tomlv, yaml};

const BRIEF: &str = include_str!("../docs/brief.md");
const COMMIT: &str = "1111111111111111111111111111111111111111";
const LISTED: [&str; 2] = ["listed.example.test", "second.example.test"];
const UNLISTED: [&str; 2] = ["other.example.test", "third.example.test"];

const FORMATS: [Format; 9] = [
    Format::Npm,
    Format::Pnpm,
    Format::YarnClassic,
    Format::YarnBerry,
    Format::Composer,
    Format::Poetry,
    Format::Uv,
    Format::Pylock,
    Format::Cargo,
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Registry,
    Listed(usize),
    Unlisted(usize),
    /// A git repository, by its owner and name.
    Commit(&'static str),
    Branch(&'static str),
    Local,
}

impl Place {
    fn is_git(self) -> bool {
        matches!(self, Place::Commit(_) | Place::Branch(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Proof {
    Strong,
    Weak,
    None,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    name: &'static str,
    version: &'static str,
    place: Place,
    proof: Proof,
    /// The name of a package it needs.
    needs: Option<&'static str>,
}

struct Cell {
    before: String,
    column: String,
    proof: String,
    named: Option<String>,
    unnamed: Option<String>,
}

fn cells() -> Vec<Cell> {
    let mut out = Vec::new();
    let mut proof = String::new();
    let mut columns: Vec<String> = Vec::new();
    let section = BRIEF
        .split("## Where a package comes from")
        .nth(1)
        .expect("the section");
    for line in section.lines() {
        if let Some(name) = line.strip_prefix("**Checksum ") {
            name.trim_end_matches('*').clone_into(&mut proof);
            continue;
        }
        let Some(row) = line.strip_prefix('|') else {
            continue;
        };
        let parts: Vec<&str> = row
            .trim_end_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if parts[0].starts_with("before") {
            columns = parts[1..].iter().map(|part| (*part).to_owned()).collect();
            continue;
        }
        if parts[0].starts_with("---") {
            continue;
        }
        for (column, text) in columns.iter().zip(&parts[1..]) {
            if *text == "-" {
                continue;
            }
            let verdict = |part: &str| part.trim()[..1].to_owned();
            let (named, unnamed) = match text.split_once('/') {
                Some((one, two)) => (Some(verdict(one)), Some(verdict(two))),
                None if column == "unlisted" => (None, Some(verdict(text))),
                None => (Some(verdict(text)), Some(verdict(text))),
            };
            out.push(Cell {
                before: parts[0].to_owned(),
                column: column.clone(),
                proof: proof.clone(),
                named,
                unnamed,
            });
        }
    }
    out
}

fn place_before(name: &str) -> Option<Place> {
    Some(match name {
        "registry" => Place::Registry,
        "listed" => Place::Listed(0),
        "unlisted" => Place::Unlisted(0),
        "commit" => Place::Commit("acme/subject"),
        "branch" => Place::Branch("acme/branchy"),
        "local" => Place::Local,
        _ => return None,
    })
}

fn place_after(column: &str, before: Option<Place>) -> Option<Place> {
    Some(match (column, before) {
        ("same version" | "new version", _) => before?,
        ("registry", _) => Place::Registry,
        ("listed", Some(Place::Listed(_))) => Place::Listed(1),
        ("listed", _) => Place::Listed(0),
        ("unlisted", Some(Place::Unlisted(_))) => Place::Unlisted(1),
        ("unlisted", _) => Place::Unlisted(0),
        ("commit", Some(Place::Commit(_))) => Place::Commit("acme/other"),
        ("commit", _) => Place::Commit("acme/subject"),
        ("branch", Some(Place::Branch(_))) => Place::Branch("acme/other"),
        ("branch", _) => Place::Branch("acme/branchy"),
        ("local", _) => Place::Local,
        _ => return None,
    })
}

/// Why a format cannot have a cell, as `docs/brief.md` says it.
fn cannot(format: Format, place: Option<Place>, proof: Proof) -> bool {
    let Some(place) = place else {
        return false;
    };
    let no_branch = matches!(
        format,
        Format::Npm
            | Format::Pnpm
            | Format::YarnClassic
            | Format::YarnBerry
            | Format::Poetry
            | Format::Pylock
    );
    let no_weak = matches!(format, Format::YarnBerry | Format::Cargo);
    (no_branch && matches!(place, Place::Branch(_)))
        || (no_weak && proof == Proof::Weak)
        || (format == Format::Composer && place == Place::Registry && proof == Proof::None)
}

fn letter(version: &str) -> char {
    if version.starts_with('1') { 'a' } else { 'b' }
}

fn hex(version: &str, length: usize) -> String {
    letter(version).to_string().repeat(length)
}

fn sri(version: &str) -> String {
    format!(
        "sha512-{}==",
        letter(version).to_ascii_uppercase().to_string().repeat(86)
    )
}

fn weak_sri(version: &str) -> String {
    format!(
        "sha1-{}=",
        letter(version).to_ascii_uppercase().to_string().repeat(27)
    )
}

fn server(place: Place, usual: &str) -> String {
    match place {
        Place::Listed(n) => LISTED[n].to_owned(),
        Place::Unlisted(n) => UNLISTED[n].to_owned(),
        _ => usual.to_owned(),
    }
}

fn npm_address(entry: &Entry) -> String {
    let host = server(entry.place, "registry.npmjs.org");
    format!(
        "https://{host}/{0}/-/{0}-{1}.tgz",
        entry.name, entry.version
    )
}

fn integrity(entry: &Entry) -> Option<String> {
    if entry.place.is_git() || entry.place == Place::Local {
        return None;
    }
    match entry.proof {
        Proof::Strong => Some(sri(entry.version)),
        Proof::Weak => Some(weak_sri(entry.version)),
        Proof::None => None,
    }
}

fn npm_lock(entries: &[Entry]) -> String {
    let names: Vec<String> = entries
        .iter()
        .map(|entry| format!("\"{}\": \"*\"", entry.name))
        .collect();
    let mut out = format!(
        "{{\"lockfileVersion\": 3, \"packages\": {{\"\": {{\"dependencies\": {{{}}}}}",
        names.join(", ")
    );
    for entry in entries {
        _ = write!(
            out,
            ",\n\"node_modules/{}\": {{\"version\": \"{}\"",
            entry.name, entry.version
        );
        match entry.place {
            Place::Local => _ = write!(out, ", \"resolved\": \"../subject\", \"link\": true"),
            Place::Commit(repo) | Place::Branch(repo) => {
                _ = write!(
                    out,
                    ", \"resolved\": \"git+ssh://git@github.com/{repo}.git#{COMMIT}\""
                );
            }
            _ => _ = write!(out, ", \"resolved\": \"{}\"", npm_address(entry)),
        }
        if let Some(text) = integrity(entry) {
            _ = write!(out, ", \"integrity\": \"{text}\"");
        }
        if let Some(needs) = entry.needs {
            _ = write!(out, ", \"dependencies\": {{\"{needs}\": \"*\"}}");
        }
        out.push('}');
    }
    out.push_str("}}\n");
    out
}

fn pnpm_lock(entries: &[Entry]) -> String {
    let mut out = String::from("lockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n");
    for entry in entries {
        _ = write!(
            out,
            "      {}:\n        specifier: '*'\n        version: {}\n",
            entry.name, entry.version
        );
    }
    out.push_str("packages:\n");
    for entry in entries {
        _ = writeln!(out, "  {}@{}:", entry.name, entry.version);
        let mut parts = Vec::new();
        match entry.place {
            Place::Local => {
                parts.push("directory: ../subject".to_owned());
                parts.push("type: directory".to_owned());
            }
            Place::Commit(repo) | Place::Branch(repo) => {
                parts.push("type: git".to_owned());
                parts.push(format!("repo: 'https://github.com/{repo}.git'"));
                parts.push(format!("commit: '{COMMIT}'"));
            }
            place => {
                if let Some(text) = integrity(entry) {
                    parts.push(format!("integrity: {text}"));
                }
                if place != Place::Registry || entry.proof == Proof::None {
                    parts.push(format!("tarball: '{}'", npm_address(entry)));
                }
            }
        }
        _ = writeln!(out, "    resolution: {{{}}}", parts.join(", "));
    }
    out.push_str("snapshots:\n");
    for entry in entries {
        match entry.needs {
            Some(needs) => {
                let version = entries
                    .iter()
                    .find(|other| other.name == needs)
                    .map_or("1.0.0", |other| other.version);
                _ = write!(
                    out,
                    "  {}@{}:\n    dependencies:\n      {needs}: {version}\n",
                    entry.name, entry.version
                );
            }
            None => _ = writeln!(out, "  {}@{}: {{}}", entry.name, entry.version),
        }
    }
    out
}

fn yarn_lock(entries: &[Entry]) -> String {
    let mut out = String::from("# yarn lockfile v1\n\n");
    for entry in entries {
        let name = entry.name;
        let descriptor = match entry.place {
            Place::Local => format!("{name}@file:../subject"),
            _ => format!("{name}@*"),
        };
        _ = write!(
            out,
            "\n\"{descriptor}\":\n  version \"{}\"\n",
            entry.version
        );
        match entry.place {
            Place::Local => {}
            Place::Commit(repo) | Place::Branch(repo) => {
                _ = writeln!(
                    out,
                    "  resolved \"git+https://github.com/{repo}.git#{COMMIT}\""
                );
            }
            _ => {
                let sha1 = if entry.proof == Proof::None {
                    String::new()
                } else {
                    format!("#{}", hex(entry.version, 40))
                };
                _ = writeln!(out, "  resolved \"{}{sha1}\"", npm_address(entry));
                if entry.proof == Proof::Strong {
                    _ = writeln!(out, "  integrity {}", sri(entry.version));
                }
            }
        }
        if let Some(needs) = entry.needs {
            _ = write!(out, "  dependencies:\n    {needs} \"*\"\n");
        }
    }
    out
}

fn berry_lock(entries: &[Entry]) -> String {
    let mut out = String::from(
        "__metadata:\n  version: 8\n  cacheKey: 10c0\n\n\"demo@workspace:.\":\n  version: 0.0.0-use.local\n  resolution: \"demo@workspace:.\"\n  dependencies:\n",
    );
    for entry in entries {
        _ = writeln!(out, "    {}: \"*\"", entry.name);
    }
    out.push_str("  languageName: unknown\n  linkType: soft\n");
    for entry in entries {
        let (name, version) = (entry.name, entry.version);
        let resolution = match entry.place {
            Place::Registry => format!("{name}@npm:{version}"),
            Place::Listed(_) | Place::Unlisted(_) => {
                let host = server(entry.place, "");
                format!("{name}@npm:{version}::__archiveUrl=https%3A%2F%2F{host}%2F{name}.tgz")
            }
            Place::Commit(repo) | Place::Branch(repo) => {
                format!("{name}@https://github.com/{repo}.git#commit={COMMIT}")
            }
            Place::Local => format!("{name}@portal:../subject"),
        };
        _ = write!(
            out,
            "\n\"{name}@{version}\":\n  version: {version}\n  resolution: \"{resolution}\"\n"
        );
        if let Some(needs) = entry.needs {
            _ = write!(out, "  dependencies:\n    {needs}: \"*\"\n");
        }
        if entry.proof == Proof::Strong && !entry.place.is_git() && entry.place != Place::Local {
            _ = writeln!(out, "  checksum: 10c0/{}", hex(version, 128));
        }
        out.push_str("  languageName: node\n  linkType: hard\n");
    }
    out
}

fn composer_lock(entries: &[Entry]) -> String {
    let mut packages = Vec::new();
    for entry in entries {
        let name = entry.name;
        let reference = hex(entry.version, 40);
        let shasum = if entry.proof == Proof::Weak {
            hex(entry.version, 40)
        } else {
            String::new()
        };
        let mut version = entry.version.to_owned();
        let referenced = entry.proof == Proof::Strong;
        let quoted = if referenced {
            format!("\"reference\": \"{reference}\", ")
        } else {
            String::new()
        };
        let repository = match entry.place {
            Place::Registry => Some(format!("acme/{name}")),
            Place::Commit(repo) => Some(repo.replace("acme/", "forker/")),
            Place::Branch(repo) => {
                version = "dev-main".into();
                Some(repo.replace("acme/", "forker/"))
            }
            _ => None,
        };
        let parts = match (repository, entry.place) {
            (Some(repo), _) => {
                let tail = if referenced {
                    format!("/{reference}")
                } else {
                    String::new()
                };
                format!(
                    "\"source\": {{\"type\": \"git\", \"url\": \"https://github.com/{repo}.git\", {quoted}\"x\": 1}}, \"dist\": {{\"type\": \"zip\", \"url\": \"https://api.github.com/repos/{repo}/zipball{tail}\", {quoted}\"shasum\": \"{shasum}\"}}"
                )
            }
            (None, Place::Local) => {
                "\"dist\": {\"type\": \"path\", \"url\": \"../subject\"}".to_owned()
            }
            (None, place) => {
                let host = server(place, "");
                format!(
                    "\"dist\": {{\"type\": \"zip\", \"url\": \"https://{host}/dist/{name}.zip\", {quoted}\"shasum\": \"{shasum}\"}}"
                )
            }
        };
        let needs = entry.needs.map_or_else(String::new, |needs| {
            format!(", \"require\": {{\"acme/{needs}\": \"*\"}}")
        });
        packages.push(format!(
            "{{\"name\": \"acme/{name}\", \"version\": \"{version}\", {parts}{needs}}}"
        ));
    }
    format!(
        "{{\"content-hash\": \"x\", \"packages\": [{}], \"packages-dev\": []}}\n",
        packages.join(",\n")
    )
}

fn python_hash(entry: &Entry) -> Option<String> {
    match entry.proof {
        Proof::Strong => Some(format!("sha256:{}", hex(entry.version, 64))),
        Proof::Weak => Some(format!("sha1:{}", hex(entry.version, 40))),
        Proof::None => None,
    }
}

fn python_address(entry: &Entry) -> String {
    let host = server(entry.place, "files.pythonhosted.org");
    format!(
        "https://{host}/packages/{}-{}.tar.gz",
        entry.name, entry.version
    )
}

fn poetry_lock(entries: &[Entry]) -> String {
    let mut out = String::new();
    for entry in entries {
        let (name, version) = (entry.name, entry.version);
        _ = write!(
            out,
            "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n"
        );
        let file = match (entry.place, python_hash(entry)) {
            (Place::Commit(_) | Place::Branch(_) | Place::Local, _) => String::new(),
            (_, Some(hash)) => {
                format!("{{file = \"{name}-{version}.tar.gz\", hash = \"{hash}\"}}")
            }
            (_, None) => format!("{{file = \"{name}-{version}.tar.gz\"}}"),
        };
        _ = writeln!(out, "files = [{file}]");
        if let Some(needs) = entry.needs {
            _ = write!(out, "[package.dependencies]\n{needs} = \"*\"\n");
        }
        match entry.place {
            Place::Registry => {}
            Place::Listed(_) | Place::Unlisted(_) => {
                let host = server(entry.place, "");
                _ = write!(
                    out,
                    "[package.source]\ntype = \"legacy\"\nurl = \"https://{host}/simple\"\nreference = \"x\"\n"
                );
            }
            Place::Commit(repo) | Place::Branch(repo) => {
                _ = write!(
                    out,
                    "[package.source]\ntype = \"git\"\nurl = \"https://github.com/{repo}.git\"\nreference = \"v1\"\nresolved_reference = \"{COMMIT}\"\n"
                );
            }
            Place::Local => {
                out.push_str("[package.source]\ntype = \"directory\"\nurl = \"../subject\"\n");
            }
        }
        out.push('\n');
    }
    out.push_str("[metadata]\nlock-version = \"2.0\"\ncontent-hash = \"x\"\n");
    out
}

fn uv_lock(entries: &[Entry]) -> String {
    let mut out = String::from(
        "version = 1\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\nsource = { virtual = \".\" }\ndependencies = [",
    );
    for entry in entries {
        _ = write!(out, "{{ name = \"{}\" }},", entry.name);
    }
    out.push_str("]\n");
    for entry in entries {
        _ = write!(
            out,
            "\n[[package]]\nname = \"{}\"\nversion = \"{}\"\n",
            entry.name, entry.version
        );
        if let Some(needs) = entry.needs {
            _ = writeln!(out, "dependencies = [{{ name = \"{needs}\" }}]");
        }
        match entry.place {
            Place::Commit(repo) => {
                _ = writeln!(
                    out,
                    "source = {{ git = \"https://github.com/{repo}?rev={COMMIT}#{COMMIT}\" }}"
                );
            }
            Place::Branch(repo) => {
                _ = writeln!(
                    out,
                    "source = {{ git = \"https://github.com/{repo}?branch=main#{COMMIT}\" }}"
                );
            }
            Place::Local => out.push_str("source = { directory = \"../subject\" }\n"),
            place => {
                let host = server(place, "pypi.org");
                let hash = python_hash(entry)
                    .map_or_else(String::new, |hash| format!(", hash = \"{hash}\""));
                _ = write!(
                    out,
                    "source = {{ registry = \"https://{host}/simple\" }}\nsdist = {{ url = \"{}\"{hash} }}\n",
                    python_address(entry)
                );
            }
        }
    }
    out
}

fn pylock_lock(entries: &[Entry]) -> String {
    let mut out = String::from("lock-version = \"1.0\"\ncreated-by = \"x\"\n");
    for entry in entries {
        _ = write!(
            out,
            "\n[[packages]]\nname = \"{}\"\nversion = \"{}\"\n",
            entry.name, entry.version
        );
        if let Some(needs) = entry.needs {
            _ = writeln!(out, "dependencies = [{{ name = \"{needs}\" }}]");
        }
        match entry.place {
            Place::Commit(repo) | Place::Branch(repo) => {
                _ = writeln!(
                    out,
                    "vcs = {{ type = \"git\", url = \"https://github.com/{repo}\", commit-id = \"{COMMIT}\" }}"
                );
            }
            Place::Local => out.push_str("directory = { path = \"../subject\" }\n"),
            place => {
                let host = server(place, "pypi.org");
                let hashes = python_hash(entry).map_or_else(String::new, |hash| {
                    let (algo, value) = hash.split_once(':').expect("a hash");
                    format!(", hashes = {{ {algo} = \"{value}\" }}")
                });
                _ = write!(
                    out,
                    "index = \"https://{host}/simple\"\nsdist = {{ url = \"{}\"{hashes} }}\n",
                    python_address(entry)
                );
            }
        }
    }
    out
}

fn cargo_lock(entries: &[Entry]) -> String {
    let mut out = String::from(
        "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\ndependencies = [",
    );
    for entry in entries {
        _ = write!(out, "\"{}\",", entry.name);
    }
    out.push_str("]\n");
    for entry in entries {
        _ = write!(
            out,
            "\n[[package]]\nname = \"{}\"\nversion = \"{}\"\n",
            entry.name, entry.version
        );
        if let Some(needs) = entry.needs {
            _ = writeln!(out, "dependencies = [\"{needs}\"]");
        }
        match entry.place {
            Place::Registry => {
                out.push_str(
                    "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
                );
            }
            Place::Listed(_) | Place::Unlisted(_) => {
                let host = server(entry.place, "");
                _ = writeln!(out, "source = \"sparse+https://{host}/index/\"");
            }
            Place::Commit(repo) => {
                _ = writeln!(
                    out,
                    "source = \"git+https://github.com/{repo}?rev={COMMIT}#{COMMIT}\""
                );
            }
            Place::Branch(repo) => {
                _ = writeln!(
                    out,
                    "source = \"git+https://github.com/{repo}?branch=main#{COMMIT}\""
                );
            }
            Place::Local => {}
        }
        if entry.proof == Proof::Strong
            && matches!(
                entry.place,
                Place::Registry | Place::Listed(_) | Place::Unlisted(_)
            )
        {
            _ = writeln!(out, "checksum = \"{}\"", hex(entry.version, 64));
        }
    }
    out
}

/// How the project file asks for a package in one place.
fn spec(format: Format, place: Place, version: &str) -> String {
    let npm = matches!(
        format,
        Format::Npm | Format::Pnpm | Format::YarnClassic | Format::YarnBerry
    );
    let wanted = format!("^{version}");
    match place {
        Place::Registry => match format {
            Format::Uv | Format::Pylock => format!("\"subject>={version}\""),
            _ => format!("\"{wanted}\""),
        },
        Place::Listed(n) | Place::Unlisted(n) => {
            let host = server(place, "");
            let index = ["listed", "second"][n];
            match format {
                _ if npm => format!("\"https://{host}/subject.tgz\""),
                Format::Composer => format!("\"{wanted}\""),
                Format::Poetry => {
                    format!("{{ version = \"{wanted}\", source = \"{index}\" }}")
                }
                Format::Cargo => {
                    format!("{{ version = \"{version}\", registry = \"{index}\" }}")
                }
                _ => format!("{{ index = \"{index}\" }}"),
            }
        }
        Place::Commit(repo) | Place::Branch(repo) => {
            let which = if matches!(place, Place::Branch(_)) {
                "branch = \"main\"".to_owned()
            } else {
                format!("rev = \"{COMMIT}\"")
            };
            match format {
                _ if npm => format!("\"github:{repo}#{COMMIT}\""),
                Format::Composer => format!("\"dev-main ({repo})\""),
                _ => format!("{{ git = \"https://github.com/{repo}\", {which} }}"),
            }
        }
        Place::Local => {
            if format == Format::Composer {
                "\"@dev\"".into()
            } else if npm {
                "\"file:../subject\"".into()
            } else {
                "{ path = \"../subject\" }".into()
            }
        }
    }
}

/// The project file: it names both listed servers and asks for the subject in
/// the given place, or not at all.
fn project(
    format: Format,
    asked: Option<(Place, &str)>,
    (lists, all): (Option<Place>, bool),
) -> String {
    match format {
        Format::Npm | Format::Pnpm | Format::YarnClassic | Format::YarnBerry => {
            let mut list = vec![
                "\"anchor\": \"*\"".to_owned(),
                format!("\"one\": \"https://{}/one.tgz\"", LISTED[0]),
                format!("\"two\": \"https://{}/two.tgz\"", LISTED[1]),
            ];
            if let Some((place, version)) = asked {
                list.push(format!("\"subject\": {}", spec(format, place, version)));
            }
            format!("{{\"dependencies\": {{{}}}}}", list.join(", "))
        }
        Format::Composer => {
            let mut list = vec!["\"acme/anchor\": \"*\"".to_owned()];
            let mut repositories: Vec<String> = LISTED
                .iter()
                .enumerate()
                .filter(|(n, _)| all || lists == Some(Place::Listed(*n)))
                .map(|(_, host)| format!("{{\"type\": \"composer\", \"url\": \"https://{host}\"}}"))
                .collect();
            if let Some((place, version)) = asked {
                list.push(format!(
                    "\"acme/subject\": {}",
                    spec(format, place, version)
                ));
            }
            if let Some(Place::Commit(repo) | Place::Branch(repo)) = lists {
                let repo = repo.replace("acme/", "forker/");
                repositories.push(format!(
                    "{{\"type\": \"vcs\", \"url\": \"https://github.com/{repo}\"}}"
                ));
            }
            if lists == Some(Place::Local) {
                repositories.push("{\"type\": \"path\", \"url\": \"../subject\"}".into());
            }
            format!(
                "{{\"require\": {{{}}}, \"repositories\": [{}]}}",
                list.join(", "),
                repositories.join(", ")
            )
        }
        Format::Poetry => {
            let mut out = String::from("[tool.poetry.dependencies]\nanchor = \"*\"\n");
            if let Some((place, version)) = asked {
                _ = writeln!(out, "subject = {}", spec(format, place, version));
            }
            for (name, host) in ["listed", "second"].iter().zip(LISTED) {
                _ = write!(
                    out,
                    "[[tool.poetry.source]]\nname = \"{name}\"\nurl = \"https://{host}/simple\"\n"
                );
            }
            out
        }
        Format::Uv | Format::Pylock => {
            let mut wanted = vec!["\"anchor\"".to_owned()];
            let mut sources = String::new();
            match asked {
                Some((Place::Registry, version)) => {
                    wanted.push(spec(format, Place::Registry, version));
                }
                Some((place, version)) => {
                    wanted.push("\"subject\"".to_owned());
                    sources = format!("subject = {}\n", spec(format, place, version));
                }
                None => {}
            }
            let mut out = format!(
                "[project]\nname = \"demo\"\ndependencies = [{}]\n[tool.uv.sources]\n{sources}",
                wanted.join(", ")
            );
            for (name, host) in ["listed", "second"].iter().zip(LISTED) {
                _ = write!(
                    out,
                    "[[tool.uv.index]]\nname = \"{name}\"\nurl = \"https://{host}/simple\"\n"
                );
            }
            out
        }
        Format::Cargo => {
            let mut out = String::from("[dependencies]\nanchor = \"1\"\n");
            if let Some((place, version)) = asked {
                let text = match place {
                    Place::Registry => format!("\"{version}\""),
                    _ => spec(format, place, version),
                };
                _ = writeln!(out, "subject = {text}");
            }
            out
        }
    }
}

fn read(format: Format, entries: &[Entry], project: &str) -> Lock {
    let text = match format {
        Format::Npm => npm_lock(entries),
        Format::Pnpm => pnpm_lock(entries),
        Format::YarnClassic => yarn_lock(entries),
        Format::YarnBerry => berry_lock(entries),
        Format::Composer => composer_lock(entries),
        Format::Poetry => poetry_lock(entries),
        Format::Uv => uv_lock(entries),
        Format::Pylock => pylock_lock(entries),
        Format::Cargo => cargo_lock(entries),
    };
    let manifest = match format {
        Format::Poetry | Format::Uv | Format::Pylock | Format::Cargo => tomlv::parse(project),
        _ => json::parse(project),
    }
    .unwrap_or_else(|error| panic!("{format:?} project: {error:?} {project}"))
    .root;
    let tree = match format {
        Format::Npm | Format::Composer => json::parse(&text),
        Format::Pnpm | Format::YarnBerry => yaml::parse(&text),
        Format::YarnClassic => json::parse("{}"),
        _ => tomlv::parse(&text),
    }
    .unwrap_or_else(|error| panic!("{format:?}: {error:?} {text}"));
    let mut lock = match format {
        Format::Npm => npm::parse(&tree, Some(&manifest)),
        Format::Composer => composer::parse(&tree, Some(&manifest)),
        Format::Pnpm => pnpm::parse(&tree),
        Format::YarnClassic => yarn::parse_classic(&text, Some(&manifest)),
        Format::YarnBerry => yarn::parse_berry(&tree),
        Format::Poetry => python::parse_poetry(&tree, Some(&manifest)),
        Format::Pylock => python::parse_pylock(&tree, Some(&manifest)),
        Format::Uv => python::parse_uv(&tree),
        Format::Cargo => cargo::parse(&tree),
    }
    .unwrap_or_else(|error| panic!("{format:?}: {error:?} {text}"));
    assert!(
        lock.unread.is_empty(),
        "{format:?}: {:?} {text}",
        lock.unread
    );
    lock.declared = Some(manifest::declared(format, &manifest));
    lock
}

struct Case {
    before: Option<Place>,
    after: Option<Place>,
    before_proof: Proof,
    after_proof: Proof,
    versions: [&'static str; 2],
    named: bool,
}

fn run(format: Format, case: &Case) -> (String, String) {
    let never = case.before_proof == Proof::None && case.after_proof == Proof::None;
    let anchor = |version| Entry {
        name: "anchor",
        version,
        place: Place::Registry,
        proof: if never { Proof::None } else { Proof::Strong },
        needs: None,
    };
    let subject = |place, proof, version| Entry {
        name: "subject",
        version,
        place,
        proof,
        needs: None,
    };
    let [old, new] = case.versions;
    let mut base = vec![anchor("1.0.0")];
    let mut head = vec![anchor("1.0.0")];
    if let Some(place) = case.before {
        base.push(subject(place, case.before_proof, old));
    } else if case.after.is_some() {
        // The anchor is updated and now needs the new package.
        head[0] = Entry {
            needs: Some("subject"),
            ..anchor("1.1.0")
        };
    }
    if let Some(place) = case.after {
        head.push(subject(place, case.after_proof, new));
    }

    // The project file does not name an unlisted server.
    let asked_before = case.before.map(|place| match place {
        Place::Unlisted(_) => (Place::Registry, old),
        _ => (place, old),
    });
    let (asked_after, lists) = match (case.after, case.named) {
        // Not named: the project file says what it said before.
        (Some(_), false) => (asked_before, case.before),
        (Some(place), true) => (Some((place, new)), Some(place)),
        (None, _) => (None, None),
    };
    // Composer names servers and repositories for the whole project only:
    // a place is named for a package when the change adds it.
    let both = !case.named;
    let base_project = project(format, asked_before, (case.before, both));
    let head_project = project(format, asked_after, (lists, both));
    let base = read(format, &base, &base_project);
    let head = read(format, &head, &head_project);
    let outcome = compare("lock", &base, &head);
    let worst = outcome
        .findings
        .iter()
        .map(|finding| finding.severity)
        .max();
    let verdict = match worst {
        Some(Severity::Strong) => "S",
        Some(Severity::Look) => "H",
        None => "O",
    };
    let said = outcome
        .findings
        .iter()
        .map(|finding| finding.message.clone())
        .chain(outcome.ordinary)
        .collect::<Vec<_>>()
        .join("; ");
    (verdict.to_owned(), said)
}

/// What a format cannot tell, so that its verdict is another one.
fn differs(format: Format, case: &Case, wanted: &str) -> Option<&'static str> {
    let after = case.after?;
    // The address of a Cargo registry is not in the project file.
    if format == Format::Cargo
        && matches!(after, Place::Listed(_))
        && case.named
        && case.before.is_some_and(|before| before != after)
        && wanted == "O"
    {
        return Some("H");
    }
    if format == Format::Cargo
        && matches!(after, Place::Listed(_))
        && case.named
        && case.before.is_none()
        && (case.before_proof == Proof::None || case.after_proof != Proof::None)
    {
        return Some("H");
    }
    // Every package of the usual Composer registry is a repository on a
    // forge, so another repository there is another owner.
    let repository = |place: Place| place == Place::Registry || place.is_git();
    if format == Format::Composer
        && !case.named
        && wanted == "S"
        && case.before != Some(after)
        && repository(after)
        && case.before.is_some_and(repository)
        && case.after_proof != Proof::None
    {
        return Some("H");
    }
    None
}

#[test]
fn every_cell_of_the_table_holds_in_every_format() {
    let mut wrong = Vec::new();
    let mut ran = 0;
    for cell in cells() {
        let before = place_before(&cell.before);
        let after = place_after(&cell.column, before);
        let (before_proof, after_proof) = match cell.proof.as_str() {
            "kept" => (Proof::Strong, Proof::Strong),
            "new" => (Proof::None, Proof::Strong),
            "weaker" => (Proof::Strong, Proof::Weak),
            "gone" => (Proof::Strong, Proof::None),
            _ => (Proof::None, Proof::None),
        };
        let versions: Vec<[&str; 2]> = match (cell.column.as_str(), cell.proof.as_str()) {
            ("same version", _) => vec![["1.0.0", "1.0.0"]],
            ("new version" | "removed", _) => vec![["1.0.0", "2.0.0"]],
            (_, "kept") if before.is_some() => {
                vec![["1.0.0", "1.0.0"], ["1.0.0", "2.0.0"]]
            }
            _ => vec![["1.0.0", "2.0.0"]],
        };
        for format in FORMATS {
            if cannot(format, before, before_proof) || cannot(format, after, after_proof) {
                continue;
            }
            // Without a checksum before there is nothing to compare with.
            for (named, expected) in [(true, &cell.named), (false, &cell.unnamed)] {
                let Some(expected) = expected else {
                    continue;
                };
                for versions in &versions {
                    let case = Case {
                        before,
                        after,
                        before_proof,
                        after_proof,
                        versions: *versions,
                        named,
                    };
                    if format == Format::Composer
                        && cell.column == "branch"
                        && versions[0] != versions[1]
                        && before.is_some_and(Place::is_git)
                    {
                        continue;
                    }
                    if format == Format::Composer
                        && before.is_none()
                        && after.is_some_and(Place::is_git)
                    {
                        continue;
                    }
                    let expected = differs(format, &case, expected).unwrap_or(expected);
                    let (verdict, said) = run(format, &case);
                    ran += 1;
                    if verdict != expected {
                        wrong.push(format!(
                            "{format:?} {} -> {} {} named={named} {}: {verdict}, table {expected}: {said}",
                            cell.before, cell.column, cell.proof, versions[1]
                        ));
                    }
                }
            }
        }
    }
    assert!(ran > 1500, "{ran}");
    assert!(
        wrong.is_empty(),
        "{} of {ran}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
