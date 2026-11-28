//! Dragging items out of the window into another program or folder. Items inside an archive are
//! unpacked to a temporary folder first; files on disk are offered as they are. Windows and macOS
//! use the `drag` crate, Linux on Wayland uses `waydrag`; where neither works the in-window drop
//! bar stays the way out.

use crate::state::App;
use crate::tl;
use archivecraft_engine::model::{Ctl, ExtractOptions, Overwrite};
use archivecraft_engine::ops;
use std::path::PathBuf;

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn preview_png() -> Vec<u8> {
    let img = image::RgbaImage::from_fn(32, 32, |x, y| {
        let band = (13..19).contains(&x);
        if !(4..28).contains(&x) || !(6..28).contains(&y) {
            image::Rgba([0, 0, 0, 0])
        } else if band {
            image::Rgba([0x2C, 0x8C, 0x99, 255])
        } else {
            image::Rgba([0xE2, 0xA2, 0x3B, 255])
        }
    });
    let mut out = std::io::Cursor::new(Vec::new());
    let _ = img.write_to(&mut out, image::ImageFormat::Png);
    out.into_inner()
}

/// Can a drag leave the window on this system and session?
pub fn available(frame: &eframe::Frame) -> bool {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let _ = frame;
        true
    }
    #[cfg(target_os = "linux")]
    {
        crate::waydrag::available(frame)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = frame;
        false
    }
}

fn system_drag(frame: &eframe::Frame, paths: Vec<PathBuf>) -> Result<(), String> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        drag::start_drag(frame, drag::DragItem::Files(paths), drag::Image::Raw(preview_png()), |_, _| {}, drag::Options::default())
            .map_err(|e| format!("{e:?}"))
    }
    #[cfg(target_os = "linux")]
    {
        crate::waydrag::start(frame, &paths)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (frame, paths);
        Err("not available on this system".into())
    }
}

/// Unpack the chosen archive items to a temporary folder and drag those. Returns whether the
/// system drag started.
pub fn start(app: &mut App, frame: &eframe::Frame, items: Vec<String>) -> bool {
    let Some(v) = app.open_archive_view() else { return false };
    let (archive, folder, pw) = (v.path.clone(), v.folder.clone(), v.password.clone().or(app.session_password.clone()));
    let dir = std::env::temp_dir().join(format!("archivecraft-drag-{}-{}", std::process::id(), app.frame_no));
    let mut o = ExtractOptions::to(&dir);
    o.overwrite = Overwrite::Always;
    o.only = items.clone();
    o.base = folder.clone();
    if let Err(e) = ops::extract(&archive, &o, pw.as_deref(), &Ctl::default()) {
        app.note(e.to_string());
        return false;
    }
    let base = folder.trim_matches('/');
    let paths: Vec<PathBuf> = items
        .iter()
        .map(|i| {
            let rel = if !base.is_empty() { i.strip_prefix(&format!("{base}/")).unwrap_or(i) } else { i.as_str() };
            dir.join(rel)
        })
        .collect();
    start_paths(app, frame, paths)
}

/// Drag files that are already on disk. Returns whether the system drag started.
pub fn start_paths(app: &mut App, frame: &eframe::Frame, paths: Vec<PathBuf>) -> bool {
    let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.exists()).collect();
    if paths.is_empty() {
        return false;
    }
    match system_drag(frame, paths) {
        Ok(()) => true,
        Err(e) => {
            app.note(format!("{}: {e}", tl!("Dragging out did not start")));
            false
        }
    }
}

/// Is a system drag we started still going on?
pub fn own_drag_active() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::waydrag::active()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Is a drop onto our window just our own drag coming back?
pub fn is_own_drop(paths: &[PathBuf]) -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::waydrag::is_own_drop(paths)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = paths;
        false
    }
}
