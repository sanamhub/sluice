//! What the app does with the system outside its window.

pub mod files;
pub mod instance;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod register;
