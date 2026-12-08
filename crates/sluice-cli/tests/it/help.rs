//! Snapshots of the help text, so a change to it shows up in review. `--color never` keeps the
//! escape codes out of them.

use crate::common::{bare, stdout_text};

fn help(args: &[&str]) -> String {
    let assert = bare()
        .args(args)
        .args(["--color", "never"])
        .assert()
        .success();
    // The line ends of a snapshot are `\n` whatever the platform.
    stdout_text(&assert).replace("\r\n", "\n")
}

#[test]
fn sluice_help() {
    insta::assert_snapshot!(help(&["--help"]));
}

#[test]
fn sluice_id_help() {
    insta::assert_snapshot!(help(&["id", "--help"]));
}

#[test]
fn sluice_doctor_help() {
    insta::assert_snapshot!(help(&["doctor", "--help"]));
}

#[test]
fn sluice_mcp_help() {
    insta::assert_snapshot!(help(&["mcp", "--help"]));
}

#[test]
fn sluice_daemon_help() {
    insta::assert_snapshot!(help(&["daemon", "--help"]));
}

#[test]
fn sluice_pair_help() {
    insta::assert_snapshot!(help(&["pair", "--help"]));
}

#[test]
fn sluice_devices_help() {
    insta::assert_snapshot!(help(&["devices", "--help"]));
}

#[test]
fn sluice_deliver_help() {
    insta::assert_snapshot!(help(&["deliver", "--help"]));
}

/// What a received file's mode becomes is a rule a user has to be able to read before they rely on
/// it, so `recv --help` says it.
#[test]
fn recv_help_says_which_mode_a_received_file_keeps() {
    let text = help(&["recv", "--help"]);
    assert!(text.contains("owner read and write"), "{text}");
}

/// The flags that take a glob say which separator `*` stops at, so a pattern tried with
/// `inspect --include` means the same thing to a receive.
#[test]
fn the_include_flag_says_how_its_patterns_match() {
    for args in [&["recv", "--help"][..], &["inspect", "--help"]] {
        let text = help(args);
        assert!(text.contains("--include"), "{args:?}: {text}");
        assert!(
            text.contains("`*` matches inside one name") && text.contains("crosses a `/`"),
            "{args:?} does not say how a pattern matches: {text}"
        );
    }
}

/// Help is prose for a user: a doc comment that carried a line break or a comment marker into its
/// text prints the source instead, and one flag with a broken doc comment is not something a reader
/// would think to look for.
#[test]
fn no_help_text_carries_the_source_of_a_doc_comment() {
    for args in [
        &["--help"][..],
        &["send", "--help"],
        &["recv", "--help"],
        &["id", "--help"],
        &["doctor", "--help"],
    ] {
        let text = help(args);
        assert!(
            !text.contains("\\n"),
            "{args:?} prints a backslash-n: {text}"
        );
        assert!(
            !text.contains("///"),
            "{args:?} prints a comment marker: {text}"
        );
    }
}

/// Every size and rate flag reads sizes with the one parser, so each one's help has to say what the
/// letters mean: nobody should have to guess between 1000 and 1024 for the flag they are reading.
#[test]
fn every_size_flag_names_the_units() {
    let send = help(&["send", "--help"]);
    assert!(
        send.contains("KiB") && send.contains("1024"),
        "send --limit-rate does not name its units: {send}"
    );
    let recv = help(&["recv", "--help"]);
    assert_eq!(
        recv.matches("KiB").count(),
        3,
        "one of --range, --limit-rate and --max-size does not name its units: {recv}"
    );
}

/// Every command shows at least one line a reader can copy, under the flags.
#[test]
fn every_command_has_examples() {
    let commands = sluice_cli::command();
    let mut names: Vec<String> = commands
        .get_subcommands()
        .map(|sub| sub.get_name().to_string())
        .filter(|name| name != "help")
        .collect();
    names.push(String::new());
    for name in names {
        let args: Vec<&str> = [name.as_str(), "--help"]
            .into_iter()
            .filter(|arg| !arg.is_empty())
            .collect();
        let text = help(&args);
        assert!(
            text.contains("Examples:"),
            "{args:?} has no examples: {text}"
        );
    }
}

/// A script reads the environment and the exit codes in `sluice --help` without the README.
#[test]
fn the_long_help_names_the_environment_and_the_exit_codes() {
    let text = help(&["--help"]);
    for wanted in [
        "SLUICE_HOME",
        "NO_COLOR",
        "RUST_LOG",
        "Exit codes:",
        "130 cancelled",
    ] {
        assert!(text.contains(wanted), "{wanted:?} is missing: {text}");
    }
    // `-h` stays short: the examples, and not the tables.
    let short = help(&["-h"]);
    assert!(short.contains("Examples:"), "{short}");
    assert!(!short.contains("SLUICE_HOME"), "{short}");
}

/// A mistyped command is a usage error that names the command it is close to.
#[test]
fn a_mistyped_command_suggests_the_one_it_is_close_to() {
    let assert = bare()
        .args(["sned", "a.bin", "--color", "never"])
        .assert()
        .code(2);
    let text = crate::common::stderr_text(&assert);
    assert!(text.contains("'send'"), "{text}");
}
