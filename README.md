<img src=".github/logo.svg" width="72" height="72" alt="">

# personsweep

Finds personal data in logs, dumps, archives and repositories, always masked.

Not released yet.

## Install and update

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/umpty/install/main/install.sh | sh -s -- personsweep
```

Windows:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/umpty/install/main/install.ps1))) -Name personsweep
```

Run the same command again to update. With Homebrew: `brew install umpty/tap/personsweep` and `brew upgrade`.

## Usage

```sh
personsweep
```

## Development

```sh
make check
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
