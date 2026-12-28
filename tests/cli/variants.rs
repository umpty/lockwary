use crate::common::{hex, json_of, pair, sri};

fn checks(name: &str, base: &str, head: &str) -> (i32, Vec<String>) {
    let (repo, one, two) = pair(name, base, head);
    let out = repo.run(&["--json", "--all", &format!("{one}..{two}")]);
    let document = json_of(&out);
    let found = document["findings"]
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
    (out.code, found)
}

#[test]
fn npm_version_1_and_2_are_read_and_compared() {
    let v1 = |hash: char, host: &str| {
        format!(
            "{{\"lockfileVersion\": 1, \"requires\": true, \"dependencies\": {{\"a\": {{\"version\": \"1.0.0\", \"resolved\": \"https://{host}/a/-/a-1.0.0.tgz\", \"integrity\": \"{}\", \"requires\": {{\"b\": \"^1\"}}, \"dependencies\": {{\"b\": {{\"version\": \"2.0.0\", \"resolved\": \"https://registry.npmjs.org/b/-/b-2.0.0.tgz\", \"integrity\": \"{}\"}}}}}}, \"g\": {{\"version\": \"github:o/g#{}\"}}, \"l\": {{\"version\": \"file:../l\"}}}}}}",
            sri(hash),
            sri('B'),
            hex('1', 40)
        )
    };
    let (code, found) = checks(
        "package-lock.json",
        &v1('A', "registry.npmjs.org"),
        &v1('C', "registry.npmjs.org"),
    );
    assert_eq!(
        (code, found),
        (1, vec!["STRONG checksum-changed".to_owned()])
    );
    let (code, found) = checks(
        "package-lock.json",
        &v1('A', "registry.npmjs.org"),
        &v1('A', "files.test"),
    );
    assert_eq!((code, found), (1, vec!["STRONG source-moved".to_owned()]));
    let v2 = |hash: char| {
        format!(
            "{{\"lockfileVersion\": 2, \"packages\": {{\"\": {{\"dependencies\": {{\"a\": \"1\"}}}}, \"node_modules/a\": {{\"version\": \"1.0.0\", \"resolved\": \"https://registry.npmjs.org/a/-/a-1.0.0.tgz\", \"integrity\": \"{}\"}}, \"node_modules/alias\": {{\"name\": \"a\", \"version\": \"1.0.0\", \"link\": true}}, \"node_modules/noversion\": {{}}}}, \"dependencies\": {{}}}}",
            sri(hash)
        )
    };
    let (code, found) = checks("npm-shrinkwrap.json", &v2('A'), &v2('C'));
    assert_eq!(
        (code, found),
        (1, vec!["STRONG checksum-changed".to_owned()])
    );
}

#[test]
fn pnpm_git_tarball_and_directory_resolutions() {
    let lock = |resolution: &str| {
        format!(
            "lockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n      a:\n        specifier: 1\n        version: 1.0.0\npackages:\n  a@1.0.0:\n    resolution: {resolution}\n    requiresBuild: true\n  b@file:../b:\n    resolution: {{directory: ../b, type: directory}}\nsnapshots:\n  a@1.0.0: {{}}\n"
        )
    };
    let git = |commit: char| {
        lock(&format!(
            "{{type: git, repo: 'https://github.com/o/a.git', commit: {}}}",
            hex(commit, 40)
        ))
    };
    let (code, found) = checks("pnpm-lock.yaml", &git('1'), &git('2'));
    assert_eq!(code, 0, "{found:?}");
    assert!(
        found.contains(&"STRONG install-script".to_owned())
            || found.iter().all(|f| f.starts_with("LOOK")),
        "{found:?}"
    );
    let tarball = lock("{tarball: 'https://files.test/a.tgz'}");
    let (_, found) = checks(
        "pnpm-lock.yaml",
        &lock(&format!("{{integrity: {}}}", sri('A'))),
        &tarball,
    );
    assert!(
        found.contains(&"STRONG source-moved".to_owned()),
        "{found:?}"
    );
}

#[test]
fn poetry_old_format_and_other_sources() {
    let lock = |source: &str, hash: char| {
        format!(
            "[[package]]\nname = \"Foo_Bar\"\nversion = \"1.0\"\n{source}\n[package.dependencies]\nbaz = \"*\"\n\n[metadata]\nlock-version = \"1.1\"\n\n[metadata.files]\nFoo_Bar = [\n    {{file = \"foo.whl\", hash = \"sha256:{}\"}},\n]\n",
            hex(hash, 64)
        )
    };
    let (code, found) = checks("poetry.lock", &lock("", 'a'), &lock("", 'b'));
    assert_eq!((code, found), (1, vec!["STRONG file-changed".to_owned()]));
    for source in [
        "[package.source]\ntype = \"git\"\nurl = \"https://github.com/o/f.git\"\nreference = \"v1\"\nresolved_reference = \"1111111\"\n",
        "[package.source]\ntype = \"legacy\"\nurl = \"https://pypi.example.test/simple\"\n",
        "[package.source]\ntype = \"url\"\nurl = \"https://files.test/f.tar.gz\"\n",
        "[package.source]\ntype = \"directory\"\nurl = \"../f\"\n",
    ] {
        let (_, found) = checks("poetry.lock", &lock("", 'a'), &lock(source, 'a'));
        assert!(
            found.iter().any(|f| f.contains("source-moved")),
            "{source}: {found:?}"
        );
    }
}

