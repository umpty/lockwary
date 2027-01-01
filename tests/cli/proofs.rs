use std::fmt::Write as _;

use crate::common::{Answer, Repo, hex, sri};

fn run(files: &[(&str, &str)], later: &[(&str, &str)]) -> Answer {
    let repo = Repo::new();
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("base");
    for (path, text) in later {
        repo.write(path, text);
    }
    repo.commit("head");
    repo.run(&["--all", "HEAD~1..HEAD"])
}

const NPM: &str = "https://registry.npmjs.org";
const ELSEWHERE: &str = "https://elsewhere.example.test";

fn npm(packages: &[(&str, &str, Option<char>)]) -> String {
    let mut text = String::from("{\"lockfileVersion\": 3, \"packages\": {\"\": {}");
    for (name, address, letter) in packages {
        _ = write!(
            text,
            ", \"node_modules/{name}\": {{\"version\": \"1.0.0\", \"resolved\": \"{address}\""
        );
        if let Some(letter) = letter {
            _ = write!(text, ", \"integrity\": \"{}\"", sri(*letter));
        }
        text.push('}');
    }
    text.push_str("}}\n");
    text
}

fn tarball(server: &str, name: &str) -> String {
    format!("{server}/{name}/-/{name}-1.0.0.tgz")
}

#[test]
fn a_git_package_that_goes_back_to_a_version_comes_from_the_usual_registry() {
    let git = format!("git+ssh://git@github.com/acme/lodash.git#{}", hex('1', 40));
    let base = npm(&[("lodash", &git, None)]);
    let wanted = "{\"dependencies\": {\"lodash\": \"github:acme/lodash#v1\"}}";
    let back = "{\"dependencies\": {\"lodash\": \"^1.0.0\"}}";
    for (server, code) in [(ELSEWHERE, 1), (NPM, 0)] {
        let head = npm(&[("lodash", &tarball(server, "lodash"), Some('B'))]);
        let out = run(
            &[("package-lock.json", &base), ("package.json", wanted)],
            &[("package-lock.json", &head), ("package.json", back)],
        );
        assert_eq!(out.code, code, "{server} {}", out.out);
    }
}

#[test]
fn a_new_server_is_not_excused_from_checksums() {
    let old = tarball(NPM, "ms");
    let fresh = tarball(ELSEWHERE, "nw");
    let out = run(
        &[("package-lock.json", &npm(&[("ms", &old, Some('A'))]))],
        &[(
            "package-lock.json",
            &npm(&[("ms", &old, Some('A')), ("nw", &fresh, None)]),
        )],
    );
    assert_eq!(out.code, 1, "{}", out.out);
    assert!(out.out.contains("no checksum"), "{}", out.out);
}

fn uv(server: &str) -> String {
    format!(
        "version = 1\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\nsource = {{ virtual = \".\" }}\ndependencies = [{{ name = \"torch\" }}]\n\n[[package]]\nname = \"torch\"\nversion = \"2.0.0\"\nsource = {{ registry = \"https://{server}/simple\" }}\nsdist = {{ url = \"https://{server}/torch-2.0.0.tar.gz\", hash = \"sha256:{}\" }}\n",
        hex('a', 64)
    )
}

#[test]
fn an_index_that_already_stands_in_the_project_file_can_be_taken_into_use() {
    let index = "[[tool.uv.index]]\nname = \"cpu\"\nurl = \"https://elsewhere.example.test/simple\"\nexplicit = true\n";
    let project = "[project]\nname = \"demo\"\ndependencies = [\"torch\"]\n";
    let before = format!("{project}{index}");
    let after = format!("{project}[tool.uv.sources]\ntorch = {{ index = \"cpu\" }}\n{index}");
    let out = run(
        &[("uv.lock", &uv("pypi.org")), ("pyproject.toml", &before)],
        &[
            ("uv.lock", &uv("elsewhere.example.test")),
            ("pyproject.toml", &after),
        ],
    );
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(
        out.out.contains("now from elsewhere.example.test"),
        "{}",
        out.out
    );
}

#[test]
fn a_cargo_registry_named_for_a_package_is_a_look() {
    let lock = |source: &str| {
        format!(
            "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\ndependencies = [\"dep\"]\n\n[[package]]\nname = \"dep\"\nversion = \"1.0.0\"\nsource = \"{source}\"\nchecksum = \"{}\"\n",
            hex('a', 64)
        )
    };
    let out = run(
        &[
            (
                "Cargo.lock",
                &lock("registry+https://github.com/rust-lang/crates.io-index"),
            ),
            ("Cargo.toml", "[dependencies]\ndep = \"1\"\n"),
        ],
        &[
            (
                "Cargo.lock",
                &lock("sparse+https://elsewhere.example.test/index/"),
            ),
            (
                "Cargo.toml",
                "[dependencies]\ndep = { version = \"1\", registry = \"corp\" }\n",
            ),
        ],
    );
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(out.out.contains("LOOK"), "{}", out.out);
}

