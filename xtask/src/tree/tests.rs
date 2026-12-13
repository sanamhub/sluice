use super::{EXEMPT, LONGEST, PREVIEWS, is_source, over_long, problems, stale_exemptions};

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|path| (*path).to_string()).collect()
}

/// The tree as it is: every path is under an entry the list names, and none is a build's.
#[test]
fn the_repositorys_own_paths_are_all_where_they_belong() {
    assert_eq!(
        problems(&paths(&[
            "README.md",
            ".github/workflows/ci.yml",
            "crates/sluice-core/src/lib.rs",
            "docs/adr/0001-reuse-iroh-stack.md",
            "tests/vectors/paths/rule-1.json",
        ])),
        Vec::<String>::new()
    );
}

/// A build folder that was committed, under any name, and in any folder: the name of the file a
/// build writes is what is wrong, not where it is. A folder that does not belong at the top is
/// named once, so a target folder with thousands of paths in it is one line and not thousands.
#[test]
fn a_file_a_build_writes_is_named_wherever_it_is() {
    for path in [
        "crates/sluice-core/target/.rustc_info.json",
        "site/dist/.rustc_info.json",
        "crates/sluice-core/CACHEDIR.TAG",
    ] {
        let found = problems(&paths(&[path]));
        assert_eq!(found.len(), 1, "{path}: {found:?}");
        assert!(found[0].contains(path), "{found:?}");
    }
    let found = problems(&paths(&[
        "target/CACHEDIR.TAG",
        "target/.rustc_info.json",
        "target/debug/libsluice.rlib",
    ]));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("target"), "{found:?}");
}

/// A folder at the top that the list does not name, which is how a target folder once appeared
/// in the checkout under a name no tool looks for.
#[test]
fn a_top_level_entry_that_is_not_listed_is_named() {
    let found = problems(&paths(&[
        "README.md",
        "C\u{ff1a}Users/me/.cache/sluice-target/debug/libsluice.rlib",
    ]));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("not a top-level entry"), "{found:?}");
}

/// A new top-level entry is one thing said once, however many paths are under it.
#[test]
fn one_unlisted_entry_is_reported_once() {
    let found = problems(&paths(&["stray/one", "stray/two", "stray/deep/three"]));
    assert_eq!(found.len(), 1, "{found:?}");
}

fn lengths(list: &[(&str, usize)]) -> Vec<(String, usize)> {
    list.iter()
        .map(|(path, length)| ((*path).to_string(), *length))
        .collect()
}

/// A source file one line over the length is named with its length, and the file at the length
/// itself is not: the rule is a bound, not a target.
#[test]
fn a_source_file_over_the_length_is_named_with_its_length() {
    let found = over_long(
        &lengths(&[
            ("crates/sluice-core/src/short.rs", 400),
            ("crates/sluice-core/src/long.rs", 401),
        ]),
        &[],
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("long.rs"), "{found:?}");
    assert!(found[0].contains("401"), "{found:?}");
}

/// An exemption lets one named file through, and only that file.
#[test]
fn an_exempt_file_is_let_through_and_its_neighbour_is_not() {
    let exempt = &[(
        "crates/sluice-core/src/long.rs",
        "one wire format changed one field at a time",
    )];
    let found = over_long(
        &lengths(&[
            ("crates/sluice-core/src/long.rs", 500),
            ("crates/sluice-core/src/other.rs", 500),
        ]),
        exempt,
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("other.rs"), "{found:?}");
}

/// An exemption is a path git tracks and a sentence about it, so a list entry that says nothing
/// is caught here rather than by the reader of a diff.
#[test]
fn every_exemption_has_a_reason() {
    for (path, reason) in EXEMPT.iter().chain(PREVIEWS) {
        assert!(
            is_source(path),
            "{path} is not a source file the rule reads"
        );
        assert!(!reason.trim().is_empty(), "{path} has no reason");
    }
}

/// The rule reads the languages this repository writes by hand, and not the data or the prose
/// beside them: a stylesheet and a script are as much ours to keep small as a Rust module.
#[test]
fn the_rule_reads_every_language_we_write() {
    for path in [
        "crates/sluice-core/src/lib.rs",
        "site/src/scripts/scene.ts",
        "site/src/styles/sections.css",
        "site/src/layouts/Base.astro",
        "site/src/components/Hero.svelte",
        "site/public/theme.js",
    ] {
        assert!(is_source(path), "{path} is a source file");
    }
    for path in ["README.md", "Cargo.toml", "tests/vectors/paths/rule-1.json"] {
        assert!(!is_source(path), "{path} is not a source file");
    }
}

/// An exemption for a file that is now under the limit, or for a path git does not track, is a
/// line that hides the next file to grow there, and it is named.
#[test]
fn an_exemption_that_no_longer_applies_is_named() {
    let tracked = paths(&[
        "crates/sluice-core/src/long.rs",
        "crates/sluice-core/src/short.rs",
    ]);
    let files = lengths(&[
        ("crates/sluice-core/src/long.rs", LONGEST + 1),
        ("crates/sluice-core/src/short.rs", LONGEST),
    ]);
    assert!(stale_exemptions(&tracked, &files, &[]).is_empty());
    let kept = &[("crates/sluice-core/src/long.rs", "it is one table")];
    assert!(stale_exemptions(&tracked, &files, kept).is_empty());

    let gone = &[("crates/sluice-core/src/removed.rs", "it is one table")];
    let found = stale_exemptions(&tracked, &files, gone);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("does not track"), "{found:?}");

    let short = &[("crates/sluice-core/src/short.rs", "it is one table")];
    let found = stale_exemptions(&tracked, &files, short);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("under the"), "{found:?}");
}
