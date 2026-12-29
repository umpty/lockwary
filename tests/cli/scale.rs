use std::fmt::Write as _;
use std::time::{Duration, Instant};

use crate::common::{hex, lockwary, sri};

const LIMIT: Duration = Duration::from_secs(30);

fn files(old: &str, new: &str) -> (tempfile::TempDir, [String; 4]) {
    let dir = tempfile::tempdir().expect("directory");
    std::fs::create_dir_all(dir.path().join("a")).expect("directory");
    std::fs::create_dir_all(dir.path().join("b")).expect("directory");
    std::fs::write(dir.path().join("a/package-lock.json"), old).expect("file");
    std::fs::write(dir.path().join("b/package-lock.json"), new).expect("file");
    let arguments = [
        "--old",
        "a/package-lock.json",
        "--new",
        "b/package-lock.json",
    ]
    .map(str::to_owned);
    (dir, arguments)
}

fn run(old: &str, new: &str) -> (i32, Duration, String) {
    let (dir, arguments) = files(old, new);
    let start = Instant::now();
    let out = lockwary(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        dir.path(),
    );
    (out.code, start.elapsed(), out.out)
}

fn lock(entries: impl Iterator<Item = String>) -> String {
    let mut text = String::from("{\"lockfileVersion\": 3, \"packages\": {\"\": {}");
    for entry in entries {
        text.push_str(",\n");
        text.push_str(&entry);
    }
    text.push_str("}}\n");
    text
}

