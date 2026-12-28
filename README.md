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

```sh
lockwary
```

## Development

```sh
make check
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
