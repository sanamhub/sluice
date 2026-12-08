//! The installer's configuration, read as text: what a release depends on but no build checks.

use std::path::Path;

fn read(path: &str) -> String {
    let full = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()))
}

/// The Windows installer must not install into `%LOCALAPPDATA%\Sluice`, which is Sluice's home on
/// a case-insensitive file system; uninstalling would remove the keys in it.
#[test]
fn the_installer_installs_under_programs_with_the_template_of_the_packager_in_use() {
    let packager = read("Packager.toml");
    assert!(packager.contains(r#"template = "packaging/installer.nsi""#));
    let template = read("packaging/installer.nsi");
    assert!(template.contains(r#"StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}""#));
    let workflow = read("../.github/workflows/app-release.yml");
    let version = template
        .lines()
        .next()
        .and_then(|line| line.split("cargo-packager ").nth(1))
        .and_then(|rest| rest.split('\'').next())
        .expect("the template names the cargo-packager version it copies");
    assert!(
        workflow.contains(&format!("cargo install cargo-packager --version {version}")),
        "app-release.yml installs cargo-packager {version}"
    );
}

/// The installer and the crate carry one version.
#[test]
fn the_installer_and_the_crate_name_one_version() {
    let version = |text: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix("version = \""))
            .and_then(|rest| rest.strip_suffix('"'))
            .map(str::to_owned)
    };
    assert_eq!(
        version(&read("Packager.toml")),
        version(&read("Cargo.toml"))
    );
}
