//! `cargo xtask site-wasm`: builds `sluice-wasm` for the browser and writes the module the website's
//! send and receive pages load into `site/public/wasm/`.
//!
//! The site deploys from the repository without a Rust toolchain, so the module is committed. Next to
//! it, `source.json` records a hash of every input the build reads: the source of each workspace crate
//! the module links, `Cargo.lock`, `rust-toolchain.toml` and the `wasm-bindgen` version. With
//! `--check`, the task recomputes that hash without building and fails if it differs, so a pull request
//! that changes the engine and forgets the module cannot pass. A byte comparison of a rebuild is not
//! used: `ring` compiles C with the host's clang, so two hosts write different bytes from the same
//! source.

use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

const CRATE: &str = "sluice-wasm";
const TARGET: &str = "wasm32-unknown-unknown";
const OUT_NAME: &str = "sluice_wasm";
const OUT_DIR: &str = "site/public/wasm";
const STAMP: &str = "source.json";

#[derive(Deserialize)]
struct Metadata {
    target_directory: PathBuf,
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    /// `None` for a crate in this repository.
    source: Option<String>,
    manifest_path: PathBuf,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dep>,
}

#[derive(Deserialize)]
struct Dep {
    name: String,
    pkg: String,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
struct Stamp {
    /// BLAKE3 over the build's inputs, in a fixed order.
    inputs: String,
    /// BLAKE3 of the committed `sluice_wasm_bg.wasm`.
    module: String,
    wasm_bindgen: String,
}

pub fn run(check: bool) -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask is not inside the workspace")?
        .to_path_buf();
    let cargo = env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    let meta = metadata(&cargo, &root)?;
    let bindgen_version = bindgen_version(&meta)?;
    let inputs = inputs_hash(&root, &meta, &bindgen_version)?;
    let out_dir = root.join(OUT_DIR);

    if check {
        return verify(&out_dir, &inputs);
    }

    check_cli_version(&bindgen_version)?;
    let wasm = build(&cargo, &root, &meta.target_directory)?;
    bindgen(&wasm, &out_dir)?;
    let module = hash_file(&out_dir.join(format!("{OUT_NAME}_bg.wasm")))?;
    let stamp = Stamp {
        inputs,
        module,
        wasm_bindgen: bindgen_version,
    };
    let mut json = serde_json::to_string_pretty(&stamp)?;
    json.push('\n');
    fs::write(out_dir.join(STAMP), json)?;
    println!("wrote {OUT_DIR}/ and {OUT_DIR}/{STAMP}");
    Ok(())
}

fn verify(out_dir: &Path, inputs: &str) -> Result<()> {
    let fix = "Run: cargo xtask site-wasm, and commit site/public/wasm/";
    let text = fs::read_to_string(out_dir.join(STAMP))
        .with_context(|| format!("{OUT_DIR}/{STAMP} is missing. {fix}"))?;
    let stamp: Stamp = serde_json::from_str(&text).context("cannot read the stamp")?;
    ensure!(
        stamp.inputs == inputs,
        "the committed module was built from other sources than the ones in this tree. {fix}"
    );
    let module = hash_file(&out_dir.join(format!("{OUT_NAME}_bg.wasm")))?;
    ensure!(
        stamp.module == module,
        "{OUT_DIR}/{OUT_NAME}_bg.wasm is not the module the stamp records. {fix}"
    );
    ensure!(
        out_dir.join(format!("{OUT_NAME}.js")).is_file(),
        "{OUT_DIR}/{OUT_NAME}.js is missing. {fix}"
    );
    println!("{OUT_DIR} matches the sources in this tree");
    Ok(())
}

fn metadata(cargo: &OsString, root: &Path) -> Result<Metadata> {
    let out = Command::new(cargo)
        .current_dir(root)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            TARGET,
        ])
        .output()
        .context("cannot run cargo metadata")?;
    ensure!(
        out.status.success(),
        "cargo metadata failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).context("cannot read cargo metadata")
}

fn bindgen_version(meta: &Metadata) -> Result<String> {
    let krate = package(meta, |p| p.name == CRATE)?;
    let node = node(meta, &krate.id)?;
    let dep = node
        .deps
        .iter()
        .find(|d| d.name == "wasm_bindgen")
        .with_context(|| format!("{CRATE} does not depend on wasm-bindgen"))?;
    Ok(package(meta, |p| p.id == dep.pkg)?.version.clone())
}

fn package(meta: &Metadata, pred: impl Fn(&Package) -> bool) -> Result<&Package> {
    meta.packages
        .iter()
        .find(|p| pred(p))
        .context("a package is missing from cargo metadata")
}

fn node<'a>(meta: &'a Metadata, id: &str) -> Result<&'a Node> {
    meta.resolve
        .nodes
        .iter()
        .find(|n| n.id == id)
        .with_context(|| format!("{id} is not in the resolved graph"))
}

