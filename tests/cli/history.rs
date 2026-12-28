//! Repositories that the real Git made.

use std::path::Path;
use std::process::Command;

use super::{Place, Run, TABLE, found};

fn git(place: &Place, directory: &str, arguments: &[&str]) {
    let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let output = Command::new("git")
        .current_dir(place.path(directory))
        .env("GIT_CONFIG_GLOBAL", nowhere)
        .env("GIT_CONFIG_SYSTEM", nowhere)
        .env("GIT_AUTHOR_DATE", "2026-05-01T10:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-05-01T10:00:00Z")
        .args([
            "-c",
            "user.name=Zork",
            "-c",
            "user.email=zork@example.org",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(["-c", "init.defaultBranch=main", "-c", "gc.auto=0"])
        .args(arguments)
        .output()
        .expect("git starts");
    assert!(
        output.status.success(),
        "{arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn commit(place: &Place, directory: &str, message: &str) {
    git(place, directory, &["add", "--all"]);
    git(
        place,
        directory,
        &["commit", "--quiet", "--allow-empty", "--message", message],
    );
}

/// A repository in which a file with values was removed again.
fn removed(options: &[&str]) -> Place {
    let place = Place::with(&[("repo/data/users.csv", TABLE), ("repo/readme", "nothing")]);
    git(&place, "repo", &[&["init", "--quiet"], options].concat());
    commit(&place, "repo", "Add users");
    std::fs::remove_file(place.path("repo/data/users.csv")).expect("the file is removed");
    commit(&place, "repo", "Remove users");
    place
}

fn scan(place: &Place) -> Run {
    let run = place.run(&["scan", "--json", "repo"]);
    run.shows_nothing();
    run
}

const REMOVED: [&str; 2] = [
    "repo/data/users.csv | column 2 (bsn) | nl-bsn 2",
    "repo/data/users.csv | column 3 (email) | email 2",
];

fn is_found(place: &Place) {
    let run = scan(place);
    assert_eq!(found(&run), REMOVED, "{}", run.err);
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""));
    let commit = &run.of("finding")[0]["commit"];
    assert_eq!(commit["known"], true);
}

#[test]
fn a_file_that_was_removed_is_found() {
    is_found(&removed(&[]));
}

#[test]
fn a_repository_that_was_packed_is_read() {
    let place = removed(&[]);
    git(&place, "repo", &["gc", "--quiet", "--prune=now"]);
    is_found(&place);
    git(
        &place,
        "repo",
        &["repack", "-q", "-a", "-d", "--write-midx"],
    );
    is_found(&place);
}

#[test]
fn a_repository_with_the_new_hash_is_read() {
    is_found(&removed(&["--object-format=sha256"]));
}

#[test]
fn a_repository_with_the_new_list_of_branches_is_read() {
    let place = Place::with(&[("repo/x", "x")]);
    let started = Command::new("git")
        .current_dir(place.path("repo"))
        .args(["init", "--quiet", "--ref-format=reftable"])
        .status();
    if !started.expect("git starts").success() {
        // Git before 2.45 does not know it.
        return;
    }
    place.write("repo/data/users.csv", TABLE);
    commit(&place, "repo", "Add users");
    std::fs::remove_file(place.path("repo/data/users.csv")).expect("the file is removed");
    is_found(&place);
}

#[test]
fn a_bare_repository_is_read() {
    let place = removed(&[]);
    let mut run = place.command(&["scan", "--json", ".git"]);
    let output = run
        .current_dir(place.path("repo"))
        .output()
        .expect("the program starts");
    assert!(String::from_utf8_lossy(&output.stdout).contains("\"path\":\"./data/users.csv\""));
    git(
        &place,
        ".",
        &["clone", "--quiet", "--bare", "repo", "copy.git"],
    );
    let run = place.run(&["scan", "--json", "copy.git"]);
    let expected = REMOVED.map(|line| line.replace("repo/", "copy.git/"));
    assert_eq!(found(&run), expected);
}

#[test]
fn the_commit_is_the_first_one_that_has_it() {
    let place = removed(&[]);
    let output = Command::new("git")
        .current_dir(place.path("repo"))
        .args(["rev-list", "--max-parents=0", "HEAD"])
        .output();
    let first = String::from_utf8(output.expect("git starts").stdout).expect("a commit");
    let run = place.run(&["scan", "repo"]);
    let expected = format!("repo/data/users.csv  (first in commit {})\n", &first[..12]);
    assert!(run.out.contains(&expected), "{}", run.out);
}

#[test]
fn versions_of_a_file_are_counted_together() {
    let place = Place::with(&[("repo/a.csv", TABLE)]);
    git(&place, "repo", &["init", "--quiet"]);
    commit(&place, "repo", "One");
    for (at, last) in ["3,999900031,", "4,999900043,", "5,,"].iter().enumerate() {
        place.write("repo/a.csv", format!("{TABLE}{last}\n"));
        commit(&place, "repo", &format!("Change {at}"));
    }
    std::fs::remove_file(place.path("repo/a.csv")).expect("the file is removed");
    let run = scan(&place);
    let findings = run.of("finding");
    assert_eq!(findings.len(), 2, "{}", run.out);
    assert_eq!(
        (&findings[0]["versions"], &findings[0]["values"]),
        (&4.into(), &3.into())
    );
    let run = place.run(&["scan", "repo"]);
    assert!(run.out.contains("3 rows, in 4 versions"), "{}", run.out);
}

#[test]
fn what_no_commit_has_is_found() {
    let place = Place::with(&[("repo/a.csv", TABLE)]);
    git(&place, "repo", &["init", "--quiet"]);
    git(&place, "repo", &["add", "a.csv"]);
    std::fs::remove_file(place.path("repo/a.csv")).expect("the file is removed");
    let run = scan(&place);
    assert_eq!(run.of("finding")[0]["commit"]["known"], false);
    assert_eq!(run.code, Some(1));
    let run = place.run(&["scan", "repo"]);
    assert!(
        run.out.starts_with("repo  (in no commit any more, object "),
        "{}",
        run.out
    );
}

#[test]
fn messages_of_commits_and_tags_are_read() {
    let place = Place::with(&[("repo/a", "x")]);
    git(&place, "repo", &["init", "--quiet"]);
    commit(
        &place,
        "repo",
        "Fix import\n\nbsn 999900055 failed\nSigned-off-by: Ada <ada.kestrel@made-up-mail.eu>",
    );
    git(
        &place,
        "repo",
        &[
            "tag",
            "--annotate",
            "--message",
            "for iban NL73TEST0000000123",
            "v1",
        ],
    );
    let mut found = found(&scan(&place));
    found.sort();
    let expected = [
        "repo | message | iban 1",
        "repo | message | nl-bsn 1",
        "repo/.git/COMMIT_EDITMSG | text | nl-bsn 1",
    ];
    assert_eq!(found, expected);
}

#[test]
fn authors_are_not_reported() {
    let place = Place::with(&[("repo/a", "x")]);
    git(&place, "repo", &["init", "--quiet"]);
    git(
        &place,
        "repo",
        &["config", "user.email", "ada.kestrel@made-up-mail.eu"],
    );
    commit(&place, "repo", "One");
    let run = scan(&place);
    assert_eq!((run.code, found(&run)), (Some(0), Vec::new()));
}

#[test]
fn an_archive_in_the_history_is_opened() {
    let place = Place::new();
    let archives = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli/archives");
    for (name, archive) in [("repo/old.zip", "nested.zip"), ("repo/deep", "deep.gz")] {
        place.write(
            name,
            std::fs::read(archives.join(archive)).expect("the archive is read"),
        );
    }
    git(&place, "repo", &["init", "--quiet"]);
    commit(&place, "repo", "One");
    for name in ["repo/old.zip", "repo/deep"] {
        std::fs::remove_file(place.path(name)).expect("the file is removed");
    }
    let run = scan(&place);
    assert_eq!(run.of("not_read")[0]["reason"], "too_deep");
    assert_eq!(
        found(&run)[0],
        "repo/old.zip!/in2.tgz!/in1.zip!/users.csv | column 2 (bsn) | nl-bsn 2"
    );
}

#[test]
fn submodules_and_second_working_trees_are_read_once() {
    let place = removed(&[]);
    place.write("outer/x", "x");
    git(&place, "outer", &["init", "--quiet"]);
    git(
        &place,
        "outer",
        &["submodule", "--quiet", "add", "../repo", "inner"],
    );
    commit(&place, "outer", "One");
    git(
        &place,
        "outer",
        &["worktree", "add", "--quiet", "../second"],
    );
    let run = place.run(&["scan", "--json", "outer"]);
    assert_eq!(found(&run).len(), 2, "{}", run.out);
    assert_eq!(
        (run.of("summary")[0]["histories"].clone(), run.err.as_str()),
        (2.into(), "")
    );
    // Its history is somewhere else.
    let run = place.run(&["scan", "second"]);
    assert!(
        run.err
            .replace('\\', "/")
            .contains("somewhere else\n    second/.git"),
        "{}",
        run.err
    );
}

#[test]
fn a_history_that_is_cut_off_is_told() {
    let place = removed(&[]);
    let address = format!(
        "file://{}",
        place.path("repo").to_string_lossy().replace('\\', "/")
    );
    git(
        &place,
        ".",
        &["clone", "--quiet", "--depth", "1", &address, "short"],
    );
    let run = place.run(&["scan", "short"]);
    assert_eq!(run.code, Some(0));
    assert!(
        run.out
            .contains("1 repository has only the last part of its history"),
        "{}",
        run.out
    );
}

#[test]
fn an_object_that_is_gone_or_damaged_is_told() {
    let place = removed(&[]);
    let objects: Vec<String> = place
        .names()
        .into_iter()
        .filter(|name| name.contains("/objects/"))
        .collect();
    assert!(objects.len() >= 6);
    for name in &objects {
        let path = place.path(name);
        let whole = std::fs::read(&path).expect("the object is read");
        std::fs::remove_file(&path).expect("the object is removed");
        let run = scan(&place);
        let is_there = found(&run).iter().any(|line| line.ends_with("nl-bsn 2"));
        assert!(
            is_there || !run.of("not_read").is_empty(),
            "{name}: {}",
            run.out
        );
        place.write(name, &whole[..whole.len() / 2]);
        let run = scan(&place);
        assert!(!run.of("not_read").is_empty(), "{name}: {}", run.out);
        assert!(!run.err.contains("fault in the program"), "{}", run.err);
        place.write(name, whole);
    }
    is_found(&place);
}

#[test]
fn a_damaged_pack_is_told() {
    let place = removed(&[]);
    git(&place, "repo", &["gc", "--quiet", "--prune=now"]);
    for name in place.names() {
        if !Path::new(&name)
            .extension()
            .is_some_and(|end| end == "pack" || end == "idx")
        {
            continue;
        }
        let path = place.path(&name);
        let whole = std::fs::read(&path).expect("the pack is read");
        std::fs::remove_file(&path).expect("the pack is removed");
        for at in (0..whole.len()).step_by(whole.len() / 40 + 1) {
            let mut changed = whole.clone();
            changed[at] ^= 0x41;
            place.write(&name, changed);
            let run = scan(&place);
            assert!(matches!(run.code, Some(0 | 1 | 3)), "{name} at {at}");
            // A change in what Git only checks itself, such as the sum at the end.
            let is_harmless = found(&run).iter().any(|line| line.ends_with("nl-bsn 2"));
            assert!(
                is_harmless || !run.of("not_read").is_empty(),
                "{name} at {at}: {}",
                run.out
            );
            assert!(!run.err.contains("fault in the program"), "{}", run.err);
        }
        place.write(&name, whole);
    }
    is_found(&place);
}

#[test]
fn the_history_can_be_left_out() {
    let place = removed(&[]);
    let run = place.run(&["scan", "--no-history", "repo"]);
    assert_eq!(run.code, Some(0));
    assert!(
        run.out.contains("Left out by --no-history: 1 history"),
        "{}",
        run.out
    );
}

#[test]
fn reading_leaves_the_repository_as_it_is() {
    let place = removed(&[]);
    let before = place.names();
    scan(&place);
    assert_eq!(place.names(), before);
}
