use std::fmt::Write as _;
use std::time::{Duration, Instant};

use crate::common::{lockwary, sri};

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
        out.contains("more than 4 million values"),
        "{}",
        &out[..out.len().min(300)]
    );
    assert!(took < LIMIT, "{took:?}");
}