/// The workspace crates the module links, found by walking the resolved graph from `sluice-wasm`.
/// Registry crates are pinned by `Cargo.lock`, which is hashed whole.
fn local_crates(meta: &Metadata) -> Result<Vec<&Package>> {
    let by_id: HashMap<&str, &Package> = meta.packages.iter().map(|p| (p.id.as_str(), p)).collect();
    let start = package(meta, |p| p.name == CRATE)?;
    let mut seen = BTreeSet::new();
    let mut stack = vec![start.id.as_str()];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        for dep in &node(meta, id)?.deps {
            stack.push(dep.pkg.as_str());
        }
    }
    let mut local: Vec<&Package> = seen
        .into_iter()
        .filter_map(|id| by_id.get(id).copied())
        .filter(|p| p.source.is_none())
        .collect();
    local.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(local)
}

fn inputs_hash(root: &Path, meta: &Metadata, bindgen_version: &str) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"wasm-bindgen ");
    hasher.update(bindgen_version.as_bytes());
    hasher.update(b"\n");
    for name in ["Cargo.lock", "rust-toolchain.toml", "Cargo.toml"] {
        add_file(&mut hasher, root, &root.join(name))?;
    }
    for krate in local_crates(meta)? {
        let dir = krate
            .manifest_path
            .parent()
            .context("a manifest has no folder")?;
        let mut files = Vec::new();
        collect(dir, &mut files)?;
        files.sort();
        for file in files {
            add_file(&mut hasher, root, &file)?;
        }
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Every file under a crate's folder except build output and tests, which do not reach the module.
fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        if entry.file_type()?.is_dir() {
            if matches!(name.to_str(), Some("target" | "tests" | "benches" | "fuzz")) {
                continue;
            }
            collect(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// Hashes a file's path relative to the root, with `/` separators, then its bytes with line endings
/// normalised, so a Windows checkout with `core.autocrlf` hashes the same as a Linux one.
fn add_file(hasher: &mut blake3::Hasher, root: &Path, file: &Path) -> Result<()> {
    let rel = file
        .strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/");
    let bytes = fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
    let bytes: Vec<u8> = if bytes.contains(&0) {
        bytes
    } else {
        String::from_utf8_lossy(&bytes)
            .replace("\r\n", "\n")
            .into_bytes()
    };
    hasher.update(rel.as_bytes());
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(&bytes);
    Ok(())
}

fn hash_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

fn check_cli_version(crate_version: &str) -> Result<()> {
    let install = format!("cargo install wasm-bindgen-cli --version {crate_version} --locked");
    let out = Command::new("wasm-bindgen")
        .arg("--version")
        .output()
        .with_context(|| format!("wasm-bindgen is not installed. Run: {install}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let cli_version = text.split_whitespace().nth(1).unwrap_or_default();
    ensure!(
        cli_version == crate_version,
        "wasm-bindgen CLI is {cli_version} but {CRATE} uses wasm-bindgen {crate_version}. Run: {install}"
    );
    Ok(())
}

fn build(cargo: &OsString, root: &Path, target_dir: &Path) -> Result<PathBuf> {
    let dir = target_dir.join("site-wasm");
    let mut cmd = Command::new(cargo);
    cmd.current_dir(root)
        .args([
            "build",
            "--locked",
            "--release",
            "--target",
            TARGET,
            "--package",
            CRATE,
        ])
        .arg("--target-dir")
        .arg(&dir);
    for setting in [
        "profile.release.lto=\"fat\"",
        "profile.release.codegen-units=1",
        "profile.release.opt-level=\"s\"",
    ] {
        cmd.args(["--config", setting]);
    }
    // The module ships to every visitor, so the builder's folders stay out of its panic messages.
    let mut flags = Vec::new();
    for (from, to) in [(root.to_path_buf(), "/sluice"), (cargo_home(), "/cargo")] {
        flags.push(format!("--remap-path-prefix={}={to}", from.display()));
    }
    cmd.env_remove("RUSTFLAGS");
    cmd.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\u{1f}"));
    println!("building {CRATE} ({TARGET}, release)");
    let status = cmd.status().context("cannot run cargo build")?;
    if !status.success() {
        bail!("the build failed. If the target is missing, run: rustup target add {TARGET}");
    }
    Ok(dir
        .join(TARGET)
        .join("release")
        .join(format!("{OUT_NAME}.wasm")))
}

fn cargo_home() -> PathBuf {
    env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .or_else(|| env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".cargo"))
        })
        .unwrap_or_else(|| PathBuf::from(".cargo"))
}

fn bindgen(wasm: &Path, out_dir: &Path) -> Result<()> {
    // A file the CLI no longer writes would otherwise stay behind and still be served.
    if out_dir.exists() {
        fs::remove_dir_all(out_dir)?;
    }
    fs::create_dir_all(out_dir)?;
    let status = Command::new("wasm-bindgen")
        .arg(wasm)
        .args(["--target", "web", "--out-name", OUT_NAME, "--no-typescript"])
        .args(["--remove-name-section", "--remove-producers-section"])
        .arg("--out-dir")
        .arg(out_dir)
        .status()
        .context("cannot run wasm-bindgen")?;
    ensure!(status.success(), "wasm-bindgen failed");
    Ok(())
}
