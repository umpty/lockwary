use std::fmt::Write as _;

use crate::common::{Repo, hex, json_of, pair, sri};
use crate::fixtures;

fn verdict(name: &str, base: &str, head: &str) -> (i32, Vec<String>) {
    let (repo, one, two) = pair(name, base, head);
    let out = repo.run(&["--json", "--all", &format!("{one}..{two}")]);
    (out.code, found(&out))
}

fn found(out: &crate::common::Answer) -> Vec<String> {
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

fn entry(name: &str, version: &str, address: &str, integrity: Option<&str>) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    let mut text = format!(
        "\"node_modules/{name}\": {{\"version\": \"{version}\", \"resolved\": \"{address}/{name}/-/{base}-{version}.tgz\""
    );
    if let Some(integrity) = integrity {
        _ = write!(text, ", \"integrity\": \"{integrity}\"");
    }
    text.push('}');
    text
}

fn npm(entries: &[String]) -> String {
    format!(
        "{{\"lockfileVersion\": 3, \"packages\": {{\"\": {{\"dependencies\": {{\"lodash\": \"*\"}}}}, {}}}}}\n",
        entries.join(",\n")
    )
}

const NPM: &str = "https://registry.npmjs.org";

fn lodash(version: &str, address: &str, integrity: Option<&str>) -> String {
    npm(&[entry("lodash", version, address, integrity)])
}

mod pnpm {
    use super::*;

    fn project(hash: char) -> String {
        format!(
            "lockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n      express:\n        specifier: ^4\n        version: 4.0.0\npackages:\n  express@4.0.0:\n    resolution: {{integrity: {}}}\nsnapshots:\n  express@4.0.0: {{}}\n",
            sri(hash)
        )
    }

    fn itself() -> String {
        format!(
            "lockfileVersion: '9.0'\nimporters:\n  .:\n    packageManagerDependencies:\n      pnpm:\n        specifier: 12.0.0\n        version: 12.0.0\npackages:\n  pnpm@12.0.0:\n    resolution: {{integrity: {}}}\nsnapshots:\n  pnpm@12.0.0: {{}}\n",
            sri('P')
        )
    }

    #[test]
    fn both_documents_of_a_current_pnpm_file_are_read() {
        let two = |hash| format!("{}---\n{}", itself(), project(hash));
        let (code, checks) = verdict("pnpm-lock.yaml", &two('A'), &two('B'));
        assert_eq!(
            (code, checks),
            (1, vec!["STRONG checksum-changed".to_owned()])
        );
        let (code, checks) = verdict("pnpm-lock.yaml", &project('A'), &two('A'));
        assert_eq!(
            (code, checks),
            (0, Vec::new()),
            "pinning the manager is no alarm"
        );
    }

    #[test]
    fn a_document_that_is_no_lockfile_is_not_green() {
        let odd = format!("{}---\nsomething: else\n", project('A'));
        let (code, _) = verdict("pnpm-lock.yaml", &project('A'), &odd);
        assert_eq!(code, 6);
    }

    #[test]
    fn a_doubled_key_on_both_sides_is_not_green() {
        let (lock, _) = fixtures::npm();
        let doubled = |letter| {
            let first = lock.text.clone();
            let second = lock.text.clone();
            let first = first.replace(&sri('A'), &sri(letter));
            let body = |text: &str| {
                text[text.find("\"packages\"").expect("packages")..text.rfind('}').expect("end")]
                    .to_owned()
            };
            format!(
                "{{\"lockfileVersion\": 3, {}, {}}}\n",
                body(&first).trim_end(),
                body(&second).trim_end()
            )
        };
        let (code, _) = verdict("package-lock.json", &doubled('B'), &doubled('C'));
        assert_eq!(code, 6);
    }
}

mod checksums {
    use super::*;

    #[test]
    fn a_weaker_checksum_for_one_package_is_strong_and_a_stronger_one_for_all_is_a_note() {
        let two = |a: &str, b: &str| {
            npm(&[
                entry("lodash", "1.0.0", NPM, Some(a)),
                entry("other", "1.0.0", NPM, Some(b)),
            ])
        };
        let sha1 = "sha1-qvuzBu5N6Ba3sUQhkgMJWWvFqBY=";
        let (code, checks) = verdict(
            "package-lock.json",
            &two(&sri('A'), &sri('B')),
            &two(sha1, &sri('B')),
        );
        assert_eq!(
            (code, checks),
            (1, vec!["STRONG checksum-changed".to_owned()])
        );
        let (code, checks) = verdict(
            "package-lock.json",
            &two(sha1, sha1),
            &two(&sri('A'), &sri('B')),
        );
        assert_eq!((code, checks), (0, Vec::new()));
        let (code, checks) = verdict(
            "package-lock.json",
            &two(&sri('A'), &sri('B')),
            &two(sha1, sha1),
        );
        assert_eq!(code, 1, "{checks:?}");
        let (code, _) = verdict("package-lock.json", &two(sha1, sha1), &two(&sri('A'), sha1));
        assert_eq!(code, 1, "another kind for some packages only");
    }

    #[test]
    fn one_yarn_entry_with_another_cache_key_is_strong_and_a_new_cache_key_for_all_is_not() {
        let (lock, _) = fixtures::yarn_berry();
        let one = lock.text.replacen(
            &format!("10c0/{}", hex('a', 128)),
            &format!("10/{}", hex('a', 128)),
            1,
        );
        let (code, checks) = verdict("yarn.lock", &lock.text, &one);
        assert_eq!(code, 1, "{checks:?}");
        let all = lock
            .text
            .replace("10c0/", "10c1/")
            .replace("cacheKey: 10c0", "cacheKey: 10c1");
        let (code, checks) = verdict("yarn.lock", &lock.text, &all);
        assert_eq!((code, checks), (0, Vec::new()));
    }

