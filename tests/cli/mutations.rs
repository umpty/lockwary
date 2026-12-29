//! Seven checks of which a review broke the code without any test noticing.

use std::fmt::Write as _;

use crate::common::{Repo, hex, json_of, pair, sri};
use crate::fixtures;

fn npm_many(count: usize, moved: usize, host_of_moved: &str) -> String {
    let mut text = String::from("{\"lockfileVersion\": 3, \"packages\": {\"\": {}");
    for n in 0..count {
        let host = if n < moved {
            host_of_moved
        } else {
            "registry.npmjs.org"
        };
        _ = write!(
            text,
            ",\n\"node_modules/p{n}\": {{\"version\": \"1.0.0\", \"resolved\": \"https://{host}/p{n}/-/p{n}-1.0.0.tgz\", \"integrity\": \"{}\"}}",
            sri('A')
        );
    }
    text.push_str("}}\n");
    text
}

#[test]
fn the_share_of_a_mass_move_counts() {
    let (repo, one, two) = pair(
        "package-lock.json",
        &npm_many(20, 0, ""),
        &npm_many(20, 4, "mirror.test"),
    );
    let out = repo.run(&[&format!("{one}..{two}")]);
    assert_eq!(out.code, 1, "{}", out.out);
    assert_eq!(out.out.matches("  STRONG ").count(), 4, "{}", out.out);
    let (repo, one, two) = pair(
        "package-lock.json",
        &npm_many(20, 0, ""),
        &npm_many(20, 20, "mirror.test"),
    );
    let out = repo.run(&[&format!("{one}..{two}")]);
    assert_eq!(out.code, 0, "{}", out.out);
}

#[test]
fn packages_that_no_longer_record_an_address_are_said() {
    let (lock, _) = fixtures::npm();
    let head = lock.text.replace(
        "\"resolved\": \"https://registry.npmjs.org/left-helper/-/left-helper-1.4.2.tgz\",",
        "",
    );
    let (repo, one, two) = pair(lock.name, &lock.text, &head);
    let out = repo.run(&[&format!("{one}..{two}")]);
    assert!(
        out.out.contains("1 packages no longer record an address"),
        "{}",
        out.out
    );
}

#[test]
fn a_doubled_key_in_the_base_does_not_hide_a_new_one() {
    let (lock, _) = fixtures::npm();
    let twice = |text: &str, what: &str| text.replace(what, &format!("{what}\n      {what}"));
    let base = twice(&lock.text, "\"version\": \"1.4.2\",");
    let head = twice(&base, "\"version\": \"3.0.0\",");
    let (repo, one, two) = pair(lock.name, &base, &head);
    let out = repo.run(&["--json", &format!("{one}..{two}")]);
    let checks: Vec<String> = json_of(&out)["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|finding| finding["check"].as_str().unwrap_or("").to_owned())
        .collect();
    assert_eq!(checks, ["ambiguous"], "{}", out.out);
    assert_eq!(out.code, 1);
}

#[test]
fn an_accepted_finding_lasts_through_its_last_day() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write(
        ".lockwary.toml",
        &format!(
            "[[accept]]\nfile = \"package-lock.json\"\ncheck = \"checksum-changed\"\npackage = \"left-helper\"\nversion = \"1.4.2\"\nafter = \"sha512:{}\"\nreason = \"x\"\nuntil = \"2027-03-01\"\n",
            &"082".repeat(43)[..128]
        ),
    );
    repo.commit("base");
    repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
    repo.commit("tampered");
    let last = repo.run(&["--today", "2027-03-01", "HEAD~1..HEAD"]);
    assert_eq!(last.code, 0, "{}", last.out);
    let after = repo.run(&["--today", "2027-03-02", "HEAD~1..HEAD"]);
    assert_eq!(after.code, 1, "{}", after.out);
    let before = repo.run(&["--today", "2027-02-28", "HEAD~1..HEAD"]);
    assert_eq!(before.code, 0, "{}", before.out);
}

#[test]
fn a_composer_entry_whose_two_references_differ_is_strong() {
    let (lock, _) = fixtures::composer();
    let head = lock
        .text
        .replace(
            &format!(
                "\"url\": \"https://api.github.com/repos/acme/log/zipball/{}\",\n                \"reference\": \"{}\"",
                hex('a', 40),
                hex('a', 40)
            ),
            &format!(
                "\"url\": \"https://files.test/log.zip\",\n                \"reference\": \"{}\"",
                hex('9', 40)
            ),
        );
    assert_ne!(head, lock.text);
    let (repo, one, two) = pair(lock.name, &lock.text, &head);
    let out = repo.run(&["--json", &format!("{one}..{two}")]);
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(out.out.contains("\"check\":\"mismatch\""), "{}", out.out);
}

#[test]
fn a_uv_tag_names_a_commit_that_must_not_move() {
    let uv = |commit: char| {
        format!(
            "version = 1\n\n[[package]]\nname = \"a\"\nversion = \"1.0\"\nsource = {{ git = \"https://github.com/o/a?tag=v1#{}\" }}\n\n[[package]]\nname = \"root\"\nsource = {{ virtual = \".\" }}\ndependencies = [{{ name = \"a\" }}]\n",
            hex(commit, 40)
        )
    };
    let (repo, one, two) = pair("uv.lock", &uv('1'), &uv('2'));
    let out = repo.run(&["--json", &format!("{one}..{two}")]);
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(
        out.out.contains("\"severity\":\"STRONG\"") && out.out.contains("commit-changed"),
        "{}",
        out.out
    );
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_in_a_commit_is_said_and_not_green() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    std::fs::remove_file(repo.path().join(lock.name)).expect("remove");
    std::os::unix::fs::symlink("x", repo.path().join(lock.name)).expect("link");
    repo.commit("link");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_ne!(out.code, 0);
    assert!(out.out.contains("symbolic link"), "{}", out.out);
}
