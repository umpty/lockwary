# Contributing

This project follows the [umpty handbook](https://github.com/umpty/handbook). Read `process.md` there before the first change.

```sh
make check
```

runs the lint, tests and audit of CI. `make fmt` formats. A change is ready when `make check` passes.

## Requirements

- Rust through [rustup](https://rustup.rs); the toolchain is pinned in `rust-toolchain.toml`
- make
- `make setup` installs the remaining tools

## Tests on hostile and large files

`make test` runs the quick tests. The tests of very large and hostile files are marked `#[ignore]` and never run directly on a working machine. Run them in a container with a limit:

```sh
docker run --rm --init --cpus 2 --memory 2g --pids-limit 1024 -v "$PWD":/src:ro rust:1.100-trixie sh -c 'cp -r /src /w && cd /w && cargo test --release --test cli -- --include-ignored scale'
```

## Corpus

`corpus/fetch.sh DIRECTORY OWNER/NAME LOCKFILE` and `corpus/run.py LOCKWARY DIRECTORY LIST RESULT` run the program over the history of public repositories. The lists are the files `corpus/repos*.txt`. A repository with two lock files in one list is fetched once for each.
