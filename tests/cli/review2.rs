use std::fmt::Write as _;

use crate::common::{Repo, hex, json_of, sri};

fn npm_lock(version: &str, address: &str, name: &str, integrity: Option<&str>) -> String {
    let mut text = format!(
        "\"node_modules/lodash\": {{\"version\": \"{version}\", \"resolved\": \"{address}/{name}/-/{name}-{version}.tgz\""
    );
    if let Some(integrity) = integrity {
        _ = write!(text, ", \"integrity\": \"{integrity}\"");
    }
    text.push('}');
    format!(
        "{{\"lockfileVersion\": 3, \"packages\": {{\"\": {{\"dependencies\": {{\"lodash\": \"*\"}}}}, {text}}}}}\n"
    )
}

fn manifest(range: &str) -> String {
    format!("{{\"dependencies\": {{\"lodash\": \"{range}\"}}}}")
}

fn changes(files: &[(&str, &str)], later: &[(&str, &str)]) -> (i32, Vec<String>) {
    let repo = Repo::new();
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("base");
    for (path, text) in later {
        repo.write(path, text);
    }
    repo.commit("head");
    let out = repo.run(&["--json", "--all", "HEAD~1..HEAD"]);
    let checks = json_of(&out)["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|finding| {
            format!(
                "{} {}",
                finding["severity"].as_str().unwrap_or(""),
                finding["check"].as_str().unwrap_or("")
            )
        })
        .collect();
    (out.code, checks)
}

const HOME: &str = "https://registry.npmjs.org";
const OTHER: &str = "https://mirror.example.test";

#[test]
fn a_raised_range_never_explains_another_server_name_or_lost_checksum() {
    let before = npm_lock("1.0.0", HOME, "lodash", Some(&sri('A')));
    let cases = [
        npm_lock("1.1.0", OTHER, "lodash", Some(&sri('B'))),
        npm_lock("1.1.0", HOME, "other-name", Some(&sri('B'))),
        npm_lock("1.1.0", HOME, "lodash", None),
    ];
    for head in &cases {
        let (code, checks) = changes(
            &[
                ("package-lock.json", &before),
                ("package.json", &manifest("^1.0.0")),
            ],
            &[
                ("package-lock.json", head),
                ("package.json", &manifest("^1.1.0")),
            ],
        );
        assert_eq!(code, 1, "{head} {checks:?}");
    }
    let ordinary = npm_lock("1.1.0", HOME, "lodash", Some(&sri('B')));
    let (code, _) = changes(
        &[
            ("package-lock.json", &before),
            ("package.json", &manifest("^1.0.0")),
        ],
        &[
            ("package-lock.json", &ordinary),
            ("package.json", &manifest("^1.1.0")),
        ],
    );
    assert_eq!(code, 0);
}

#[test]
fn a_new_python_version_without_hashes_is_reported_when_the_old_one_had_them() {
    let poetry = |version: &str, files: &str| {
        format!(
            "[[package]]\nname = \"requests\"\nversion = \"{version}\"\ndescription = \"\"\noptional = false\npython-versions = \"*\"\nfiles = [{files}]\n\n[metadata]\nlock-version = \"2.0\"\npython-versions = \"*\"\ncontent-hash = \"{}\"\n",
            hex('c', 64)
        )
    };
    let file = format!(
        "{{file = \"requests.whl\", hash = \"sha256:{}\"}}",
        hex('a', 64)
    );
    let (code, checks) = changes(
        &[("poetry.lock", &poetry("1.0.0", &file))],
        &[("poetry.lock", &poetry("1.1.0", ""))],
    );
    assert_eq!(code, 1, "{checks:?}");
}

fn real(
    manifest: &str,
    name: &str,
    before: &str,
    after: &str,
    lock_before: &str,
    lock_after: &str,
) -> (i32, Vec<String>) {
    changes(
        &[(name, lock_before), (manifest, before)],
        &[(name, lock_after), (manifest, after)],
    )
}

#[test]
fn files_made_by_the_real_tools_give_no_alarm_for_a_new_package_from_a_forge() {
    macro_rules! files {
        ($dir:literal, $lock:literal, $before:literal, $after:literal) => {
            real(
                $before,
                $lock,
                include_str!(concat!("../real/", $dir, "/before.json")),
                include_str!(concat!("../real/", $dir, "/after.json")),
                include_str!(concat!("../real/", $dir, "/before.lock")),
                include_str!(concat!("../real/", $dir, "/after.lock")),
            )
        };
    }
    for (code, checks) in [
        files!("yarn1", "yarn.lock", "package.json", ""),
        files!("pnpm9", "pnpm-lock.yaml", "package.json", ""),
        files!("pnpm10", "pnpm-lock.yaml", "package.json", ""),
        files!("composer", "composer.lock", "composer.json", ""),
    ] {
        assert_eq!((code, checks), (0, Vec::new()));
    }
}

