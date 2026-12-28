<img src=".github/logo.svg" width="72" height="72" alt="">

# lockwary

Shows which changes in a lock file an ordinary update cannot explain, without internet.

Not released yet.

## Install and update

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/umpty/install/main/install.sh | sh -s -- lockwary
```

Windows:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/umpty/install/main/install.ps1))) -Name lockwary
```

Run the same command again to update. With Homebrew: `brew install umpty/tap/lockwary` and `brew upgrade`.

## Usage

Compare a pull request with the point where it left its base. Three dots, because main may have moved on since, and two dots would show the newer versions of main as changes of the branch:

```sh
lockwary origin/main...HEAD
```

In GitHub Actions the checkout needs the whole history for that, `fetch-depth: 0`, and a fetch of the base branch.

```
package-lock.json
  STRONG  left-helper 1.4.2  now from files.test, was registry.npmjs.org  (line 64)
  LOOK    fast-thing 3.0.1  new, runs a script at installation, needed by: build-kit  (line 274)
41 other changes are ordinary. --all shows them.
1 lock files changed, 0 unchanged. 1 STRONG, 1 LOOK.
```

The exit code is 1 because of the STRONG line. Without an argument it compares `HEAD` with the working tree. More ways to ask:

```sh
lockwary
lockwary --all origin/main...HEAD
lockwary --file web/package-lock.json origin/main...HEAD
lockwary --old base/package-lock.json --new package-lock.json
lockwary --json origin/main...HEAD
lockwary --sarif origin/main...HEAD
lockwary --comment origin/main...HEAD
```

`--json` prints one document, `--sarif` SARIF 2.1.0 and `--comment` Markdown for a pull request comment, in which every name from the lock file is in a code span. `lockwary --help` lists every option. `lockwary --completions bash` prints a completion script and `lockwary --man` the manual page.

Lock files are found at every depth of the repository. Only the ones that changed are read.

### What it says

STRONG is a change that an ordinary update cannot explain, and gives exit code 1. LOOK is worth a second look and gives exit code 0, unless `--fail-on look` is given.

| Check | | Says |
|---|---|---|
| `checksum-changed` | STRONG | The same version, another checksum, another kind of checksum for some packages only, or a weaker one. Also two checksums for one version |
| `checksum-removed` | STRONG | The checksum is gone, or a new version or package has none while the rest of the file has them. For Python also a file without its hash |
| `file-changed` | STRONG | Python: a file with the same name and another checksum |
| `source-moved` | STRONG | Another host, feed, repository or index than the earlier state. LOOK for a local path, and for another owner of a repository when the version changed or the commit is the same |
| `source-moved-many` | LOOK | Three or more packages, at least four in five of those from one source, that moved to one other with every checksum the same: one line |
| `insecure-source` | STRONG | Fetched over plain http, new or now |
| `commit-changed` | STRONG | The same version from git, and another commit, when a tag or a full revision names it. LOOK when it is not known. Ordinary when the manifest changed to that revision in the same comparison |
| `install-script` | STRONG | The same version, and now an install script. LOOK for a new package, or a new version that gains one |
| `plugin` | STRONG | Composer: the same version, and now a plugin. LOOK for a new one |
| `mismatch` | STRONG | An entry that contradicts itself: the address of a registry tarball names another package or version, the address of a Composer zip does not end in its own reference, the two halves of an npm version 2 file disagree, a Yarn checksum has another cache key than `__metadata` |
| `ambiguous` | STRONG | A doubled key, a YAML anchor, alias, tag or second document: a package manager takes one value and this program must not take the other |
| `file-added` | LOOK | Python: a new file under an old version |
| `new-host` | LOOK | New packages, or new Python files, from a host that nothing else in the file uses |
| `dependencies-changed` | LOOK | The same version, and now it needs a package that is new to the file |
| `downgrade` | LOOK | A version older than every version that was there |
| `unneeded` | LOOK | New packages that nothing asks for |
| `lookalike` | LOOK | A new name that looks like an existing one (`rn` for `m`, `1` for `l`) |
| `patch-changed` | LOOK | A patch that changes the contents of a version (yarn) |
| `setting-changed` | LOOK | pnpm: `overrides`, `patchedDependencies` and other settings that change what is installed |
| `accept-changed` | LOOK | The change edits the list of accepted findings |

A source that moved is ordinary when the manifest beside the lock file changed what it asks for (`package.json`, `composer.json`, `pyproject.toml`, `Cargo.toml`). Names with a login in an address never show it: `https://bob:secret@host/` is printed as `https://***@host/`.

### Lock files of other tools

Go (`go.sum`), Bundler (`Gemfile.lock`), Bun, Pipfile, pdm, Deno, Gradle, NuGet, Swift and Dart lock files are not supported in this version. A change in one is named in the report and gives exit code 4, so it is never a green check. Yarn 2 and 3 (`__metadata` 4 to 6) and pnpm 6 to 8 also give exit code 4.