    #[test]
    fn many_packages_that_move_with_their_checksums_gone_or_over_http_are_not_one_look() {
        let many = |address: &str, with: bool| {
            let entries: Vec<String> = (0..12)
                .map(|n| {
                    entry(
                        &format!("p{n}"),
                        "1.0.0",
                        address,
                        with.then(|| sri('A')).as_deref(),
                    )
                })
                .collect();
            npm(&entries)
        };
        let (code, checks) = verdict(
            "package-lock.json",
            &many(NPM, true),
            &many("https://mirror.test", false),
        );
        assert_eq!(code, 1);
        assert!(
            checks
                .iter()
                .filter(|check| *check == "STRONG checksum-removed")
                .count()
                == 12,
            "{checks:?}"
        );
        let (code, checks) = verdict(
            "package-lock.json",
            &many(NPM, true),
            &many("http://mirror.test", true),
        );
        assert_eq!(code, 1, "{checks:?}");
        assert!(
            checks.iter().any(|check| check == "STRONG insecure-source"),
            "{checks:?}"
        );
        let (code, checks) = verdict(
            "package-lock.json",
            &many(NPM, true),
            &many("https://mirror.test", true),
        );
        assert_eq!(
            (code, checks),
            (0, vec!["LOOK source-moved-many".to_owned()])
        );
    }
}

mod versions {
    use super::*;

    #[test]
    fn a_new_version_cannot_point_at_another_package_or_lack_a_checksum() {
        let (code, checks) = verdict(
            "package-lock.json",
            &lodash("4.17.21", NPM, Some(&sri('A'))),
            &npm(&[format!(
                "\"node_modules/lodash\": {{\"version\": \"4.17.22\", \"resolved\": \"{NPM}/left-pad/-/left-pad-1.3.0.tgz\", \"integrity\": \"{}\"}}",
                sri('B')
            )]),
        );
        assert_eq!((code, checks), (1, vec!["STRONG mismatch".to_owned()]));
        let two = |integrity: Option<&str>| {
            npm(&[
                entry("lodash", "4.17.22", NPM, integrity),
                entry("other", "1.0.0", NPM, Some(&sri('C'))),
            ])
        };
        let before = npm(&[
            entry("lodash", "4.17.21", NPM, Some(&sri('A'))),
            entry("other", "1.0.0", NPM, Some(&sri('C'))),
        ]);
        let (code, checks) = verdict("package-lock.json", &before, &two(None));
        assert_eq!(
            (code, checks),
            (1, vec!["STRONG checksum-removed".to_owned()])
        );
    }

    #[test]
    fn yarn_one_and_pnpm_check_the_name_in_the_address_too() {
        let (lock, _) = fixtures::yarn_classic();
        let moved = lock
            .text
            .replace(
                "fast-thing@^3.0.0:\n  version \"3.0.0\"",
                "fast-thing@^3.0.0:\n  version \"3.0.1\"",
            )
            .replace(
                "https://registry.yarnpkg.com/fast-thing/-/fast-thing-3.0.0.tgz",
                "https://registry.yarnpkg.com/left-helper/-/left-helper-1.4.2.tgz",
            );
        let (code, checks) = verdict("yarn.lock", &lock.text, &moved);
        assert_eq!(code, 1, "{checks:?}");
        assert!(checks.contains(&"STRONG mismatch".to_owned()), "{checks:?}");
        let (lock, _) = fixtures::pnpm();
        let moved = lock.text.replace(
            &format!("  fast-thing@3.0.0:\n    resolution: {{integrity: {}}}", sri('B')),
            &format!("  fast-thing@3.0.0:\n    resolution: {{integrity: {}, tarball: 'https://registry.npmjs.org/left-helper/-/left-helper-1.4.2.tgz'}}", sri('B')),
        );
        assert_ne!(moved, lock.text);
        let (code, checks) = verdict("pnpm-lock.yaml", &lock.text, &moved);
        assert_eq!(code, 1, "{checks:?}");
        assert!(checks.contains(&"STRONG mismatch".to_owned()), "{checks:?}");
    }

    #[test]
    fn another_feed_on_the_same_host_and_plain_http_for_new_packages_are_strong() {
        let feed = |name: &str| format!("https://corp.test/api/npm/{name}");
        let (code, checks) = verdict(
            "package-lock.json",
            &lodash("1.0.0", &feed("private"), Some(&sri('A'))),
            &lodash("1.0.1", &feed("public"), Some(&sri('B'))),
        );
        assert_eq!((code, checks), (1, vec!["STRONG source-moved".to_owned()]));
        let before = lodash("1.0.0", NPM, Some(&sri('A')));
        let after = npm(&[
            entry("lodash", "1.0.0", NPM, Some(&sri('A'))),
            entry(
                "fresh",
                "1.0.0",
                "http://registry.npmjs.org",
                Some(&sri('B')),
            ),
        ]);
        let (code, checks) = verdict("package-lock.json", &before, &after);
        assert_eq!(code, 1, "{checks:?}");
        assert!(
            checks.contains(&"STRONG insecure-source".to_owned()),
            "{checks:?}"
        );
    }

