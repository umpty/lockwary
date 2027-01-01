# Brief

| Field | Value |
|---|---|
| Size | tool |
| Blueprint | [cli.md](https://github.com/umpty/handbook/blob/main/blueprints/cli.md), with findings as in [security-tool.md](https://github.com/umpty/handbook/blob/main/blueprints/security-tool.md) |
| Stack | rust |
| Owner | ssl |

## Problem

A lock file is the list of exactly what gets installed, and nobody reads it. A pull request that "updates dependencies" changes thousands of lines, and an attacker (or a mistake, or a leaked internal address) hides in them: the same version with another checksum, a package that now comes from another address, a login in a URL, a new install script, a plugin that runs in the package manager. The tools around it ask about known holes and young versions. Nothing asks the question that a lock file can answer alone: which of these changes can an ordinary update not explain?

## Users

People who review or gate changes to dependencies: maintainers who merge update pull requests, teams with a pipeline that installs from a lock file, people who audit a repository. They use git and a terminal, and know what a lock file is.

## Prior art

Two tools were run in a container (node 22) on the same pair of `package-lock.json` files: a package at the same version, with another address (`files.test`) and another checksum.

| Tool | Used or read | Gets right | Gets wrong | We take |
|---|---|---|---|---|
| lockfile-lint 5.1.1 | Used | Names the host that is not allowed, and what was expected | One state, so no change and no checksum is ever looked at. npm and yarn only (pnpm is its most wanted issue) | Host against name, as one of the checks |
| lockdelta 0.1.11 | Used | Compares two git states of a lock file for uv, poetry, pdm, npm, pnpm, yarn, bun, composer | The two states above gave `"total_changes": 0`: same version with another address and checksum is not mentioned, in a file that really changed. Lists added, removed and updated, with no judgement | The idea of comparing two states from git |
| osv-scanner 2.8.1 | Read | Known holes and known malware, all formats | Only what is known already | Nothing: a different question |
| Safe Chain 1.5.32, package managers' own age settings | Read | Refuse versions that are too young at installation | Need the network, and say nothing about the change itself | Nothing |
| Socket, GuardDog 3.2.0 | Read | Look inside the package | A service, or a download of every package | Nothing: reading packages is out of scope |

## What makes this one worth using

1. It compares two states of a lock file, offline, in nine formats (npm, pnpm, yarn 1 and later, Composer, Poetry, uv, pylock.toml, Cargo), and says which changes an ordinary update cannot explain, with the line. The same version with another checksum or another source is found, which lockdelta (the only one that compares) does not say.
2. It does not cry wolf. Over 1,911 pairs of neighbouring versions of lock files from the history of 76 public repositories it gave STRONG on 5 pairs, each of them a real event (checksums lost, 111 addresses at an internal feed, a package that switches between two forks), and counts the pairs that it did not read in full apart. The numbers and the commands are in the README. The tool says in each report what it could not look at.

## Stack

Rust: one binary that any pipeline can fetch, a parser of untrusted input, and no runtime to attack ([stack.md](https://github.com/umpty/handbook/blob/main/stack.md), step 3). Python and Node were ruled out because the tool runs in the pipeline that installs packages, which is the place a runtime of the same kind should not be.

## Scope

- `lockwary [RANGE]` judges every lock file that changed between two states: `A..B`, `A...B`, `A` and the working tree, or the working tree and `HEAD`.
- `lockwary --old FILE --new FILE` judges two files without git.
- Formats: `package-lock.json` and `npm-shrinkwrap.json` (versions 1 to 3), `pnpm-lock.yaml` (9, every document), `yarn.lock` (1, and `__metadata` 8, 9 and 10 of the later ones), `composer.lock`, `poetry.lock` (1 and 2), `uv.lock` (1), `pylock.toml` (1), `Cargo.lock` (2 to 4).
- Findings: STRONG when the change cannot be explained by an ordinary update, LOOK when it is worth a second look. Exit 1 on STRONG. Green, exit 0, means that every lock file that changed was read in full and understood.
- What the manifest beside the lock file asks for: a changed source is explained when the manifest changed what it asks for.
- Accepted findings in `.lockwary.toml`, each with a reason and an end date, read from the base only.
- Text, JSON, SARIF 2.1.0 and a Markdown comment for a pull request.

## Non goals

- Known holes, known malware, the age of versions (many tools do it).
- Reading the contents of packages, installing, running a package manager, fetching anything from the network.
- Fixing or rewriting a lock file.
- Judging a lock file without an earlier state to compare to: a new lock file is said to be new, and nothing more.
- Go, Bundler, Bun, Deno, Pipenv, pdm, Gradle, NuGet, Swift, Dart, Yarn 2 and 3, pnpm 6 to 8: not supported in v0.1.0. A change in a lock file of those is named in the report and gives exit code 4, never green.

## Updates

One command installs and updates it on Linux and macOS, with the umpty installer or Homebrew. Nothing is stored between runs, so there is nothing to migrate. `.lockwary.toml` is the only file of the user.

## Budgets

On an Apple M4 Max, measured with the machine quiet, by `cargo bench`.

| Budget | Target | Measured by |
|---|---|---|
| Start, 99th percentile of 200 runs of `--version` | under 50 ms | `benches/budgets.rs` |
| Two states of a `package-lock.json` of 20,000 packages | under 2 s | `benches/budgets.rs`, on a GitHub worker |
| Resident memory for the same | under 300 MB | `benches/budgets.rs` |

## Entry points

| Input | Defended against |
|---|---|
| Lock files and manifests (from git, the working tree or `--old` and `--new`) | Untrusted. Read as text with limits of 64 MiB (12 MiB for TOML), a depth of 100 and 3 million values, each with exit 5 and a message. No recursion past the depth. A merge conflict, a zero byte, bytes that are no UTF-8 and syntax errors give exit 3 (a limit exit 5) and are never "nothing found". A format or version that is not known gives exit 4. No evaluation: anchors, aliases and tags are not expanded, a doubled key keeps the last value. Each of them, on either side, makes the answer "read in part" (exit 6), and a new one is a STRONG finding, because a package manager takes one value and this tool must not take the other. Further YAML documents of a pnpm file are read, as pnpm 12 writes the project in the second. Entries that are not understood are counted and say the same. Lists of oddities stop at a hundred. Doubled keys in TOML are refused by the parser |
| Addresses inside lock files | Split the way a browser does: a login in front of the host (`https://registry.npmjs.org@evil.test/`) and a backslash do not make the host. Compared by host, or for a forge by repository. A login, a token in a query and a control character never reach the output: all text passes one function that masks logins, writes control and invisible characters out, and cuts long text with a count |
| Revisions in the arguments | Resolved to a commit id with `rev-parse --end-of-options`, never passed to git as an option. A revision that starts with a dash is refused |
| git | The only program that is started: `rev-parse`, `merge-base`, `ls-tree`, `ls-files`, `diff-tree` and `show`, with fixed arguments, `GIT_NO_LAZY_FETCH` and `GIT_TERMINAL_PROMPT=0`, no pager, a time limit of two minutes and a limit on what it may print. No package manager, no hook, no configuration of the judged branch |
| Files of the working tree | Only plain files at a path that git lists, never a symbolic link and never a path outside the tree |
| `.lockwary.toml` | Read from the base revision. A change of it is a LOOK, and an accepted finding counts only when it was on the base. A broken one stops the run (exit 3) |
| Output | Terminals: control characters, bidirectional marks and zero width characters are written as `\u{..}`. Pull request comments: every dynamic text is in a code span, so there is no mention and no link. A closed pipe ends the output quietly |

Out of scope: a lock file that lies about itself in ways the manager would also accept (a registry that serves other bytes than its checksum says), and what a package does once it runs.

## Choices

- **Findings are about the change, not the package.** Every STRONG says what differs from the earlier state. A new package is never STRONG.
- **Only what is certainly wrong changes the exit code.** A source that moved by a version change inside one forge is a LOOK. Many packages that move together to one host are one LOOK. A source change that the manifest asks for is ordinary.
- **Checksums are compared as bytes.** SRI strings, base64 variants and hex are turned into hex, so the form never causes a difference. A checksum that cannot be compared (another algorithm, another cache key of Yarn) is counted and said, not guessed.
- **A missing manifest is said.** Orphans and manifest explanations need the manifest beside the lock file. Without it the report says that they were not looked for.

## Deviations

- **Exit codes 3 to 6.** The blueprint has 0, 1 and 3. A damaged file (3), a format it does not know (4), a file over a limit (5) and a file read in part (6) are different faults for a pipeline. 3, 4 and 5 win over findings, a finding wins over 6.
- **More than `git show`.** Listing the lock files needs `ls-tree` or `ls-files`, pairing a moved lock file uses `diff-tree` for git's own rename information, a range with three dots needs `merge-base`, and revisions are checked with `rev-parse`. All of them only read.
- **`--json` is one document**, not one object per line: a run is one verdict.

## Done

- Each format and each kind of change in the table of tampered files is found, and an ordinary update of every format gives nothing. (`tests/cli/formats.rs`, `tests/cli/ordinary.rs`)
- Over the real updates of the four lists in `corpus/` no ordinary update gives STRONG, and the pairs that are not read in full are counted apart. (`corpus/run.py`)
- Every damaged, unknown, over-limit and half-read file gives exit 3, 4, 5 or 6 on either side. (`tests/cli/hostile.rs`, `tests/cli/repairs.rs`)
- No login, token or control character reaches any output. (`tests/cli/hostile.rs`)
- A change that accepts its own finding is not believed. (`tests/cli/accept.rs`)
- Every option, exit code and JSON field is documented and tested.

## Where a package comes from

Every combination of the place a package came from, the place it comes from now, what happened to its checksum, and whether the project file names the new place. A cell holds the verdict (`O` ordinary, `H` hint, `S` STRONG) and the number of its reason. Where two verdicts stand, the first is for a place that the project file names and the second for one it does not. `-` is a combination that cannot happen.

- registry: the usual registry of the format. listed: another server that the project file names. unlisted: a server that it does not name and that the file did not use for this package. commit and branch: a git repository pinned to a commit, or following a branch. local: a path. none: the package was not there.
- In a row and column of the same name (listed to listed, commit to commit), the column is another server or repository of that kind.
- A full git commit counts as a checksum of the strong kind, as do sha256, sha384, sha512 and the checksums of Yarn. sha1 and md5 are weaker.
- A checksum that changed at the same version is STRONG wherever the package comes from.

**Checksum kept**

| before \ now | same version | new version | registry | listed | unlisted | commit | branch | local | removed |
|---|---|---|---|---|---|---|---|---|---|
| registry | O1 | O1 | - | O8 / S9 | S6 | O8 / S9 | O8 / S9 | - | O2 |
| listed | O1 | O1 | O8 / S9 | O8 / S9 | S6 | O8 / S9 | O8 / S9 | - | O2 |
| unlisted | O1 | O1 | S9 / S9 | O8 / S9 | S6 | O8 / S9 | O8 / S9 | - | O2 |
| commit | O1 | O1 | O8 / S9 | O8 / S9 | S6 | O8 / H13 | O8 / H13 | - | O2 |
| branch | O1 | O1 | O8 / S9 | O8 / S9 | S6 | O8 / H13 | O8 / H13 | - | O2 |
| local | - | - | - | - | - | - | - | - | O2 |

**Checksum new**

| before \ now | same version | new version | registry | listed | unlisted | commit | branch | local | removed |
|---|---|---|---|---|---|---|---|---|---|
| registry | O1 | O1 | - | O8 / S9 | S6 | O8 / S9 | O8 / S9 | - | - |
| listed | O1 | O1 | O8 / S9 | O8 / S9 | S6 | O8 / S9 | O8 / S9 | - | - |
| unlisted | O1 | O1 | S9 / S9 | O8 / S9 | S6 | O8 / S9 | O8 / S9 | - | - |
| local | - | - | O8 / H12 | O8 / S9 | S6 | O8 / S9 | O8 / S9 | - | - |
| none | - | - | O14 / O14 | O8 / H7 | H7 | O8 / H7 | O8 / H7 | - | - |

**Checksum weaker**

| before \ now | same version | new version | registry | listed | unlisted | commit | branch | local | removed |
|---|---|---|---|---|---|---|---|---|---|
| registry | S3 | H4 | - | H4 / S9 | S6 | - | - | - | - |
| listed | S3 | H4 | H4 / S9 | H4 / S9 | S6 | - | - | - | - |
| unlisted | S3 | H4 | S9 / S9 | H4 / S9 | S6 | - | - | - | - |
| commit | - | - | H4 / S9 | H4 / S9 | S6 | - | - | - | - |
| branch | - | - | H4 / S9 | H4 / S9 | S6 | - | - | - | - |
| none | - | - | H4 / H4 | H4 / H4 | H4 | - | - | - | - |

**Checksum gone**

| before \ now | same version | new version | registry | listed | unlisted | commit | branch | local | removed |
|---|---|---|---|---|---|---|---|---|---|
| registry | S3 | S5 | - | S5 / S5 | S6 | - | - | H10 / H10 | - |
| listed | S3 | S5 | S5 / S5 | S5 / S5 | S6 | - | - | H10 / H10 | - |
| unlisted | S3 | S5 | S5 / S5 | S5 / S5 | S6 | - | - | H10 / H10 | - |
| commit | - | - | S5 / S5 | S5 / S5 | S6 | - | - | H10 / H10 | - |
| branch | - | - | S5 / S5 | S5 / S5 | S6 | - | - | H10 / H10 | - |
| none | - | - | S5 / S5 | S5 / S5 | S5 | - | - | - | - |

**Checksum never**

| before \ now | same version | new version | registry | listed | unlisted | commit | branch | local | removed |
|---|---|---|---|---|---|---|---|---|---|
| registry | O1 | O1 | - | O8 / S9 | S6 | - | - | O8 / H10 | - |
| listed | O1 | O1 | O8 / S9 | O8 / S9 | S6 | - | - | O8 / H10 | - |
| unlisted | O1 | O1 | S9 / S9 | O8 / S9 | S6 | - | - | O8 / H10 | - |
| local | O1 | O1 | O8 / H12 | O8 / S9 | S6 | - | - | - | - |
| none | - | - | O14 / O14 | O8 / H7 | H7 | - | - | O11 / O11 | - |

1. The same place, with proof as good as before.
2. The package is gone and nothing comes in.
3. The same version lost its checksum or has a weaker one, which no update does.
4. The new entry has only a weaker kind of checksum.
5. There was a checksum, or the rest of the file has them, and this entry has none.
6. A server that the project file does not name and that the package did not use.
7. A new package from a place that nothing else in the file uses and the project file does not name.
8. The project file names the new place; the report says which.
9. Nothing in the project file asks for this move.
10. The code now comes from a local path, where no checksum is kept.
11. A local package of the project, whose code is part of the repository.
12. A local package that now comes from the registry without the project file asking.
13. The same commit in another repository on the same forge.
14. A new package from the usual registry.

What a format cannot tell:

- npm, pnpm, Yarn, Poetry and pylock: a branch is not told apart from a commit.
- Yarn 2 and later and Cargo keep no weaker kind of checksum.
- Cargo: the address of a registry is not in the project file, so a move to a registry that the project file names for the package is a hint.
- Composer: a package of the usual registry is a repository on a forge, so a move between such repositories that the project file does not name is a hint, and a new package from one is not told apart from a usual new package. A package of the usual registry always carries a commit. Servers and repositories are named for the whole project, so they count as named for a package when the change adds them.
