use std::fmt::Write as _;

use crate::common::{Repo, hex, json_of, pair, sri};
use crate::fixtures;

fn judged(name: &str, before: &str, after: &str) -> (crate::common::Answer, Repo) {
    let (repo, base, head) = pair(name, before, after);
    let out = repo.run(&[&format!("{base}..{head}")]);
    (out, repo)
}

#[test]
fn a_format_version_it_does_not_know_has_its_own_exit_code() {
    let cases = [
        (
            "package-lock.json",
            fixtures::npm().0.text,
            "\"lockfileVersion\": 3",
            "\"lockfileVersion\": 4",
        ),
        (
            "package-lock.json",
            fixtures::npm().0.text,
            "\"lockfileVersion\": 3,",
            "",
        ),
        (
            "pnpm-lock.yaml",
            fixtures::pnpm().0.text,
            "lockfileVersion: '9.0'",
            "lockfileVersion: '10.0'",
        ),
        (
            "pnpm-lock.yaml",
            fixtures::pnpm().0.text,
            "lockfileVersion: '9.0'",
            "lockfileVersion: '6.0'",
        ),
        (
            "yarn.lock",
            fixtures::yarn_berry().0.text,
            "version: 8\n",
            "version: 11\n",
        ),
        (
            "yarn.lock",
            fixtures::yarn_classic().0.text,
            "# yarn lockfile v1",
            "# yarn lockfile v2",
        ),
        (
            "composer.lock",
            fixtures::composer().0.text,
            "\"packages",
            "\"pakkages",
        ),
        (
            "poetry.lock",
            fixtures::poetry().0.text,
            "lock-version = \"2.0\"",
            "lock-version = \"3.0\"",
        ),
        (
            "uv.lock",
            fixtures::uv().0.text,
            "version = 1\nrevision",
            "version = 2\nrevision",
        ),
        (
            "pylock.toml",
            fixtures::pylock().0.text,
            "lock-version = \"1.0\"",
            "lock-version = \"2.0\"",
        ),
        (
            "Cargo.lock",
            fixtures::cargo().0.text,
            "version = 4",
            "version = 5",
        ),
    ];
    for (name, text, from, to) in cases {
        assert!(text.contains(from), "{name}: {from}");
        let (out, _) = judged(
            name,
            &text,
            &text.replace(from, to).replace("1.4.2", "1.4.3"),
        );
        assert_eq!(out.code, 4, "{name} {to}: {}{}", out.out, out.err);
        assert!(out.out.contains("UNKNOWN FORMAT"), "{name}: {}", out.out);
        assert!(
            !out.out.contains("0 STRONG, 0 LOOK") || out.out.contains("UNKNOWN"),
            "{}",
            out.out
        );
    }
}

#[test]
fn a_damaged_file_gives_exit_code_3_on_either_side() {
    let (lock, _) = fixtures::npm();
    let conflict = format!(
        "<<<<<<< HEAD\n{}=======\n{}>>>>>>> branch\n",
        lock.text, lock.text
    );
    let damaged: Vec<(&str, String)> = vec![
        ("a merge conflict", conflict),
        ("cut off", lock.text[..lock.text.len() / 2].to_owned()),
        (
            "a trailing comma",
            lock.text
                .replace("\"requires\": true", "\"requires\": true,"),
        ),
        ("not json", "this is not a lock file".to_owned()),
        ("a zero byte", format!("{}\0", lock.text)),
        ("empty", String::new()),
    ];
    for (what, text) in damaged {
        let (out, _) = judged("package-lock.json", &lock.text, &text);
        assert_eq!(out.code, 3, "{what}: {}{}", out.out, out.err);
        assert!(
            out.out.contains("CANNOT READ  head:"),
            "{what}: {}",
            out.out
        );
        let (out, _) = judged("package-lock.json", &text, &lock.text);
        assert_eq!(out.code, 3, "{what} on the base: {}", out.out);
        assert!(
            out.out.contains("CANNOT READ  base:"),
            "{what}: {}",
            out.out
        );
    }
}