    #[test]
    fn a_new_cargo_version_without_a_checksum_and_a_new_git_host_are_flagged() {
        let (lock, _) = fixtures::cargo();
        let head = lock
            .text
            .replace(
                "name = \"left-helper\"\nversion = \"1.4.2\"",
                "name = \"left-helper\"\nversion = \"1.4.3\"",
            )
            .replace(&format!("checksum = \"{}\"\n", hex('a', 64)), "");
        let (code, checks) = verdict("Cargo.lock", &lock.text, &head);
        assert_eq!(
            (code, checks),
            (1, vec!["STRONG checksum-removed".to_owned()])
        );
        let git = format!(
            "{}\n[[package]]\nname = \"gitty\"\nversion = \"0.1.0\"\nsource = \"git+https://evil.test/o/gitty#{}\"\n",
            lock.text
                .replace("\"left-helper\",\n]", "\"left-helper\",\n \"gitty\",\n]"),
            hex('1', 40)
        );
        let (code, checks) = verdict("Cargo.lock", &lock.text, &git);
        assert_eq!(code, 0, "{checks:?}");
        assert!(checks.contains(&"LOOK new-host".to_owned()), "{checks:?}");
    }

    #[test]
    fn a_new_wheel_from_another_host_over_http_is_strong_in_uv() {
        let (lock, _) = fixtures::uv();
        let head = lock
            .text
            .replace(
                "name = \"left-helper\"\nversion = \"1.4.2\"",
                "name = \"left-helper\"\nversion = \"1.4.3\"",
            )
            .replace(
                "https://files.pythonhosted.org/packages/cc/left_helper-1.4.2-py3-none-any.whl",
                "http://files.evil.test/left_helper-1.4.3-py3-none-any.whl",
            );
        let (code, checks) = verdict("uv.lock", &lock.text, &head);
        assert_eq!(code, 1, "{checks:?}");
        assert!(
            checks.contains(&"STRONG insecure-source".to_owned()),
            "{checks:?}"
        );
        assert!(checks.contains(&"LOOK new-host".to_owned()), "{checks:?}");
    }

    #[test]
    fn a_version_older_than_all_before_is_a_look() {
        let (code, checks) = verdict(
            "package-lock.json",
            &lodash("4.17.21", NPM, Some(&sri('A'))),
            &lodash("4.17.4", NPM, Some(&sri('B'))),
        );
        assert_eq!((code, checks), (0, vec!["LOOK downgrade".to_owned()]));
    }
}

mod same_version {
    use super::*;

    #[test]
    fn a_new_dependency_of_the_same_version_is_a_look() {
        let before = npm(&[entry("lodash", "1.0.0", NPM, Some(&sri('A')))]);
        let after = format!(
            "{{\"lockfileVersion\": 3, \"packages\": {{\"\": {{\"dependencies\": {{\"lodash\": \"*\"}}}}, \"node_modules/lodash\": {{\"version\": \"1.0.0\", \"resolved\": \"{NPM}/lodash/-/lodash-1.0.0.tgz\", \"integrity\": \"{}\", \"dependencies\": {{\"sneaky\": \"^1\"}}}}, {}}}}}\n",
            sri('A'),
            entry("sneaky", "1.0.0", NPM, Some(&sri('S')))
        );
        let (code, checks) = verdict("package-lock.json", &before, &after);
        assert_eq!(code, 0, "{checks:?}");
        assert!(
            checks.contains(&"LOOK dependencies-changed".to_owned()),
            "{checks:?}"
        );
    }

    #[test]
    fn python_hashes_that_go_away_are_strong() {
        let (lock, _) = fixtures::poetry();
        let one = lock
            .text
            .replacen(&format!(", hash = \"sha256:{}\"", hex('a', 64)), "", 1);
        let (code, checks) = verdict("poetry.lock", &lock.text, &one);
        assert_eq!(
            (code, checks),
            (1, vec!["STRONG checksum-removed".to_owned()])
        );
        let none = lock
            .text
            .replace(
                "files = [\n    {file = \"fast_thing-3.0.0.tar.gz\", hash = \"sha256:",
                "files = [\n#",
            )
            .replace(&format!("{}\"}},\n]", hex('c', 64)), "\n]");
        let _ = none;
        let (lock, _) = fixtures::uv();
        let head = lock
            .text
            .replace(&format!(", hash = \"sha256:{}\"", hex('a', 64)), "")
            .replace(
                "https://files.pythonhosted.org/packages/cc/left_helper-1.4.2-py3-none-any.whl",
                "http://files.evil.test/left_helper-1.4.2-py3-none-any.whl",
            );
        let (code, checks) = verdict("uv.lock", &lock.text, &head);
        assert_eq!(code, 1, "{checks:?}");
        assert!(
            checks.contains(&"STRONG checksum-removed".to_owned()),
            "{checks:?}"
        );
        let (lock, _) = fixtures::pylock();
        let head = lock.text.replace(
            &format!("hashes = {{ sha256 = \"{}\" }}", hex('a', 64)),
            "hashes = {}",
        );
        let (code, checks) = verdict("pylock.toml", &lock.text, &head);
        assert_eq!(code, 1, "{checks:?}");
    }

    #[test]
    fn all_the_files_of_a_poetry_version_going_away_is_strong() {
        let (lock, _) = fixtures::poetry();
        let start = lock
            .text
            .find("files = [\n    {file = \"fast_thing")
            .expect("files");
        let end = lock.text[start..].find("\n]\n").expect("end") + start + 3;
        let head = format!("{}files = []\n{}", &lock.text[..start], &lock.text[end..]);
        let (code, checks) = verdict("poetry.lock", &lock.text, &head);
        assert_eq!(
            (code, checks),
            (1, vec!["STRONG checksum-removed".to_owned()])
        );
    }

