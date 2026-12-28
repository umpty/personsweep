//! The text below the options in the help.

pub(super) const HELP: &str = "\
Example:
  personsweep scan backup/
  personsweep scan --json export.zip | jq .
  mariadb-dump shop | personsweep scan -

Exit codes:
  0  nothing was found that is certainly personal data, and everything was read
  1  personal data was found
  2  wrong usage
  3  nothing was found, and something was not read. It is named";

pub(super) const KINDS_HELP: &str = "\
The first word is the name for --kinds, for the JSON and for the file with
accepted findings.";

pub(super) const SCAN_HELP: &str = "\
Reads text in UTF-8, UTF-16 and older encodings, dumps of MySQL, MariaDB,
PostgreSQL, SQLite and SQL Server, files with columns, and documents that are
zip archives, such as .docx, .xlsx and .ods, with their tables by column. It
opens gzip, bzip2, xz, zstd, zip and tar, also inside each other. Nothing is
unpacked to the disk, changed or sent.

No value is shown, not even a part of one: only the place where it is. Names of
files, directories, tables and columns with something in them get stars, too, and
so does every number of eight digits or more in them that is not a date.

What is not read is named on the standard error, such as an encrypted archive, a
PDF, a database file, a part of a file that is not text, or a link to a file that
is not in the directory. Links are only followed when they are named on the
command line. Pictures, sound, films, fonts and programs are counted.

A Git repository is read with every version of every file that it still has, also
what is in no commit any more, and with the messages of commits and tags. Git is
not needed for that, and nothing of the repository is run. The commit is the
oldest one that has it. Removing a file does not remove it from there.

Sure and possible:
  Every number has to pass the checks of its kind: length, date and check digit.
  One in ten or eleven numbers of the right length does so by chance, and a
  number without a label is only possible. It is sure
    when a label says what it is, as in bsn=, <iban> or a column with that name,
    when nearly all numbers of a column pass, and ten different ones at least,
    or when its form leaves no doubt, as with an IBAN or a card in four groups.
  A mail address is sure in a table, in a line with a time and behind a label.
  Those of authors and of a role, such as info@, are only possible.
  A phone number needs a label such as phone= or, with a plus, a word such as to
  or call. Others are possible, or sure when a whole column has them.
  Numbers that banks and governments print as examples are not reported, and
  neither are addresses at example.com and the like. They are counted.

Accepted findings, for --accept. path takes *, ** and ?, and place is as it is
printed. place, at_most and until can be left out:
  [[accept]]
  path = \"tests/**/*.csv\"
  kind = \"iban\"
  place = \"column 3\"
  at_most = 200
  until = 2027-06-30
  reason = \"Invented numbers\"

With --json every line is one object. The field type says which:
  finding    path, path_masked, commit, place, table, column, column_name, kind,
             title, certainty (sure or possible), values, rows, lines (the first
             20), character, versions, accepted
  not_read   path, path_masked, commit, reason, message
  summary    version, files, bytes, sure, possible, accepted, examples, not_read,
             media, excluded, histories, histories_shallow, histories_left_out,
             links, devices, complete
reason is failed, encrypted, damaged, format, binary, text_ends, encoded, unlisted,
elsewhere, too_deep, too_large, too_much, missing or fault. commit has id, and known says whether a
commit has the content. Fields that say nothing are left out.

Examples:
  personsweep scan /var/log
  personsweep scan --exclude node_modules --kinds nl-bsn,iban project/
  personsweep scan --sarif --output result.sarif .";
