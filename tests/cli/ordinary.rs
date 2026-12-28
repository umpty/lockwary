use crate::common::{hex, json_of, pair, sri};
use crate::fixtures;

fn bump(text: &str) -> String {
    text.replace("1.4.2", "1.4.3")
        .replace("2.1.0", "2.2.0")
        .replace(&sri('A'), &sri('Z'))
        .replace(&hex('a', 128), &hex('e', 128))
        .replace(&hex('a', 64), &hex('e', 64))
        .replace(&hex('a', 40), &hex('e', 40))
        .replace(&hex('1', 40), &hex('4', 40))
}

#[test]
fn an_ordinary_update_gives_no_alarm_in_any_format() {
    for (lock, _) in fixtures::all() {
        let (repo, base, head) = pair(lock.name, &lock.text, &bump(&lock.text));
        assert_ne!(lock.text, bump(&lock.text), "{}", lock.name);
        let out = repo.run(&["--json", &format!("{base}..{head}")]);
        assert_eq!(out.code, 0, "{}: {}", lock.name, out.out);
        let document = json_of(&out);
        assert_eq!(
            document["findings"].as_array().map(Vec::len),
            Some(0),
            "{}: {}",
            lock.name,
            out.out
        );
        assert!(
            document["ordinary_changes"].as_u64().unwrap_or(0) >= 1,
            "{}: {}",
            lock.name,
            out.out
        );
    }
}

#[test]
fn packages_that_come_and_go_are_ordinary() {
    let (lock, _) = fixtures::npm();
    let added = lock.text.replace(
        "    \"node_modules/left-helper\"",
        &format!(
            "    \"node_modules/new-one\": {{\n      \"version\": \"1.0.0\",\n      \"resolved\": \"https://registry.npmjs.org/new-one/-/new-one-1.0.0.tgz\",\n      \"integrity\": \"{}\"\n    }},\n    \"node_modules/left-helper\"",
            sri('Q')
        ),
    ).replace("\"left-helper\": \"^1.4.2\"", "\"left-helper\": \"^1.4.2\",\n        \"new-one\": \"^1.0.0\"");
    let (repo, base, head) = pair(lock.name, &lock.text, &added);
    let out = repo.run(&["--all", &format!("{base}..{head}")]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(out.out.contains("new-one added 1.0.0"), "{}", out.out);
    let out = repo.run(&["--all", &format!("{head}..{base}")]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(out.out.contains("new-one removed 1.0.0"), "{}", out.out);
}

#[test]
fn text_says_how_many_changes_are_ordinary() {
    let (lock, _) = fixtures::npm();
    let (repo, base, head) = pair(lock.name, &lock.text, &bump(&lock.text));
    let out = repo.run(&[&format!("{base}..{head}")]);
    assert_eq!(out.code, 0);
    assert!(
        out.out
            .contains("1 other changes are ordinary. --all shows them."),
        "{}",
        out.out
    );
}

#[test]
fn a_new_install_script_and_an_orphan_are_looked_at_but_do_not_fail() {
    let (lock, _) = fixtures::npm();
    let added = lock.text.replace(
        "    \"node_modules/left-helper\"",
        &format!(
            "    \"node_modules/loud-thing\": {{\n      \"version\": \"1.0.0\",\n      \"resolved\": \"https://registry.npmjs.org/loud-thing/-/loud-thing-1.0.0.tgz\",\n      \"integrity\": \"{}\",\n      \"hasInstallScript\": true\n    }},\n    \"node_modules/left-helper\"",
            sri('Q')
        ),
    );
    let (repo, base, head) = pair(lock.name, &lock.text, &added);
    let out = repo.run(&["--json", &format!("{base}..{head}")]);
    assert_eq!(out.code, 0, "{}", out.out);
    let checks: Vec<String> = json_of(&out)["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|finding| format!("{} {}", finding["severity"], finding["check"]))
        .collect();
    assert!(
        checks.contains(&"\"LOOK\" \"install-script\"".to_owned()),
        "{checks:?}"
    );
    assert!(
        checks.contains(&"\"LOOK\" \"unneeded\"".to_owned()),
        "{checks:?}"
    );
    let out = repo.run(&["--fail-on", "look", &format!("{base}..{head}")]);
    assert_eq!(out.code, 1);
}

#[test]
fn a_look_alike_name_is_a_look_only_when_it_is_new() {
    let (lock, _) = fixtures::npm();
    let with = |names: &[&str]| {
        let mut text = lock.text.clone();
        for name in names {
            text = text.replace(
                "    \"node_modules/left-helper\"",
                &format!(
                    "    \"node_modules/{name}\": {{\n      \"version\": \"1.0.0\",\n      \"resolved\": \"https://registry.npmjs.org/{name}/-/{name}-1.0.0.tgz\",\n      \"integrity\": \"{}\"\n    }},\n    \"node_modules/left-helper\"",
                    sri('Q')
                ),
            );
        }
        text.replace(
            "\"left-helper\": \"^1.4.2\"",
            &format!(
                "\"left-helper\": \"^1.4.2\",\n        {}",
                names
                    .iter()
                    .map(|name| format!("\"{name}\": \"^1.0.0\""))
                    .collect::<Vec<_>>()
                    .join(",\n        ")
            ),
        )
    };
    let (repo, base, head) = pair(
        "package-lock.json",
        &with(&["lodash"]),
        &with(&["lodash", "1odash"]),
    );
    let out = repo.run(&["--json", &format!("{base}..{head}")]);
    let document = json_of(&out);
    assert!(
        document["findings"]
            .as_array()
            .expect("findings")
            .iter()
            .any(|finding| finding["check"] == "lookalike"),
        "{}",
        out.out
    );
    assert_eq!(out.code, 0);
    let (repo, base, head) = pair(
        "package-lock.json",
        &with(&["lodash", "1odash"]),
        &with(&["lodash", "1odash", "left-pad"]),
    );
    let out = repo.run(&["--json", &format!("{base}..{head}")]);
    assert!(
        !json_of(&out)["findings"]
            .as_array()
            .expect("findings")
            .iter()
            .any(|finding| finding["check"] == "lookalike")
    );
}
