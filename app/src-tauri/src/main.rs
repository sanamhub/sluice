//! The desktop app's entry point.

// No console window behind the app on Windows in a release build.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    sluice_app_lib::run();
}
