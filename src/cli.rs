use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::{CommandFactory, Parser, ValueEnum};
use clap_complete::Shell;

use crate::accept;
use crate::check::{self, Report, Setup};
use crate::finding::Severity;
use crate::report::{self, Style};
use crate::source::{self, Listing, Side};

const AFTER_HELP: &str = "\
Exit codes:
  0  nothing that an ordinary update cannot explain
  1  at least one STRONG finding (with --fail-on look, also LOOK)
  2  wrong usage
  3  a lock file could not be read: a merge conflict, a syntax error, not UTF-8
  4  a lock file format or version this program does not know
  5  a lock file is over a limit: 64 MiB (12 MiB for TOML), 100 levels deep,
     3 million values, 64 fields in a yarn entry
  6  nothing found, but a lock file was read only in part: an entry, a doubled
     key, a further document or an anchor that this program could not take in
  A file that was not read or not understood (3, 4, 5) wins over findings.

Reads only: the one program it starts is git, to list and show files.

Examples:
  lockwary origin/main...HEAD
  lockwary --old base/package-lock.json --new package-lock.json --json";

#[derive(Parser, Debug)]
#[command(
    name = "lockwary",
    version,
    about = "Shows which changes in a lock file an ordinary update cannot explain, without internet",
    after_help = AFTER_HELP
)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one switch of the command line"
)]
struct Args {
    /// A..B, A...B or A: two states of the repository, or a state and the working tree. Default: HEAD and the working tree
    #[arg(value_name = "RANGE", conflicts_with_all = ["old", "new"])]
    range: Option<String>,

    /// A directory inside the repository
    #[arg(short = 'C', long, value_name = "DIR", conflicts_with_all = ["old", "new"])]
    directory: Option<PathBuf>,

    /// The earlier lock file, to compare two files without git
    #[arg(long, value_name = "FILE", requires = "new")]
    old: Option<PathBuf>,

    /// The later lock file
    #[arg(long, value_name = "FILE", requires = "old")]
    new: Option<PathBuf>,

    /// Look only at this lock file, as written in the repository. Can be repeated
    #[arg(long, value_name = "PATH")]
    file: Vec<String>,

    /// A file of accepted findings. Without it the one on the base is read
    #[arg(long, value_name = "FILE")]
    accept: Option<PathBuf>,

    /// The date for the end of accepted findings, YYYY-MM-DD
    #[arg(long, value_name = "DATE")]
    today: Option<String>,

    /// Also list the ordinary changes
    #[arg(long)]
    all: bool,

    /// JSON, one document
    #[arg(long, conflicts_with_all = ["sarif", "comment"])]
    json: bool,

    /// SARIF 2.1.0
    #[arg(long, conflicts_with = "comment")]
    sarif: bool,

    /// Markdown for a pull request comment
    #[arg(long)]
    comment: bool,

    /// Which findings give exit code 1
    #[arg(long, value_enum, default_value = "strong")]
    fail_on: FailOn,

    /// Print only findings and what could not be checked
    #[arg(short, long)]
    quiet: bool,

    /// Print a completion script
    #[arg(long, value_name = "SHELL", exclusive = true)]
    completions: Option<Shell>,

