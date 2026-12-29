//! Where the two states of a lock file come from. Only reads, and the only
//! program it starts is git, with fixed arguments.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use crate::format::is_lock_file_name;

pub(crate) const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_LISTING: u64 = 512 * 1024 * 1024;
const GIT_TIME: Duration = Duration::from_secs(120);

#[derive(Debug)]
pub(crate) enum Fetch {
    Found(Vec<u8>),
    Missing,
    Failed(String),
    TooBig(String),
}

#[derive(Debug, Clone)]
pub(crate) enum Side {
    Git {
        root: PathBuf,
        id: String,
        files: BTreeMap<String, String>,
        links: std::collections::BTreeSet<String>,
    },
    Dir {
        root: PathBuf,
        files: Vec<String>,
    },
    One {
        file: PathBuf,
        name: String,
    },
}

/// What a listing left out, said in the report.
#[derive(Debug, Default)]
pub(crate) struct Listing {
    pub(crate) skipped: Vec<String>,
}

fn git(root: &Path, arguments: &[&str], limit: u64) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    command
        .arg("--no-pager")
        .arg("--no-optional-locks")
        .args(["-c", "core.fsmonitor=false"])
        .args(arguments)
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("cannot start git: {error}"))?;
    let Some(stdout) = child.stdout.take() else {
        return Err("cannot read from git".into());
    };
    let stderr = child.stderr.take();
    let said = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(stderr) = stderr {
            _ = stderr.take(4096).read_to_end(&mut text);
        }
        String::from_utf8_lossy(&text)
            .lines()
            .next()
            .unwrap_or("")
            .to_owned()
    });
    let (done, wait) = mpsc::channel::<()>();
    let child = std::sync::Arc::new(std::sync::Mutex::new(child));
    let watch = std::sync::Arc::clone(&child);
    let watchdog = std::thread::spawn(move || {
        if wait.recv_timeout(GIT_TIME).is_err()
            && let Ok(mut child) = watch.lock()
        {
            _ = child.kill();
        }
    });
    let mut out = Vec::new();
    let read = stdout.take(limit + 1).read_to_end(&mut out);
    let too_big = out.len() as u64 > limit;
    if too_big && let Ok(mut child) = child.lock() {
        _ = child.kill();
    }
    let status = child.lock().map_err(|_| "git".to_owned())?.wait();
    _ = done.send(());
    _ = watchdog.join();
    if too_big {
        return Err(format!("git printed more than {limit} bytes"));
    }
    read.map_err(|error| format!("cannot read from git: {error}"))?;
    match status {
        Ok(status) if status.success() => Ok(out),
        Ok(_) => {
            let line = said.join().unwrap_or_default();
            Err(if line.is_empty() {
                "git refused".to_owned()
            } else {
                format!("git said: {line}")
            })
        }
        Err(error) => Err(format!("git: {error}")),
    }
}

/// Turns what the user typed into a full commit id.
pub(crate) fn resolve(root: &Path, text: &str) -> Result<String, String> {
    if text.is_empty() || text.starts_with('-') || text.contains(['\0', '\n']) {
        return Err(format!("{text:?} is not a revision"));
    }
    let wanted = format!("{text}^{{commit}}");
    let out = git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &wanted,
        ],
        4096,
    )
    .map_err(|_| format!("{text:?} is not a commit in this repository"))?;
    let id = String::from_utf8_lossy(&out).trim().to_owned();
    if id.len() >= 40 && id.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(id)
    } else {
        Err(format!("{text:?} is not a commit in this repository"))
    }
}

