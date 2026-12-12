//! The one call into macFUSE: `fuse_mount_compat25` from its libfuse, which mounts a folder and
//! returns the file descriptor the kernel's FUSE requests arrive on. fuser serves that descriptor
//! as it does on Linux.
//!
//! The library is opened when a mount starts, not linked, so the `sluice` binary starts on a Mac
//! without macFUSE and only `sluice mount` needs it. Everything that needs `unsafe` in the mount
//! is in this file.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use sluice_core::Error;

/// Where the macFUSE installer puts its libfuse 2 library, which is the one fuser speaks to.
pub(crate) const LIBRARY: &CStr = c"/usr/local/lib/libfuse.2.dylib";

/// The bundle macFUSE installs its mount helper and kernel extension in.
const BUNDLE: &str = "/Library/Filesystems/macfuse.fs";

/// `struct fuse_args` from libfuse's `fuse_opt.h`.
#[repr(C)]
struct FuseArgs {
    argc: c_int,
    argv: *const *const c_char,
    allocated: c_int,
}

type MountFn = unsafe extern "C" fn(*const c_char, *const FuseArgs) -> c_int;

/// Mounts `mountpoint` with `options`, each passed as one `-o`, and returns the FUSE descriptor.
pub(crate) fn mount(mountpoint: &Path, options: &[String]) -> Result<OwnedFd, Error> {
    let refused =
        |what: String| Error::Policy(format!("cannot mount at {}: {what}", mountpoint.display()));
    let call = load()?;
    let point = CString::new(mountpoint.as_os_str().as_bytes())
        .map_err(|_| refused("the path holds a NUL byte".into()))?;
    let mut args = vec![c"sluice".to_owned()];
    for option in options {
        args.push(c"-o".to_owned());
        args.push(
            CString::new(option.as_str())
                .map_err(|_| refused(format!("the option {option:?} holds a NUL byte")))?,
        );
    }
    let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    let fuse_args = FuseArgs {
        argc: c_int::try_from(argv.len()).map_err(|_| refused("too many options".into()))?,
        argv: argv.as_ptr(),
        allocated: 0,
    };
    // SAFETY: `call` has the C signature of `fuse_mount_compat25`; the path and every argument are
    // NUL-terminated strings that outlive the call, and `allocated: 0` tells libfuse not to free
    // them.
    let fd = unsafe { call(point.as_ptr(), &fuse_args) };
    if fd < 0 {
        return Err(refused(
            "macFUSE refused the mount. On Apple Silicon its kernel extension needs Reduced \
             Security and an Allow in System Settings, then a restart: \
             https://github.com/macfuse/macfuse/wiki/Getting-Started"
                .into(),
        ));
    }
    // SAFETY: libfuse returned a new descriptor that nothing else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Whether macFUSE's libfuse loads and has the mount call, so a Mac without it is told before the
/// mount dials anything.
pub(crate) fn check() -> Result<(), Error> {
    load().map(|_| ())
}

/// Opens macFUSE's libfuse and finds `fuse_mount_compat25`. The library stays loaded for the rest
/// of the process, which is what a mount needs and costs one mapping.
fn load() -> Result<MountFn, Error> {
    // SAFETY: the path is a NUL-terminated constant. Loading runs the library's initialisers,
    // which is what linking it would do at start.
    let library = unsafe { libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if library.is_null() {
        return Err(Error::Policy(not_installed(Path::new(BUNDLE).exists())));
    }
    // SAFETY: `library` is a live handle and the name is NUL-terminated.
    let symbol: *mut c_void = unsafe { libc::dlsym(library, c"fuse_mount_compat25".as_ptr()) };
    if symbol.is_null() {
        return Err(Error::Policy(
            "the installed macFUSE has no fuse_mount_compat25; update macFUSE to 4.0 or later"
                .to_string(),
        ));
    }
    // SAFETY: the symbol is libfuse's `int fuse_mount_compat25(const char *, struct fuse_args *)`.
    Ok(unsafe { std::mem::transmute::<*mut c_void, MountFn>(symbol) })
}

/// What to tell a user whose Mac cannot load libfuse.
pub(crate) fn not_installed(bundle: bool) -> String {
    let found = if bundle {
        "macFUSE is installed but its library is missing from /usr/local/lib; reinstall it"
    } else {
        "mount on macOS needs macFUSE, which is not installed"
    };
    format!(
        "{found}: https://macfuse.github.io or `brew install --cask macfuse`, then allow its \
         system extension and run the command again"
    )
}
