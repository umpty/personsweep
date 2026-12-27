# Contributing

This project follows the [umpty handbook](https://github.com/umpty/handbook). Read `process.md` there before the first change.

```sh
make check
```

runs the lint, tests and audit of CI. `make fmt` formats. A change is ready when `make check` passes.

```sh
make real
```

lets MariaDB, MySQL, PostgreSQL and SQLite write their dumps in containers and compares what is found with what is in them. `make real DATABASES=sqlite` runs one. Run it after every change to the reading of dumps and tables.

```sh
make accuracy
```

makes sets with a known answer and counts what is missed and what is reported wrongly. `make accuracy COMPARED=--compared` also compares every check with python-stdnum for a million random numbers. Run it after every change to what is found.

CI runs both on Linux. `cargo bench` measures the budgets of [docs/brief.md](docs/brief.md#budgets).

## Test data

Every value in a test is invented:

- Dutch numbers start with 9999, and other numbers are in a range that is not given out where a country has one.
- Dates of birth are in 1900 to 1909.
- Bank accounts are at a bank that does not exist, such as `TEST`.
- Mail addresses are at `made-up-mail.eu`, because those at `example.org` are left out as examples.

No test reads anything outside of its own temporary directory.

## Requirements

- Rust through [rustup](https://rustup.rs); the toolchain is pinned in `rust-toolchain.toml`
- make and Git
- Docker, `jq` and Python 3 for `make real` and `make accuracy`
- `make setup` installs the remaining tools