fn composer(address: &str, reference: char) -> String {
    format!(
        "{{\"packages\": [{{\"name\": \"acme/tool\", \"version\": \"1.0.0\", \"dist\": {{\"type\": \"zip\", \"url\": \"{address}\", \"reference\": \"{}\", \"shasum\": \"\"}}}}], \"packages-dev\": []}}\n",
        hex(reference, 40)
    )
}

#[test]
fn a_composer_address_is_held_against_its_reference() {
    let sha = hex('a', 40);
    let gitlab = "https://gitlab.com/api/v4/projects/acme%2Ftool/repository/archive.zip";
    let with = composer(&format!("{gitlab}?sha={sha}"), 'a');
    for (head, code) in [
        (composer(gitlab, 'a'), 1),
        (composer(&format!("{gitlab}?sha={}", hex('b', 40)), 'a'), 1),
        (with.replace("[]}", "[ ]}"), 0),
    ] {
        let out = run(&[("composer.lock", &with)], &[("composer.lock", &head)]);
        assert_eq!(out.code, code, "{head} {}", out.out);
    }
    let address = |letter| {
        format!(
            "https://api.github.com/repos/acme/tool/zipball/{}",
            hex(letter, 40)
        )
    };
    let out = run(
        &[("composer.lock", &composer(&address('a'), 'a'))],
        &[("composer.lock", &composer(&address('b'), 'a'))],
    );
    assert_eq!(out.code, 1, "{}", out.out);
}

#[test]
fn one_file_of_several_without_a_hash_is_reported() {
    let uv = |second: &str| {
        format!(
            "version = 1\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\nsource = {{ virtual = \".\" }}\ndependencies = [{{ name = \"torch\" }}]\n\n[[package]]\nname = \"torch\"\nversion = \"2.0.0\"\nsource = {{ registry = \"https://pypi.org/simple\" }}\nsdist = {{ url = \"https://files.pythonhosted.org/torch-2.0.0.tar.gz\", hash = \"sha256:{}\" }}\nwheels = [{{ url = \"https://files.pythonhosted.org/torch-2.0.0-py3-none-any.whl\"{second} }}]\n",
            hex('a', 64)
        )
    };
    let old = uv(&format!(", hash = \"sha256:{}\"", hex('b', 64))).replace("2.0.0", "1.0.0");
    let out = run(&[("uv.lock", &old)], &[("uv.lock", &uv(""))]);
    assert_eq!(out.code, 1, "{}", out.out);
}

#[test]
fn lock_files_that_share_little_are_not_compared() {
    let many = |prefix: &str, server: &str, letter: Option<char>| {
        let names: Vec<String> = (0..8).map(|n| format!("{prefix}{n}")).collect();
        let addresses: Vec<String> = names.iter().map(|name| tarball(server, name)).collect();
        let packages: Vec<(&str, &str, Option<char>)> = names
            .iter()
            .zip(&addresses)
            .enumerate()
            .map(|(n, (name, address))| {
                let letter = letter.filter(|_| !(prefix == "new" && n == 0));
                (name.as_str(), address.as_str(), letter)
            })
            .collect();
        npm(&packages)
    };
    let repo = Repo::new();
    repo.write("docs/package-lock.json", &many("old", NPM, Some('A')));
    repo.commit("base");
    repo.git(&["rm", "-q", "-r", "docs"]);
    repo.write("site/package-lock.json", &many("new", NPM, Some('B')));
    repo.commit("head");
    let out = repo.run(&["HEAD~1..HEAD"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(!out.out.contains("STRONG "), "{}", out.out);
}

#[test]
fn a_server_that_never_had_checksums_in_the_base_is_excused() {
    let registry = tarball(NPM, "ms");
    let unhashed = tarball(ELSEWHERE, "old");
    let fresh = tarball(ELSEWHERE, "nw");
    let base = [("ms", &*registry, Some('A')), ("old", &*unhashed, None)];
    let mut head = base.to_vec();
    head.push(("nw", &fresh, None));
    let out = run(
        &[("package-lock.json", &npm(&base))],
        &[("package-lock.json", &npm(&head))],
    );
    assert_eq!(out.code, 0, "{}", out.out);
}
