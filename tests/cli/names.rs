//! What is in a directory: links, devices, and names that deceive.

use super::{Place, TABLE, found};

#[test]
fn files_come_in_the_order_of_their_names() {
    let place = Place::new();
    for name in ["b/2.csv", "b/10.csv", "a.csv", "c.csv"] {
        place.write(name, TABLE);
    }
    let first = place.run(&["scan", "--json", "--threads", "8", "."]);
    let paths: Vec<String> = found(&first)
        .iter()
        .map(|line| line[..line.find(' ').unwrap_or(0)].to_owned())
        .collect();
    assert_eq!(
        paths,
        [
            "./a.csv",
            "./a.csv",
            "./b/10.csv",
            "./b/10.csv",
            "./b/2.csv",
            "./b/2.csv",
            "./c.csv",
            "./c.csv"
        ]
    );
    for _ in 0..5 {
        assert_eq!(
            place.run(&["scan", "--json", "--threads", "8", "."]).out,
            first.out
        );
    }
}

#[test]
fn what_is_excluded_is_counted() {
    let place = Place::with(&[
        ("node_modules/a/x.csv", TABLE),
        ("src/x.csv", TABLE),
        ("src/x.log", "x"),
        ("y/node_modules/z", ""),
    ]);
    let run = place.run(&[
        "scan",
        "--exclude",
        "node_modules/",
        "--exclude",
        "*.csv",
        ".",
    ]);
    assert_eq!(run.code, Some(0));
    assert!(
        run.out.contains("Left out by --exclude: 3 names"),
        "{}",
        run.out
    );
    let run = place.run(&["scan", "--exclude", "src/*.csv", "--json", "."]);
    assert_eq!(found(&run).len(), 2);
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn a_link_is_followed_only_as_an_argument() {
        let outside = Place::with(&[("x.csv", TABLE)]);
        let place = Place::with(&[("dir/a.txt", "x")]);
        symlink(outside.path("x.csv"), place.path("dir/out")).expect("a link");
        symlink("a.txt", place.path("dir/in")).expect("a link");
        symlink("..", place.path("dir/loop")).expect("a link");
        symlink("nothing", place.path("dir/broken")).expect("a link");
        let run = place.run(&["scan", "dir"]);
        assert_eq!(run.code, Some(3));
        for name in ["dir/out", "dir/loop"] {
            assert!(run.err.contains(name), "{}", run.err);
        }
        assert!(!run.err.contains("dir/in") && !run.err.contains("dir/broken"));
        let run = place.run(&["scan", "--json", "dir"]);
        assert_eq!(run.of("not_read")[0]["reason"], "elsewhere");
        assert_eq!(run.of("summary")[0]["complete"], false);
        assert_eq!(place.run(&["scan", "dir/out"]).code, Some(1));
    }

    #[test]
    fn a_pipe_is_not_waited_for() {
        let place = Place::with(&[("a", "x")]);
        let _socket = UnixListener::bind(place.path("s")).expect("a socket");
        let made = std::process::Command::new("mkfifo")
            .arg(place.path("p"))
            .status();
        assert!(made.expect("mkfifo starts").success());
        let run = place.run(&["scan", "."]);
        assert_eq!(run.code, Some(0));
        assert!(
            run.out.contains("2 devices, pipes and sockets"),
            "{}",
            run.out
        );
        assert_eq!(place.run(&["scan", "p"]).code, Some(3));
    }

    #[test]
    fn a_file_without_permission_is_named() {
        let place = Place::with(&[("secret", TABLE), ("dir/x", TABLE)]);
        for name in ["secret", "dir"] {
            std::fs::set_permissions(place.path(name), std::fs::Permissions::from_mode(0o000))
                .expect("the mode is set");
        }
        if std::fs::read(place.path("secret")).is_ok() {
            // Nothing is closed to root.
            return;
        }
        let run = place.run(&["scan", "--json", "."]);
        std::fs::set_permissions(place.path("dir"), std::fs::Permissions::from_mode(0o700))
            .expect("the mode is set");
        assert_eq!(run.code, Some(3));
        let paths: Vec<_> = run
            .of("not_read")
            .iter()
            .map(|line| line["path"].clone())
            .collect();
        assert_eq!(paths, ["./dir", "./secret"]);
    }

    #[test]
    fn a_name_cannot_break_a_line_or_colour_the_terminal() {
        let place = Place::new();
        place.write("a\n  line 1  IBAN\u{1b}[31m\u{202e}.csv", TABLE);
        let run = place.run(&["scan", "."]);
        assert!(
            run.out
                .starts_with("./a\\n  line 1  IBAN\\u{1b}[31m\\u{202e}.csv\n"),
            "{}",
            run.out
        );
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_name_that_is_not_text_is_read() {
        use std::os::unix::ffi::OsStrExt;
        let place = Place::new();
        let name = std::ffi::OsStr::from_bytes(b"caf\xe9.csv");
        std::fs::write(place.directory.path().join(name), TABLE).expect("the file is written");
        let run = place.run(&["scan", "--json", "."]);
        assert_eq!(run.of("finding")[0]["path"], "./caf\\xe9.csv");
    }
}
