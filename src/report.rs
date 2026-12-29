//! Every word that leaves the program passes through `clean` here.

use std::io::{self, Write};

use serde_json::{Value, json};

use crate::check::{FileReport, Outcome, Report};
use crate::error::Unreadable;
use crate::finding::{CHECKS, Finding, Severity};
use crate::text::clean;

pub(crate) struct Style {
    pub(crate) all: bool,
    pub(crate) quiet: bool,
}

fn label(finding: &Finding) -> String {
    match (finding.package.is_empty(), finding.version.is_empty()) {
        (true, _) => String::new(),
        (false, true) => clean(&finding.package),
        (false, false) => format!("{} {}", clean(&finding.package), clean(&finding.version)),
    }
}

fn where_line(line: u32) -> String {
    if line > 0 {
        format!("  (line {line})")
    } else {
        String::new()
    }
}

fn error_words(error: &Unreadable) -> (&'static str, String, u32) {
    match error {
        Unreadable::Broken { why, line } => ("CANNOT READ", clean(why), line.unwrap_or(0)),
        Unreadable::Unknown { why } => ("UNKNOWN FORMAT", clean(why), 0),
        Unreadable::Limit { why } => ("OVER A LIMIT", clean(why), 0),
    }
}

pub(crate) fn text(report: &Report, style: &Style, out: &mut impl Write) -> io::Result<()> {
    for file in &report.files {
        write_file(file, style, out)?;
    }
    let ordinary = report.ordinary();
    if !style.quiet {
        if ordinary > 0 && !style.all {
            writeln!(
                out,
                "{ordinary} other changes are ordinary. --all shows them."
            )?;
        }
        let looks = report.count(Severity::Look);
        let strong = report.count(Severity::Strong);
        writeln!(
            out,
            "{} lock files changed, {} unchanged. {strong} STRONG, {looks} LOOK.",
            report.files.len(),
            report.unchanged
        )?;
    }
    for item in &report.skipped {
        writeln!(out, "not looked at: {}", clean(item))?;
    }
    for note in &report.notes {
        writeln!(out, "note: {}", clean(note))?;
    }
    Ok(())
}

fn write_file(file: &FileReport, style: &Style, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "{}", clean(&file.path))?;
    match &file.outcome {
        Outcome::Compared { findings, ordinary } => {
            for finding in findings {
                write_finding(finding, out)?;
            }
            if findings.is_empty() && !style.quiet {
                if ordinary.is_empty() {
                    writeln!(out, "  no package changed")?;
                } else {
                    writeln!(out, "  every change is ordinary ({})", ordinary.len())?;
                }
            }
            if style.all {
                for line in ordinary {
                    writeln!(out, "  ok      {}", clean(line))?;
                }
            }
        }
        Outcome::New { packages, findings } => {
            writeln!(
                out,
                "  new lock file with {packages} packages, nothing to compare with"
            )?;
            for finding in findings {
                write_finding(finding, out)?;
            }
        }
        Outcome::Removed { packages } => {
            writeln!(out, "  lock file removed, it had {packages} packages")?;
        }
        Outcome::Unreadable(errors) => {
            for (side, error) in errors {
                let (word, why, line) = error_words(error);
                writeln!(out, "  {word}  {side}: {why}{}", where_line(line))?;
            }
        }
        Outcome::Failed(why) => writeln!(out, "  CANNOT READ  {}", clean(why))?,
    }
    for item in &file.unread {
        writeln!(out, "  NOT FULLY READ  {}", clean(item))?;
    }
    for item in &file.blind {
        writeln!(out, "  not checked: {}", clean(item))?;
    }
    Ok(())
}

fn write_finding(finding: &Finding, out: &mut impl Write) -> io::Result<()> {
    let package = label(finding);
    let gap = if package.is_empty() {
        String::new()
    } else {
        format!("{package}  ")
    };
    match &finding.accepted {
        Some(accepted) => writeln!(
            out,
            "  accepted {}  {gap}{}  (until {}: {})",
            finding.severity.word(),
            clean(&finding.message),
            clean(&accepted.until),
            clean(&accepted.reason)
        ),
        None => writeln!(
            out,
            "  {:<8}{gap}{}{}",
            finding.severity.word(),
            clean(&finding.message),
            where_line(finding.line)
        ),
    }
}