    /// Print the manual page
    #[arg(long, exclusive = true)]
    man: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum FailOn {
    Strong,
    Look,
}

pub fn run(arguments: Vec<OsString>, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let args = match Args::try_parse_from(arguments) {
        Ok(args) => args,
        Err(error) => {
            let code = u8::from(error.use_stderr()) * 2;
            _ = if error.use_stderr() {
                write!(err, "{}", error.render())
            } else {
                write!(out, "{}", error.render())
            };
            return code;
        }
    };
    if let Some(shell) = args.completions {
        clap_complete::generate(shell, &mut Args::command(), "lockwary", out);
        return 0;
    }
    if args.man {
        return finish(&clap_mangen::Man::new(Args::command()).render(out), err);
    }
    match prepare(&args) {
        Ok(setup) => judge(&args, &setup, out, err),
        Err((code, why)) => {
            _ = writeln!(err, "lockwary: {}", crate::text::clean(&why));
            code
        }
    }
}

fn finish(result: &std::io::Result<()>, err: &mut impl Write) -> u8 {
    match result {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => {
            _ = writeln!(err, "lockwary: {error}");
            1
        }
        _ => 0,
    }
}

fn judge(args: &Args, setup: &Setup, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let report = match check::judge(setup) {
        Ok(report) => report,
        Err(why) => {
            _ = writeln!(err, "lockwary: {}", crate::text::clean(&why));
            return 3;
        }
    };
    let code = exit_code(&report, args.fail_on);
    let style = Style {
        all: args.all,
        quiet: args.quiet,
    };
    let written = if args.json {
        report::json(&report, code, &style, out)
    } else if args.sarif {
        report::sarif(&report, code, out)
    } else if args.comment {
        report::comment(&report, out)
    } else {
        report::text(&report, &style, out)
    };
    match finish(&written, err) {
        0 => code,
        other => other,
    }
}

fn exit_code(report: &Report, fail_on: FailOn) -> u8 {
    if report.unknown_format() {
        4
    } else if report.over_limit() {
        5
    } else if report.broken() {
        3
    } else if report.count(Severity::Strong) > 0
        || (fail_on == FailOn::Look && report.count(Severity::Look) > 0)
    {
        1
    } else if report.partial() {
        6
    } else {
        0
    }
}

fn prepare(args: &Args) -> Result<Setup, (u8, String)> {
    let usage = |why: String| (2, why);
    let today = match &args.today {
        Some(date) if accept::days(date).is_none() => {
            return Err(usage(format!(
                "--today wants a date like 2027-03-01, not {date:?}"
            )));
        }
        Some(date) => date.clone(),
        None => accept::today(),
    };
    let mut listing = Listing::default();
    if let (Some(old), Some(new)) = (&args.old, &args.new) {
        let name = new
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        if !crate::format::is_lock_file_name(&name) {
            return Err(usage(format!(
                "the name {name:?} is not one of a lock file"
            )));
        }
        for file in [old, new] {
            if !file.is_file() {
                return Err((3, format!("cannot read {}: not a file", file.display())));
            }
        }
        return Ok(Setup {
            base: Side::single(old),
            head: Side::single(new),
            base_label: old.display().to_string(),
            head_label: new.display().to_string(),
            accept_file: args.accept.clone(),
            only: args.file.clone(),
            today,
            listing,
        });
    }
    let directory = args.directory.as_deref().unwrap_or_else(|| Path::new("."));
    let (root, no_tree) = source::repository_root(directory).map_err(|why| (3, why))?;
    let spec = args.range.as_deref();
    let (base_text, head_text, three_dots) = split_range(spec).map_err(usage)?;
    let mut base_id = source::resolve(&root, &base_text).map_err(usage)?;
    let head = match head_text {
        Some(text) => {
            let id = source::resolve(&root, &text).map_err(usage)?;
            if three_dots {
                base_id = source::merge_base(&root, &base_id, &id).map_err(|why| (3, why))?;
            }
            let side = Side::commit(&root, &id, &mut listing).map_err(|why| (3, why))?;
            (side, text)
        }
        None if no_tree => {
            return Err(usage(
                "a bare repository has no working tree, give two revisions: A..B".into(),
            ));
        }
        None => (
            Side::working_tree(&root, &mut listing).map_err(|why| (3, why))?,
            "the working tree".to_owned(),
        ),
    };
    let base = Side::commit(&root, &base_id, &mut listing).map_err(|why| (3, why))?;
    Ok(Setup {
        base,
        head: head.0,
        base_label: base_text,
        head_label: head.1,
        accept_file: args.accept.clone(),
        only: args.file.clone(),
        today,
        listing,
    })
}

type Range = (String, Option<String>, bool);

fn split_range(spec: Option<&str>) -> Result<Range, String> {
    let Some(spec) = spec else {
        return Ok(("HEAD".into(), None, false));
    };
    let (one, two, three) = if let Some((one, two)) = spec.split_once("...") {
        (one, Some(two), true)
    } else if let Some((one, two)) = spec.split_once("..") {
        (one, Some(two), false)
    } else {
        (spec, None, false)
    };
    if two.is_some_and(|two| two.contains("..")) {
        return Err(format!("{spec:?} has more than one range in it"));
    }
    let side = |text: &str| {
        if text.is_empty() {
            "HEAD".to_owned()
        } else {
            text.to_owned()
        }
    };
    Ok((side(one), two.map(side), three))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_ranges_the_way_git_does() {
        assert_eq!(split_range(None).unwrap(), ("HEAD".into(), None, false));
        assert_eq!(split_range(Some("a")).unwrap(), ("a".into(), None, false));
        assert_eq!(
            split_range(Some("a..b")).unwrap(),
            ("a".into(), Some("b".into()), false)
        );
        assert_eq!(
            split_range(Some("a...b")).unwrap(),
            ("a".into(), Some("b".into()), true)
        );
        assert_eq!(
            split_range(Some("a..")).unwrap(),
            ("a".into(), Some("HEAD".into()), false)
        );
        assert!(split_range(Some("a..b..c")).is_err());
    }
}