pub(crate) fn merge_base(root: &Path, one: &str, two: &str) -> Result<String, String> {
    let out = git(root, &["merge-base", "--end-of-options", one, two], 4096)
        .map_err(|_| "the two revisions have no common ancestor".to_owned())?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// The top of the work tree, or the repository itself when it is bare.
pub(crate) fn repository_root(directory: &Path) -> Result<(PathBuf, bool), String> {
    let nowhere = |why: String| {
        format!(
            "{} is not inside a git repository ({why})",
            directory.display()
        )
    };
    let bare = git(directory, &["rev-parse", "--is-bare-repository"], 64).map_err(nowhere)?;
    if String::from_utf8_lossy(&bare).trim() == "true" {
        return Ok((directory.to_owned(), true));
    }
    let out = git(directory, &["rev-parse", "--show-toplevel"], 65536).map_err(nowhere)?;
    let text = String::from_utf8_lossy(&out);
    Ok((PathBuf::from(text.trim_end_matches('\n')), false))
}

impl Side {
    pub(crate) fn commit(root: &Path, id: &str, listing: &mut Listing) -> Result<Side, String> {
        let out = git(
            root,
            &["ls-tree", "-r", "-z", "--full-tree", "--end-of-options", id],
            MAX_LISTING,
        )?;
        let mut files = BTreeMap::new();
        let mut links = std::collections::BTreeSet::new();
        for record in out
            .split(|byte| *byte == 0)
            .filter(|record| !record.is_empty())
        {
            let Some(tab) = record.iter().position(|byte| *byte == b'\t') else {
                continue;
            };
            let (meta, path) = record.split_at(tab);
            let meta = String::from_utf8_lossy(meta);
            let mut parts = meta.split(' ');
            let (mode, kind, object) = (parts.next(), parts.next(), parts.next());
            let Ok(path) = std::str::from_utf8(&path[1..]) else {
                continue;
            };
            if !wanted_name(path) {
                continue;
            }
            match (mode, kind, object) {
                (Some("120000"), _, _) => {
                    links.insert(path.to_owned());
                }
                (Some(_), Some("blob"), Some(object)) => {
                    files.insert(path.to_owned(), object.to_owned());
                }
                _ => listing.skipped.push(format!("{path}: not a plain file")),
            }
        }
        Ok(Side::Git {
            links,
            id: id.to_owned(),
            root: root.to_owned(),
            files,
        })
    }

    pub(crate) fn working_tree(root: &Path, listing: &mut Listing) -> Result<Side, String> {
        let out = git(
            root,
            &[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--full-name",
            ],
            MAX_LISTING,
        )?;
        let mut files: Vec<String> = Vec::new();
        for record in out
            .split(|byte| *byte == 0)
            .filter(|record| !record.is_empty())
        {
            let Ok(path) = std::str::from_utf8(record) else {
                continue;
            };
            if wanted_name(path) && safe_relative(path) {
                files.push(path.to_owned());
            }
        }
        files.sort();
        files.dedup();
        let _ = listing;
        Ok(Side::Dir {
            root: root.to_owned(),
            files,
        })
    }

    pub(crate) fn single(file: &Path) -> Side {
        let name = file
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        Side::One {
            file: file.to_owned(),
            name,
        }
    }

    /// Files with this name below a directory, for workspaces.
    pub(crate) fn named_below(&self, directory: &str, name: &str) -> Vec<String> {
        let wanted = |path: &&String| {
            let inside = directory.is_empty() || path.starts_with(&format!("{directory}/"));
            inside && path.rsplit('/').next() == Some(name)
        };
        match self {
            Side::Git { files, .. } => files.keys().filter(wanted).cloned().collect(),
            Side::Dir { files, .. } => files.iter().filter(wanted).cloned().collect(),
            Side::One { .. } => Vec::new(),
        }
    }

    pub(crate) fn lock_files(&self) -> Vec<String> {
        match self {
            Side::Git { files, links, .. } => files
                .keys()
                .chain(links)
                .filter(|path| is_lock_file_name(path))
                .cloned()
                .collect(),
            Side::Dir { files, .. } => files
                .iter()
                .filter(|path| is_lock_file_name(path))
                .cloned()
                .collect(),
            Side::One { name, .. } => vec![name.clone()],
        }
    }

    /// An identity that is the same when the bytes are the same, so that a
    /// file that did not change is not read twice.
    /// Which files git itself sees as renamed between two commits.
    pub(crate) fn renames(&self, other: &Side) -> Vec<(String, String)> {
        let (Side::Git { root, id: one, .. }, Side::Git { id: two, .. }) = (self, other) else {
            return Vec::new();
        };
        let Ok(out) = git(
            root,
            &[
                "diff-tree",
                "-r",
                "-M",
                "--name-status",
                "-z",
                "--end-of-options",
                one,
                two,
            ],
            MAX_LISTING,
        ) else {
            return Vec::new();
        };
        let mut parts = out.split(|byte| *byte == 0);
        let mut found = Vec::new();
        while let Some(status) = parts.next() {
            if status.is_empty() {
                continue;
            }
            let width = if status[0] == b'R' || status[0] == b'C' {
                2
            } else {
                1
            };
            let names: Vec<&[u8]> = parts.by_ref().take(width).collect();
            if status[0] == b'R'
                && let [from, to] = names[..]
                && let (Ok(from), Ok(to)) = (std::str::from_utf8(from), std::str::from_utf8(to))
            {
                found.push((from.to_owned(), to.to_owned()));
            }
        }
        found
    }

    pub(crate) fn object(&self, path: &str) -> Option<String> {
        match self {
            Side::Git { files, .. } => files.get(path).cloned(),
            _ => None,
        }
    }

    pub(crate) fn read(&self, path: &str) -> Fetch {
        match self {
            Side::Git {
                root, files, links, ..
            } => {
                if links.contains(path) {
                    return Fetch::Failed(format!(
                        "{path} is a symbolic link, which is not followed"
                    ));
                }
                let Some(object) = files.get(path) else {
                    return Fetch::Missing;
                };
                match git(root, &["show", "--end-of-options", object], MAX_FILE) {
                    Ok(bytes) => Fetch::Found(bytes),
                    Err(error) if error.contains("more than") => {
                        Fetch::TooBig(format!("{path}: {error}"))
                    }
                    Err(error) => Fetch::Failed(format!("{path}: {error}")),
                }
            }
            Side::Dir { root, files } => {
                if !safe_relative(path) {
                    return Fetch::Missing;
                }
                if !files.iter().any(|known| known == path) {
                    return Fetch::Missing;
                }
                read_plain(&root.join(path), path)
            }
            Side::One { file, name } => {
                if path == name {
                    read_plain(file, path)
                } else if let (true, Some(parent)) = (safe_relative(path), file.parent()) {
                    read_plain(&parent.join(path), path)
                } else {
                    Fetch::Missing
                }
            }
        }
    }
}

fn wanted_name(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path);
    is_lock_file_name(file)
        || matches!(
            file,
            "package.json" | "composer.json" | "pyproject.toml" | "Cargo.toml" | ".lockwary.toml"
        )
}

