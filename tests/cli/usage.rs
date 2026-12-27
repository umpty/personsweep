use super::{Place, TABLE};

#[test]
fn help_and_version_are_no_failure() {
    let place = Place::new();
    for arguments in [
        &["--help"][..],
        &["-h"],
        &["scan", "--help"],
        &["help", "scan"],
        &["--version"],
        &["kinds"],
        &["man"],
        &["man", "scan"],
    ] {
        let run = place.run(arguments);
        assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{arguments:?}");
        assert_ne!(run.out, "");
    }
    for shell in ["bash", "zsh", "fish", "powershell"] {
        assert!(
            place
                .run(&["completions", shell])
                .out
                .contains("max-unpacked"),
            "{shell}"
        );
    }
}

#[test]
fn wrong_usage_says_what_is_wrong() {
    let place = Place::new();
    for (arguments, message) in [
        (&["scan"][..], "PATH"),
        (&["scan", "--nope", "."], "--nope"),
        (&["scan", "--kinds", "bsn", "."], "personsweep kinds"),
        (&["scan", "--max-unpacked", "1.5G", "."], "K, M, G or T"),
        (&["scan", "--threads", "0", "."], "1..=256"),
        (&["scan", "--exclude", "[", "."], "--exclude"),
        (&["scan", "--json", "--sarif", "."], "--sarif"),
        (&["scan", "--accept", "nope", "."], "accepted findings"),
        (&["nope"], "nope"),
        (&[], "Usage"),
    ] {
        let run = place.run(arguments);
        assert_eq!(
            (run.code, run.out.as_str()),
            (Some(2), ""),
            "{arguments:?} {}",
            run.err
        );
        assert!(run.err.contains(message), "{arguments:?} {}", run.err);
        assert!(!run.err.contains("panic"));
    }
}

#[test]
fn a_value_in_an_argument_is_not_repeated() {
    let place = Place::new();
    for arguments in [
        &["scan", "bsn-999900055"][..],
        &["scan", "--bsn=999900055"],
        &["scan", "--kinds", "999900055", "."],
        &["ada.kestrel@made-up-mail.eu"],
    ] {
        place.run(arguments).shows_nothing();
    }
}

#[test]
fn a_path_that_is_not_there_is_not_clean() {
    let place = Place::with(&[("a.csv", "nothing\n")]);
    let run = place.run(&["scan", "a.csv", "nope"]);
    assert_eq!(run.code, Some(3));
    assert!(run.err.contains("nope"), "{}", run.err);
    assert!(run.out.contains("in what was read"), "{}", run.out);
}

#[test]
fn the_standard_input_is_read() {
    let place = Place::new();
    let run = place.run_with_input(&["scan", "-"], TABLE.as_bytes());
    assert_eq!(run.code, Some(1));
    assert!(run.out.starts_with("-\n  column 2 (bsn)"), "{}", run.out);
    let run = place.run_with_input(&["scan", "-"], b"");
    assert_eq!(run.code, Some(0));
}

#[test]
fn a_closed_pipe_is_no_crash() {
    let place = Place::new();
    for at in 0..400 {
        place.write(&format!("{at}.csv"), TABLE);
    }
    let mut child = place
        .command(&["scan", "--json", "."])
        .spawn()
        .expect("the program starts");
    drop(child.stdout.take());
    let output = child.wait_with_output().expect("the program ends");
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn kinds_can_be_chosen() {
    let place = Place::with(&[("a.csv", TABLE)]);
    let run = place.run(&["scan", "--quiet", "--kinds", "email,iban", "a.csv"]);
    assert_eq!(
        run.out,
        "a.csv\n  column 3 (email)  mail addresses  2 rows\n"
    );
    let run = place.run(&["scan", "--quiet", "--kinds", "iban", "a.csv"]);
    assert_eq!((run.code, run.out.as_str()), (Some(0), ""));
}
