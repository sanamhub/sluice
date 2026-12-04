//! The C ABI of Sluice. Every value crosses as a C string: tickets and paths as text, configuration,
//! events, listings, outcomes and errors as JSON. A string this library returns is freed with
//! [`sluice_string_free`]; a client and a transfer with their own `_free` function.
//!
//! A call that can fail takes `char **error`. On failure it returns `NULL` (or `false`) and, when
//! `error` is not `NULL`, stores a JSON object `{"kind": ..., "message": ...}` there for the caller
//! to free.
//!
//! The functions are safe to call from any thread. A transfer's functions may be called from
//! several threads at once, but [`sluice_transfer_free`] must be the last call on it.

use std::{
    ffi::{CStr, CString, c_char},
    path::PathBuf,
    ptr,
    time::Duration,
};

use sluice_embed::{Client, ClientConfig, Error, ReceiveConfig, SendConfig, Transfer};

/// A Sluice client: one runtime and one configuration, shared by every transfer it starts.
pub struct SluiceClient(Client);

/// A send or a receive running in the background.
pub struct SluiceTransfer(Transfer);

fn into_c(text: String) -> *mut c_char {
    // Every string handed out is JSON or a ticket, neither of which holds a NUL byte.
    CString::new(text).map_or(ptr::null_mut(), CString::into_raw)
}

/// Stores `error` in `out` when the caller gave somewhere to put it.
///
/// # Safety
///
/// `out` is `NULL` or points to writable storage for one pointer.
unsafe fn set_error(out: *mut *mut c_char, error: &Error) {
    if !out.is_null() {
        // SAFETY: the caller promised `out` is writable when it is not NULL.
        unsafe { *out = into_c(sluice_embed::error_json(error)) };
    }
}

/// Reads a C string argument, refusing NULL and invalid UTF-8.
///
/// # Safety
///
/// `text` is `NULL` or a NUL-terminated string that stays valid for the call.
unsafe fn text<'a>(text: *const c_char, what: &str) -> Result<&'a str, Error> {
    if text.is_null() {
        return Err(Error::Policy(format!("{what} is NULL")));
    }
    // SAFETY: not NULL, and the caller promised a NUL-terminated string.
    unsafe { CStr::from_ptr(text) }
        .to_str()
        .map_err(|_| Error::Policy(format!("{what} is not UTF-8")))
}

/// Parses an optional JSON configuration; `NULL` is the default.
///
/// # Safety
///
/// As for [`text`].
unsafe fn config<T: serde::de::DeserializeOwned + Default>(
    json: *const c_char,
) -> Result<T, Error> {
    if json.is_null() {
        return Ok(T::default());
    }
    // SAFETY: forwarded from the caller's promise.
    let json = unsafe { text(json, "the configuration") }?;
    serde_json::from_str(json)
        .map_err(|e| Error::Policy(format!("the configuration is not valid: {e}")))
}

/// Runs `body` and reports a failure through `error`.
///
/// # Safety
///
/// `error` is as for [`set_error`].
unsafe fn report<T>(
    error: *mut *mut c_char,
    failed: T,
    body: impl FnOnce() -> Result<T, Error>,
) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(Ok(value)) => value,
        Ok(Err(e)) => {
            // SAFETY: forwarded from the caller's promise.
            unsafe { set_error(error, &e) };
            failed
        }
        Err(_) => {
            // SAFETY: as above.
            unsafe { set_error(error, &Error::Bug("Sluice panicked".to_string())) };
            failed
        }
    }
}

/// The library's version, such as `"0.2.0"`. The string is static and is not freed.
#[unsafe(no_mangle)]
pub extern "C" fn sluice_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

/// Frees a string this library returned. `NULL` is ignored.
///
/// # Safety
///
/// `text` is `NULL` or a string from this library, not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_string_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: the caller promised this came from `CString::into_raw` here.
        drop(unsafe { CString::from_raw(text) });
    }
}

/// Starts a client. `config_json` is `NULL` or `{"home": ..., "relay": ..., "n0_relays": ...}`.
///
/// # Safety
///
/// `config_json` is `NULL` or a NUL-terminated string; `error` is `NULL` or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_client_new(
    config_json: *const c_char,
    error: *mut *mut c_char,
) -> *mut SluiceClient {
    // SAFETY: forwarded from the caller's promise.
    unsafe {
        report(error, ptr::null_mut(), || {
            let config: ClientConfig = config(config_json)?;
            Ok(Box::into_raw(Box::new(SluiceClient(Client::new(config)?))))
        })
    }
}

/// Frees a client. Its transfers must be freed first. `NULL` is ignored.
///
/// # Safety
///
/// `client` is `NULL` or from [`sluice_client_new`], not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_client_free(client: *mut SluiceClient) {
    if !client.is_null() {
        // SAFETY: the caller promised this came from `Box::into_raw` here.
        drop(unsafe { Box::from_raw(client) });
    }
}