    #[test]
    fn a_copy_that_moved_to_another_place_without_a_checksum_is_strong() {
        let before = npm(&[entry("lodash", "1.0.0", NPM, Some(&sri('A')))]);
        let after = npm(&[entry("lodash", "1.0.0", NPM, Some(&sri('A')))
            .replace(
                "node_modules/lodash\"",
                "node_modules/x/node_modules/lodash\"",
            )
            .replace(&format!(", \"integrity\": \"{}\"", sri('A')), "")]);
        let (code, checks) = verdict("package-lock.json", &before, &after);
        assert_eq!(
            (code, checks),
            (1, vec!["STRONG checksum-removed".to_owned()])
        );
    }

    #[test]
    fn yarn_one_from_github_notices_another_commit_in_the_address() {
        let lock = |commit: char| {
            format!(
                "# yarn lockfile v1\n\n\nleft@^1:\n  version \"1.0.0\"\n  resolved \"https://codeload.github.com/o/left/tar.gz/{}\"\n",
                hex(commit, 40)
            )
        };
        let (code, checks) = verdict("yarn.lock", &lock('1'), &lock('2'));
        assert_eq!((code, checks), (0, vec!["LOOK commit-changed".to_owned()]));
    }

    #[test]
    fn a_composer_zip_that_is_not_the_reference_is_strong_in_every_spelling() {
        let (lock, _) = fixtures::composer();
        let a = hex('a', 40);
        for to in [
            format!("zipball/{}.tar.gz", hex('c', 40)),
            "zipball/refs/pull/7/head".to_owned(),
            format!("zipball/{}", hex('c', 40)),
        ] {
            let head = lock.text.replace(&format!("zipball/{a}"), &to);
            let (code, checks) = verdict("composer.lock", &lock.text, &head);
            assert!(
                code == 1 && checks.contains(&"STRONG mismatch".to_owned()),
                "{to}: {checks:?}"
            );
        }
    }

    #[test]
    fn the_old_half_of_an_npm_two_file_is_read_too() {
        let two = |old: &str| {
            format!(
                "{{\"lockfileVersion\": 2, \"packages\": {{\"\": {{\"dependencies\": {{\"lodash\": \"*\"}}}}, \"node_modules/lodash\": {{\"version\": \"1.0.0\", \"resolved\": \"{NPM}/lodash/-/lodash-1.0.0.tgz\", \"integrity\": \"{}\"}}}}, \"dependencies\": {{\"lodash\": {{\"version\": \"1.0.0\", \"resolved\": \"{NPM}/lodash/-/lodash-1.0.0.tgz\", \"integrity\": \"{old}\"}}}}}}\n",
                sri('A')
            )
        };
        let (code, checks) = verdict("package-lock.json", &two(&sri('A')), &two(&sri('B')));
        assert_eq!((code, checks), (1, vec!["STRONG mismatch".to_owned()]));
    }

    #[test]
    fn a_package_that_became_a_link_or_a_path_is_a_look() {
        let before = lodash("1.0.0", NPM, Some(&sri('A')));
        let after = "{\"lockfileVersion\": 3, \"packages\": {\"\": {\"dependencies\": {\"lodash\": \"*\"}}, \"node_modules/lodash\": {\"resolved\": \"packages/lodash\", \"link\": true}, \"packages/lodash\": {\"version\": \"1.0.0\"}}}\n";
        let (code, checks) = verdict("package-lock.json", &before, after);
        assert_eq!((code, checks), (0, vec!["LOOK source-moved".to_owned()]));
        let (lock, _) = fixtures::composer();
        let head = lock.text.replace("\"type\": \"zip\",\n                \"url\": \"https://api.github.com/repos/acme/log/zipball/", "\"type\": \"path\",\n                \"url\": \"../log\", \"x\": \"");
        let (code, checks) = verdict("composer.lock", &lock.text, &head);
        assert_eq!((code, checks), (0, vec!["LOOK source-moved".to_owned()]));
    }
}

mod revisions {
    use super::*;

    fn cargo(rev: &str, commit: char) -> String {
        format!(
            "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\ndependencies = [\"gitty\"]\n\n[[package]]\nname = \"gitty\"\nversion = \"0.1.0\"\nsource = \"git+https://github.com/o/gitty?rev={rev}#{}\"\n",
            hex(commit, 40)
        )
    }

    #[test]
    fn a_revision_that_the_manifest_raised_is_ordinary_and_one_that_it_did_not_is_strong() {
        let repo = Repo::new();
        repo.write("Cargo.lock", &cargo("1111111", '1'));
        repo.write(
            "Cargo.toml",
            "[dependencies]\ngitty = { git = \"https://github.com/o/gitty\", rev = \"1111111\" }\n",
        );
        repo.commit("base");
        repo.write("Cargo.lock", &cargo("2222222", '2'));
        repo.write(
            "Cargo.toml",
            "[dependencies]\ngitty = { git = \"https://github.com/o/gitty\", rev = \"2222222\" }\n",
        );
        repo.commit("raised");
        let out = repo.run(&["--json", "HEAD~1..HEAD"]);
        assert_eq!((out.code, found(&out)), (0, Vec::new()), "{}", out.out);
        repo.write("Cargo.lock", &cargo("3333333", '3'));
        repo.commit("lock only");
        let out = repo.run(&["--json", "HEAD~1..HEAD"]);
        assert_eq!(
            (out.code, found(&out)),
            (1, vec!["STRONG commit-changed".to_owned()]),
            "{}",
            out.out
        );
        repo.write("Cargo.lock", &cargo("4444444", '4'));
        repo.write(
            "Cargo.toml",
            "[dependencies]\ngitty = { git = \"https://github.com/o/gitty\", rev = \"5555555\" }\n",
        );
        repo.commit("manifest names another revision");
        let out = repo.run(&["--json", "HEAD~1..HEAD"]);
        assert_eq!(out.code, 1, "{}", out.out);
    }

