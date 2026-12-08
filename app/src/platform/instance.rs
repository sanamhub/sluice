//! One instance. The first launch listens on a local socket; a second one connects, sends `open`
//! and the links it was started with, one per line, and exits. The listener runs on a thread of its
//! own and hands each request to the window's thread, because a Slint component is not `Send`.
//!
//! The socket is `sluice-app-<user hash>.sock` in the system's namespace where there is one
//! (Windows, Linux), and a file in the data-local folder on macOS. A stale file is removed and the
//! listener made again.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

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
/// The most connections read at once. More are closed unread.
const READERS_LIMIT: usize = 4;
/// How long a connection may take to send its request, where the system supports a timeout.
const READ_TIMEOUT: Duration = Duration::from_secs(5);

enum Address {
    Namespaced(String),
    File(PathBuf),
}

/// Claims the socket, or hands `links` to the running instance.
pub fn claim(links: &[String]) -> std::io::Result<Claim> {
    claim_at(&address()?, links)
}

/// Serves the listener on a thread of its own: `opened` gets the links of each `open` request.
/// Each connection is read on a thread of its own, so one that sends nothing holds up no other.
pub fn serve(listener: Listener, opened: impl Fn(Vec<String>) + Send + Sync + 'static) {
    let opened = Arc::new(opened);
    let reading = Arc::new(AtomicUsize::new(0));
    let spawned = std::thread::Builder::new()
        .name("sluice-instance".to_string())
        .spawn(move || {
            for connection in listener.incoming() {
                let stream = match connection {
                    Ok(stream) => stream,
                    Err(error) => {
                        eprintln!("sluice: a second launch could not connect: {error}");
                        // A failure that repeats does not spin the thread.
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                };
                if reading.fetch_add(1, Ordering::SeqCst) >= READERS_LIMIT {
                    reading.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let opened = Arc::clone(&opened);
                let done = Arc::clone(&reading);
                let read = std::thread::Builder::new()
                    .name("sluice-instance-read".to_string())
                    .spawn(move || {
                        // Where the system has read timeouts, a silent client is let go.
                        let _ = stream.set_recv_timeout(Some(READ_TIMEOUT));
                        if let Some(links) = read_request(stream) {
                            opened(links);
                        }
                        done.fetch_sub(1, Ordering::SeqCst);
                    });
                if let Err(error) = read {
                    eprintln!("sluice: could not read a second launch: {error}");
                    reading.fetch_sub(1, Ordering::SeqCst);
                }
            }
        });
    if let Err(error) = spawned {
        eprintln!("sluice: running without the one-instance check: {error}");
    }
}

/// `open`, then up to `LINKS_LIMIT` lines that each hold a link. Anything else is not ours.
fn read_request(stream: impl Read) -> Option<Vec<String>> {
    let mut reader = BufReader::new(stream);
    match read_line(&mut reader) {
        Line::Text(first) if first == "open" => {}
        _ => return None,
    }
    let mut links = Vec::new();
    while links.len() < LINKS_LIMIT {
        match read_line(&mut reader) {
            Line::Text(line) if !line.is_empty() => links.push(line),
            // A line cut at the limit would read as a link that was never sent, so it and
            // everything after it is dropped.
            _ => break,
        }
    }
    Some(links)
}

enum Line {
    Text(String),
    /// The stream ended, failed, or sent a line longer than `LINE_LIMIT`.
    End,
}

fn read_line(reader: &mut impl BufRead) -> Line {
    let mut line = String::new();
    match reader.by_ref().take(LINE_LIMIT).read_line(&mut line) {
        Ok(0) | Err(_) => Line::End,
        Ok(read)
            if u64::try_from(read).unwrap_or(u64::MAX) >= LINE_LIMIT && !line.ends_with('\n') =>
        {
            Line::End
        }
        Ok(_) => Line::Text(line.trim().to_owned()),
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
    fn a_client_that_sends_nothing_holds_up_no_other() {
        let (address, _dir) = test_address("silent");
        let Ok(Claim::Primary(listener)) = claim_at(&address, &[]) else {
            panic!("the first claim listens");
        };
        let (tx, rx) = std::sync::mpsc::channel();
        serve(listener, move |links| {
            let _ = tx.send(links);
        });
        let silent = connect(&address).expect("connects");
        let links = vec!["sluice://receive#sluice1abc".to_string()];
        assert!(matches!(claim_at(&address, &links), Ok(Claim::Secondary)));
        let got = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the second launch is heard while the first client is silent");
        assert_eq!(got, links);
        drop(silent);
    }

    #[test]
    fn a_request_is_open_then_links_and_a_line_at_the_limit_ends_it() {
        let request = |text: &str| read_request(std::io::Cursor::new(text.as_bytes().to_vec()));
        assert_eq!(
            request("open\na\nb\n"),
            Some(vec!["a".to_string(), "b".to_string()])
        );
        assert_eq!(request("open\na"), Some(vec!["a".to_string()]));
        assert_eq!(request("hello\na\n"), None);
        assert_eq!(request(""), None);
        let limit = usize::try_from(LINE_LIMIT).expect("fits");
        let long = "x".repeat(limit + 10);
        assert_eq!(
            request(&format!("open\na\n{long}\nb\n")),
            Some(vec!["a".to_string()])
        );
        assert_eq!(request(&format!("{long}\n")), None);
        let many = "link\n".repeat(20);
        assert_eq!(
            request(&format!("open\n{many}")).map(|links| links.len()),
            Some(LINKS_LIMIT)
        );
    }

    #[test]
    fn fnv1a_is_stable() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
