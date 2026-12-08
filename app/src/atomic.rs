//! Replacing a small file whole: written beside it, flushed to disk, then renamed over it, so a
//! failed write or a power cut never leaves half a file.

use std::fs::File;
use std::io::Write;
use std::path::Path;

/// Writes `bytes` to `path` through `staged`, a file in the same folder.
pub fn write(path: &Path, staged: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let written = File::create(staged).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    let result = written.and_then(|()| std::fs::rename(staged, path));
    if result.is_err() {
        let _ = std::fs::remove_file(staged);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_replaced_and_the_staged_one_is_gone() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("a.json");
        let staged = dir.path().join("a.json.tmp");
        std::fs::write(&path, "old").expect("writes");
        write(&path, &staged, b"new").expect("replaces");
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "new");
        assert!(!staged.exists());
    }
}