    #[test]
    fn a_member_of_a_workspace_can_raise_the_revision() {
        let repo = Repo::new();
        repo.write("Cargo.lock", &cargo("1111111", '1'));
        repo.write("Cargo.toml", "[workspace]\nmembers = [\"crates/a\"]\n");
        repo.write(
            "crates/a/Cargo.toml",
            "[dependencies]\ngitty = { git = \"https://github.com/o/gitty\", rev = \"1111111\" }\n",
        );
        repo.commit("base");
        repo.write("Cargo.lock", &cargo("2222222", '2'));
        repo.write(
            "crates/a/Cargo.toml",
            "[dependencies]\ngitty = { git = \"https://github.com/o/gitty\", rev = \"2222222\" }\n",
        );
        repo.commit("raised in the member");
        let out = repo.run(&["--json", "HEAD~1..HEAD"]);
        assert_eq!((out.code, found(&out)), (0, Vec::new()), "{}", out.out);
    }

    #[test]
    fn a_revision_that_is_a_branch_name_moves_on_its_own() {
        let (code, checks) = verdict("Cargo.lock", &cargo("main", '1'), &cargo("main", '2'));
        assert_eq!((code, checks), (0, Vec::new()));
        let uv = |commit: char| {
            format!(
                "version = 1\n\n[[package]]\nname = \"a\"\nversion = \"1.0\"\nsource = {{ git = \"https://github.com/o/a?rev=main#{}\" }}\n\n[[package]]\nname = \"root\"\nsource = {{ virtual = \".\" }}\ndependencies = [{{ name = \"a\" }}]\n",
                hex(commit, 40)
            )
        };
        let (code, checks) = verdict("uv.lock", &uv('1'), &uv('2'));
        assert_eq!((code, checks), (0, Vec::new()));
    }

    #[test]
    fn a_composer_path_package_of_the_project_is_not_a_commit() {
        let lock = |word: &str| {
            format!(
                "{{\"packages\": [{{\"name\": \"me/own\", \"version\": \"1.0.0\", \"dist\": {{\"type\": \"path\", \"url\": \"../own\", \"reference\": \"{word}\"}}, \"source\": {{\"type\": \"path\", \"url\": \"../own\", \"reference\": \"{word}\"}}}}], \"packages-dev\": []}}"
            )
        };
        let (code, checks) = verdict("composer.lock", &lock("aaaa"), &lock("bbbb"));
        assert_eq!((code, checks), (0, Vec::new()));
    }

    #[test]
    fn a_small_project_that_moves_to_a_mirror_is_one_look() {
        let many = |address: &str| {
            let entries: Vec<String> = (0..4)
                .map(|n| entry(&format!("p{n}"), "1.0.0", address, Some(&sri('A'))))
                .collect();
            npm(&entries)
        };
        let (code, checks) = verdict(
            "package-lock.json",
            &many(NPM),
            &many("https://mirror.test"),
        );
        assert_eq!(
            (code, checks),
            (0, vec!["LOOK source-moved-many".to_owned()])
        );
    }
}

mod green_only_when_read {
    use super::*;

    fn repo_with_change() -> Repo {
        let (lock, _) = fixtures::npm();
        let repo = Repo::new();
        repo.write(lock.name, &lock.text);
        repo.commit("base");
        repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
        repo.commit("tampered");
        repo
    }

    #[test]
    fn a_mistyped_file_is_not_a_green_check() {
        let repo = repo_with_change();
        for name in ["package-lock.jsn", "web/package-lock.json"] {
            let out = repo.run(&["--file", name, "HEAD~1..HEAD"]);
            assert_eq!(out.code, 3, "{name}: {}{}", out.out, out.err);
            assert!(out.err.contains("nothing was looked at"), "{}", out.err);
        }
        let out = repo.run(&["--file", "./package-lock.json", "HEAD~1..HEAD"]);
        assert_eq!(out.code, 1, "{}", out.out);
    }

    #[cfg(unix)]
    #[test]
    fn a_lock_file_that_became_a_symbolic_link_is_not_green() {
        let (lock, _) = fixtures::npm();
        let repo = Repo::new();
        repo.write(lock.name, &lock.text);
        repo.commit("base");
        std::fs::remove_file(repo.path().join(lock.name)).expect("remove");
        std::os::unix::fs::symlink("elsewhere.json", repo.path().join(lock.name)).expect("link");
        repo.commit("a link");
        let out = repo.run(&["HEAD~1..HEAD"]);
        assert_eq!(out.code, 3, "{}", out.out);
        assert!(out.out.contains("symbolic link"), "{}", out.out);
    }

