//! Look inside a file without unpacking it: text (with encoding detection), pictures, or a
//! hexadecimal dump for anything else.

use super::Flow;
use crate::settings::Viewer as ViewerPrefs;
use crate::state::App;
use crate::{tf, tl};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_VIEWER_ID: AtomicU64 = AtomicU64::new(1);

/// Maximum UTF-8 bytes handed to egui's multiline TextEdit so huge text files never freeze the UI.
const TEXT_PREVIEW_LIMIT: usize = 512 * 1024;
/// Maximum image dimension uploaded as a GPU texture.
const MAX_TEXTURE_DIM: u32 = 4096;
/// Maximum bytes rendered in the hexadecimal dump.
const HEX_PREVIEW_LIMIT: usize = 64 * 1024;

enum Body {
    Text(String, &'static str, bool),
    Picture(egui::TextureHandle, [usize; 2]),
    Bytes(String),
}

enum PreparedBody {
    Text(String, &'static str, bool),
    Picture(Vec<u8>, [usize; 2]),
    Bytes(String),
}

/// Decoded viewer content prepared on a worker thread, ready to turn into a [`Viewer`] on the UI thread.
pub struct PreparedViewer {
    name: String,
    size: usize,
    body: PreparedBody,
    wrap: bool,
    hex_preview: String,
    ask: bool,
}

impl PreparedViewer {
    pub fn prepare(name: String, data: Vec<u8>, prefs: ViewerPrefs, ask: bool) -> Self {
        let size = data.len();
        let hex_preview = hex_dump(&data, HEX_PREVIEW_LIMIT);
        let body = if let Ok(img) = image::load_from_memory(&data) {
            let img =
                if img.width() > MAX_TEXTURE_DIM || img.height() > MAX_TEXTURE_DIM { img.thumbnail(MAX_TEXTURE_DIM, MAX_TEXTURE_DIM) } else { img };
            let rgba = img.to_rgba8();
            let dims = [rgba.width() as usize, rgba.height() as usize];
            PreparedBody::Picture(rgba.into_raw(), dims)
        } else if let Some((mut t, enc)) = decode_text(&data, prefs.detect_encoding) {
            let truncated = t.len() > TEXT_PREVIEW_LIMIT;
            if truncated {
                let mut end = TEXT_PREVIEW_LIMIT;
                while end > 0 && !t.is_char_boundary(end) {
                    end -= 1;
                }
                t.truncate(end);
            }
            PreparedBody::Text(t, enc, truncated)
        } else {
            PreparedBody::Bytes(hex_preview.clone())
        };
        PreparedViewer { name, size, body, wrap: prefs.word_wrap, hex_preview, ask }
    }
}

pub struct Viewer {
    id: u64,
    name: String,
    size: usize,
    body: Body,
    wrap: bool,
    hex: bool,
    hex_preview: String,
    ask: bool,
}

/// Decode text: UTF-8 (with or without BOM), UTF-16 with a BOM, else Latin-1 when it looks like
/// text at all. `None` for binary data.
pub fn decode_text(data: &[u8], detect: bool) -> Option<(String, &'static str)> {
    if let Some(rest) = data.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Some((String::from_utf8_lossy(rest).into_owned(), "UTF-8"));
    }
    if detect && data.len() >= 2 && (data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF])) {
        let le = data[0] == 0xFF;
        let units: Vec<u16> = data[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        return Some((String::from_utf16_lossy(&units), if le { "UTF-16 LE" } else { "UTF-16 BE" }));
    }
    let sample = &data[..data.len().min(8192)];
    let controls = sample.iter().filter(|b| **b < 9 || (**b > 13 && **b < 32)).count();
    if sample.contains(&0) || controls * 20 > sample.len().max(1) {
        return None;
    }
    match std::str::from_utf8(data) {
        Ok(s) => Some((s.to_string(), "UTF-8")),
        Err(_) if detect => Some((data.iter().map(|b| *b as char).collect(), "Latin-1")),
        Err(_) => Some((String::from_utf8_lossy(data).into_owned(), "UTF-8")),
    }
}

pub fn hex_dump(data: &[u8], limit: usize) -> String {
    let mut out = String::new();
    for (i, chunk) in data[..data.len().min(limit)].chunks(16).enumerate() {
        out.push_str(&format!("{:08X}  ", i * 16));
        for j in 0..16 {
            match chunk.get(j) {
                Some(b) => out.push_str(&format!("{b:02X} ")),
                None => out.push_str("   "),
            }
        }
        out.push(' ');
        out.extend(chunk.iter().map(|b| if b.is_ascii_graphic() || *b == b' ' { *b as char } else { '.' }));
        out.push('\n');
    }
    out
}

