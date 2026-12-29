use std::fmt::Write as _;

use crate::common::{Repo, hex, json_of, lockwary, pair, sri};
use crate::fixtures;

#[test]
fn judges_the_working_tree_against_head_by_default() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
    let out = repo.run(&[]);
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(
        out.out
            .contains("STRONG  left-helper 1.4.2  same version, other checksum: sha512:"),
        "{}",
        out.out
    );
    assert!(out.out.contains("(line 20)"), "{}", out.out);
}

#[test]
fn a_lock_file_that_is_not_in_git_yet_is_still_judged() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write("README", "x");
    repo.commit("base");
    repo.write(lock.name, &lock.text);
    let out = repo.run(&[]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(
        out.out.contains("new lock file with 2 packages"),
        "{}",
        out.out
    );
}

#[test]
fn three_dots_compare_from_the_common_ancestor() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
    repo.commit("side tampered");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("other", "y");
    repo.commit("main moved on");
    let out = repo.run(&["main...side"]);
    assert_eq!(out.code, 1, "{}", out.out);
    let out = repo.run(&["main..side"]);
    assert_eq!(out.code, 1, "{}", out.out);
}

#[test]
fn works_in_a_bare_repository_and_says_so_without_a_range() {
    let (lock, _) = fixtures::npm();
    let (repo, base, head) = pair(
        lock.name,
        &lock.text,
        &lock.text.replace(&sri('A'), &sri('C')),
    );
    let bare_dir = tempfile::tempdir().expect("directory");
    repo.git(&[
        "clone",
        "-q",
        "--bare",
        ".",
        bare_dir.path().to_str().expect("utf8"),
    ]);
    let out = lockwary(&[&format!("{base}..{head}")], bare_dir.path());
    assert_eq!(out.code, 1, "{}{}", out.out, out.err);
    let out = lockwary(&[], bare_dir.path());
    assert_eq!(out.code, 2, "{}", out.err);
    assert!(out.err.contains("no working tree"), "{}", out.err);
}

#[test]
fn refuses_what_is_not_a_revision_and_what_is_not_a_repository() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    for bad in ["--output=/tmp/x", "nope..HEAD", "HEAD..nope", "a..b..c"] {
        let out = repo.run(&[bad]);
        assert!(out.code == 2, "{bad}: {} {}", out.code, out.err);
    }
    let nowhere = tempfile::tempdir().expect("directory");
    let out = lockwary(&[], nowhere.path());
    assert_eq!(out.code, 3, "{}", out.err);
    assert!(
        out.err.contains("not inside a git repository"),
        "{}",
        out.err
    );
}

#[test]
fn compares_two_files_without_git() {
    let (lock, _) = fixtures::npm();
    let dir = tempfile::tempdir().expect("directory");
    std::fs::create_dir_all(dir.path().join("a")).expect("directory");
    std::fs::create_dir_all(dir.path().join("b")).expect("directory");
    std::fs::write(dir.path().join("a/package-lock.json"), &lock.text).expect("file");
    std::fs::write(
        dir.path().join("b/package-lock.json"),
        lock.text.replace(&sri('A'), &sri('C')),
    )
    .expect("file");
    let out = lockwary(
        &[
            "--old",
            "a/package-lock.json",
            "--new",
            "b/package-lock.json",
        ],
        dir.path(),
    );
    assert_eq!(out.code, 1, "{}{}", out.out, out.err);
    let out = lockwary(
        &[
            "--old",
            "a/package-lock.json",
            "--new",
            "a/package-lock.json",
        ],
        dir.path(),
    );
    assert_eq!(out.code, 0);
    assert!(
        out.out.contains("0 lock files changed, 1 unchanged")
            || out.out.contains("0 lock files changed"),
        "{}",
        out.out
    );
    let out = lockwary(&["--old", "a/package-lock.json"], dir.path());
    assert_eq!(out.code, 2);
    std::fs::write(dir.path().join("notalock.json"), "{}").expect("file");
    let out = lockwary(
        &["--old", "notalock.json", "--new", "notalock.json"],
        dir.path(),
    );
    assert_eq!(out.code, 2, "{}", out.err);
}

