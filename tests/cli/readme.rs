use crate::common::{Repo, sri};
use crate::fixtures;

/// Every command that the README and the help show is run, in a repository
/// where it makes sense, and has to give an answer rather than a complaint.
#[test]
fn every_command_in_the_documents_works_as_written() {
    let (lock, _) = fixtures::npm();
    let repo = Repo::new();
    for path in [
        "package-lock.json",
        "base/package-lock.json",
        "web/package-lock.json",
    ] {
        repo.write(path, &lock.text);
    }
    repo.commit("base");
    repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let changed = lock.text.replace(&sri('A'), &sri('C'));
    repo.write("package-lock.json", &changed);
    repo.write("web/package-lock.json", &changed);
    repo.commit("changed");

    let help = repo.run(&["--help"]).out;
    let mut commands = Vec::new();
    for document in [include_str!("../../README.md"), help.as_str()] {
        for line in document.lines() {
            if let Some(command) = line.trim().strip_prefix("lockwary ") {
                commands.push(command.to_owned());
            }
        }
    }
    commands.retain(|command| !command.contains("--help") && !command.contains("--completions"));
    commands.sort();
    commands.dedup();
    assert!(commands.len() >= 8, "{commands:?}");
    for command in commands {
        let arguments: Vec<&str> = command.split_whitespace().collect();
        let out = repo.run(&arguments);
        assert!(
            out.code == 0 || out.code == 1,
            "lockwary {command}: {} {}{}",
            out.code,
            out.out,
            out.err
        );
        assert!(!out.out.is_empty(), "lockwary {command}");
    }
}
