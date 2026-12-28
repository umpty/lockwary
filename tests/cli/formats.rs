use serde_json::Value;

use crate::common::Repo;
use crate::fixtures;

fn judged(repo: &Repo, base: &str, head: &str) -> (i32, Value, String) {
    let out = repo.run(&["--json", &format!("{base}..{head}")]);
    let document: Value = serde_json::from_str(&out.out)
        .unwrap_or_else(|error| panic!("{error}: {} {}", out.out, out.err));
    (out.code, document, out.out)
}

fn findings(document: &Value) -> Vec<(String, String)> {
    document["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|finding| {
            (
                finding["check"].as_str().unwrap_or("").to_owned(),
                finding["severity"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

#[test]
fn every_kind_of_change_in_every_format_is_found() {
    for (lock, tampers) in fixtures::all() {
        for tamper in tampers {
            let repo = Repo::new();
            repo.write(lock.name, &lock.text);
            let base = repo.commit("base");
            assert!(
                lock.text.contains(&tamper.from),
                "{} {}: the edit does not apply",
                lock.name,
                tamper.what
            );
            let mut edited = lock.text.replace(&tamper.from, &tamper.to);
            for (from, to) in &tamper.then {
                edited = edited.replace(from, to);
            }
            repo.write(lock.name, &edited);
            let head = repo.commit("tampered");
            let (code, document, raw) = judged(&repo, &base, &head);
            let found = findings(&document);
            assert!(
                found.contains(&(tamper.check.to_owned(), tamper.severity.to_owned())),
                "{} {}: wanted {} {}, got {found:?}\n{raw}",
                lock.name,
                tamper.what,
                tamper.check,
                tamper.severity
            );
            assert_eq!(
                code,
                i32::from(tamper.severity == "STRONG"),
                "{} {}",
                lock.name,
                tamper.what
            );
        }
    }
}

#[test]
fn an_unchanged_lock_file_gives_nothing() {
    for (lock, _) in fixtures::all() {
        let repo = Repo::new();
        repo.write(lock.name, &lock.text);
        let base = repo.commit("base");
        repo.write("README", "x");
        let head = repo.commit("other");
        let (code, document, _) = judged(&repo, &base, &head);
        assert_eq!(code, 0, "{}", lock.name);
        assert_eq!(findings(&document).len(), 0);
        assert_eq!(document["unchanged_files"], 1);
    }
}