#[test]
fn uv_and_pylock_other_sources() {
    let uv = |source: &str| {
        format!(
            "version = 1\n\n[[package]]\nname = \"a\"\nversion = \"1.0\"\nsource = {source}\n\n[[package]]\nname = \"root\"\nsource = {{ editable = \".\" }}\ndependencies = [{{ name = \"a\" }}]\n"
        )
    };
    for source in [
        "{ git = \"https://github.com/o/a?rev=abc#1111111111111111111111111111111111111111\" }",
        "{ git = \"https://github.com/o/a?branch=main#1111111111111111111111111111111111111111\" }",
        "{ url = \"https://files.test/a.zip\" }",
        "{ path = \"../a\" }",
    ] {
        let (_, found) = checks(
            "uv.lock",
            &uv("{ registry = \"https://pypi.org/simple\" }"),
            &uv(source),
        );
        assert!(
            found.iter().any(|f| f.contains("source-moved")),
            "{source}: {found:?}"
        );
    }
    let lock = |vcs: &str| {
        format!(
            "lock-version = \"1.0\"\n\n[[packages]]\nname = \"a\"\nversion = \"1.0\"\n{vcs}\n[[packages]]\nname = \"b\"\n[packages.directory]\npath = \".\"\n"
        )
    };
    let vcs = |commit: char| {
        format!(
            "[packages.vcs]\ntype = \"git\"\nurl = \"https://github.com/o/a\"\ncommit-id = \"{}\"\n",
            hex(commit, 40)
        )
    };
    let (code, found) = checks("pylock.toml", &lock(&vcs('1')), &lock(&vcs('2')));
    assert_eq!((code, found), (0, vec!["LOOK commit-changed".to_owned()]));
}

#[test]
fn yarn_classic_git_and_file_and_cargo_git_and_registries() {
    let yarn = |resolved: &str| {
        format!(
            "# yarn lockfile v1\n\n\n\"@s/a@^1.0.0\", \"@s/a@^1.1\":\n  version \"1.0.0\"\n  resolved \"{resolved}\"\n  dependencies:\n    b \"^1\"\n  optionalDependencies:\n    c \"^1\"\n\nl@file:../l:\n  version \"1.0.0\"\n  resolved \"file:../l\"\n"
        )
    };
    let (code, found) = checks(
        "yarn.lock",
        &yarn("git+ssh://git@github.com/o/a.git#1111111111111111111111111111111111111111"),
        &yarn("git+ssh://git@github.com/o/a.git#2222222222222222222222222222222222222222"),
    );
    assert_eq!((code, found), (0, vec!["LOOK commit-changed".to_owned()]));
    let cargo = |source: &str| {
        format!(
            "version = 3\n\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\nsource = \"{source}\"\n\n[[package]]\nname = \"root\"\nversion = \"0.1.0\"\ndependencies = [\"a 1.0.0 (registry+https://x)\"]\n"
        )
    };
    let (code, found) = checks(
        "Cargo.lock",
        &cargo("sparse+https://index.crates.io/"),
        &cargo("registry+https://github.com/rust-lang/crates.io-index"),
    );
    assert_eq!((code, found), (0, vec![]));
    let (_, found) = checks(
        "Cargo.lock",
        &cargo("registry+https://a.test/index/"),
        &cargo("sparse+https://b.test/index/"),
    );
    assert!(
        found.contains(&"STRONG source-moved".to_owned()),
        "{found:?}"
    );
    let git = |commit: char, how: &str| {
        cargo(&format!(
            "git+https://github.com/o/a?{how}#{}",
            hex(commit, 40)
        ))
    };
    let (code, found) = checks("Cargo.lock", &git('1', "tag=v1"), &git('2', "tag=v1"));
    assert_eq!((code, found), (1, vec!["STRONG commit-changed".to_owned()]));
    let (code, found) = checks(
        "Cargo.lock",
        &git('1', "branch=main"),
        &git('2', "branch=main"),
    );
    assert_eq!((code, found), (0, vec![]));
}

#[test]
fn composer_path_packages_and_missing_manifest_names() {
    let lock = |extra: &str| {
        format!(
            "{{\"packages\": [{{\"name\": \"A/Local\", \"version\": \"1.0.0\"}}{extra}], \"packages-dev\": [], \"content-hash\": \"x\"}}"
        )
    };
    let (code, found) = checks(
        "composer.lock",
        &lock(""),
        &lock(
            ", {\"name\": \"b/c\", \"version\": \"1.0\", \"dist\": {\"url\": \"https://files.test/c.zip\", \"shasum\": \"abc\"}, \"require\": {\"php\": \">=8\", \"a/local\": \"*\"}}",
        ),
    );
    assert_eq!(code, 0, "{found:?}");
}
