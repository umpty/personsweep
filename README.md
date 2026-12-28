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
| 3 | Nothing was found, and something was not read, such as a PDF or what a link leads to. It is named |

### What it finds

Mail addresses, phone numbers, IBANs, payment cards, and the numbers that these countries give to a person: Austria, Belgium, Czechia, Denmark, Finland, France, Germany, Ireland, Italy, the Netherlands, Poland, Portugal, Slovakia, Spain and Sweden.

It does not look for names, street addresses, dates of birth, passport numbers or IP addresses. "No personal data found" is only about the kinds above.

### Where it looks

- Text of any kind, also in UTF-16, and in UTF-32 when it starts with its mark. Mail is read by its parts: what is quoted-printable is read as it stands and as it reads, with its lines joined. The escapes `\u002B`, `&#43;` and `%2B` are decoded.
- Documents and spreadsheets that are zip archives, such as `.docx`, `.pptx`, `.xlsx` and `.ods`, with their tables by column.
- Dumps of MySQL, MariaDB, PostgreSQL, SQLite and SQL Server, by table and column. Files with columns.
- gzip, bzip2, xz, zstd, zip and tar, also inside each other.
- Git repositories: every version of every file that is still in there, also what is in no commit any more. That needs no Git, and nothing of the repository is run.
- The names of files and directories, also those that a file once had in a repository.

What is not read is named: PDF, databases as files, 7z, RAR, everything that is encrypted, parts of a file that are not text, submodules and content of Git LFS that are not there, and links to files elsewhere. For a SQLite database and for `pg_dump -Fc` and `-Ft` it prints the command that makes text of it.

### What it does not see

- What is in pictures, sound, films, fonts and programs, or behind their end. They are only counted.
- Content in base64 that has a mark: a part of a mail, a `data:` address anywhere in the text or in a cell, a value in LDIF after its `dn`. It is not decoded, and the file is named as not read, so the exit code is 3 when nothing else was found. Pictures, sound, films and fonts in base64 are counted, as loose ones are. A PDF in base64 is named. So is a part of a mail in any encoding that is not known, such as uuencode, and a block that starts with `begin 644`.
- Base64 without a mark, as in `{"content":"aWQ7..."}`, and the words of a mail header that are written as `=?utf-8?B?...?=`. They are neither read nor named.
- A value that is encoded twice, as `%252B`.
- A part that is not text and is shorter than about a hundred bytes, between text. It is read as loose text and not told.
- What stands behind the end of a compressed file or archive. It is named as damaged, and the file is read up to there. A zip archive with anything behind its end is not opened at all, and is named as such.
- A Git repository inside a tar or zip archive. Its objects are named as not read. Scan the repository itself, unpacked.
- In files with columns of a fixed width, a number that touches the next word. The names above such columns, and those of a table in HTML, do not count as labels.
- A value that goes on in the next line.
- A phone number without a plus and without a label, unless it starts with a zero and has signs in it, as `06-12345678`. Then it is possible.
- The names of the columns when they stand below the twentieth row, or next to another table.
- Names of branches in a repository with a reftable.

### Sure and possible

One in eleven numbers of nine digits is a valid Dutch BSN, so a number alone says little. It is sure when a label says what it is, as in `bsn=` or a column with that name, when nearly all numbers of a column pass the check, or when nothing else has its form, as with an IBAN. Others are possible: they are counted, `--possible` lists them, and they do not change the exit code.

A phone number is sure behind a label, behind a word such as `to` or `call` when it has a plus, and when nearly a whole column has them. A number of nine digits that starts with an 8 is only a BSN with a label, because the RSIN of an organization starts so and has the same check.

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
| 31 million in tables: orders, barcodes, times, places, sessions, messages and more | 0 | 6.8 million |
| The same sorts in a log | 0 | 6.8 million |

In the source of Cargo, Django, Git, Nextcloud and Symfony, 460 MB, the only national numbers, bank accounts and cards that were reported as sure are in the test of a program that checks IBANs. Mail addresses in tests and phone numbers in examples are reported there too.

These 31 sorts are the ones that we thought of, a million of each, and other sorts can do worse. Real files have more, so look at what is found, and do not take an empty result as proof.

On one thread of a worker of GitHub, a log of 1 GB takes 11 seconds, a CSV file 10 seconds and a dump 7 seconds, with 7 MB of memory. Several files are read at the same time. Archives inside archives are held in memory: twelve files with 150 MB each in them, read at once, take less than 800 MB together on Linux.

## Development

```sh
make check
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
