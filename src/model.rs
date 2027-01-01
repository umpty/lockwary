use std::collections::BTreeSet;

use crate::url::{self, Url};
use crate::value::Oddity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Format {
    Npm,
    Pnpm,
    YarnClassic,
    YarnBerry,
    Composer,
    Poetry,
    Uv,
    Pylock,
    Cargo,
}

impl Format {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Format::Npm => "npm",
            Format::Pnpm => "pnpm",
            Format::YarnClassic => "yarn 1",
            Format::YarnBerry => "yarn",
            Format::Composer => "composer",
            Format::Poetry => "poetry",
            Format::Uv => "uv",
            Format::Pylock => "pylock",
            Format::Cargo => "cargo",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tri {
    Yes,
    No,
    Unknown,
}

/// Whether the commit of a git source may move on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pin {
    /// A tag or a revision names it: it cannot move.
    Fixed,
    /// A branch: every update moves it.
    Moving,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Registry,
    Git,
    Archive,
    Local,
    Unrecorded,
}

/// Where a package comes from. Two sources are the same when `id` is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    pub(crate) kind: Kind,
    pub(crate) id: String,
    pub(crate) host: String,
    pub(crate) plain_http: bool,
}

impl Source {
    pub(crate) fn unrecorded() -> Self {
        Source {
            kind: Kind::Unrecorded,
            id: String::new(),
            host: String::new(),
            plain_http: false,
        }
    }

    pub(crate) fn local() -> Self {
        Source {
            kind: Kind::Local,
            id: "local".into(),
            host: "a local path".into(),
            plain_http: false,
        }
    }

    /// A registry with a path in front of the packages: another feed on the
    /// same host is another source.
    pub(crate) fn registry_at(host: &str, prefix: &str, plain_http: bool) -> Self {
        let mut source = Source::registry(host, plain_http);
        let prefix = prefix.trim_end_matches('/');
        if !prefix.is_empty() {
            source.id = format!("{}{prefix}", source.host);
        }
        source
    }

    pub(crate) fn registry(host: &str, plain_http: bool) -> Self {
        let host = url::canonical_host(host).to_owned();
        Source {
            kind: Kind::Registry,
            id: host.clone(),
            host,
            plain_http,
        }
    }

    /// A tarball or zip on some address: the repository for forges, else the
    /// host and path.
    pub(crate) fn archive(address: &Url) -> Self {
        let host = url::canonical_host(&address.host);
        let id = if host == "github.com"
            || address.host.contains("gitlab")
            || address.host == "bitbucket.org"
        {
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

    pub(crate) fn git(address: &Url) -> Self {
        Source {
            kind: Kind::Git,
            id: address.repository(),
            host: address.host.clone(),
            plain_http: address.scheme == "git" || address.is_plain_http(),
        }
    }

    pub(crate) fn describe(&self) -> String {
        match self.kind {
            Kind::Registry => self.host.clone(),
            Kind::Git | Kind::Archive => self.id.clone(),
            Kind::Local => "a local path".into(),
            Kind::Unrecorded => "an address that is not recorded".into(),
        }
    }
}

/// A checksum as lower case hex, whatever form the lock file wrote it in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Hash {
    pub(crate) algo: String,
    pub(crate) hex: String,
}

impl Hash {
    pub(crate) fn short(&self) -> String {
        let cut: String = self.hex.chars().take(10).collect();
        format!("{}:{cut}", self.algo)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileHash {
    pub(crate) name: String,
    pub(crate) hash: Option<Hash>,
    pub(crate) host: String,
    pub(crate) plain_http: bool,
}

impl FileHash {
    pub(crate) fn new(name: String, hash: Option<Hash>, address: Option<&str>) -> Self {
        let parsed = address.and_then(url::parse);
        FileHash {
            name,
            hash,
            host: parsed
                .as_ref()
                .map_or_else(String::new, |found| found.host.clone()),
            plain_http: parsed.as_ref().is_some_and(Url::is_plain_http),
        }
    }
}

#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "what a lock file says of one package"
)]
pub(crate) struct Pkg {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) line: u32,
    /// Where this copy sits, for formats that can hold one version twice.
    pub(crate) place: String,
    pub(crate) source: Source,
    pub(crate) hashes: Vec<Hash>,
    pub(crate) files: Vec<FileHash>,
    pub(crate) commit: Option<String>,
    pub(crate) pin: Pin,
    pub(crate) scripts: Tri,
    pub(crate) plugin: bool,
    pub(crate) requires: Vec<String>,
    pub(crate) patch: Option<String>,
    /// A package that may have no checksum: Yarn leaves it out for platforms
    /// that are not wanted.
    pub(crate) hash_optional: bool,
    /// One download for each system, so one version has several checksums.
    pub(crate) variants: bool,
    /// The entry contradicts itself, in words.
    pub(crate) inconsistent: Option<String>,
    /// Part of the project itself, not something that was fetched.
    pub(crate) own: bool,
}

impl Pkg {
    /// Something that proves what was fetched: a checksum, the hash of a
    /// file, or a full commit in the address of an archive.
    pub(crate) fn proven(&self) -> bool {
        !self.hashes.is_empty()
            || self.files.iter().any(|file| file.hash.is_some())
            || (self.source.kind == Kind::Archive && self.commit.is_some())
    }

