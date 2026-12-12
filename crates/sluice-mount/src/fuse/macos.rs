//! What a mount on macOS adds to the FUSE filesystem: the options macFUSE mounts with and the
//! unmount that stops it.

use std::path::Path;

#[cfg(target_os = "macos")]
use sluice_core::Error;

/// The options macFUSE mounts with, the same as Linux's where macFUSE has them: read-only, with the
/// kernel checking permissions (`default_permissions`). The volume is named after its folder, and
/// `noappledouble` and `noapplexattr` stop Finder from looking for `._` files and Apple extended
/// attributes, which a read-only mount could never hold.
pub(crate) fn options(mountpoint: &Path) -> Vec<String> {
    vec![
        "ro".to_string(),
        "fsname=sluice".to_string(),
        "default_permissions".to_string(),
        format!("volname={}", volume_name(mountpoint)),
        "noappledouble".to_string(),
        "noapplexattr".to_string(),
    ]
}

/// The folder's name as Finder's volume name. macFUSE's option parser cannot escape a comma or a
/// backslash, so the name keeps ASCII letters and digits, space, `-`, `_` and `.`, and every other
/// character becomes `_`.
fn volume_name(mountpoint: &Path) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.');
    let name: String = mountpoint
        .file_name()
        .map(|n| {
            n.to_string_lossy()
                .chars()
                .map(|c| if safe(c) { c } else { '_' })
                .collect()
        })
        .unwrap_or_default();
    if name.is_empty() {
        "sluice".to_string()
    } else {
        name
    }
}

/// Unmounts a macFUSE folder this user mounted, forcing it when a program still has a file open
/// in it: stopping is what the user asked for, and nothing in the mount can be lost.
#[cfg(target_os = "macos")]
pub(super) fn unmount(mountpoint: &Path) -> Result<(), Error> {
    use nix::errno::Errno;
    use nix::mount::{MntFlags, unmount};
    unmount(mountpoint, MntFlags::empty())
        .or_else(|e| match e {
            Errno::EBUSY => unmount(mountpoint, MntFlags::MNT_FORCE),
            other => Err(other),
        })
        // Not a mount any more, or no folder at all: someone else unmounted it, which is the goal.
        .or_else(|e| match e {
            Errno::EINVAL | Errno::ENOENT => Ok(()),
            other => Err(other),
        })
        .map_err(|e| {
            Error::Policy(format!(
                "cannot unmount {}: {e}; run `diskutil unmount force {}`",
                mountpoint.display(),
                mountpoint.display()
            ))
        })
}