fn fingerprint(finding: &Finding) -> String {
    let (file, check, package, version, after) = finding.key();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in [file, check, package, version, after].join("\0").bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn finding_json(finding: &Finding) -> Value {
    json!({
        "file": clean(&finding.file),
        "line": finding.line,
        "severity": finding.severity.word(),
        "check": finding.check.id(),
        "title": finding.check.title(),
        "cwe": finding.check.cwe(),
        "package": clean(&finding.package),
        "version": clean(&finding.version),
        "message": clean(&finding.message),
        "before": clean(&finding.before),
        "after": clean(&finding.after),
        "verify": finding.check.how_to_verify(),
        "fingerprint": fingerprint(finding),
        "accepted": finding.accepted.as_ref().map(|accepted| json!({
            "reason": clean(&accepted.reason),
            "until": clean(&accepted.until),
        })),
    })
}

fn file_json(file: &FileReport) -> Value {
    let (status, packages, errors): (&str, Option<usize>, Vec<Value>) = match &file.outcome {
        Outcome::Compared { .. } => ("compared", None, Vec::new()),
        Outcome::New { packages, .. } => ("new", Some(*packages), Vec::new()),
        Outcome::Removed { packages } => ("removed", Some(*packages), Vec::new()),
        Outcome::Unreadable(list) => (
            "unreadable",
            None,
            list.iter()
                .map(|(side, error)| {
                    let (word, why, line) = error_words(error);
                    json!({"side": side, "kind": match word { "UNKNOWN FORMAT" => "unknown", "OVER A LIMIT" => "limit", _ => "broken" }, "why": why, "line": line})
                })
                .collect(),
        ),
        Outcome::Failed(why) => ("failed", None, vec![json!({"why": clean(why)})]),
    };
    json!({
        "path": clean(&file.path),
        "format": file.format.map(super::model::Format::name),
        "status": status,
        "packages": packages,
        "ordinary": match &file.outcome { Outcome::Compared { ordinary, .. } => ordinary.len(), _ => 0 },
        "errors": errors,
        "not_checked": file.blind.iter().map(|item| clean(item)).collect::<Vec<_>>(),
        "not_fully_read": file.unread.iter().map(|item| clean(item)).collect::<Vec<_>>(),
    })
}

pub(crate) fn json(
    report: &Report,
    exit: u8,
    style: &Style,
    out: &mut impl Write,
) -> io::Result<()> {
    let findings: Vec<Value> = report.findings().map(finding_json).collect();
    let ordinary: Vec<String> = if style.all {
        report
            .files
            .iter()
            .flat_map(|file| match &file.outcome {
                Outcome::Compared { ordinary, .. } => {
                    ordinary.iter().map(|line| clean(line)).collect()
                }
                _ => Vec::new(),
            })
            .collect()
    } else {
        Vec::new()
    };
    let document = json!({
        "schema": 1,
        "tool": "lockwary",
        "version": env!("CARGO_PKG_VERSION"),
        "base": clean(&report.base),
        "head": clean(&report.head),
        "today": report.today,
        "exit": exit,
        "files": report.files.iter().map(file_json).collect::<Vec<_>>(),
        "findings": findings,
        "ordinary_changes": report.ordinary(),
        "ordinary": ordinary,
        "unchanged_files": report.unchanged,
        "not_looked_at": report.skipped.iter().map(|item| clean(item)).collect::<Vec<_>>(),
        "notes": report.notes.iter().map(|item| clean(item)).collect::<Vec<_>>(),
    });
    writeln!(out, "{document}")
}

pub(crate) fn sarif(report: &Report, exit: u8, out: &mut impl Write) -> io::Result<()> {
    let rules: Vec<Value> = CHECKS
        .iter()
        .map(|check| {
            json!({
                "id": check.id(),
                "name": check.title(),
                "shortDescription": {"text": check.title()},
                "help": {"text": check.how_to_verify()},
                "properties": {"tags": [check.cwe()]},
            })
        })
        .collect();
    let results: Vec<Value> = report
        .findings()
        .map(|finding| {
            let mut result = json!({
                "ruleId": finding.check.id(),
                "level": if finding.severity == Severity::Strong { "error" } else { "warning" },
                "message": {"text": format!("{} {}: {}", clean(&finding.package), clean(&finding.version), clean(&finding.message)).trim().to_owned()},
                "locations": [{"physicalLocation": {
                    "artifactLocation": {"uri": clean(&finding.file)},
                    "region": {"startLine": finding.line.max(1)},
                }}],
                "partialFingerprints": {"lockwary/v1": fingerprint(finding)},
            });
            if let Some(accepted) = &finding.accepted {
                result["suppressions"] = json!([{"kind": "external", "justification": clean(&accepted.reason)}]);
            }
            result
        })
        .collect();
    let mut notifications = Vec::new();
    for file in &report.files {
        match &file.outcome {
            Outcome::Unreadable(errors) => {
                for (side, error) in errors {
                    let (word, why, _) = error_words(error);
                    notifications.push(json!({
                        "level": "error",
                        "message": {"text": format!("{}: {word}, {side}: {why}", clean(&file.path))},
                    }));
                }
            }
            Outcome::Failed(why) => {
                notifications.push(json!({"level": "error", "message": {"text": clean(why)}}));
            }
            _ => {}
        }
        for item in &file.unread {
            notifications.push(json!({"level": "error", "message": {"text": format!("{}: not fully read: {}", clean(&file.path), clean(item))}}));
        }
        for item in &file.blind {
            notifications.push(json!({"level": "note", "message": {"text": format!("{}: not checked: {}", clean(&file.path), clean(item))}}));
        }
    }
    let document = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {"driver": {
                "name": "lockwary",
                "version": env!("CARGO_PKG_VERSION"),
                "informationUri": "https://github.com/umpty/lockwary",
                "rules": rules,
            }},
            "invocations": [{
                "executionSuccessful": !matches!(exit, 3..=6),
                "exitCode": exit,
                "toolExecutionNotifications": notifications,
            }],
            "results": results,
        }],
    });
    writeln!(out, "{document}")
}

