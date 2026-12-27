use std::fs;
use std::io::Write;

use serde_json::Value;

use super::{Place, TABLE, found};

const LOG: &str = "10:00:00 ada.kestrel@made-up-mail.eu\nbsn=999900055\nbsn=999900055\nnumber 999900018\ncard 4111 1111 1111 1111\n";

#[test]
fn people_get_a_short_list() {
    let place = Place::with(&[("a.log", LOG), ("b.csv", TABLE)]);
    let run = place.run(&["scan", "a.log", "b.csv"]);
    assert_eq!(
        run.out,
        "a.log\n  \
line 1:10                  mail address\n  \
line 2:5 and 1 other line  Dutch BSNs\n\
b.csv\n  \
column 2 (bsn)    Dutch BSNs      2 rows\n  \
column 3 (email)  mail addresses  2 rows\n\
\n\
Personal data: 7 values in 2 files. Read 2 files, 201 bytes\n\
Possible: 1 other value. --possible lists them\n\
Not counted: 1 known example\n"
    );
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""));
}

#[test]
fn possible_values_count_when_they_are_asked_for() {
    let place = Place::with(&[("a.log", "number 999900018\n")]);
    let run = place.run(&["scan", "a.log"]);
    assert_eq!(run.code, Some(0));
    assert!(
        run.out.contains("No personal data found") && run.out.contains("Possible: 1 other value")
    );
    let run = place.run(&["scan", "--possible", "a.log"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.out.contains("line 1:8  possibly Dutch BSN"),
        "{}",
        run.out
    );
}

#[test]
fn json_has_every_field_that_the_help_names() {
    let place = Place::with(&[
        (
            "a.sql",
            "INSERT INTO `users` (`bsn`) VALUES ('999900055');\n",
        ),
        ("b.log", "bsn=999900055 bsn=999900055"),
        ("c.db", "SQLite format 3\0"),
    ]);
    let run = place.run(&["scan", "--json", "."]);
    let lines = run.lines();
    let expected: Vec<Value> = [
        r#"{"type":"finding","path":"./a.sql","place":"table users, column bsn","table":"users","column":1,"column_name":"bsn","kind":"nl-bsn","title":"Dutch BSN","certainty":"sure","values":1,"rows":1,"lines":[1],"accepted":false}"#,
        r#"{"type":"finding","path":"./b.log","place":"text","kind":"nl-bsn","title":"Dutch BSN","certainty":"sure","values":2,"rows":1,"lines":[1],"character":5,"accepted":false}"#,
        r#"{"type":"not_read","path":"./c.db","reason":"format","message":"a SQLite database. This reads it: sqlite3 FILE .dump | personsweep scan -"}"#,
        r#"{"type":"summary","version":"VERSION","files":2,"bytes":93,"sure":3,"possible":0,"accepted":0,"examples":0,"not_read":1,"media":{},"excluded":0,"histories":0,"histories_shallow":0,"histories_left_out":0,"links":0,"devices":0,"complete":false}"#,
    ]
    .iter()
    .map(|line| serde_json::from_str(&line.replace("VERSION", env!("CARGO_PKG_VERSION"))).expect("an object"))
    .collect();
    let paths = |lines: Vec<Value>| -> Vec<Value> {
        let slashes = |line: Value| {
            serde_json::from_str(&line.to_string().replace("\\\\", "/")).expect("an object")
        };
        lines.into_iter().map(slashes).collect()
    };
    assert_eq!(paths(lines), expected);
}

#[test]
fn sarif_points_at_the_line() {
    let place = Place::with(&[("dir/a b.log", LOG), ("c.db", "SQLite format 3\0")]);
    let run = place.run(&["scan", "--sarif", "."]);
    run.shows_nothing();
    let result: Value = serde_json::from_str(&run.out).expect("one document");
    let run = &result["runs"][0];
    assert_eq!(result["version"], "2.1.0");
    let first = &run["results"][0];
    assert_eq!(
        (&first["ruleId"], &first["level"]),
        (&"email".into(), &"error".into())
    );
    let location = &first["locations"][0]["physicalLocation"];
    assert_eq!(location["artifactLocation"]["uri"], "dir/a%20b.log");
    assert_eq!(location["region"]["startLine"], 1);
    assert_eq!(run["invocations"][0]["executionSuccessful"], false);
    assert_eq!(
        run["invocations"][0]["toolExecutionNotifications"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn the_result_goes_to_a_file_that_others_cannot_read() {
    let place = Place::with(&[("a.csv", TABLE), ("result.json", "old")]);
    let run = place.run(&["scan", "--json", "--output", "result.json", "a.csv"]);
    assert_eq!((run.code, run.out.as_str()), (Some(1), ""));
    let result = fs::read_to_string(place.path("result.json")).expect("the result is there");
    assert_eq!(result.lines().count(), 3);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(place.path("result.json"))
            .expect("it is there")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(place.names(), ["a.csv", "result.json"]);
    // A run that is stopped leaves nothing behind.
    let mut child = place
        .command(&["scan", "--output", "stopped.json", "-"])
        .spawn()
        .expect("the program starts");
    // More than a pipe holds, so the program is reading when this ends.
    let mut stdin = child.stdin.take().expect("stdin is a pipe");
    stdin
        .write_all(&vec![b'x'; 1 << 20])
        .expect("the program reads");
    child.kill().expect("the program is stopped");
    child.wait().expect("the program ends");
    assert_eq!(place.names(), ["a.csv", "result.json"]);
    let run = place.run(&["scan", "--output", "nope/result", "a.csv"]);
    assert_eq!(run.code, Some(3));
    assert!(run.err.contains("cannot write the output"), "{}", run.err);
}

#[test]
fn accepted_findings_do_not_count() {
    let place = Place::with(&[
        ("tests/a.csv", TABLE),
        (
            "accepted.toml",
            "[[accept]]\npath = \"tests/*.csv\"\nkind = \"nl-bsn\"\nplace = \"column 2 (bsn)\"\nat_most = 2\nreason = \"Invented\"\n\
[[accept]]\npath = \"tests/**\"\nkind = \"email\"\nreason = \"Invented\"\n",
        ),
    ]);
    let run = place.run(&["scan", "--accept", "accepted.toml", "tests"]);
    assert_eq!(run.code, Some(0));
    assert!(
        run.out.contains("Dutch BSNs (accepted)") && run.out.contains("Accepted: 4 values"),
        "{}",
        run.out
    );
    place.write("tests/a.csv", format!("{TABLE}3,999900031,\n"));
    let run = place.run(&["scan", "--json", "--accept", "accepted.toml", "tests"]);
    assert_eq!(run.code, Some(1));
    assert_eq!(run.of("finding")[0]["accepted"], false);
    assert_eq!(found(&run).len(), 2);
}

#[test]
fn entries_that_do_nothing_are_named() {
    let entry =
        "[[accept]]\npath = \"nope\"\nkind = \"email\"\nreason = \"x\"\nuntil = 2020-01-01\n";
    let place = Place::with(&[("a", "x"), ("accepted.toml", entry)]);
    let run = place.run(&["scan", "--accept", "accepted.toml", "a"]);
    assert!(run.err.contains("fit nothing: 1"), "{}", run.err);
    place.write("nope", "to: ada.kestrel@made-up-mail.eu");
    let run = place.run(&["scan", "--accept", "accepted.toml", "nope"]);
    assert_eq!(run.code, Some(1));
    assert!(run.err.contains("date has passed: 1"), "{}", run.err);
}

#[test]
fn a_long_list_of_what_was_not_read_is_never_cut_silently() {
    let place = Place::new();
    for at in 0..9 {
        place.write(&format!("{at}.pdf"), "%PDF-1.7\n");
    }
    let run = place.run(&["scan", "--quiet", "."]);
    assert_eq!((run.code, run.out.as_str()), (Some(3), ""));
    assert!(
        run.err.contains("and 4 others. --verbose names them"),
        "{}",
        run.err
    );
    let run = place.run(&["scan", "--verbose", "."]);
    assert!(
        run.err.contains("8.pdf") && !run.err.contains("others"),
        "{}",
        run.err
    );
}
