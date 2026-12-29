use std::io::Read;
use std::process::{Command, Stdio};

use crate::common::{json_of, lockwary, pair, sri};
use crate::fixtures;

fn tampered() -> (crate::common::Repo, String) {
    let (lock, _) = fixtures::npm();
    let (repo, base, head) = pair(
        lock.name,
        &lock.text,
        &lock.text.replace(&sri('A'), &sri('C')),
    );
    (repo, format!("{base}..{head}"))
}

#[test]
fn text_names_the_package_the_change_and_the_line() {
    let (repo, range) = tampered();
    let out = repo.run(&[&range]);
    assert_eq!(out.code, 1);
    assert!(
        out.out.starts_with(
            "package-lock.json\n  STRONG  left-helper 1.4.2  same version, other checksum: sha512:"
        ),
        "{}",
        out.out
    );
    assert!(
        out.out
            .contains("1 lock files changed, 0 unchanged. 1 STRONG, 0 LOOK."),
        "{}",
        out.out
    );
}

#[test]
fn json_has_a_stable_shape() {
    let (repo, range) = tampered();
    let out = repo.run(&["--json", &range]);
    let document = json_of(&out);
    assert_eq!(document["schema"], 1);
    assert_eq!(document["exit"], 1);
    let finding = &document["findings"][0];
    for key in [
        "file",
        "line",
        "severity",
        "check",
        "title",
        "cwe",
        "package",
        "version",
        "message",
        "before",
        "after",
        "verify",
        "fingerprint",
        "accepted",
    ] {
        assert!(finding.get(key).is_some(), "{key}");
    }
    assert_eq!(finding["fingerprint"].as_str().map(str::len), Some(16));
    let again = repo.run(&["--json", &range]);
    assert_eq!(
        out.out.replace(&document["today"].to_string(), ""),
        again.out.replace(&document["today"].to_string(), "")
    );
}

#[test]
fn sarif_is_version_2_1_0_with_a_location_and_a_rule() {
    let (repo, range) = tampered();
    let out = repo.run(&["--sarif", &range]);
    let document = json_of(&out);
    assert_eq!(document["version"], "2.1.0");
    let run = &document["runs"][0];
    let result = &run["results"][0];
    assert_eq!(result["ruleId"], "checksum-changed");
    assert_eq!(result["level"], "error");
    assert_eq!(
        result["locations"][0]["physicalLocation"]["region"]["startLine"],
        20
    );
    let rules: Vec<&str> = run["tool"]["driver"]["rules"]
        .as_array()
        .expect("rules")
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect();
    assert!(rules.contains(&"checksum-changed"));
    assert_eq!(run["invocations"][0]["exitCode"], 1);
}

#[test]
fn the_comment_is_markdown_without_raw_mentions() {
    let (lock, _) = fixtures::npm();
    let text = lock
        .text
        .replace("left-helper", "@octocat-helper")
        .replace(&sri('A'), &sri('C'));
    let (repo, base, head) = pair(
        lock.name,
        &lock.text.replace("left-helper", "@octocat-helper"),
        &text,
    );
    let out = repo.run(&["--comment", &format!("{base}..{head}")]);
    assert!(
        out.out.starts_with("<!-- lockwary -->\n### lockwary\n"),
        "{}",
        out.out
    );
    assert!(out.out.contains("- STRONG `"), "{}", out.out);
    for line in out
        .out
        .lines()
        .filter(|line| line.contains('@') && !line.starts_with("<!--"))
    {
        let outside: String = line.split('`').step_by(2).collect();
        assert!(!outside.contains('@'), "{line}");
    }
}

#[test]
fn quiet_leaves_findings_and_what_was_not_checked() {
    let (lock, _) = fixtures::yarn_classic();
    let (repo, base, head) = pair(
        lock.name,
        &lock.text,
        &lock.text.replace(&sri('A'), &sri('C')),
    );
    let out = repo.run(&["--quiet", &format!("{base}..{head}")]);
    assert_eq!(out.code, 1);
    assert!(
        out.out.contains("STRONG") && out.out.contains("not checked:"),
        "{}",
        out.out
    );
    assert!(!out.out.contains("lock files changed"), "{}", out.out);
}

#[test]
fn help_version_and_wrong_usage() {
    let (repo, _) = tampered();
    let out = repo.run(&["--help"]);
    assert_eq!(out.code, 0);
    for needle in [
        "Exit codes:",
        "4  a lock file format or version this program does not know",
        "--fail-on",
        "--sarif",
        "--comment",
        "--accept",
        "lockwary origin/main...HEAD",
    ] {
        assert!(out.out.contains(needle), "{needle}");
    }
    let out = repo.run(&["--version"]);
    assert_eq!(
        (out.code, out.out.as_str()),
        (0, concat!("lockwary ", env!("CARGO_PKG_VERSION"), "\n"))
    );
    for bad in [
        vec!["--nope"],
        vec!["--json", "--sarif"],
        vec!["--old", "x"],
        vec!["--fail-on", "maybe"],
        vec!["--today", "tomorrow", "HEAD"],
        vec!["--js"],
    ] {
        let out = repo.run(&bad);
        assert_eq!(out.code, 2, "{bad:?}: {}{}", out.out, out.err);
        assert!(out.out.is_empty(), "{bad:?}");
    }
}

#[test]
fn completions_and_the_manual_page_are_made() {
    let (repo, _) = tampered();
    let out = repo.run(&["--completions", "bash"]);
    assert_eq!(out.code, 0);
    assert!(out.out.contains("lockwary"));
    let out = repo.run(&["--man"]);
    assert_eq!(out.code, 0);
    assert!(
        out.out.contains(".TH lockwary"),
        "{}",
        &out.out[..80.min(out.out.len())]
    );
}

#[test]
fn a_closed_pipe_ends_the_output_quietly() {
    let (repo, range) = tampered();
    let mut child = Command::new(env!("CARGO_BIN_EXE_lockwary"))
        .args(["--all", &range])
        .current_dir(repo.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("starts");
    drop(child.stdout.take());
    let mut error = String::new();
    child
        .stderr
        .take()
        .expect("stderr")
        .read_to_string(&mut error)
        .expect("read");
    let status = child.wait().expect("wait");
    assert!(!error.contains("panicked"), "{error}");
    assert!(
        status.code().is_some_and(|code| code == 0 || code == 1),
        "{status:?} {error}"
    );
}

#[test]
fn nothing_is_written_next_to_the_repository() {
    let (repo, range) = tampered();
    let before = repo.git(&["status", "--porcelain", "--ignored"]);
    for flag in ["--json", "--sarif", "--comment", "--all"] {
        repo.run(&[flag, &range]);
    }
    assert_eq!(before, repo.git(&["status", "--porcelain", "--ignored"]));
    let outside = tempfile::tempdir().expect("directory");
    let out = lockwary(
        &[
            "--old",
            "x/package-lock.json",
            "--new",
            "y/package-lock.json",
        ],
        outside.path(),
    );
    assert_eq!(out.code, 3, "{}{}", out.out, out.err);
    assert_eq!(std::fs::read_dir(outside.path()).expect("dir").count(), 0);
}