fn package(path: &str, name: &str, version: &str, letter: char) -> String {
    format!(
        "\"{path}\": {{\"version\": \"{version}\", \"resolved\": \"https://registry.npmjs.org/{name}/-/{name}-{version}.tgz\", \"integrity\": \"{}\"}}",
        sri(letter)
    )
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn a_hundred_thousand_packages_in_one_map_are_linear() {
    let make = |letter| {
        lock((0..100_000).map(move |n| {
            package(
                &format!("node_modules/p{n}"),
                &format!("p{n}"),
                "1.0.0",
                letter,
            )
        }))
    };
    let (code, took, out) = run(&make('A'), &make('B'));
    assert_eq!(code, 1, "{}", &out[..out.len().min(300)]);
    assert!(took < LIMIT, "{took:?}");
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn one_name_with_fifty_thousand_versions_is_linear() {
    let make = |letter| {
        lock((0..50_000).map(move |n| {
            package(
                &format!("node_modules/a/node_modules/p{n}"),
                "p",
                &format!("1.{n}.0"),
                letter,
            )
        }))
    };
    let (code, took, _) = run(&make('A'), &make('B'));
    assert_eq!(code, 1);
    assert!(took < LIMIT, "{took:?}");
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn fifty_thousand_copies_of_one_version_are_linear() {
    let make = |letter| {
        lock((0..50_000).map(move |n| {
            package(
                &format!("node_modules/a{n}/node_modules/p"),
                "p",
                "1.0.0",
                letter,
            )
        }))
    };
    let (code, took, _) = run(&make('A'), &make('B'));
    assert_eq!(code, 1);
    assert!(took < LIMIT, "{took:?}");
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn fifty_thousand_copies_that_all_move_to_another_host_are_linear() {
    let make = |host: &str| {
        lock((0..50_000).map(move |n| {
            format!(
                "\"node_modules/a{n}/node_modules/p\": {{\"version\": \"1.0.0\", \"resolved\": \"https://{host}{n}.test/p/-/p-1.0.0.tgz\", \"integrity\": \"{}\"}}",
                sri('A')
            )
        }))
    };
    let (code, took, _) = run(&make("old"), &make("new"));
    assert_eq!(code, 1);
    assert!(took < LIMIT, "{took:?}");
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn a_hundred_thousand_fields_in_one_yarn_entry_are_refused() {
    let mut text = String::from("# yarn lockfile v1\n\n\nleft@^1:\n");
    for n in 0..100_000 {
        _ = writeln!(text, "  field{n} \"x\"");
    }
    let dir = tempfile::tempdir().expect("directory");
    for side in ["a", "b"] {
        std::fs::create_dir_all(dir.path().join(side)).expect("directory");
        std::fs::write(dir.path().join(side).join("yarn.lock"), &text).expect("file");
    }
    std::fs::write(
        dir.path().join("b/yarn.lock"),
        format!("{text}  more \"y\"\n"),
    )
    .expect("file");
    let start = Instant::now();
    let out = lockwary(
        &["--old", "a/yarn.lock", "--new", "b/yarn.lock"],
        dir.path(),
    );
    assert_eq!(out.code, 5, "{}", out.out);
    assert!(start.elapsed() < LIMIT);
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn more_than_four_million_values_are_refused_before_they_fill_the_memory() {
    let big = format!("[{}]", "1,".repeat(4_100_000) + "1");
    let (code, took, out) = run(&big, &big.replace("[1", "[2"));
    assert_eq!(code, 5, "{}", &out[..out.len().min(300)]);
    assert!(
        out.contains("more than 3 million values"),
        "{}",
        &out[..out.len().min(300)]
    );
    assert!(took < LIMIT, "{took:?}");
}

fn run_named(name: &str, old: &str, new: &str) -> (i32, Duration, String) {
    let dir = tempfile::tempdir().expect("directory");
    for side in ["a", "b"] {
        std::fs::create_dir_all(dir.path().join(side)).expect("directory");
    }
    std::fs::write(dir.path().join("a").join(name), old).expect("file");
    std::fs::write(dir.path().join("b").join(name), new).expect("file");
    let start = Instant::now();
    let old = format!("a/{name}");
    let new = format!("b/{name}");
    let out = lockwary(&["--old", &old, "--new", &new], dir.path());
    (out.code, start.elapsed(), out.out)
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn toml_over_the_size_limit_and_toml_with_millions_of_values_are_refused() {
    let numbers = |count: usize| {
        format!(
            "[[package]]\nname = \"a\"\nversion = \"1\"\nlist = [{}1]\n",
            "1,".repeat(count)
        )
    };
    let (code, took, out) = run_named("Cargo.lock", &numbers(7_000_000), &numbers(7_000_001));
    assert_eq!(code, 5, "{}", &out[..out.len().min(300)]);
    assert!(took < LIMIT, "{took:?}");
    let (code, took, out) = run_named("Cargo.lock", &numbers(4_900_000), &numbers(4_900_001));
    assert_eq!(code, 5, "{}", &out[..out.len().min(300)]);
    assert!(
        out.contains("more than 3 million values"),
        "{}",
        &out[..out.len().min(300)]
    );
    assert!(took < LIMIT, "{took:?}");
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn a_key_that_is_doubled_millions_of_times_stays_small_and_is_not_green() {
    let doubled = |last: &str| {
        format!(
            "{{\"lockfileVersion\": 3, \"packages\": {{}}, {}\"packages\": {last}}}\n",
            "\"x\": 1, ".repeat(1_400_000)
        )
    };
    let (code, took, out) = run_named("package-lock.json", &doubled("{}"), &doubled("{\"\": {}}"));
    assert_eq!(code, 6, "{}", &out[..out.len().min(300)]);
    assert!(out.len() < 20_000, "{} bytes of output", out.len());
    assert!(took < LIMIT, "{took:?}");
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn a_million_anchors_give_a_hundred_lines_and_not_two_hundred_megabytes() {
    let mut text = String::from("lockfileVersion: '9.0'\n");
    for n in 0..1_000_000 {
        _ = writeln!(text, "k{n}: &a{n} x");
    }
    let (code, took, out) = run_named("pnpm-lock.yaml", &text, &text.replace("x\n", "y\n"));
    assert_eq!(code, 6, "{}", &out[..out.len().min(300)]);
    assert!(out.len() < 100_000, "{} bytes of output", out.len());
    assert!(took < LIMIT, "{took:?}");
}

#[test]
#[ignore = "hostile and large input: run in a container with --memory 2g"]
fn very_many_files_and_packages_inside_the_limits_fit_in_the_memory() {
    let mut poetry = String::from("[[package]]\nname = \"a\"\nversion = \"1\"\nfiles = [\n");
    for n in 0..100_000 {
        _ = writeln!(
            poetry,
            "    {{file = \"f{n}.whl\", hash = \"sha256:{}\"}},",
            hex('a', 64)
        );
    }
    poetry.push_str("]\n\n[metadata]\nlock-version = \"2.0\"\n");
    assert!(poetry.len() < 12 * 1024 * 1024, "{}", poetry.len());
    let (code, took, out) = run_named("poetry.lock", &poetry, &poetry.replace("f1.whl", "g1.whl"));
    assert_eq!(code, 0, "{}", &out[..out.len().min(300)]);
    assert!(took < LIMIT, "{took:?}");
    let mut cargo = String::from("version = 4\n");
    for n in 0..55_000 {
        _ = write!(
            cargo,
            "\n[[package]]\nname = \"p{n}\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{}\"\n",
            hex('a', 64)
        );
    }
    assert!(cargo.len() < 12 * 1024 * 1024, "{}", cargo.len());
    let (code, took, out) = run_named("Cargo.lock", &cargo, &cargo.replace("p1\"", "q1\""));
    assert_eq!(code, 0, "{}", &out[..out.len().min(300)]);
    assert!(took < LIMIT, "{took:?}");
}