    /// How strong the proof of what is installed is: 2 for a strong checksum
    /// or a full commit, 1 for a weaker checksum, 0 for none.
    pub(crate) fn strength(&self) -> u8 {
        let commit = matches!(self.source.kind, Kind::Git | Kind::Archive)
            && self
                .commit
                .as_ref()
                .is_some_and(|commit| commit.len() >= 40);
        let of = |algo: &str| {
            let strong = matches!(algo, "sha256" | "sha384" | "sha512") || algo.starts_with("yarn");
            if strong { 2 } else { 1 }
        };
        let hashes = self.hashes.iter().map(|hash| of(&hash.algo));
        let files = self
            .files
            .iter()
            .filter_map(|file| file.hash.as_ref())
            .map(|hash| of(&hash.algo));
        hashes
            .chain(files)
            .chain(commit.then_some(2))
            .max()
            .unwrap_or(0)
    }

    pub(crate) fn hashed(&self) -> bool {
        !self.hashes.is_empty() || self.files.iter().any(|file| file.hash.is_some())
    }

    pub(crate) fn new(name: impl Into<String>, version: impl Into<String>, line: u32) -> Self {
        Pkg {
            name: name.into(),
            version: version.into(),
            line,
            place: String::new(),
            source: Source::unrecorded(),
            hashes: Vec::new(),
            files: Vec::new(),
            commit: None,
            pin: Pin::Unknown,
            scripts: Tri::Unknown,
            plugin: false,
            requires: Vec::new(),
            patch: None,
            inconsistent: None,
            hash_optional: false,
            variants: false,
            own: false,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Lock {
    pub(crate) pkgs: Vec<Pkg>,
    /// Names the project asks for itself, when the file or the manifest says.
    pub(crate) wanted: Option<BTreeSet<String>>,
    /// Settings that change what is installed without changing a package.
    pub(crate) settings: Vec<(String, String, u32)>,
    pub(crate) oddities: Vec<Oddity>,
    /// What this format cannot say, for the report.
    pub(crate) blind: Vec<String>,
    /// What the format could not read: entries left out, doubled keys.
    pub(crate) unread: Vec<String>,
    /// Whether the format keeps a checksum for every fetched package.
    pub(crate) checksummed: bool,
    /// Places where the file says two things that cannot both be true.
    pub(crate) contradictions: Vec<(String, String, u32, String)>,
    /// What the manifest asks for, by name, when there is one.
    pub(crate) declared: Option<std::collections::BTreeMap<String, String>>,
}

use std::fmt::Write as _;

pub(crate) fn hex_of_base64(text: &str) -> Option<String> {
    let mut bits = 0_u32;
    let mut count = 0;
    let mut out = String::new();
    for character in text.trim_end_matches('=').chars() {
        let value = match character {
            'A'..='Z' => u32::from(character) - 65,
            'a'..='z' => u32::from(character) - 97 + 26,
            '0'..='9' => u32::from(character) - 48 + 52,
            '+' | '-' => 62,
            '/' | '_' => 63,
            _ => return None,
        };
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            _ = write!(out, "{:02x}", (bits >> count) & 0xff);
            bits &= (1 << count) - 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Subresource Integrity: several hashes after each other. A hash with an
/// algorithm that is not known is left out, as browsers do.
pub(crate) fn sri(text: &str) -> Vec<Hash> {
    let mut out = Vec::new();
    for token in text.split_whitespace() {
        let token = token.split('?').next().unwrap_or(token);
        let Some((algo, encoded)) = token.split_once('-') else {
            continue;
        };
        let algo = algo.to_ascii_lowercase();
        if !matches!(algo.as_str(), "sha1" | "sha256" | "sha384" | "sha512") {
            continue;
        }
        if let Some(hex) = hex_of_base64(encoded) {
            out.push(Hash { algo, hex });
        }
    }
    out
}

pub(crate) fn hex_hash(algo: &str, hex: &str) -> Option<Hash> {
    let hex = hex.trim().to_ascii_lowercase();
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(Hash {
        algo: algo.to_ascii_lowercase(),
        hex,
    })
}

pub(crate) fn short(commit: &str) -> String {
    commit.chars().take(7).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_integrity_strings_into_hex() {
        let hashes = sri("sha1-qvuzBu5N6Ba3sUQhkgMJWWvFqBY= sha512-AAAA nonsense md5-xx");
        assert_eq!(hashes.len(), 2);
        assert_eq!(hashes[0].algo, "sha1");
        assert_eq!(hashes[0].hex, "aafbb306ee4de816b7b14421920309596bc5a816");
        assert_eq!(hashes[1].hex, "000000");
    }

    #[test]
    fn reads_url_safe_and_unpadded_forms_alike() {
        assert_eq!(hex_of_base64("+/+/"), hex_of_base64("-_-_"));
        assert_eq!(hex_of_base64("AAA="), hex_of_base64("AAA"));
        assert_eq!(hex_of_base64("A$A"), None);
    }
}
