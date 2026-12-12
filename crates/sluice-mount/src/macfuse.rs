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

/// `struct fuse_args` from libfuse's `fuse_opt.h`. libfuse parses it in place: `fuse_opt_parse`
/// swaps in a list it allocated, with `allocated` set, and leaves the caller to free that one.
#[repr(C)]
struct FuseArgs {
    argc: c_int,
    argv: *mut *mut c_char,
    allocated: c_int,
}

type MountFn = unsafe extern "C" fn(*const c_char, *mut FuseArgs) -> c_int;
type FreeArgsFn = unsafe extern "C" fn(*mut FuseArgs);

/// The two calls the mount needs from libfuse.
struct Library {
    mount: MountFn,
    free_args: FreeArgsFn,
}

/// Mounts `mountpoint` with `options`, each passed as one `-o`, and returns the FUSE descriptor.
pub(crate) fn mount(mountpoint: &Path, options: &[String]) -> Result<OwnedFd, Error> {
    let refused =
        |what: String| Error::Policy(format!("cannot mount at {}: {what}", mountpoint.display()));
    let library = load()?;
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
    // `args` owns the strings until the end of this function, past the call. The list ends in NULL
    // as a C `argv` does; `argc` does not count it.
    let mut argv: Vec<*mut c_char> = args.iter().map(|a| a.as_ptr().cast_mut()).collect();
    argv.push(std::ptr::null_mut());
    let mut fuse_args = FuseArgs {
        argc: c_int::try_from(args.len()).map_err(|_| refused("too many options".into()))?,
        argv: argv.as_mut_ptr(),
        allocated: 0,
    };
    // SAFETY: `mount` has the C signature of `fuse_mount_compat25`. The path and every argument
    // are NUL-terminated strings that outlive the call, and `fuse_args` is a live, writable
    // struct. With `allocated: 0` libfuse frees none of them; it only replaces the struct's list.
    let fd = unsafe { (library.mount)(point.as_ptr(), &mut fuse_args) };
    if fuse_args.allocated != 0 {
        // SAFETY: the list was allocated by libfuse's own option parser, which this frees once.
        unsafe { (library.free_args)(&mut fuse_args) };
    }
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

/// Opens macFUSE's libfuse and finds the two calls. The library stays loaded for the rest of the
/// process, which is what a mount needs and costs one mapping.
fn load() -> Result<Library, Error> {
    if !Path::new(LIBRARY.to_str().unwrap_or_default()).exists() {
        return Err(Error::Policy(not_installed(Path::new(BUNDLE).exists())));
    }
    // SAFETY: the path is a NUL-terminated constant. Loading runs the library's initialisers,
    // which is what linking it would do at start.
    let library = unsafe { libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if library.is_null() {
        return Err(Error::Policy(format!(
            "cannot load macFUSE's library {}: {}; reinstall macFUSE",
            LIBRARY.to_string_lossy(),
            last_error()
        )));
    }
    let find = |name: &CStr| {
        // SAFETY: `library` is a live handle and the name is NUL-terminated.
        let symbol: *mut c_void = unsafe { libc::dlsym(library, name.as_ptr()) };
        if symbol.is_null() {
            Err(Error::Policy(format!(
                "the installed macFUSE has no {}: {}; update macFUSE",
                name.to_string_lossy(),
                last_error()
            )))
        } else {
            Ok(symbol)
        }
    };
    let mount = find(c"fuse_mount_compat25")?;
    let free_args = find(c"fuse_opt_free_args")?;
    // SAFETY: the symbols are libfuse's `int fuse_mount_compat25(const char *, struct fuse_args *)`
    // and `void fuse_opt_free_args(struct fuse_args *)`.
    unsafe {
        Ok(Library {
            mount: std::mem::transmute::<*mut c_void, MountFn>(mount),
            free_args: std::mem::transmute::<*mut c_void, FreeArgsFn>(free_args),
        })
    }
}

/// The dynamic loader's message for the last failed call.
fn last_error() -> String {
    // SAFETY: `dlerror` returns NULL or a NUL-terminated string that stays valid until the next
    // loader call on this thread, and it is copied before then.
    let message = unsafe { libc::dlerror() };
    if message.is_null() {
        "no reason given".to_string()
    } else {
        // SAFETY: checked non-NULL above; see the call.
        unsafe { CStr::from_ptr(message) }
            .to_string_lossy()
            .into_owned()
    }
}

/// What to tell a user whose Mac has no libfuse at macFUSE's path.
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