#[test]
fn a_conflict_and_a_cut_off_file_are_damaged_in_every_format() {
    for (lock, _) in fixtures::all() {
        let conflict = format!(
            "<<<<<<< ours\n{}=======\n{}>>>>>>> theirs\n",
            lock.text, lock.text
        );
        for text in [conflict, lock.text.replace('\n', "\u{0}\n")] {
            let (out, _) = judged(lock.name, &lock.text, &text);
            assert_eq!(out.code, 3, "{}: {}{}", lock.name, out.out, out.err);
        }
        let cut = &lock.text[..lock.text.len() * 2 / 3];
        let (out, _) = judged(lock.name, &lock.text, cut);
        assert!(
            [0, 1, 3, 4].contains(&out.code),
            "{}: {}",
            lock.name,
            out.code
        );
        if matches!(lock.name, "package-lock.json" | "composer.lock") {
            assert_eq!(out.code, 3, "{} cut off: {}", lock.name, out.out);
        }
    }
}

#[test]
fn a_file_that_is_not_utf8_is_damaged() {
    let repo = Repo::new();
    repo.write("package-lock.json", &fixtures::npm().0.text);
    let base = repo.commit("base");
    std::fs::write(
        repo.path().join("package-lock.json"),
        [b'{', 0xff, 0xfe, b'}'],
    )
    .expect("file");
    let head = repo.commit("bytes");
    let out = repo.run(&[&format!("{base}..{head}")]);
    assert_eq!(out.code, 3, "{}", out.out);
    assert!(out.out.contains("not UTF-8"), "{}", out.out);
}

#[test]
fn a_doubled_key_in_json_and_yaml_is_a_finding() {
    let (lock, _) = fixtures::npm();
    let text = lock.text.replace(
        "\"version\": \"1.4.2\",",
        "\"version\": \"1.4.2\",\n      \"version\": \"9.9.9\",",
    );
    let (out, _) = judged(lock.name, &lock.text, &text);
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(out.out.contains("key \"version\" twice"), "{}", out.out);
    let (lock, _) = fixtures::pnpm();
    let text = lock.text.replace(
        "autoInstallPeers: true",
        "autoInstallPeers: true\n  autoInstallPeers: false",
    );
    let (out, _) = judged(lock.name, &lock.text, &text);
    assert_eq!(out.code, 1, "{}", out.out);
}

#[test]
fn a_doubled_key_that_was_there_before_is_not_new() {
    let (lock, _) = fixtures::npm();
    let text = lock.text.replace(
        "\"version\": \"1.4.2\",",
        "\"version\": \"1.4.2\",\n      \"version\": \"1.4.2\",",
    );
    let (out, _) = judged(lock.name, &text, &text.replace("1.4.2", "1.4.3"));
    assert!(!out.out.contains("twice appears"), "{}", out.out);
    assert_eq!(out.code, 6, "{}", out.out);
    assert!(
        out.out
            .contains("NOT FULLY READ  base: key \"version\" twice"),
        "{}",
        out.out
    );
    assert!(
        out.out
            .contains("NOT FULLY READ  head: key \"version\" twice"),
        "{}",
        out.out
    );
}

#[test]
fn nothing_from_the_file_reaches_the_terminal_raw() {
    let (lock, _) = fixtures::npm();
    let evil = "evil\u{1b}[31m\u{202e}name\nSTRONG forged";
    let head = lock
        .text
        .replace(
            "node_modules/left-helper",
            &format!(
                "node_modules/{}",
                evil.replace('\n', "\\n")
                    .replace('\u{1b}', "\\u001b")
                    .replace('\u{202e}', "\\u202e")
            ),
        )
        .replace(&sri('A'), &sri('C'));
    let (repo, base, head_id) = pair(
        lock.name,
        &lock.text.replace(
            "node_modules/left-helper",
            &format!(
                "node_modules/{}",
                evil.replace('\n', "\\n")
                    .replace('\u{1b}', "\\u001b")
                    .replace('\u{202e}', "\\u202e")
            ),
        ),
        &head,
    );
    for flag in ["--all", "--json", "--sarif", "--comment"] {
        let out = repo.run(&[flag, &format!("{base}..{head_id}")]);
        for text in [&out.out, &out.err] {
            assert!(!text.contains('\u{1b}'), "{flag}: {text:?}");
            assert!(!text.contains('\u{202e}'), "{flag}");
            assert!(!text.contains("\nSTRONG forged"), "{flag}");
        }
    }
    let out = repo.run(&[&format!("{base}..{head_id}")]);
    assert!(out.out.contains("\\u{1b}"), "{}", out.out);
}

