//! Folder sizes for the disk list, worked out in the background: each subfolder is walked (links
//! are not followed and other file systems are skipped, like `du -x`), and its total is sent back
//! as soon as it is known. Moving to another folder stops the walk.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub struct FolderSizes {
    stop: Arc<AtomicBool>,
    rx: Receiver<(PathBuf, u64)>,
}

impl Drop for FolderSizes {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl FolderSizes {
    /// Start adding up `folders`. `wake` is called after each result so the window redraws.
    pub fn start(folders: Vec<PathBuf>, wake: impl Fn() + Send + 'static) -> FolderSizes {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let s = stop.clone();
        let _ = std::thread::Builder::new().name("archivecraft-folder-sizes".into()).spawn(move || {
            for f in folders {
                if s.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(size) = total(&f, &s)
                    && tx.send((f, size)).is_ok()
                {
                    wake();
                }
            }
        });
        FolderSizes { stop, rx }
    }

    /// Results that arrived since the last call.
    pub fn take(&self) -> Vec<(PathBuf, u64)> {
        self.rx.try_iter().collect()
    }
}

#[cfg(unix)]
fn device(m: &std::fs::Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(m.dev())
}

#[cfg(not(unix))]
fn device(_: &std::fs::Metadata) -> Option<u64> {
    None
}

/// Total size of the files under `root`; `None` if stopped.
pub fn total(root: &Path, stop: &AtomicBool) -> Option<u64> {
    let dev = std::fs::symlink_metadata(root).ok().and_then(|m| device(&m));
    let mut sum = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                if dev.is_none() || device(&m) == dev {
                    stack.push(e.path());
                }
            } else if m.is_file() {
                sum += m.len();
            }
        }
    }
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adds_up_nested_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        std::fs::write(d.path().join("a/x"), vec![0u8; 100]).unwrap();
        std::fs::write(d.path().join("a/b/y"), vec![0u8; 23]).unwrap();
        assert_eq!(total(&d.path().join("a"), &AtomicBool::new(false)), Some(123));
        let sizes = FolderSizes::start(vec![d.path().join("a")], || {});
        let mut got = Vec::new();
        for _ in 0..200 {
            got.extend(sizes.take());
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(got, vec![(d.path().join("a"), 123)]);
    }
}
