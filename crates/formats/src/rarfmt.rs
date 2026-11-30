//! RAR: read-only, through the Apache-2.0 `rars` crate's reading API. ArchiveCraft never
//! writes RAR.

use crate::conv::Ac;
use crate::read::{VisitFn, Want};
use crate::volumes;
use archivecraft_model::{Ctl, Entry, Error, Format, Listing, Result};
use std::io;
use std::path::Path;
use std::time::SystemTime;

// ---------------------------------------------------------------- RAR (read-only)

pub fn open(path: &Path, password: Option<&str>) -> Result<rars::Archive> {
    let pw = password.filter(|p| !p.is_empty()).map(|p| p.as_bytes());
    let opts = rars::ArchiveReadOptions::with_optional_password(pw);
    rars::ArchiveReader::read_reader_with_options(volumes::open_reader(path)?, opts).ac()
}

fn rar_time(t: Option<rars::Timestamp>) -> Option<SystemTime> {
    t.and_then(|t| archivecraft_model::util::from_unix_secs(t.unix_seconds()))
}

pub(crate) fn list(path: &Path, password: Option<&str>) -> Result<Listing> {
    let ar = open(path, password)?;
    let mut entries = Vec::new();
    let mut solid = false;
    for m in ar.members() {
        let meta = &m.meta;
        let name = m.decoded_name(None).map(|c| String::from_utf8_lossy(&c).to_string()).unwrap_or_else(|_| meta.name_lossy());
        let mut en = Entry::new(&name, meta.is_directory);
        en.is_link = meta.is_redirection;
        en.size = meta.unpacked_size;
        en.packed = Some(meta.packed_size);
        en.modified = rar_time(meta.modification_time());
        en.encrypted = meta.is_encrypted;
        en.method = if meta.is_stored { "stored".into() } else { "compressed".into() };
        solid |= m.is_solid();
        entries.push(en);
    }
    let comment = ar.comment(password.map(|p| p.as_bytes())).ok().flatten().map(|c| String::from_utf8_lossy(&c).to_string());
    Ok(Listing {
        format: Format::Rar,
        entries,
        comment,
        solid,
        names_encrypted: false,
        volumes: 1,
        archive_size: 0,
        methods: vec![format!("{:?}", ar.family())],
    })
}