pub(crate) fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn read_plain(path: &Path, shown: &str) -> Fetch {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Fetch::Missing,
        Err(error) => return Fetch::Failed(format!("{shown}: {error}")),
    };
    if !meta.is_file() {
        return Fetch::Failed(format!(
            "{shown}: not a plain file (a link or something else)"
        ));
    }
    if meta.len() > MAX_FILE {
        return Fetch::TooBig(format!("{shown}: larger than {MAX_FILE} bytes"));
    }
    match std::fs::File::open(path).and_then(|file| {
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    }) {
        Ok(bytes) if bytes.len() as u64 > MAX_FILE => {
            Fetch::TooBig(format!("{shown}: larger than {MAX_FILE} bytes"))
        }
        Ok(bytes) => Fetch::Found(bytes),
        Err(error) => Fetch::Failed(format!("{shown}: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_inside_the_tree_are_read() {
        for bad in ["", "/etc/passwd", "../x", "a/../b", "a//b", "a\\b", "./a"] {
            assert!(!safe_relative(bad), "{bad}");
        }
        assert!(safe_relative("a/b/package-lock.json"));
    }

    #[test]
    fn refuses_revisions_that_look_like_options() {
        let here = std::env::temp_dir();
        for text in ["--output=x", "-h", "", "a\nb"] {
            assert!(resolve(&here, text).is_err());
        }
    }
}