#[test]
fn a_login_in_an_address_is_never_printed() {
    let (lock, _) = fixtures::npm();
    let with_login = lock.text.replace(
        "https://registry.npmjs.org/left-helper/",
        "https://bob:s3cr3t-token@registry.npmjs.org/left-helper/",
    );
    let moved = with_login
        .replace(
            "https://bob:s3cr3t-token@registry.npmjs.org/",
            "https://bob:s3cr3t-token@files.test/?token=abc123&x=1#frag",
        )
        .replace(&sri('A'), &sri('C'));
    let (repo, base, head) = pair(lock.name, &with_login, &moved);
    for flag in ["--all", "--json", "--sarif", "--comment"] {
        let out = repo.run(&[flag, &format!("{base}..{head}")]);
        for text in [&out.out, &out.err] {
            assert!(
                !text.contains("s3cr3t") && !text.contains("abc123") && !text.contains("bob:"),
                "{flag}: {text}"
            );
        }
    }
    let out = repo.run(&[&format!("{base}..{head}")]);
    assert!(out.out.contains("files.test"), "{}", out.out);
}

#[test]
fn a_login_in_a_package_name_or_version_is_hidden_too() {
    let (lock, _) = fixtures::cargo();
    let head = lock
        .text
        .replace(
            "name = \"left-helper\"",
            "name = \"https://bob:s3cr3t@x.test/left-helper\"",
        )
        .replace(&hex('a', 64), &hex('d', 64));
    let (repo, base, head_id) = pair(
        lock.name,
        &lock.text.replace(
            "name = \"left-helper\"",
            "name = \"https://bob:s3cr3t@x.test/left-helper\"",
        ),
        &head,
    );
    let out = repo.run(&[&format!("{base}..{head_id}")]);
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(!out.out.contains("s3cr3t"), "{}", out.out);
}

#[test]
fn deep_yaml_and_toml_and_a_flood_of_anchors_stay_small() {
    let (lock, _) = fixtures::pnpm();
    let deep = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
    let (out, _) = judged(
        lock.name,
        &lock.text,
        &format!("lockfileVersion: '9.0'\nx: {deep}\n"),
    );
    assert!(out.code == 3 || out.code == 5, "{}", out.out);
    let mut laughs = String::from("lockfileVersion: '9.0'\na: &a [x, x, x, x, x, x, x, x, x, x]\n");
    for (name, before) in [
        ("b", "a"),
        ("c", "b"),
        ("d", "c"),
        ("e", "d"),
        ("f", "e"),
        ("g", "f"),
        ("h", "g"),
        ("i", "h"),
    ] {
        _ = writeln!(
            laughs,
            "{name}: &{name} [*{before}, *{before}, *{before}, *{before}, *{before}, *{before}, *{before}, *{before}, *{before}]"
        );
    }
    let (out, _) = judged(lock.name, &lock.text, &laughs);
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(out.out.contains("a YAML anchor") && out.out.contains("a YAML alias"));
    let (lock, _) = fixtures::cargo();
    let (out, _) = judged(
        lock.name,
        &lock.text,
        &format!(
            "{}\nx = {}1{}\n",
            lock.text,
            "[".repeat(100_000),
            "]".repeat(100_000)
        ),
    );
    assert_eq!(out.code, 3, "{}", out.out);
}

#[test]
fn json_output_of_a_hostile_run_still_parses() {
    let (lock, _) = fixtures::npm();
    let (repo, base, head) = pair(lock.name, &lock.text, "{");
    let out = repo.run(&["--json", &format!("{base}..{head}")]);
    assert_eq!(out.code, 3);
    let document = json_of(&out);
    assert_eq!(document["files"][0]["status"], "unreadable");
}

#[test]
fn a_limit_has_its_own_exit_code_and_a_clear_message() {
    let (lock, _) = fixtures::npm();
    let deep = format!("{}{}", "[".repeat(50_000), "]".repeat(50_000));
    let (out, _) = judged(lock.name, &lock.text, &deep);
    assert_eq!(out.code, 5, "{}", out.out);
    assert!(
        out.out
            .contains("OVER A LIMIT  head: nested deeper than 100 levels"),
        "{}",
        out.out
    );
    let (repo, base, head) = pair(lock.name, &lock.text, &deep);
    let out = repo.run(&["--json", &format!("{base}..{head}")]);
    assert_eq!(json_of(&out)["files"][0]["errors"][0]["kind"], "limit");
}