    #[test]
    fn lock_files_of_other_tools_are_named_and_not_green() {
        let repo = Repo::new();
        repo.write("bun.lock", "{}");
        repo.write("go.sum", "a v1 h1:x\n");
        repo.commit("base");
        repo.write("bun.lock", "{\"a\": 1}");
        repo.write("go.sum", "a v1 h1:y\n");
        repo.commit("changed");
        let out = repo.run(&["HEAD~1..HEAD"]);
        assert_eq!(out.code, 4, "{}", out.out);
        assert!(
            out.out
                .contains("bun.lock is a lock file that this program does not support"),
            "{}",
            out.out
        );
        assert!(
            out.out
                .contains("go.sum is a lock file that this program does not support"),
            "{}",
            out.out
        );
    }

    #[test]
    fn entries_that_are_not_understood_are_counted_and_not_green() {
        let (lock, _) = fixtures::composer();
        let head = lock
            .text
            .replace("\"version\": \"2.1.0\"", "\"version\": 2.1");
        let (repo, one, two) = pair(lock.name, &lock.text, &head);
        let out = repo.run(&[&format!("{one}..{two}")]);
        assert_eq!(out.code, 6, "{}", out.out);
        assert!(
            out.out.contains(
                "NOT FULLY READ  head: 1 entries without a name or a text version were not read"
            ),
            "{}",
            out.out
        );
        let (lock, _) = fixtures::uv();
        let head = lock.text.replace(
            "[[package]]\nname = \"left-helper\"",
            "[[package]]\nnamee = \"left-helper\"",
        );
        let (code, _) = verdict(lock.name, &lock.text, &head);
        assert_eq!(code, 6);
        let head = lock.text.replace("[[package]]", "[[packages]]");
        let (code, _) = verdict(lock.name, &lock.text, &head);
        assert_eq!(code, 6);
    }

    #[test]
    fn a_lock_file_that_moved_is_compared_with_its_old_self() {
        let (lock, _) = fixtures::npm();
        let repo = Repo::new();
        repo.write("package-lock.json", &lock.text);
        repo.commit("base");
        repo.git(&["mv", "package-lock.json", "npm-shrinkwrap.json"]);
        repo.write(
            "npm-shrinkwrap.json",
            &lock.text.replace(&sri('A'), &sri('C')),
        );
        repo.commit("moved and tampered");
        let out = repo.run(&["--json", "HEAD~1..HEAD"]);
        assert_eq!(
            (out.code, found(&out)),
            (1, vec!["STRONG checksum-changed".to_owned()]),
            "{}",
            out.out
        );
    }
}

mod pipeline {
    use super::*;

    #[test]
    fn three_dots_see_the_branch_when_main_has_moved_on_and_the_readme_says_so() {
        let (lock, _) = fixtures::npm();
        let repo = Repo::new();
        repo.write(lock.name, &lock.text);
        repo.commit("base");
        repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        repo.git(&["checkout", "-q", "-b", "branch"]);
        repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
        repo.commit("branch tampers");
        repo.git(&["checkout", "-q", "main"]);
        repo.write(
            lock.name,
            &lock
                .text
                .replace("1.4.2", "1.5.0")
                .replace(&sri('A'), &sri('D')),
        );
        repo.commit("main moves on");
        repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        repo.git(&["checkout", "-q", "branch"]);
        let two = repo.run(&["origin/main..HEAD"]);
        let three = repo.run(&["origin/main...HEAD"]);
        assert_eq!(two.code, 0, "two dots go wrong: {}", two.out);
        assert_eq!(three.code, 1, "{}", three.out);
        let readme = include_str!("../../README.md");
        let usage = readme.split("## Usage").nth(1).expect("the usage section");
        let first = usage.split("```sh").nth(1).expect("the first example");
        assert!(
            first
                .trim_start()
                .starts_with("lockwary origin/main...HEAD"),
            "{first}"
        );
        assert!(readme.contains("fetch-depth: 0"));
    }
}

mod logins {
    use super::*;

    #[test]
    fn a_login_in_a_setting_is_hidden_in_every_form() {
        let (lock, _) = fixtures::pnpm();
        let secret = [
            "https://proxy.test/https://user:s3cretA@host.test/x",
            "https://user%3As3cretB%40host.test/x",
            "//user:s3cretC@host.test/x",
            "user:s3cretD@host.test:path/x",
            "https://user:s3cr/etE@host.test/x",
            "https://tokenF9z@host.test/x",
        ];
        for address in secret {
            let head = lock.text.replace(
                "settings:",
                &format!("overrides:\n  left-helper: \"{address}\"\n\nsettings:"),
            );
            let (repo, one, two) = pair(lock.name, &lock.text, &head);
            for flag in ["--json", "--sarif", "--comment", "--all"] {
                let out = repo.run(&[flag, &format!("{one}..{two}")]);
                for text in [&out.out, &out.err] {
                    for piece in [
                        "s3cretA", "s3cretB", "s3cretC", "s3cretD", "s3cr/etE", "etE@", "tokenF9z",
                    ] {
                        assert!(!text.contains(piece), "{flag}: a login shows in the output");
                    }
                }
            }
        }
    }
}

mod small_things {
    use super::*;

    #[test]
    fn the_comment_is_cut_at_what_github_takes() {
        let many = |letter: char| {
            let entries: Vec<String> = (0..3000)
                .map(|n| entry(&format!("p{n}"), "1.0.0", NPM, Some(&sri(letter))))
                .collect();
            npm(&entries)
        };
        let (repo, one, two) = pair("package-lock.json", &many('A'), &many('B'));
        let out = repo.run(&["--comment", &format!("{one}..{two}")]);
        assert!(
            out.out.chars().count() < 65_536,
            "{}",
            out.out.chars().count()
        );
        assert!(
            out.out.contains("The rest was cut off"),
            "{}",
            &out.out[out.out.len() - 200..]
        );
    }