#[test]
fn finds_lock_files_at_every_depth_and_can_be_limited() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write("web/app/package-lock.json", &lock.text);
    repo.write("web/other/package-lock.json", &lock.text);
    repo.commit("base");
    repo.write(
        "web/app/package-lock.json",
        &lock.text.replace(&sri('A'), &sri('C')),
    );
    repo.write(
        "web/other/package-lock.json",
        &lock.text.replace(&sri('B'), &sri('D')),
    );
    repo.commit("both");
    let out = repo.run(&["--json", "HEAD~1..HEAD"]);
    assert_eq!(
        json_of(&out)["findings"].as_array().map(Vec::len),
        Some(2),
        "{}",
        out.out
    );
    let out = repo.run(&[
        "--json",
        "--file",
        "web/app/package-lock.json",
        "HEAD~1..HEAD",
    ]);
    assert_eq!(json_of(&out)["findings"].as_array().map(Vec::len), Some(1));
    let out = repo.run(&["--file", "nowhere/package-lock.json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 3, "{}", out.out);
    assert!(
        out.err.contains("is no lock file on either side"),
        "{}",
        out.err
    );
    let out = repo.run(&["--file", "./web/app/package-lock.json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 1, "{}", out.out);
}

#[test]
fn a_new_lock_file_and_a_removed_one_are_said() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write("README", "x");
    let base = repo.commit("base");
    repo.write(lock.name, &lock.text);
    let added = repo.commit("added");
    let out = repo.run(&[&format!("{base}..{added}")]);
    assert_eq!(out.code, 0);
    assert!(
        out.out
            .contains("new lock file with 2 packages, nothing to compare with"),
        "{}",
        out.out
    );
    let out = repo.run(&[&format!("{added}..{base}")]);
    assert!(
        out.out.contains("lock file removed, it had 2 packages"),
        "{}",
        out.out
    );
}

#[cfg(unix)]
#[test]
fn a_lock_file_that_is_a_symbolic_link_is_not_followed() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    std::fs::remove_file(repo.path().join(lock.name)).expect("remove");
    let outside = tempfile::tempdir().expect("directory");
    std::fs::write(outside.path().join("x.json"), "{\"secret\": \"hunter2\"}").expect("file");
    std::os::unix::fs::symlink(outside.path().join("x.json"), repo.path().join(lock.name))
        .expect("link");
    let out = repo.run(&[]);
    assert_eq!(out.code, 3, "{}", out.out);
    assert!(out.out.contains("not a plain file"), "{}", out.out);
    assert!(!out.out.contains("hunter2") && !out.err.contains("hunter2"));
}

#[test]
fn many_packages_that_move_together_are_reported_once() {
    let many = |host: &str, count: usize| {
        let mut text = String::from(
            "{\n  \"name\": \"demo\",\n  \"lockfileVersion\": 3,\n  \"packages\": {\n    \"\": {\"dependencies\": {",
        );
        let names: Vec<String> = (0..count).map(|n| format!("\"p{n}\": \"^1\"")).collect();
        text.push_str(&names.join(", "));
        text.push_str("}}");
        for n in 0..count {
            _ = write!(
                text,
                ",\n    \"node_modules/p{n}\": {{\"version\": \"1.0.0\", \"resolved\": \"https://{host}/p{n}/-/p{n}-1.0.0.tgz\", \"integrity\": \"{}\"}}",
                sri('A')
            );
        }
        text.push_str("\n  }\n}\n");
        text
    };
    let (repo, base, head) = pair(
        "package-lock.json",
        &many("registry.npmjs.org", 12),
        &many("mirror.test", 12),
    );
    let out = repo.run(&[&format!("{base}..{head}")]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(
        out.out.contains(
            "LOOK    12 packages  12 packages moved from registry.npmjs.org to mirror.test"
        ),
        "{}",
        out.out
    );
    assert_eq!(out.out.matches("  LOOK ").count(), 1, "{}", out.out);
    let (repo, base, head) = pair(
        "package-lock.json",
        &many("registry.npmjs.org", 2),
        &many("mirror.test", 2),
    );
    let out = repo.run(&[&format!("{base}..{head}")]);
    assert_eq!(out.code, 1);
    assert_eq!(out.out.matches("  STRONG ").count(), 2, "{}", out.out);
    let _ = hex('a', 1);
}
