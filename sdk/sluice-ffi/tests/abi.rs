//! The C ABI end to end: the header matches the source, and a file goes out and comes back through
//! nothing but the exported functions.

use std::{
    ffi::{CStr, CString, c_char},
    ptr,
};

use sluice_ffi::*;

#[test]
fn the_header_is_what_cbindgen_writes() {
    let crate_dir = env!("CARGO_MANIFEST_DIR");
    let config = cbindgen::Config::from_file(format!("{crate_dir}/cbindgen.toml")).unwrap();
    let mut written = Vec::new();
    cbindgen::Builder::new()
        .with_crate(crate_dir)
        .with_config(config)
        .generate()
        .unwrap()
        .write(&mut written);
    let path = format!("{crate_dir}/include/sluice.h");
    if std::env::var_os("UPDATE_HEADER").is_some() {
        std::fs::write(&path, &written).unwrap();
    }
    let committed = std::fs::read(&path).unwrap_or_default();
    assert!(
        committed == written,
        "include/sluice.h is stale: run `UPDATE_HEADER=1 cargo test -p sluice-ffi`"
    );
}

fn take(text: *mut c_char) -> String {
    assert!(!text.is_null());
    // SAFETY: a string this library returned, freed once below.
    let owned = unsafe { CStr::from_ptr(text) }
        .to_str()
        .unwrap()
        .to_string();
    unsafe { sluice_string_free(text) };
    owned
}

#[test]
fn a_file_goes_out_and_comes_back_through_the_abi() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("hello.txt");
    std::fs::write(&source, b"hello from C").unwrap();
    let home = dir.path().join("home").display().to_string();
    let config = CString::new(serde_json::json!({ "home": home }).to_string()).unwrap();
    let mut error = ptr::null_mut();
    // SAFETY: every pointer below is a live CString or a value this library returned.
    unsafe {
        let client = sluice_client_new(config.as_ptr(), &mut error);
        assert!(!client.is_null(), "{}", take(error));
        let paths =
            CString::new(serde_json::to_string(&[source.display().to_string()]).unwrap()).unwrap();
        let send = sluice_send(client, paths.as_ptr(), ptr::null(), &mut error);
        assert!(!send.is_null(), "{}", take(error));
        let ticket = take(sluice_transfer_ticket(send));
        let listed = take(sluice_inspect(
            client,
            CString::new(ticket.clone()).unwrap().as_ptr(),
            &mut error,
        ));
        assert!(listed.contains("\"hello.txt\""), "{listed}");

        let out = CString::new(dir.path().join("out").display().to_string()).unwrap();
        let ticket = CString::new(ticket).unwrap();
        let recv = sluice_receive(
            client,
            ticket.as_ptr(),
            out.as_ptr(),
            ptr::null(),
            &mut error,
        );
        assert!(!recv.is_null(), "{}", take(error));
        let outcome = take(sluice_transfer_wait(recv, &mut error));
        assert!(outcome.contains("\"received\""), "{outcome}");
        assert_eq!(
            std::fs::read(dir.path().join("out/hello.txt")).unwrap(),
            b"hello from C"
        );
        let mut saw_done = false;
        loop {
            let event = sluice_transfer_next_event(recv, 50);
            if event.is_null() {
                break;
            }
            saw_done |= take(event).contains("\"done\"");
        }
        assert!(saw_done);
        let sent = take(sluice_transfer_wait(send, &mut error));
        assert!(sent.contains("\"sent\""), "{sent}");
        sluice_transfer_free(recv);
        sluice_transfer_free(send);

        let bad = CString::new("not a ticket").unwrap();
        let none = sluice_receive(client, bad.as_ptr(), out.as_ptr(), ptr::null(), &mut error);
        assert!(none.is_null());
        assert!(take(error).contains("\"kind\""));
        sluice_client_free(client);
    }
}
