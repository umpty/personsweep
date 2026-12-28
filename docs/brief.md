# Brief

| Field | Value |
|---|---|
| Size | tool |
| Blueprint | [security-tool.md](https://github.com/umpty/handbook/blob/main/blueprints/security-tool.md), [cli.md](https://github.com/umpty/handbook/blob/main/blueprints/cli.md) |
| Stack | rust |
| Owner | ssl |

## Problem

Personal data ends up in places that nobody thinks of: a log that prints a request, an export in a zip file, a dump of a database in a backup, a table that was once committed and removed again. Before it can be protected or deleted somebody has to know where it is. `grep` puts it on the screen again, and does not look inside archives or in old commits. Scanners look at plain files, say nothing about the archives and dumps that they pass by, and end with "nothing found".

## Users

Administrators, developers and people who answer for data protection, in Europe. They know what a BSN or a DNI is. They get a directory with backups, logs or a repository, and have to say whether there is personal data in it, and where.

## Prior art

All were run on 2026-12-28 in a container, on the same made up set: 200 rows with nine kinds of numbers as a labelled log, a CSV file with and without names, a dump of MySQL plain and in gzip, a zip archive with a zip archive in it, a tar.gz, a file in UTF-16, and a repository in which the CSV file was committed and removed.

| Tool | Used or read | Gets right | Gets wrong | We take |
|---|---|---|---|---|
| [ferret-scan](https://github.com/awslabs/ferret-scan) 2.9.1 | Used | The widest one. Finds the numbers of Belgium, Finland, the Netherlands, Poland and Spain in a log and in a CSV file when a label is near. Hides values by default | None of those numbers in the dump, nor in columns without a name. Zip, tar and gzip: "No matches found" with exit code 0, for zip also with `--fail-on-incomplete`. Does not read old commits. 90,000 of 100,000 order numbers were "SSN, low" | Sure and possible |
| [piisweep](https://github.com/sriharifortitude/piisweep) 0.1.0 | Used | Seven countries. Reads gzip and UTF-16, and never prints a value | Bare numbers without a label or in a table are left out without a word at the usual level. Zip and tar: "0 findings", exit code 0. Leaves out `.git` | A test that no output has a value |
| [piilint](https://github.com/thelonewander3r/PIIScanner) 0.1.0 | Used | Tells a column of a CSV file by its share of matches | Called national numbers phone numbers. Read no `.log`, `.gz` or `.zip`, and said "No PII findings, 0 files scanned" | Judging a column as a whole |
| [leak-sweep](https://github.com/26zl/leak-sweep) | Read | Old commits, national numbers by python-stdnum | Made for the repositories of one person on GitHub. Needs Python, gitleaks, Presidio and a model of a language | |
| [gitleaks](https://github.com/gitleaks/gitleaks) 8.30.1 | Read | Old commits | Secrets, no personal data | |
| [Presidio](https://github.com/microsoft/presidio) 2.2 | Read | Names and places in free text | A library, too slow for backups | |
| [Angry Data Scanner](https://github.com/angryscan/angrydata-app) | Read | Archives and databases, a window | Numbers of Russia and the United States | |

ferret-scan recognizes more kinds than this does, and it recognizes European numbers in plain text too. That part is no reason to use this one.

## What makes this one worth using

1. It looks where the others do not: in dumps by table and column, in compressed files and archives inside each other, and in every version of every file of a repository.
2. It never says that all is well when it passed something by. What was not read is named, and the exit code says so.
3. It shows no character of what it found, not even in the names of files.

## Stack

Rust: it reads terabytes of untrusted input as a stream and ships as one binary ([stack.md](https://github.com/umpty/handbook/blob/main/stack.md), step 3).

## Scope

- `personsweep scan` for files, directories, the standard input and Git repositories, as text, JSON and SARIF.
- Mail addresses, phone numbers, IBANs, payment cards, and the national numbers of Austria, Belgium, Czechia, Denmark, Finland, France, Germany, Ireland, Italy, the Netherlands, Poland, Portugal, Slovakia, Spain and Sweden.
- gzip, bzip2, xz, zstd, zip and tar. SQL of MySQL, MariaDB, PostgreSQL, SQLite and SQL Server. Files with columns.
- Accepted findings with a reason and a date.

## Non goals

- Names, street addresses, dates of birth, passport numbers and IP addresses. A program cannot tell those without many mistakes.
- Changing, masking or deleting anything. For dumps there is [dumpmask](https://github.com/umpty/dumpmask).
- Passwords and tokens. gitleaks does that, and [histsecret](https://github.com/umpty/histsecret) for histories of shells.
- Connecting to a database or to anything else.
- PDF, old documents of Office, pictures, databases as files, 7z and RAR. They are named as not read.

## Updates

One command installs and updates it, with the umpty installer or Homebrew. The file with accepted findings is the only thing that lasts, and it is only read.

## Budgets

| Budget | Target | Measured by |
|---|---|---|
| Start, 99th percentile of 200 runs of `--version` | under 50 ms | `benches/budgets.rs` |
| A log, a CSV file and a dump of 1 GB, each on one thread of a worker of GitHub | under 15 s | `benches/budgets.rs` |
| Resident memory of that | under 100 MB | `benches/budgets.rs` |
| Resident memory on Linux of twelve files at once that need 150 MB each | under 800 MB | `tests/cli/hostile.rs` |
| Sure among 62 million numbers of nobody, of 31 sorts | 0 | `tests/accuracy/run.sh` |
| Values with a label that are found | at least 99 percent | `tests/accuracy/run.sh` |

## Entry points

| Input | Defended against |
|---|---|
| Arguments | Parsed into types before anything is read. What the parser quotes is masked |
| Names of files, tables, columns and commits | Masked more widely than what is searched: every word with an at sign, every row of eight digits that is no date, and every account inside a longer word. Control and invisible characters are escaped. The heading of a file with columns is only shown when it is known not to be a row |
| Text | Read as a stream. Lines and values are cut at 1 MiB, between two fields. The time grows with the length only, which `tests/cli/hostile.rs` checks |
| Compressed files and archives | At most 32 inside each other. One file unpacks to at most 1100 times its size, or 256 MB when that is more. Archives inside archives, lists, texts of spreadsheets and dictionaries take at most 256 MB for one file, and all threads together wait for each other at 256 MB. One of them can go on above that, so that they never wait forever. Sums are checked. Nothing is written to the disk |
| Repositories | Read as files, without Git, so no setting, hook or remote of theirs is used. Objects of more than 128 MB are named and not read. A fault of the library on a damaged one is caught and told as damage |
| The file with accepted findings | At most 16 MiB. It is only read when it is named, so nothing in the scanned directory can hide a finding. An error in it does not quote it |
| Values | Never in the output, a message, a panic or a file. The check of `tests/cli/leaks.rs` looks for any five characters in a row |
| The result | Says where the personal data is. A file made with `--output` can be read by its owner only |

Out of scope: a file that another program cuts off while a pack of a repository is read. The pack is mapped into memory, and the system then ends the program.

## Choices

- **One account of every byte.** `src/text/characters.rs` judges each kilobyte: it is text, or it is counted, and then the file is named as not wholly read. No rule looks at a share of a file.
- **A format is known by its structure.** Files that are only counted, such as pictures, have to have the right structure behind their mark. Everything that can be text is read as text.
- **Links to somewhere else give exit code 3.** What they lead to was not read, and `--exclude` leaves them out.
- **Sure and possible.** One in eleven numbers of nine digits passes for a Dutch BSN. So a bare number is only possible, and possible ones are counted and not listed. A label, a column in which nearly all pass, or a form that nothing else has makes it sure. Only sure ones change the exit code.
- **The Danish number needs a label.** Its check digit does not hold since 2007, and a date with four digits is also the number of an order.
- **A mail address is sure only where people are named**: in a table, in a line with a time, behind a label. Every project has the addresses of its authors in it, and a tool that fails on all of them is switched off.
- **Examples of banks and governments, and the domains that are reserved for examples, are counted and not reported.**
- **No character of a value, also not the last four digits of a card.** The line and the place in it are enough to look at it.
- **The exit code is 1 when something was found, also when not all was read.** Both are in the output.
- **All objects of a repository are read, not only what a branch leads to.** What was committed by mistake and taken back is what people look for.
- **Archives inside archives stay in memory.** A temporary file would be one more copy.
- **Its own unpacking of bzip2.** `libbz2-rs-sys` has a license that is not on the list of the handbook, and the only other decoder has had no release since 2021 and does not read files that were appended to. It is checked against files of the real program.

## Deviations

- The blueprint wants evidence with each finding. Here that is the place, because the value is what may not be shown.
- Tests that need the right answer from somebody else use [python-stdnum](https://arthurdejong.org/python-stdnum/) and real databases in containers. They are written in Python and shell, and run on Linux in CI.

## Done

- The sets with a known answer give the numbers in the README.
- Dumps that MariaDB, MySQL, PostgreSQL and SQLite write, with all options that change their form, give the same findings by column.
- Archives by gzip, bzip2, xz, zstd, zip, 7z, bsdtar and GNU tar are read or named.
- With any byte of a compressed file changed or cut off, nothing is lost without being told.
- No five characters in a row of a value appear in any output, message or file.
- The budgets are met.