fn code(text: &str) -> String {
    let cleaned = clean(text).replace('`', "'").replace('\n', " ");
    format!("`{cleaned}`")
}

const COMMENT_LIMIT: usize = 60_000;

/// GitHub takes 65,536 characters in a comment.
pub(crate) fn comment(report: &Report, out: &mut impl Write) -> io::Result<()> {
    let mut buffer = Vec::new();
    comment_all(report, &mut buffer)?;
    let text = String::from_utf8_lossy(&buffer);
    if text.chars().count() <= COMMENT_LIMIT {
        return out.write_all(text.as_bytes());
    }
    let cut: String = text.chars().take(COMMENT_LIMIT).collect();
    let cut = cut.rsplit_once('\n').map_or(cut.as_str(), |(head, _)| head);
    writeln!(out, "{cut}")?;
    writeln!(out)?;
    writeln!(
        out,
        "The rest was cut off, GitHub takes 65,536 characters. `--json` and `--sarif` hold everything."
    )
}

fn comment_all(report: &Report, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "<!-- lockwary -->")?;
    writeln!(out, "### lockwary")?;
    writeln!(out)?;
    let strong = report.count(Severity::Strong);
    let looks = report.count(Severity::Look);
    if strong + looks == 0
        && !report.files.iter().any(|file| {
            matches!(file.outcome, Outcome::Unreadable(_) | Outcome::Failed(_))
                || !file.unread.is_empty()
        })
    {
        writeln!(
            out,
            "No change in the lock files that an ordinary update cannot explain. {} ordinary changes, {} lock files changed.",
            report.ordinary(),
            report.files.len()
        )?;
    } else {
        writeln!(out, "{strong} STRONG and {looks} LOOK in the lock files.")?;
    }
    for file in &report.files {
        let findings: &[Finding] = match &file.outcome {
            Outcome::Compared { findings, .. } | Outcome::New { findings, .. } => findings,
            _ => &[],
        };
        let trouble = matches!(file.outcome, Outcome::Unreadable(_) | Outcome::Failed(_))
            || !file.unread.is_empty();
        if findings.is_empty() && !trouble {
            continue;
        }
        writeln!(out)?;
        writeln!(out, "{}", code(&file.path))?;
        writeln!(out)?;
        for finding in findings {
            let name = label(finding);
            let accepted = finding.accepted.as_ref().map_or(String::new(), |accepted| {
                format!(
                    " Accepted until {}: {}",
                    code(&accepted.until),
                    code(&accepted.reason)
                )
            });
            writeln!(
                out,
                "- {}{} {}{}{}",
                finding.severity.word(),
                if name.is_empty() {
                    String::new()
                } else {
                    format!(" {}", code(&name))
                },
                code(&finding.message),
                if finding.line > 0 {
                    format!(" (line {})", finding.line)
                } else {
                    String::new()
                },
                accepted
            )?;
        }
        if let Outcome::Unreadable(errors) = &file.outcome {
            for (side, error) in errors {
                let (word, why, _) = error_words(error);
                writeln!(out, "- {word} on the {side}: {}", code(&why))?;
            }
        }
        if let Outcome::Failed(why) = &file.outcome {
            writeln!(out, "- CANNOT READ {}", code(why))?;
        }
        for item in &file.unread {
            writeln!(out, "- NOT FULLY READ {}", code(item))?;
        }
    }
    let blind: std::collections::BTreeSet<&String> =
        report.files.iter().flat_map(|file| &file.blind).collect();
    if !blind.is_empty() {
        writeln!(out)?;
        writeln!(out, "Not checked:")?;
        for item in blind {
            writeln!(out, "- {}", code(item))?;
        }
    }
    for item in report.skipped.iter().chain(&report.notes) {
        writeln!(out)?;
        writeln!(out, "{}", code(item))?;
    }
    Ok(())
}
