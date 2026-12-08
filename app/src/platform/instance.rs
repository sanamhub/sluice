//! One instance. The first launch listens on a local socket; a second one connects, sends `open`
//! and the links it was started with, one per line, and exits. The listener runs on a thread of its
//! own and hands each request to the window's thread, because a Slint component is not `Send`.
//!
//! The socket is `sluice-app-<user hash>.sock` in the system's namespace where there is one
//! (Windows, Linux), and a file in the data-local folder on macOS. A stale file is removed and the
//! listener made again.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, Listener, ListenerOptions, Stream,
};

/// What this process is.
pub enum Claim {
    /// The first instance: it keeps the listener.
    Primary(Listener),
    /// Another instance is running and was handed the links.
    Secondary,
}

/// The longest line read. A link with a ticket is a few hundred bytes.
const LINE_LIMIT: u64 = 4096;
/// The most links one request carries.
const LINKS_LIMIT: usize = 8;

enum Address {
    Namespaced(String),
    File(PathBuf),
}

/// Claims the socket, or hands `links` to the running instance.
pub fn claim(links: &[String]) -> std::io::Result<Claim> {
    claim_at(&address()?, links)
}

/// Serves the listener on a thread of its own: `opened` gets the links of each `open` request.
pub fn serve(listener: Listener, opened: impl Fn(Vec<String>) + Send + 'static) {
    std::thread::Builder::new()
        .name("sluice-instance".to_string())
        .spawn(move || {
            for connection in listener.incoming() {
                let Ok(stream) = connection else { break };
                if let Some(links) = read_request(stream) {
                    opened(links);
                }
            }
        })
        .ok();
}

/// `open`, then up to `LINKS_LIMIT` lines that each hold a link. Anything else is not ours.
fn read_request(stream: Stream) -> Option<Vec<String>> {
    let mut reader = BufReader::new(stream);
    if read_line(&mut reader)? != "open" {
        return None;
    }
    let mut links = Vec::new();
    while links.len() < LINKS_LIMIT {
        match read_line(&mut reader) {
            Some(line) if !line.is_empty() => links.push(line),
            _ => break,
        }
    }
    Some(links)
}

fn read_line(reader: &mut BufReader<Stream>) -> Option<String> {
    let mut line = String::new();
    match reader.by_ref().take(LINE_LIMIT).read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_owned()),
    }
}

fn claim_at(address: &Address, links: &[String]) -> std::io::Result<Claim> {
    if let Ok(listener) = create(address) {
        return Ok(Claim::Primary(listener));
    }
    if signal(address, links).is_ok() {
        return Ok(Claim::Secondary);
    }
    // Nobody answered: a file left by a copy that crashed.
    if let Address::File(path) = address {
        let _ = std::fs::remove_file(path);
    }
    Ok(Claim::Primary(create(address)?))
}

fn signal(address: &Address, links: &[String]) -> std::io::Result<()> {
    let mut stream = connect(address)?;
    let mut message = String::from("open\n");
    for link in links.iter().take(LINKS_LIMIT) {
        message.push_str(link.trim());
        message.push('\n');
    }
    stream.write_all(message.as_bytes())?;
    stream.flush()
}

fn address() -> std::io::Result<Address> {
    let name = format!("sluice-app-{:016x}.sock", user_hash());
    if GenericNamespaced::is_supported() {
        return Ok(Address::Namespaced(name));
    }
    let dir = dirs::data_local_dir()
        .ok_or_else(|| std::io::Error::other("no data-local folder for the socket"))?
        .join("Sluice");
    std::fs::create_dir_all(&dir)?;
    Ok(Address::File(dir.join(name)))
}

fn user_hash() -> u64 {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();
    fnv1a(user.as_bytes())
}

/// 64-bit FNV-1a: the name must stay the same across builds and Rust releases, so an upgraded app
/// still finds the running one, which `DefaultHasher` does not promise.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn create(address: &Address) -> std::io::Result<Listener> {
    match address {
        Address::Namespaced(name) => ListenerOptions::new()
            .name(name.as_str().to_ns_name::<GenericNamespaced>()?)
            .create_sync(),
        Address::File(path) => ListenerOptions::new()
            .name(path.as_path().to_fs_name::<GenericFilePath>()?)
            .create_sync(),
    }
}

fn connect(address: &Address) -> std::io::Result<Stream> {
    match address {
        Address::Namespaced(name) => {
            Stream::connect(name.as_str().to_ns_name::<GenericNamespaced>()?)
        }
        Address::File(path) => Stream::connect(path.as_path().to_fs_name::<GenericFilePath>()?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_address(tag: &str) -> (Address, Option<tempfile::TempDir>) {
        if GenericNamespaced::is_supported() {
            let name = format!("sluice-app-test-{tag}-{}", std::process::id());
            return (Address::Namespaced(name), None);
        }
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join(format!("{tag}.sock"));
        (Address::File(path), Some(dir))
    }

    #[test]
    fn a_second_launch_hands_its_links_to_the_first() {
        let (address, _dir) = test_address("links");
        let Ok(Claim::Primary(listener)) = claim_at(&address, &[]) else {
            panic!("the first claim listens");
        };
        let (tx, rx) = std::sync::mpsc::channel();
        serve(listener, move |links| {
            let _ = tx.send(links);
        });
        let links = vec!["sluice://receive#sluice1abc".to_string()];
        assert!(matches!(claim_at(&address, &links), Ok(Claim::Secondary)));
        let got = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the first instance hears the second");
        assert_eq!(got, links);
    }

    #[test]
    fn fnv1a_is_stable() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