impl Viewer {
    pub fn from_prepared(ctx: &egui::Context, prepared: PreparedViewer) -> Viewer {
        let id = NEXT_VIEWER_ID.fetch_add(1, Ordering::Relaxed);
        let body = match prepared.body {
            PreparedBody::Picture(rgba, size) => {
                let tex = ctx.load_texture(
                    format!("ac-view-{id}-{}", prepared.name),
                    egui::ColorImage::from_rgba_unmultiplied(size, &rgba),
                    egui::TextureOptions::LINEAR,
                );
                Body::Picture(tex, size)
            }
            PreparedBody::Text(t, enc, truncated) => Body::Text(t, enc, truncated),
            PreparedBody::Bytes(s) => Body::Bytes(s),
        };
        Viewer {
            id,
            name: prepared.name,
            size: prepared.size,
            body,
            wrap: prepared.wrap,
            hex: false,
            hex_preview: prepared.hex_preview,
            ask: prepared.ask,
        }
    }

    pub fn new(ctx: &egui::Context, name: String, data: Vec<u8>, prefs: ViewerPrefs, ask: bool) -> Viewer {
        Self::from_prepared(ctx, PreparedViewer::prepare(name, data, prefs, ask))
    }

    pub fn show(&mut self, _app: &mut App, ctx: &egui::Context) -> Flow {
        let mut flow = Flow::Keep;
        let mut open = true;
        let wid = format!("ac-viewer-{}", self.id);
        super::show_dialog(ctx, &wid, tf!("Looking at {n}", n = self.name), [720.0, 520.0], true, Some(&mut open), |ui| {
            ui.horizontal(|ui| {
                ui.label(tf!("{n} bytes", n = archivecraft_engine::model::util::group_digits(self.size as u64)));
                if let Body::Text(_, enc, truncated) = &self.body {
                    ui.separator();
                    ui.label(*enc);
                    ui.checkbox(&mut self.wrap, tl!("Wrap long lines"));
                    if *truncated {
                        ui.label(egui::RichText::new(tl!("(showing first 512 KB)")).weak());
                    }
                }
                ui.checkbox(&mut self.hex, tl!("Show as bytes"));
                if self.ask {
                    ui.label(egui::RichText::new(tl!("(The viewer setting is \"ask\": this is the built-in one.)")).weak());
                }
            });
            ui.separator();
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                if self.hex {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.hex_preview)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .interactive(true),
                    );
                    return;
                }
                match &mut self.body {
                    Body::Text(t, _, _) => {
                        let mut te = egui::TextEdit::multiline(t).font(egui::TextStyle::Monospace).desired_width(if self.wrap {
                            ui.available_width()
                        } else {
                            f32::INFINITY
                        });
                        if !self.wrap {
                            te = te.desired_width(10_000.0);
                        }
                        ui.add(te);
                    }
                    Body::Picture(tex, size) => {
                        let avail = ui.available_size();
                        let scale = (avail.x / size[0] as f32).min(avail.y / size[1] as f32).min(1.0);
                        ui.image((tex.id(), egui::vec2(size[0] as f32 * scale, size[1] as f32 * scale)));
                    }
                    Body::Bytes(s) => {
                        ui.add(egui::TextEdit::multiline(s).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                    }
                }
            });
            if super::escape(ui) {
                flow = Flow::Close;
            }
        });
        if !open { Flow::Close } else { flow }
    }
}

/// Open a file or folder with another program: the given one, or the system's choice.
pub fn open_outside(path: &Path, program: &str) -> std::io::Result<()> {
    use std::process::Command;
    if !program.trim().is_empty() {
        Command::new(program.trim()).arg(path).spawn()?;
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    Command::new("explorer").arg(path).spawn()?;
    #[cfg(target_os = "macos")]
    Command::new("open").arg(path).spawn()?;
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // Prefer kioclient / gio over xdg-open so Terminal=true apps (like micro/vim) open
        // inside a terminal window instead of failing silently without a TTY.
        if Command::new("kioclient").arg("exec").arg(path).spawn().is_ok() {
            return Ok(());
        }
        if Command::new("gio").arg("open").arg(path).spawn().is_ok() {
            return Ok(());
        }
        Command::new("xdg-open").arg(path).spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_detection() {
        assert_eq!(decode_text(b"hello\nworld", true).unwrap().1, "UTF-8");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'h', 0, b'i', 0], true).unwrap().0, "hi");
        assert_eq!(decode_text(&[b'c', b'a', b'f', 0xE9], true).unwrap().0, "café");
        assert!(decode_text(&[0, 1, 2, 3, 4, 5], true).is_none());
        assert!(hex_dump(b"AB", 100).starts_with("00000000  41 42"));
    }
}
