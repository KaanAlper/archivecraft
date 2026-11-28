//! Operations over several items at once, shared by the window and the command line.

use crate::ops::{self, CreateReport, ExtractReport};
use crate::{CreateOptions, Ctl, Error, ExtractOptions, Result};
use std::path::{Path, PathBuf};

/// Packs each of `sources` into an archive of its own in `dir`, named after the item, in
/// `opts.format`. Stops at the first failure.
pub fn create_each(sources: &[PathBuf], dir: &Path, opts: &CreateOptions, ctl: &Ctl) -> Result<Vec<CreateReport>> {
    let mut out = Vec::with_capacity(sources.len());
    for source in sources {
        let item = std::slice::from_ref(source);
        let archive = dir.join(ops::archive_path_for(item, opts.format).file_name().unwrap_or_default());
        out.push(ops::create(item, &archive, opts, ctl)?);
    }
    Ok(out)
}

/// Where [`extract_many`] unpacks `archive`: `dest` itself, or with `own_folder` a folder inside
/// it named after the archive.
pub fn extract_dest(archive: &Path, dest: &Path, own_folder: bool) -> PathBuf {
    if own_folder { dest.join(ops::folder_for(archive).file_name().unwrap_or_default()) } else { dest.to_path_buf() }
}

/// Unpacks `archives` one after another with `opts`, each into [`extract_dest`]. A failure is
/// reported and the next archive is tried; a cancel stops the rest.
pub fn extract_many(
    archives: &[PathBuf],
    opts: &ExtractOptions,
    own_folder: bool,
    password: Option<&str>,
    ctl: &Ctl,
) -> Vec<(PathBuf, Result<ExtractReport>)> {
    let mut out = Vec::with_capacity(archives.len());
    for archive in archives {
        let mut o = opts.clone();
        o.dest = extract_dest(archive, &opts.dest, own_folder);
        let result = ops::extract(archive, &o, password, ctl);
        let cancelled = matches!(result, Err(Error::Cancelled));
        out.push((archive.clone(), result));
        if cancelled {
            break;
        }
    }
    out
}

/// The archive [`convert_many`] writes for `source`: in `out_dir`, named after the source, with
/// the extension of `format`.
pub fn convert_target(source: &Path, out_dir: &Path, format: crate::Format) -> PathBuf {
    let stem = ops::folder_for(source).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    out_dir.join(format!("{stem}.{}", format.extension()))
}

/// Copies each archive in `sources` into [`convert_target`] in `opts.format`. With
/// `recycle_originals`, an original that converted cleanly goes to the recycle bin with all its
/// volumes. Returns each target with the number of items copied, or the failure.
pub fn convert_many(
    sources: &[PathBuf],
    out_dir: &Path,
    opts: &CreateOptions,
    password: Option<&str>,
    recycle_originals: bool,
    ctl: &Ctl,
) -> Vec<(PathBuf, Result<usize>)> {
    let mut out = Vec::with_capacity(sources.len());
    for source in sources {
        let target = convert_target(source, out_dir, opts.format);
        let result = ops::convert(source, &target, opts, password, ctl);
        if result.is_ok() && recycle_originals {
            // The copy is safe; a failure to recycle leaves the original where it was.
            let _ = crate::send_to_recycle_bin(&crate::formats::volumes::volume_parts(source));
        }
        out.push((target, result));
    }
    out
}