### What it did not look at

The report names it, also with `--quiet`:

```
  not checked: install scripts: yarn.lock does not record them
  not checked: packages that nothing needs: not looked for, the project has workspaces
  not checked: 12 checksums not compared, the algorithm changed from sha1 to sha512
```

A new lock file has nothing to be compared with, and is said to be new.

### Exit codes

| Code | Means |
|---|---|
| 0 | Nothing that an ordinary update cannot explain |
| 1 | At least one STRONG finding. With `--fail-on look` also LOOK |
| 2 | Wrong usage |
| 3 | A lock file could not be read: a merge conflict, a syntax error, text that is not UTF-8. Also a missing file, or a broken `.lockwary.toml` |
| 4 | A format or version of a lock file that this program does not know. It is never reported as nothing found |
| 5 | A lock file over a limit: 64 MiB (12 MiB for TOML), 100 levels deep, 3 million values, 64 fields in one Yarn entry |
| 6 | Nothing found, but a lock file was read only in part: an entry that is not understood, a doubled key, an anchor, an alias, or a further YAML document that is no lock file. Said for each, on either side |

Green, exit code 0, means that every lock file that changed was read in full and understood. A file that was not read or not understood (3, 4, 5) wins over findings, so a script sees what it cannot trust. A finding (1) wins over 6. Everything that was found is printed all the same. A `--file` that names no lock file, also with a typing error, is exit code 3.

### Formats

| File | Versions |
|---|---|
| `package-lock.json`, `npm-shrinkwrap.json` | 1, 2, 3 |
| `pnpm-lock.yaml` | 9, with every document of the file (pnpm 12 writes two) |
| `yarn.lock` | 1, and `__metadata` 8, 9 and 10 of the later ones |
| `composer.lock` | all |
| `poetry.lock` | lock-version 1 and 2 |
| `uv.lock` | 1 |
| `pylock.toml`, `pylock.NAME.toml` | 1 |
| `Cargo.lock` | 2, 3 and 4 |

### Accepting a finding

A finding that people looked at goes in `.lockwary.toml` in the root of the repository, with a reason and an end date:

```toml
[[accept]]
file = "package-lock.json"
check = "source-moved"
package = "left-helper"
version = "1.4.2"
after = "files.test"
reason = "the internal mirror"
until = "2027-03-01"
```

`--json` shows `file`, `check`, `package`, `version` and `after` of every finding, with the whole checksum or commit in `after`. An accepted finding is listed as accepted and does not count. The list is read from the base revision only, so a change cannot accept itself: when a change edits the list, that is a LOOK of its own. After the end date the finding counts again. `--accept FILE` names a file instead, and `--today DATE` sets the date for the end.

### What it does not do

It does not look for known holes or malware, does not look at the age of a version, does not read packages and does not run a package manager or fetch anything. It never writes. The only program it starts is git, to list and show files.

### Real updates

The history of 45 public repositories (npm, pnpm, yarn 1, 8 and 10, Composer, Poetry, uv, Cargo) gave 1,111 pairs of neighbouring versions of a lock file and 20,954 ordinary changes of packages. 1,110 of the pairs gave no STRONG. The one that did is a commit in which 111 addresses in the `package-lock.json` of one repository point at an internal package feed. 38 pairs gave a LOOK.

Some rules (the owner of a repository, the manifest) were made while looking at 7 pairs of that set. So a second set of 26 repositories that had never been looked at was run afterwards: 640 pairs, 8,853 ordinary changes. 638 gave no STRONG. The other 2 are one package in a Composer project (`dev-master`) that changes between two forks of the repository in two merge commits. That run also found a false alarm (a copy of a package that went away is not a checksum that was removed) and a Yarn file version (9) that was not known yet; both were repaired and both sets were run again with the program as it is now. The files are in `corpus/`:

```sh
corpus/fetch.sh /tmp/corpus OWNER/NAME LOCKFILE
python3 corpus/run.py $(command -v lockwary) /tmp/corpus corpus/repos.txt /tmp/corpus/result.json
```

### Speed and memory

Measured in a container with 2 CPUs and 2 GB, on Linux, with generated files: two `package-lock.json` files of 20,000 packages (4.9 MB each) take 0.4 s and 136 MiB at most. Two files of 100,000 packages (25 MB each) take 2.4 s and 677 MiB. Hostile files stop at the limits: 4.1 million values give exit 5 after 0.8 s and 446 MiB at most. `cargo bench` on a GitHub worker (ubuntu-latest): start time 0.7 ms at the 99th percentile of 200 runs, two files of 20,000 packages in 231 ms (best of 5) with 132 MiB.

## Development

```sh
make check
```

See [CONTRIBUTING.md](CONTRIBUTING.md). `cargo bench` measures the budgets in [docs/brief.md](docs/brief.md).

## License

[MIT](LICENSE)