    #[test]
    fn git_that_distrusts_the_directory_is_said_as_git_said_it() {
        let outside = tempfile::tempdir().expect("directory");
        let out = crate::common::lockwary(&[], outside.path());
        assert_eq!(out.code, 3);
        assert!(
            out.err.contains("not inside a git repository"),
            "{}",
            out.err
        );
    }

    #[test]
    fn an_accepted_finding_is_the_whole_value_and_not_its_beginning() {
        let (lock, _) = fixtures::npm();
        let other = format!("{}{}", &sri('C')[..7 + 40], "D".repeat(46));
        let repo = Repo::new();
        repo.write(lock.name, &lock.text);
        repo.write(
            ".lockwary.toml",
            &format!(
                "[[accept]]\nfile = \"package-lock.json\"\ncheck = \"checksum-changed\"\npackage = \"left-helper\"\nversion = \"1.4.2\"\nafter = \"sha512:{}\"\nreason = \"x\"\nuntil = \"2027-03-01\"\n",
                "08208208208".repeat(0) + &"082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082082"[..128]
            ),
        );
        repo.commit("base");
        repo.write(lock.name, &lock.text.replace(&sri('A'), &other));
        repo.commit("another checksum with the same beginning");
        let out = repo.run(&["--today", "2026-12-28", "HEAD~1..HEAD"]);
        assert_eq!(out.code, 1, "{}", out.out);
        repo.write(lock.name, &lock.text.replace(&sri('A'), &sri('C')));
        repo.commit("the checksum that was accepted");
        let out = repo.run(&["--today", "2026-12-28", "HEAD~2..HEAD"]);
        assert_eq!(out.code, 0, "{}", out.out);
    }
}

mod false_alarms_found_in_real_projects {
    use super::*;

    #[test]
    fn all_packages_of_one_git_repository_follow_the_manifest() {
        let lock = |commit: char, rev: &str| {
            format!(
                "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\ndependencies = [\"floem-a\", \"floem-b\"]\n\n[[package]]\nname = \"floem-a\"\nversion = \"0.3.0\"\nsource = \"git+https://github.com/lapce/floem?rev={rev}#{c}\"\n\n[[package]]\nname = \"floem-b\"\nversion = \"0.3.0\"\nsource = \"git+https://github.com/lapce/floem?rev={rev}#{c}\"\n",
                c = hex(commit, 40)
            )
        };
        let repo = Repo::new();
        repo.write("Cargo.lock", &lock('1', "1111111"));
        repo.write("Cargo.toml", "[dependencies]\nfloem = { git = \"https://github.com/lapce/floem\", rev = \"1111111\" }\n");
        repo.commit("base");
        repo.write("Cargo.lock", &lock('2', "2222222"));
        repo.write("Cargo.toml", "[dependencies]\nfloem = { git = \"https://github.com/lapce/floem\", rev = \"2222222\" }\n");
        repo.commit("raised");
        let out = repo.run(&["--json", "HEAD~1..HEAD"]);
        assert_eq!((out.code, found(&out)), (0, Vec::new()), "{}", out.out);
    }

    #[test]
    fn a_workspace_table_with_the_old_revision_in_front_does_not_hide_the_new_one() {
        let lock = |commit: char| {
            format!(
                "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\ndependencies = [\"floem-a\"]\n\n[[package]]\nname = \"floem-a\"\nversion = \"0.3.0\"\nsource = \"git+https://github.com/lapce/floem?rev={c}#{c}\"\n",
                c = hex(commit, 40)
            )
        };
        let manifest = |commit: char| {
            format!(
                "[workspace.dependencies.floem]\ngit = \"https://github.com/lapce/floem\"\nrev = \"{}\"\n",
                hex(commit, 40)
            )
        };
        let repo = Repo::new();
        repo.write("Cargo.lock", &lock('1'));
        repo.write("Cargo.toml", &manifest('1'));
        repo.commit("base");
        repo.write("Cargo.lock", &lock('2'));
        repo.write("Cargo.toml", &manifest('2'));
        repo.commit("raised");
        let out = repo.run(&["--json", "HEAD~1..HEAD"]);
        assert_eq!((out.code, found(&out)), (0, Vec::new()), "{}", out.out);
    }

    #[test]
    fn yarn_aliases_and_packages_for_platforms_that_are_not_wanted() {
        let lock = "# yarn lockfile v1\n\n\n\"vite-8@npm:vite@8\":\n  version \"8.4.2\"\n  resolved \"https://registry.yarnpkg.com/vite/-/vite-8.4.2.tgz#aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n";
        let (code, checks) = verdict("yarn.lock", "# yarn lockfile v1\n\n\n", lock);
        assert_eq!((code, checks), (0, Vec::new()));
        let (lock, _) = fixtures::yarn_berry();
        let optional = format!(
            "{}\n\"fsevents@npm:^2\":\n  version: 2.3.3\n  resolution: \"fsevents@npm:2.3.3\"\n  conditions: os=darwin\n  languageName: node\n  linkType: hard\n",
            lock.text
        );
        let (code, checks) = verdict("yarn.lock", &lock.text, &optional);
        assert_eq!(code, 0, "{checks:?}");
        assert!(
            checks.iter().all(|check| check.starts_with("LOOK")),
            "{checks:?}"
        );
    }

