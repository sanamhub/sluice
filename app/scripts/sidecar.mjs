// Builds the `sluice` command and puts it where Tauri bundles a sidecar: src-tauri/binaries, named
// for the target triple. The app ships the CLI so a user gets `sluice` too, and so the app can add
// `sluice mcp` to an AI assistant. Tauri runs this before each build, with the target and profile in
// TAURI_ENV_TARGET_TRIPLE and TAURI_ENV_DEBUG.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const app = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const root = resolve(app, "..");
const host = /host: (\S+)/.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))[1];
const target = process.env.TAURI_ENV_TARGET_TRIPLE || host;
const debug = process.env.TAURI_ENV_DEBUG === "true";
const exe = target.includes("windows") ? ".exe" : "";

const args = ["build", "-p", "sluice-cli", "--bin", "sluice", "--locked"];
if (!debug) args.push("--release");
if (target !== host) args.push("--target", target);
execFileSync("cargo", args, { cwd: root, stdio: "inherit" });

const targetDir = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, "target");
const built = join(targetDir, target !== host ? target : "", debug ? "debug" : "release", `sluice${exe}`);
const bins = join(app, "src-tauri", "binaries");
mkdirSync(bins, { recursive: true });
copyFileSync(built, join(bins, `sluice-${target}${exe}`));
console.log(`sidecar: sluice-${target}${exe}`);