/// Starts sending. `paths_json` is a JSON array of paths; `config_json` is `NULL` or
/// `{"keep": n, "expires_in": seconds}`. The ticket is ready on return: read it with
/// [`sluice_transfer_ticket`].
///
/// # Safety
///
/// `client` is a live client; the strings are as for [`sluice_client_new`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_send(
    client: *const SluiceClient,
    paths_json: *const c_char,
    config_json: *const c_char,
    error: *mut *mut c_char,
) -> *mut SluiceTransfer {
    // SAFETY: forwarded from the caller's promise.
    unsafe {
        report(error, ptr::null_mut(), || {
            let client = client
                .as_ref()
                .ok_or_else(|| Error::Policy("the client is NULL".into()))?;
            let paths: Vec<PathBuf> = serde_json::from_str(text(paths_json, "the paths")?)
                .map_err(|e| Error::Policy(format!("the paths are not a JSON array: {e}")))?;
            let config: SendConfig = config(config_json)?;
            let transfer = client.0.send(&paths, &config)?;
            Ok(Box::into_raw(Box::new(SluiceTransfer(transfer))))
        })
    }
}

/// Starts receiving `ticket` into the folder `out`. `config_json` is `NULL` or
/// `{"force": bool, "include": [globs], "mirrors": [tickets]}`.
///
/// # Safety
///
/// As for [`sluice_send`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_receive(
    client: *const SluiceClient,
    ticket: *const c_char,
    out: *const c_char,
    config_json: *const c_char,
    error: *mut *mut c_char,
) -> *mut SluiceTransfer {
    // SAFETY: forwarded from the caller's promise.
    unsafe {
        report(error, ptr::null_mut(), || {
            let client = client
                .as_ref()
                .ok_or_else(|| Error::Policy("the client is NULL".into()))?;
            let ticket = text(ticket, "the ticket")?;
            let out = text(out, "the output folder")?;
            let config: ReceiveConfig = config(config_json)?;
            let transfer = client.0.receive(ticket, out.as_ref(), &config)?;
            Ok(Box::into_raw(Box::new(SluiceTransfer(transfer))))
        })
    }
}

/// What `ticket` offers, as a JSON array of `{"path", "kind", "size", "mtime_ms"}`, read from its
/// manifest without fetching content.
///
/// # Safety
///
/// As for [`sluice_send`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_inspect(
    client: *const SluiceClient,
    ticket: *const c_char,
    error: *mut *mut c_char,
) -> *mut c_char {
    // SAFETY: forwarded from the caller's promise.
    unsafe {
        report(error, ptr::null_mut(), || {
            let client = client
                .as_ref()
                .ok_or_else(|| Error::Policy("the client is NULL".into()))?;
            let listed = client.0.inspect(text(ticket, "the ticket")?)?;
            let json = serde_json::to_string(&listed).map_err(|e| Error::Bug(e.to_string()))?;
            Ok(into_c(json))
        })
    }
}

/// The ticket of a send, to be freed by the caller; `NULL` for a receive.
///
/// # Safety
///
/// `transfer` is a live transfer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_transfer_ticket(transfer: *const SluiceTransfer) -> *mut c_char {
    // SAFETY: the caller promised a live transfer or NULL.
    match unsafe { transfer.as_ref() }.and_then(|t| t.0.ticket()) {
        Some(ticket) => into_c(ticket.to_string()),
        None => ptr::null_mut(),
    }
}

/// The next event as JSON, waiting up to `timeout_ms`; `NULL` when none arrived in that time or the
/// transfer has ended. The event names are those of `sluice --json`.
///
/// # Safety
///
/// `transfer` is a live transfer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_transfer_next_event(
    transfer: *const SluiceTransfer,
    timeout_ms: u32,
) -> *mut c_char {
    // SAFETY: the caller promised a live transfer or NULL.
    let Some(transfer) = (unsafe { transfer.as_ref() }) else {
        return ptr::null_mut();
    };
    match transfer
        .0
        .next_event(Duration::from_millis(u64::from(timeout_ms)))
    {
        Some(event) => into_c(event.json()),
        None => ptr::null_mut(),
    }
}

/// Blocks until the transfer ends and returns its outcome as JSON: `{"outcome": "sent", "end": ...}`
/// or `{"outcome": "received", "path", "bytes", "files"}`.
///
/// # Safety
///
/// `transfer` is a live transfer; `error` is `NULL` or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_transfer_wait(
    transfer: *const SluiceTransfer,
    error: *mut *mut c_char,
) -> *mut c_char {
    // SAFETY: forwarded from the caller's promise.
    unsafe {
        report(error, ptr::null_mut(), || {
            let transfer = transfer
                .as_ref()
                .ok_or_else(|| Error::Policy("the transfer is NULL".into()))?;
            Ok(into_c(transfer.0.wait()?.json()))
        })
    }
}

/// Stops a transfer. A receive keeps its partial store, so receiving the ticket again resumes.
///
/// # Safety
///
/// `transfer` is a live transfer or `NULL`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_transfer_cancel(transfer: *const SluiceTransfer) {
    // SAFETY: the caller promised a live transfer or NULL.
    if let Some(transfer) = unsafe { transfer.as_ref() } {
        transfer.0.cancel();
    }
}

/// Frees a transfer, cancelling it if it is still running. `NULL` is ignored.
///
/// # Safety
///
/// `transfer` is `NULL` or from this library, not yet freed, and no other call on it is running.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sluice_transfer_free(transfer: *mut SluiceTransfer) {
    if !transfer.is_null() {
        // SAFETY: the caller promised this came from `Box::into_raw` here.
        drop(unsafe { Box::from_raw(transfer) });
    }
}