    #[test]
    fn a_workspace_member_that_gets_published_is_a_look() {
        let linked = "{\"lockfileVersion\": 3, \"packages\": {\"\": {\"dependencies\": {\"lodash\": \"*\"}}, \"node_modules/lodash\": {\"resolved\": \"packages/lodash\", \"link\": true}, \"packages/lodash\": {\"version\": \"1.0.0\"}}}\n";
        let (code, checks) = verdict(
            "package-lock.json",
            linked,
            &lodash("1.0.0", NPM, Some(&sri('A'))),
        );
        assert_eq!((code, checks), (0, vec!["LOOK source-moved".to_owned()]));
    }

    #[test]
    fn a_runtime_with_one_download_for_each_system_is_not_two_checksums() {
        let doc = |version: &str, hash: char| {
            format!(
                "lockfileVersion: '9.0'\n---\n{{\n\t\"lockfileVersion\": \"13.0\",\n\t\"projects\": {{\".\": {{\"devDependencies\": {{\"node\": \"tool:{version}\"}}}}}},\n\t\"packages\": {{\n\t\t\"node@tool:{version}\": {{\n\t\t\t\"resolution\": {{\n\t\t\t\t\"type\": \"variations\",\n\t\t\t\t\"variants\": [\n\t\t\t\t\t{{\"integrity\": \"{}\", \"resolution\": {{\"type\": \"binary\", \"url\": \"https://nodejs.org/dist/node-{version}-linux.tar.gz\"}}}},\n\t\t\t\t\t{{\"integrity\": \"{}\", \"resolution\": {{\"type\": \"binary\", \"url\": \"https://nodejs.org/dist/node-{version}-mac.tar.gz\"}}}},\n\t\t\t\t],\n\t\t\t}},\n\t\t}},\n\t}},\n}}\n",
                sri(hash),
                sri('Z')
            )
        };
        let (code, checks) = verdict("pnpm-lock.yaml", &doc("26.1.0", 'A'), &doc("26.1.1", 'B'));
        assert_eq!((code, checks), (0, Vec::new()));
        let (code, checks) = verdict("pnpm-lock.yaml", &doc("26.1.0", 'A'), &doc("26.1.0", 'B'));
        assert_eq!(
            (code, checks),
            (1, vec!["STRONG checksum-changed".to_owned()])
        );
    }

    #[test]
    fn pnpm_twelve_writes_the_project_as_version_13_in_a_second_document() {
        let project = |hash: char| {
            format!(
                "---\n{{\n\t\"lockfileVersion\": \"13.0\",\n\n\t\"settings\": {{\n\t\t\"autoInstallPeers\": true,\n\t}},\n\n\t\"projects\": {{\n\t\t\".\": {{\n\t\t\t\"dependencies\": {{\n\t\t\t\t\"express\": \"^4\",\n\t\t\t}},\n\t\t}},\n\t}},\n\n\t\"packages\": {{\n\t\t\"express@4.0.0\": {{\n\t\t\t\"integrity\": \"{}\",\n\t\t\t\"engines\": {{\"node\": \">=6\"}},\n\t\t}},\n\t}},\n}}\n",
                sri(hash)
            )
        };
        let manager = format!(
            "lockfileVersion: '9.0'\nimporters:\n  .:\n    packageManagerDependencies:\n      pnpm:\n        specifier: 12.0.0\n        version: 12.0.0\npackages:\n  pnpm@12.0.0:\n    resolution: {{integrity: {}}}\nsnapshots:\n  pnpm@12.0.0: {{}}\n",
            sri('P')
        );
        let (code, checks) = verdict(
            "pnpm-lock.yaml",
            &format!("{manager}{}", project('A')),
            &format!("{manager}{}", project('B')),
        );
        assert_eq!(
            (code, checks),
            (1, vec!["STRONG checksum-changed".to_owned()])
        );
        let other = project('A').replace("13.0", "14.0");
        let (code, _) = verdict(
            "pnpm-lock.yaml",
            &format!("{manager}{}", project('A')),
            &format!("{manager}{other}"),
        );
        assert_eq!(
            code, 4,
            "an unknown version in the second document is exit 4"
        );
    }
}

mod from_git_back_to_a_registry {
    use super::*;

    #[test]
    fn a_workspace_that_goes_back_to_crates_io_follows_the_manifest() {
        let lock = |source: &str| {
            format!(
                "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\ndependencies = [\"sqlx-core\"]\n\n[[package]]\nname = \"sqlx-core\"\nversion = \"0.9.1\"\nsource = \"{source}\"\n"
            )
        };
        let git = format!(
            "git+https://github.com/transact-rs/sqlx?rev=1111111#{}",
            hex('1', 40)
        );
        let registry = "registry+https://github.com/rust-lang/crates.io-index";
        let repo = Repo::new();
        repo.write("Cargo.lock", &lock(&git));
        repo.write("Cargo.toml", "[dependencies]\nsqlx = { git = \"https://github.com/transact-rs/sqlx\", rev = \"1111111\" }\n");
        repo.commit("base");
        let sum = format!("checksum = \"{}\"\n", hex('a', 64));
        repo.write("Cargo.lock", &format!("{}{sum}", lock(registry)));
        repo.write("Cargo.toml", "[dependencies]\nsqlx = \"0.9\"\n");
        repo.commit("back to the registry");
        let out = repo.run(&["--json", "HEAD~1..HEAD"]);
        assert_eq!((out.code, found(&out)), (0, Vec::new()), "{}", out.out);
    }
}