pub(crate) fn visit(path: &Path, password: Option<&str>, want: Want, f: VisitFn, ctl: Option<&Ctl>) -> Result<()> {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, SyncSender};

    const CHUNK_SIZE: usize = 256 * 1024;
    const CHANNEL_SLOTS: usize = 8;

    fn wait_or_cancel(cancel: &Option<Arc<AtomicBool>>, pause: &Option<Arc<AtomicBool>>) -> io::Result<()> {
        while pause.as_ref().is_some_and(|p| p.load(Ordering::Relaxed)) && !cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        Ok(())
    }

    struct CancelSink {
        cancel: Option<Arc<AtomicBool>>,
        pause: Option<Arc<AtomicBool>>,
    }
    impl io::Write for CancelSink {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            wait_or_cancel(&self.cancel, &self.pause)?;
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct ChanWriter {
        tx: SyncSender<Vec<u8>>,
        buf: Vec<u8>,
        cancel: Option<Arc<AtomicBool>>,
        pause: Option<Arc<AtomicBool>>,
        broken: bool,
    }
    impl ChanWriter {
        fn flush_buf(&mut self) -> io::Result<()> {
            if !self.buf.is_empty() && !self.broken {
                let chunk = std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK_SIZE));
                if self.tx.send(chunk).is_err() {
                    self.broken = true;
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, "stopped"));
                }
            }
            Ok(())
        }
    }
    impl io::Write for ChanWriter {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            wait_or_cancel(&self.cancel, &self.pause)?;
            if self.broken {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "stopped"));
            }
            if self.buf.len() + b.len() >= CHUNK_SIZE {
                self.flush_buf()?;
                if b.len() >= CHUNK_SIZE {
                    if self.tx.send(b.to_vec()).is_err() {
                        self.broken = true;
                        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "stopped"));
                    }
                    return Ok(b.len());
                }
            }
            self.buf.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.flush_buf()
        }
    }
    impl Drop for ChanWriter {
        fn drop(&mut self) {
            if !self.buf.is_empty() && !self.broken {
                let chunk = std::mem::take(&mut self.buf);
                let _ = self.tx.send(chunk);
            }
        }
    }

    struct ChanReader {
        rx: Receiver<Vec<u8>>,
        cur: Vec<u8>,
        pos: usize,
    }
    impl ChanReader {
        fn new(rx: Receiver<Vec<u8>>) -> Self {
            Self { rx, cur: Vec::new(), pos: 0 }
        }
    }
    impl io::Read for ChanReader {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if out.is_empty() {
                return Ok(0);
            }
            while self.pos >= self.cur.len() {
                match self.rx.recv() {
                    Ok(chunk) => {
                        self.cur = chunk;
                        self.pos = 0;
                    }
                    Err(_) => return Ok(0),
                }
            }
            let n = (self.cur.len() - self.pos).min(out.len());
            out[..n].copy_from_slice(&self.cur[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    let cancel = ctl.map(|c| c.cancel_token());
    let pause = ctl.map(|c| c.pause_token());
    let is_cancelled = || cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed));
    if is_cancelled() {
        return Err(Error::Cancelled);
    }

    type EntryMsg = (Entry, SyncSender<Option<SyncSender<Vec<u8>>>>);
    let (entry_tx, entry_rx) = mpsc::sync_channel::<EntryMsg>(0);
    let mut failure: Option<Error> = None;

    let worker_res: Result<()> = std::thread::scope(|s| {
        let worker_cancel = cancel.clone();
        let handle = s.spawn(move || -> Result<()> {
            let ar = open(path, password)?;
            let sizes: HashMap<String, u64> = ar
                .members()
                .map(|m| {
                    let name = m.decoded_name(None).map(|c| String::from_utf8_lossy(&c).to_string()).unwrap_or_else(|_| m.meta.name_lossy());
                    (archivecraft_model::normalize_name(&name), m.meta.unpacked_size)
                })
                .collect();
            let pw = password.filter(|p| !p.is_empty()).map(|p| p.as_bytes());
            let res = ar.extract_to(pw, |meta| {
                if worker_cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled").into());
                }
                let mut en = Entry::new(&meta.name_lossy(), meta.is_directory);
                en.modified = rar_time(meta.modified);
                if let Some(&sz) = sizes.get(&en.path) {
                    en.size = sz;
                }
                let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                if entry_tx.send((en, reply_tx)).is_err() {
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, "stopped").into());
                }
                match reply_rx.recv() {
                    Ok(Some(data_tx)) => Ok(Box::new(ChanWriter {
                        tx: data_tx,
                        buf: Vec::with_capacity(CHUNK_SIZE),
                        cancel: worker_cancel.clone(),
                        pause: pause.clone(),
                        broken: false,
                    }) as Box<dyn io::Write>),
                    Ok(None) => Ok(Box::new(CancelSink { cancel: worker_cancel.clone(), pause: pause.clone() }) as Box<dyn io::Write>),
                    Err(_) => Err(io::Error::new(io::ErrorKind::BrokenPipe, "stopped").into()),
                }
            });
            drop(entry_tx);
            match res {
                Ok(()) => Ok(()),
                Err(e) => {
                    if worker_cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
                        Err(Error::Cancelled)
                    } else {
                        Err(crate::conv::rar_err(e))
                    }
                }
            }
        });

        while let Ok((en, reply_tx)) = entry_rx.recv() {
            if failure.is_some() {
                drop(reply_tx);
                break;
            }
            if is_cancelled() {
                failure = Some(Error::Cancelled);
                drop(reply_tx);
                break;
            }
            if !want(&en) {
                let _ = reply_tx.send(None);
                continue;
            }
            let (data_tx, data_rx) = mpsc::sync_channel::<Vec<u8>>(CHANNEL_SLOTS);
            if reply_tx.send(Some(data_tx)).is_err() {
                break;
            }
            let mut reader = ChanReader::new(data_rx);
            if let Err(e) = f(&en, &mut reader) {
                failure = Some(e);
                drop(reader);
                break;
            }
        }
        drop(entry_rx);

        handle.join().unwrap_or_else(|_| Err(Error::other("RAR worker panicked")))
    });

    if let Some(e) = failure {
        return Err(e);
    }
    worker_res
}
