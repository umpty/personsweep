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
personsweep scan backup shop
```

```
backup/app.log
  line 2000:33 and 41 other lines  mail addresses
backup/old.zip!/export.csv
  column 4 (account)  IBANs  240 rows
backup/shop.sql.gz
  table users, column bsn    Dutch BSNs      5000 rows
  table users, column email  mail addresses  5000 rows
shop/import/test.csv  (first in commit 919f1edae12b)
  column 2 (dni)  Spanish DNIs or NIEs  12 rows, in 3 versions

Personal data: 10294 values in 4 files. Read 28 files, 4758 KB
Not read:
  a PDF
    backup/old.zip!/contract.pdf
```

No character of what is found is shown, only where it is. Nothing is changed, unpacked to the disk or sent anywhere. More examples:

```sh
mariadb-dump shop | personsweep scan -                # a dump that is not a file yet
personsweep scan --kinds nl-bsn,iban --exclude node_modules .
personsweep scan --possible notes.txt                 # also what is only possibly personal data
personsweep scan --json --output result.jsonl backup  # one object for each finding, for you alone to read
```

`personsweep help scan` describes every option and the JSON fields, and `personsweep kinds` lists what is looked for. `personsweep completions <shell>` prints a completion script and `personsweep man` the manual page.

| Exit code | |
|---|---|
| 0 | Nothing was found that is certainly personal data, and everything was read |
| 1 | Personal data was found |
| 2 | Wrong usage |
| 3 | Nothing was found, and something could not be read. It is named |

### What it finds

Mail addresses, phone numbers, IBANs, payment cards, and the numbers that these countries give to a person: Austria, Belgium, Czechia, Denmark, Finland, France, Germany, Ireland, Italy, the Netherlands, Poland, Portugal, Slovakia, Spain and Sweden.

It does not look for names, street addresses, dates of birth, passport numbers or IP addresses. "No personal data found" is only about the kinds above.

### Where it looks

- Text of any kind, also in UTF-16, and documents that are zip archives, such as `.docx` and `.xlsx`.
- Dumps of MySQL, MariaDB, PostgreSQL, SQLite and SQL Server, by table and column. Files with columns.
- gzip, bzip2, xz, zstd, zip and tar, also inside each other.
- Git repositories: every version of every file that is still in there, also what is in no commit any more. That needs no Git, and nothing of the repository is run.
- The names of files.

PDF, databases as files, 7z, RAR and everything that is encrypted are named as not read. For a SQLite database and for `pg_dump -Fc` it prints the command that makes text of it. Pictures, sound, films, fonts and programs are counted. Text that is encoded inside other text, such as the attachments of a mail, is not decoded, and in files with columns of a fixed width a number that touches the next word is not seen.

### Sure and possible

One in eleven numbers of nine digits is a valid Dutch BSN, so a number alone says little. It is sure when a label says what it is, as in `bsn=` or a column with that name, when nearly all numbers of a column pass the check, or when nothing else has its form, as with an IBAN. Others are possible: they are counted, `--possible` lists them, and they do not change the exit code.

A mail address is sure in a table, behind a label and in a line with a time. Those of authors and those like `info@` are possible. Addresses at `example.com` and numbers that banks and governments print as examples are counted apart.

Accept what you have looked at with `--accept accepted.toml`:

```toml
[[accept]]
path = "tests/**/*.csv"
kind = "iban"
reason = "Invented numbers"
until = 2027-06-30
```

### How well it does

Measured on made up sets with a known answer, which `make accuracy` makes again. The right answers come from [python-stdnum](https://arthurdejong.org/python-stdnum/).

| 9500 values, 500 of each of the 19 kinds | Found, and sure |
|---|---|
| In a log, in sentences and in JSON, with a label | more than 99.9 percent |
| In a CSV file with a name above the column | more than 99.9 percent |
| In a CSV file and in a dump where the column has a name that says nothing | 94.7 percent |

Without a label Danish numbers are never sure, because they have no check digit any more.

| Numbers that belong to nobody | Reported as sure | As possible |
|---|---|---|
| 24 million in tables: orders, barcodes, times, sessions and more | 0 | 1 |
| As many of the same sorts in a log | 0 | 1.8 million |

In the source of Cargo, Django, Git, Nextcloud and Symfony, 460 MB, the only national numbers, bank accounts and cards that were reported as sure are in the test of a program that checks IBANs. Mail addresses in tests and phone numbers in examples are reported there too.

The made up sets have what we thought of. Real files have more, so look at what is found, and do not take an empty result as proof.

On one thread of a worker of GitHub, a log of 1 GB takes 13 seconds and a dump or a CSV file 11 seconds, with 6 MB of memory. Several files are read at the same time.

## Development

```sh
make check
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
