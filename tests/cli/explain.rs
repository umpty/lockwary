use std::fmt::Write as _;

use crate::common::{Repo, hex, json_of, sri};
use crate::fixtures;

#[test]
fn a_source_the_manifest_asks_for_is_ordinary_and_one_it_does_not_is_strong() {
    let (lock, _) = fixtures::npm();
    let moved = lock.text.replace(
        "https://registry.npmjs.org/left-helper/-/left-helper-1.4.2.tgz",
        "git+ssh://git@github.com/acme/left-helper.git#1111111111111111111111111111111111111111",
    );
    let before = "{\"dependencies\": {\"left-helper\": \"^1.4.2\", \"fast-thing\": \"^3.0.0\"}}";
    let after = "{\"dependencies\": {\"left-helper\": \"github:acme/left-helper#1111111111111111111111111111111111111111\", \"fast-thing\": \"^3.0.0\"}}";

    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write("package.json", before);
    repo.commit("base");
    repo.write("package.json", after);
    repo.write(lock.name, &moved);
    repo.commit("explained");
    let out = repo.run(&["--all", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(out.out.contains("left-helper"), "{}", out.out);

    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write("package.json", before);
    repo.commit("base");
    repo.write(lock.name, &moved);
    repo.commit("unexplained");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(
        out.out.contains("STRONG  left-helper 1.4.2  now from"),
        "{}",
        out.out
    );
}

#[test]
fn a_patch_table_in_cargo_toml_explains_a_crate_from_git() {
    let (lock, _) = fixtures::cargo();
    let moved = lock
        .text
        .replace(
            "name = \"left-helper\"\nversion = \"1.4.2\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"",
            "name = \"left-helper\"\nversion = \"1.4.2\"\nsource = \"git+https://github.com/acme/left-helper?rev=1111111#1111111111111111111111111111111111111111\"",
        )
        .replace(&format!("checksum = \"{}\"\n", hex('a', 64)), "");
    assert_ne!(moved, lock.text);
    let manifest = "[workspace]\nmembers = [\"demo\"]\n";
    let patched = format!(
        "{manifest}\n[patch.crates-io]\nleft_helper = {{ git = \"https://github.com/acme/left-helper\", rev = \"1111111\" }}\n"
    );
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write("Cargo.toml", manifest);
    repo.commit("base");
    repo.write(lock.name, &moved);
    repo.write("Cargo.toml", &patched);
    repo.commit("patched");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write("Cargo.toml", manifest);
    repo.commit("base");
    repo.write(lock.name, &moved);
    repo.commit("not patched");
    let out = repo.run(&["--json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 1, "{}", out.out);
    let checks: Vec<String> = json_of(&out)["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|finding| finding["check"].as_str().unwrap_or("").to_owned())
        .collect();
    assert_eq!(
        checks,
        ["source-moved"],
        "the checksum that goes with a move is not a second finding"
    );
}

#[test]
fn a_changed_index_in_the_manifest_explains_another_index_in_uv_lock() {
    let (lock, _) = fixtures::uv();
    let moved = lock
        .text
        .replace("https://pypi.org/simple", "https://mirror.test/simple");
    let before = "[project]\nname = \"demo\"\ndependencies = [\"left-helper\", \"fast-thing\"]\n";
    let after = format!(
        "{before}\n[[tool.uv.index]]\nname = \"mirror\"\nurl = \"https://mirror.test/simple\"\ndefault = true\n"
    );
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write("pyproject.toml", before);
    repo.commit("base");
    repo.write(lock.name, &moved);
    repo.write("pyproject.toml", &after);
    repo.commit("mirror");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write("pyproject.toml", before);
    repo.commit("base");
    repo.write(lock.name, &moved);
    repo.commit("mirror without a word");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 1, "{}", out.out);
}

#[test]
fn a_manifest_that_cannot_be_read_is_said() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.write("package.json", "{ not json");
    repo.commit("base");
    repo.write(
        lock.name,
        &lock
            .text
            .replace(&sri('A'), &sri('Z'))
            .replace("1.4.2", "1.4.3"),
    );
    repo.commit("update");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(
        out.out.contains("the manifest could not be read"),
        "{}",
        out.out
    );
}

#[test]
fn another_owner_with_the_same_commit_is_a_look_and_with_another_commit_a_strong() {
    let (lock, _) = fixtures::composer();
    let moved = lock
        .text
        .replace(
            "https://github.com/acme/log.git",
            "https://github.com/renamed/log.git",
        )
        .replace(
            "https://api.github.com/repos/acme/log/",
            "https://api.github.com/repos/renamed/log/",
        );
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    repo.write(lock.name, &moved);
    repo.commit("transferred");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(
        out.out.contains(
            "LOOK    acme/log 2.1.0  now from github.com/renamed/log, was github.com/acme/log"
        ),
        "{}",
        out.out
    );
    repo.write(lock.name, &moved.replace(&hex('a', 40), &hex('c', 40)));
    repo.commit("and another commit");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 1, "{}", out.out);
}

#[test]
fn a_package_from_a_host_nothing_else_uses_is_a_look_once() {
    let (lock, _) = fixtures::npm();
    let added = lock
        .text
        .replace(
            "    \"node_modules/left-helper\"",
            &format!(
                "    \"node_modules/odd-one\": {{\"version\": \"1.0.0\", \"resolved\": \"https://files.test/odd-one/-/odd-one-1.0.0.tgz\", \"integrity\": \"{}\"}},\n    \"node_modules/odd-two\": {{\"version\": \"1.0.0\", \"resolved\": \"https://files.test/odd-two/-/odd-two-1.0.0.tgz\", \"integrity\": \"{}\"}},\n    \"node_modules/left-helper\"",
                sri('Q'),
                sri('R')
            ),
        )
        .replace("\"left-helper\": \"^1.4.2\"", "\"left-helper\": \"^1.4.2\",\n        \"odd-one\": \"^1\",\n        \"odd-two\": \"^1\"");
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    repo.write(lock.name, &added);
    repo.commit("added");
    let out = repo.run(&["--json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    let document = json_of(&out);
    let found: Vec<&serde_json::Value> = document["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|finding| finding["check"] == "new-host")
        .collect();
    assert_eq!(found.len(), 1, "{}", out.out);
    assert!(
        found[0]["message"]
            .as_str()
            .unwrap_or("")
            .starts_with("2 new packages from files.test"),
        "{}",
        out.out
    );
}

fn checks(out: &crate::common::Answer) -> Vec<String> {
    json_of(out)["findings"]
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
        .collect()
}

#[test]
fn another_owner_and_a_new_version_is_a_look() {
    let (lock, _) = fixtures::composer();
    let moved = lock
        .text
        .replace(
            "https://github.com/acme/log.git",
            "https://github.com/renamed/log.git",
        )
        .replace(
            "https://api.github.com/repos/acme/log/",
            "https://api.github.com/repos/renamed/log/",
        )
        .replace(&hex('a', 40), &hex('c', 40))
        .replace("2.1.0", "2.2.0");
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    repo.write(lock.name, &moved);
    repo.commit("new version");
    let out = repo.run(&["--json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert_eq!(checks(&out), ["LOOK source-moved"]);
}

#[test]
fn a_new_plugin_and_a_patch_that_changed_are_looks() {
    let (lock, _) = fixtures::composer();
    let added = lock.text.replace(
        "    \"packages-dev\": [],",
        "    \"packages-dev\": [{\"name\": \"acme/plug\", \"version\": \"1.0.0\", \"type\": \"composer-plugin\", \"dist\": {\"type\": \"zip\", \"url\": \"https://api.github.com/repos/acme/plug/zipball/1\", \"reference\": \"1\"}, \"source\": {\"type\": \"git\", \"url\": \"https://github.com/acme/plug.git\", \"reference\": \"1\"}}],",
    );
    let repo = Repo::new();
    repo.write(lock.name, &lock.text);
    repo.commit("base");
    repo.write(lock.name, &added);
    repo.commit("plugin");
    let out = repo.run(&["--json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(
        checks(&out).contains(&"LOOK plugin".to_owned()),
        "{:?}",
        checks(&out)
    );

    let (lock, _) = fixtures::yarn_berry();
    let patched = |hash: &str| {
        format!(
            "{}\n\"left-helper@patch:left-helper@npm%3A1.4.2#./patches/x.patch::version=1.4.2&hash={hash}&locator=demo%40workspace%3A.\":\n  version: 1.4.2\n  resolution: \"left-helper@patch:left-helper@npm%3A1.4.2#./patches/x.patch::version=1.4.2&hash={hash}&locator=demo%40workspace%3A.\"\n  checksum: 10c0/{}\n  languageName: node\n  linkType: hard\n",
            lock.text,
            hex('9', 128)
        )
    };
    let repo = Repo::new();
    repo.write(lock.name, &patched("abc123"));
    repo.commit("base");
    repo.write(
        lock.name,
        &patched("def456").replace(&hex('9', 128), &hex('8', 128)),
    );
    repo.commit("patch edited");
    let out = repo.run(&["--json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert_eq!(checks(&out), ["LOOK patch-changed"]);
}

#[test]
fn a_git_commit_that_may_move_is_a_look_and_an_unknown_algorithm_is_said() {
    let (lock, _) = fixtures::npm();
    let git = |commit: char| {
        lock.text.replace(
            "https://registry.npmjs.org/left-helper/-/left-helper-1.4.2.tgz",
            &format!(
                "git+ssh://git@github.com/acme/left-helper.git#{}",
                hex(commit, 40)
            ),
        )
    };
    let repo = Repo::new();
    repo.write(lock.name, &git('1'));
    repo.commit("base");
    repo.write(lock.name, &git('2'));
    repo.commit("moved");
    let out = repo.run(&["--json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert_eq!(checks(&out), ["LOOK commit-changed"]);

    let old = lock
        .text
        .replace(&sri('A'), "sha1-qvuzBu5N6Ba3sUQhkgMJWWvFqBY=")
        .replace(&sri('B'), "sha1-aaaaaaaaaaaaaaaaaaaaaaaaaaa=");
    let repo = Repo::new();
    repo.write(lock.name, &old);
    repo.commit("base");
    repo.write(lock.name, &lock.text);
    repo.commit("stronger hash");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(
        out.out
            .contains("2 checksums not compared, the algorithm changed from sha1 to sha512"),
        "{}",
        out.out
    );
}

#[test]
fn a_copy_that_went_away_is_not_a_checksum_that_was_removed() {
    let copy = |with_hash: bool, nested: bool| {
        let mut text = String::from(
            "{\n  \"name\": \"demo\",\n  \"lockfileVersion\": 3,\n  \"packages\": {\n    \"\": {\"dependencies\": {\"tool\": \"^1\"}},\n",
        );
        _ = write!(
            text,
            "    \"node_modules/tool\": {{\"version\": \"1.0.0\", \"resolved\": \"https://registry.npmjs.org/tool/-/tool-1.0.0.tgz\", \"integrity\": \"{}\", \"dependencies\": {{\"yp\": \"^21\"}}}}",
            sri('T')
        );
        if nested {
            _ = write!(
                text,
                ",\n    \"node_modules/tool/node_modules/yp\": {{\"version\": \"21.1.1\", \"resolved\": \"https://registry.npmjs.org/yp/-/yp-21.1.1.tgz\", \"integrity\": \"{}\"}}",
                sri('Y')
            );
        }
        let hash = if with_hash {
            format!(", \"integrity\": \"{}\"", sri('Y'))
        } else {
            String::new()
        };
        _ = write!(
            text,
            ",\n    \"packages/x/node_modules/yp\": {{\"version\": \"21.1.1\"{hash}}}\n  }}\n}}\n"
        );
        text
    };
    let repo = Repo::new();
    repo.write("package-lock.json", &copy(false, true));
    repo.commit("base");
    repo.write("package-lock.json", &copy(false, false));
    repo.commit("the copy with the checksum went away");
    let out = repo.run(&["--json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(
        !checks(&out).iter().any(|check| check.contains("checksum")),
        "{:?}",
        checks(&out)
    );
    repo.write("package-lock.json", &copy(true, false));
    repo.commit("a checksum appears");
    repo.write("package-lock.json", &copy(false, false));
    repo.commit("and goes again");
    let out = repo.run(&["--json", "HEAD~1..HEAD"]);
    assert_eq!(out.code, 1, "{}", out.out);
    assert_eq!(checks(&out), ["STRONG checksum-removed"]);
}
