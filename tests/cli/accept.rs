use crate::common::{Repo, json_of, sri};
use crate::fixtures;

const ENTRY: &str = "[[accept]]\nfile = \"package-lock.json\"\ncheck = \"checksum-changed\"\npackage = \"left-helper\"\nversion = \"1.4.2\"\nafter = \"sha512:08208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208208\"\nreason = \"republished by the maintainer\"\nuntil = \"2027-03-01\"\n";

fn tampered() -> (Repo, String) {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write(".lockwary.toml", ENTRY);
    repo.commit("base");
    repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
    repo.commit("tampered");
    (repo, lock.text)
}

#[test]
fn a_finding_on_the_base_list_is_accepted_and_shown() {
    let (repo, _) = tampered();
    let out = repo.run(&["--today", "2026-12-28", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(out.out.contains("accepted STRONG"), "{}", out.out);
    assert!(
        out.out.contains("republished by the maintainer"),
        "{}",
        out.out
    );
    assert!(out.out.contains("until 2027-03-01"), "{}", out.out);
}

#[test]
fn an_accepted_finding_counts_again_after_its_end_date() {
    let (repo, _) = tampered();
    let out = repo.run(&["--today", "2027-03-02", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(out.out.contains("accepted until 2027-03-01"), "{}", out.out);
}

#[test]
fn a_change_that_accepts_itself_is_not_believed() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
    repo.write(".lockwary.toml", ENTRY);
    repo.commit("tampered and accepted");
    let out = repo.run(&["--json", "--today", "2026-12-28", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 1, "{}", out.out);
    let document = json_of(&out);
    let checks: Vec<&str> = document["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["check"].as_str().unwrap_or(""))
        .collect();
    assert!(
        checks.contains(&"checksum-changed") && checks.contains(&"accept-changed"),
        "{checks:?}"
    );
    let first = &document["findings"][0];
    assert!(first["accepted"].is_null());
}

#[test]
fn the_working_tree_cannot_accept_its_own_change_either() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
    repo.write(".lockwary.toml", ENTRY);
    let out = repo.run(&["--today", "2026-12-28"]);
    assert_eq!(out.code, 1, "{}", out.out);
}

#[test]
fn an_entry_that_matches_nothing_is_said() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write(".lockwary.toml", ENTRY);
    repo.commit("base");
    repo.write(
        lock.name,
        &lock
            .text
            .replace(&sri('A'), &sri('Z'))
            .replace("1.4.2", "1.4.3"),
    );
    repo.commit("update");
    let out = repo.run(&["--today", "2026-12-28", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0);
    assert!(
        out.out.contains("matches nothing in this change"),
        "{}",
        out.out
    );
}

#[test]
fn a_broken_accept_file_stops_the_run() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write(".lockwary.toml", "[[accept]]\ncheck = \"nonsense\"\n");
    repo.commit("base");
    repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
    repo.commit("tampered");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 3, "{}{}", out.out, out.err);
    assert!(out.err.contains(".lockwary.toml"), "{}", out.err);
}

#[test]
fn an_accept_file_given_on_the_command_line_is_read_from_there() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
    repo.commit("tampered");
    let outside = tempfile::tempdir().expect("directory");
    let file = outside.path().join("accepted.toml");
    std::fs::write(&file, ENTRY).expect("file");
    let out = repo.run(&[
        "--today",
        "2026-12-28",
        "--accept",
        file.to_str().expect("utf8"),
        "HEAD~1..HEAD",
    ]);
    assert_eq!(out.code, 0, "{}", out.out);
}
