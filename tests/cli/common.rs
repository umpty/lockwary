use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tempfile::TempDir;

pub(crate) struct Answer {
    pub(crate) code: i32,
    pub(crate) out: String,
    pub(crate) err: String,
}

pub(crate) fn lockwary(arguments: &[&str], cwd: &Path) -> Answer {
    let output = Command::new(env!("CARGO_BIN_EXE_lockwary"))
        .args(arguments)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .stdin(Stdio::null())
        .output()
        .expect("lockwary starts");
    Answer {
        code: output.status.code().unwrap_or(-1),
        out: String::from_utf8_lossy(&output.stdout).into_owned(),
        err: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

pub(crate) struct Repo {
    pub(crate) dir: TempDir,
}

impl Repo {
    pub(crate) fn new() -> Repo {
        let repo = Repo {
            dir: tempfile::tempdir().expect("temporary directory"),
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }

    pub(crate) fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(self.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.test")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.test")
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    pub(crate) fn write(&self, path: &str, content: &str) {
        let full: PathBuf = self.path().join(path);
        std::fs::create_dir_all(full.parent().expect("a parent")).expect("directory");
        std::fs::write(full, content).expect("file");
    }

    pub(crate) fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    pub(crate) fn run(&self, arguments: &[&str]) -> Answer {
        lockwary(arguments, self.path())
    }
}

/// A valid integrity string of the strongest kind, made from one letter.
pub(crate) fn sri(letter: char) -> String {
    format!("sha512-{}==", letter.to_string().repeat(86))
}

pub(crate) fn hex(letter: char, length: usize) -> String {
    letter.to_string().repeat(length)
}

pub(crate) fn json_of(out: &Answer) -> serde_json::Value {
    serde_json::from_str(&out.out)
        .unwrap_or_else(|error| panic!("{error}: {} {}", out.out, out.err))
}

/// A repository with two commits: the lock file as given, and then edited.
pub(crate) fn pair(name: &str, before: &str, after: &str) -> (Repo, String, String) {
    let repo = Repo::new();
    repo.write(name, before);
    let base = repo.commit("base");
    repo.write(name, after);
    let head = repo.commit("head");
    (repo, base, head)
}