#[test]
fn a_branch_that_moved_is_named_as_an_ordinary_line() {
    let cargo = |commit: &str| {
        format!(
            "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\ndependencies = [\"tool\"]\n\n[[package]]\nname = \"tool\"\nversion = \"0.2.0\"\nsource = \"git+https://github.com/acme/tool?branch=main#{commit}\"\n"
        )
    };
    let repo = Repo::new();
    repo.write("Cargo.lock", &cargo(&hex('1', 40)));
    repo.commit("base");
    repo.write("Cargo.lock", &cargo(&hex('2', 40)));
    repo.commit("head");
    let out = repo.run(&["--all", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(out.out.contains("now at 2222222"), "{}", out.out);
    assert!(out.out.contains("a branch"), "{}", out.out);
    assert!(!out.out.contains("no package changed"), "{}", out.out);
}

fn moved(unrelated: bool) -> (i32, String) {
    let one = |version: &str, letter: char| {
        let mut text = npm_lock(version, HOME, "lodash", Some(&sri(letter)));
        for _ in 0..30 {
            text.push_str(
                " 
",
            );
        }
        text
    };
    let repo = Repo::new();
    repo.write("apps/a/package-lock.json", &one("1.0.0", 'A'));
    repo.write("apps/b/package-lock.json", &one("2.0.0", 'B'));
    repo.commit("base");
    repo.git(&["rm", "-q", "-r", "apps"]);
    let (second_text, first_text) = if unrelated {
        (
            npm_lock("3.0.0", HOME, "lodash", Some(&sri('E'))),
            npm_lock("4.0.0", HOME, "lodash", Some(&sri('F'))),
        )
    } else {
        (one("2.0.0", 'B'), one("1.0.0", 'A'))
    };
    repo.write("libs/z/package-lock.json", &first_text);
    repo.write("libs/a/package-lock.json", &second_text);
    repo.commit("head");
    let out = repo.run(&["--all", "HEAD~1..HEAD"]);
    (out.code, out.out)
}

#[test]
fn moved_lock_files_are_paired_by_their_contents_and_never_guessed() {
    let (code, text) = moved(false);
    assert_eq!(code, 0, "{text}");
    let (code, text) = moved(true);
    assert_eq!(code, 6, "{text}");
}

fn many(count: usize, changed: Option<usize>) -> String {
    let mut text = String::from("{\"lockfileVersion\": 3, \"packages\": {\"\": {}");
    for n in 0..count {
        let host = if changed.is_some() {
            "mirror.example.test"
        } else {
            "registry.npmjs.org"
        };
        let letter = if changed == Some(n) { 'B' } else { 'A' };
        _ = write!(
            text,
            ",\n\"node_modules/p{n}\": {{\"version\": \"1.0.0\", \"resolved\": \"https://{host}/p{n}/-/p{n}-1.0.0.tgz\", \"integrity\": \"{}\"}}",
            sri(letter)
        );
    }
    text.push_str("}}\n");
    text
}

#[test]
fn a_mass_move_with_one_changed_checksum_groups_the_rest_and_names_the_one() {
    let (repo, one, two) =
        crate::common::pair("package-lock.json", &many(12, None), &many(12, Some(3)));
    let out = repo.run(&["--json", &format!("{one}..{two}")]);
    assert_eq!(out.code, 1, "{}", out.out);
    let found = json_of(&out);
    let findings = found["findings"].as_array().expect("findings");
    let grouped: Vec<_> = findings
        .iter()
        .filter(|finding| finding["check"] == "source-moved-many")
        .collect();
    assert_eq!(grouped.len(), 1, "{}", out.out);
    assert!(
        grouped[0]["message"]
            .as_str()
            .unwrap_or("")
            .starts_with("11 packages")
    );
    assert_eq!(
        findings
            .iter()
            .filter(|finding| finding["check"] == "checksum-changed" && finding["package"] == "p3")
            .count(),
        1,
        "{}",
        out.out
    );
}

#[test]
fn a_checksum_with_another_cache_key_than_the_metadata_is_a_mismatch() {
    let (lock, _) = crate::fixtures::yarn_berry();
    let head = lock.text.replacen("checksum: 10c0/", "checksum: 9/", 1);
    assert_ne!(head, lock.text);
    let (repo, one, two) = crate::common::pair(lock.name, &lock.text, &head);
    let out = repo.run(&["--json", &format!("{one}..{two}")]);
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(
        out.out.contains("another cache key than __metadata"),
        "{}",
        out.out
    );
}
