//! Linux on Wayland: a real drag of files out of the window into another program (Dolphin, Files,
//! a browser…). winit cannot start one, so this attaches to the window's own Wayland connection,
//! watches pointer presses for the serial a drag needs, and offers the files as `text/uri-list`
//! through the standard `wl_data_device` protocol, with a small picture of what is dragged under
//! the cursor. On X11 or when anything is missing it stays off and the in-window drop bar is used.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::os::fd::AsFd;
use std::path::PathBuf;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::WlDataOffer;
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};

const URI_LIST: &str = "text/uri-list";
const PLAIN: &str = "text/plain;charset=utf-8";
/// Size of the picture under the cursor, in pixels.
const ICON: i32 = 72;

/// The picture shown under the cursor while dragging, kept alive until the drag ends.
struct DragIcon {
    surface: WlSurface,
    buffer: WlBuffer,
    pool: WlShmPool,
    _file: std::fs::File,
}

impl DragIcon {
    fn destroy(self) {
        self.buffer.destroy();
        self.pool.destroy();
        self.surface.destroy();
    }
}

#[derive(Default)]
struct State {
    /// Serial of the latest pointer press: a drag must name the press that holds the pointer.
    press_serial: Option<u32>,
    uris: Vec<u8>,
    plain: Vec<u8>,
    source: Option<WlDataSource>,
    icon: Option<DragIcon>,
}

impl State {
    fn end_drag(&mut self) {
        if let Some(s) = self.source.take() {
            s.destroy();
        }
        if let Some(i) = self.icon.take() {
            i.destroy();
        }
        ACTIVE.with(|a| a.set(false));
    }
}

struct Session {
    conn: Connection,
    queue: EventQueue<State>,
    qh: QueueHandle<State>,
    state: State,
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    surface: WlSurface,
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    _seat: WlSeat,
    _pointer: WlPointer,
}

thread_local! {
    /// `None`: not tried yet. `Some(None)`: not available (X11, no data device…).
    static SESSION: RefCell<Option<Option<Session>>> = const { RefCell::new(None) };
    /// What the last drag offered, so a drop back onto our own window can be ignored.
    static LAST: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    /// A drag we started is still going on.
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
}

fn open(frame: &eframe::Frame) -> Option<Session> {
    let RawDisplayHandle::Wayland(d) = frame.display_handle().ok()?.as_raw() else { return None };
    let RawWindowHandle::Wayland(w) = frame.window_handle().ok()?.as_raw() else { return None };
    // SAFETY: both pointers come from the live window this frame belongs to; the display outlives
    // every frame of the app, and we only add our own objects and event queue to it.
    let backend = unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) };
    let conn = Connection::from_backend(backend);
    let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=7, ()).ok()?;
    let manager: WlDataDeviceManager = globals.bind(&qh, 1..=3, ()).ok()?;
    let compositor: Option<WlCompositor> = globals.bind(&qh, 1..=4, ()).ok();
    let shm: Option<WlShm> = globals.bind(&qh, 1..=1, ()).ok();
    let pointer = seat.get_pointer(&qh, ());
    let device = manager.get_data_device(&seat, &qh, ());
    // SAFETY: as above; this is the window's own wl_surface.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()) }.ok()?;
    let surface = WlSurface::from_id(&conn, id).ok()?;
    let _ = conn.flush();
    Some(Session { conn, queue, qh, state: State::default(), manager, device, surface, compositor, shm, _seat: seat, _pointer: pointer })
}

fn with_session<R>(frame: &eframe::Frame, f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    SESSION.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(open(frame));
        }
        slot.as_mut().and_then(|s| s.as_mut()).map(f)
    })
}

/// Call once per frame: picks up pointer presses and answers the drop target's data requests.
/// Returns whether a drag is in progress (keep frames coming until it ends).
pub fn pump(frame: &eframe::Frame) -> bool {
    with_session(frame, |s| {
        let _ = s.queue.dispatch_pending(&mut s.state);
        let _ = s.conn.flush();
        s.state.source.is_some()
    })
    .unwrap_or(false)
}

/// Whether a system drag can be started here.
pub fn available(frame: &eframe::Frame) -> bool {
    with_session(frame, |_| ()).is_some()
}

/// A drag we started is still under way (the pointer may be back over our own window).
pub fn active() -> bool {
    ACTIVE.with(Cell::get)
}

/// What the picture under the cursor shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    File,
    Folder,
    Archive,
}

fn look_of(p: &std::path::Path) -> Look {
    if p.is_dir() {
        Look::Folder
    } else if archivecraft_engine::model::format::looks_like_archive(&p.to_string_lossy()) {
        Look::Archive
    } else {
        Look::File
    }
}

/// ARGB8888 pixels (premultiplied) of the drag picture: one item, or a small stack for several.
pub fn icon_pixels(look: Look, count: usize) -> Vec<u32> {
    let n = ICON as usize;
    let mut px = vec![0u32; n * n];
    let argb = |a: u8, r: u8, g: u8, b: u8| -> u32 {
        let pm = |c: u8| (c as u32 * a as u32 / 255) as u8;
        u32::from_be_bytes([a, pm(r), pm(g), pm(b)])
    };
    let rect = |px: &mut Vec<u32>, x0: i32, y0: i32, x1: i32, y1: i32, c: u32| {
        for y in y0.max(0)..y1.min(ICON) {
            for x in x0.max(0)..x1.min(ICON) {
                px[(y * ICON + x) as usize] = c;
            }
        }
    };
    let alpha = 235;
    let copies = count.clamp(1, 3) as i32;
    for k in (0..copies).rev() {
        let (ox, oy) = (16 + k * 5, 12 + k * 5);
        match look {
            Look::File => {
                let (edge, paper, fold) = (argb(alpha, 0x7A, 0x86, 0x94), argb(alpha, 0xF7, 0xF7, 0xF5), argb(alpha, 0xD8, 0xDC, 0xE0));
                rect(&mut px, ox, oy, ox + 34, oy + 44, edge);
                rect(&mut px, ox + 2, oy + 2, ox + 32, oy + 42, paper);
                rect(&mut px, ox + 22, oy + 2, ox + 32, oy + 12, fold);
                for line in 0..4 {
                    rect(&mut px, ox + 7, oy + 18 + line * 6, ox + 27, oy + 20 + line * 6, edge);
                }
            }
            Look::Folder => {
                let (dark, body, light) = (argb(alpha, 0xB9, 0x7A, 0x1E), argb(alpha, 0xE2, 0xA2, 0x3B), argb(alpha, 0xF0, 0xBD, 0x5E));
                rect(&mut px, ox, oy + 4, ox + 18, oy + 10, dark);
                rect(&mut px, ox, oy + 8, ox + 44, oy + 40, body);
                rect(&mut px, ox + 2, oy + 16, ox + 42, oy + 38, light);
            }
            Look::Archive => {
                let (edge, body, lid, band) =
                    (argb(alpha, 0x6B, 0x45, 0x12), argb(alpha, 0xE2, 0xA2, 0x3B), argb(alpha, 0xB9, 0x7A, 0x1E), argb(alpha, 0x2C, 0x8C, 0x99));
                rect(&mut px, ox + 2, oy + 10, ox + 42, oy + 42, edge);
                rect(&mut px, ox + 4, oy + 12, ox + 40, oy + 40, body);
                rect(&mut px, ox, oy + 4, ox + 44, oy + 14, lid);
                rect(&mut px, ox + 18, oy + 4, ox + 26, oy + 40, band);
            }
        }
    }
    px
}

fn make_icon(s: &mut Session, paths: &[PathBuf]) -> Option<DragIcon> {
    let compositor = s.compositor.as_ref()?;
    let shm = s.shm.as_ref()?;
    let look = paths.first().map(|p| look_of(p)).unwrap_or(Look::File);
    let px = icon_pixels(look, paths.len());
    let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
    let mut file = tempfile::tempfile_in(std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)).ok()?;
    file.write_all(&bytes).ok()?;
    file.flush().ok()?;
    let pool = shm.create_pool(file.as_fd(), bytes.len() as i32, &s.qh, ());
    let buffer = pool.create_buffer(0, ICON, ICON, ICON * 4, wl_shm::Format::Argb8888, &s.qh, ());
    let surface = compositor.create_surface(&s.qh, ());
    surface.attach(Some(&buffer), 0, 0);
    surface.damage(0, 0, ICON, ICON);
    surface.commit();
    Some(DragIcon { surface, buffer, pool, _file: file })
}

/// Start a drag of `paths` (which must exist). Must run while the pointer button is still held.
pub fn start(frame: &eframe::Frame, paths: &[PathBuf]) -> Result<(), String> {
    with_session(frame, |s| {
        let _ = s.queue.dispatch_pending(&mut s.state);
        let serial = s.state.press_serial.ok_or("no pointer press to start from")?;
        s.state.end_drag();
        let source = s.manager.create_data_source(&s.qh, ());
        source.offer(URI_LIST.into());
        source.offer(PLAIN.into());
        if source.version() >= 3 {
            source.set_actions(DndAction::Copy);
        }
        s.state.uris = uri_list(paths).into_bytes();
        s.state.plain = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n").into_bytes();
        let icon = make_icon(s, paths);
        s.device.start_drag(Some(&source), &s.surface, icon.as_ref().map(|i| &i.surface), serial);
        s.state.source = Some(source);
        s.state.icon = icon;
        s.conn.flush().map_err(|e| e.to_string())?;
        LAST.with(|l| *l.borrow_mut() = paths.to_vec());
        ACTIVE.with(|a| a.set(true));
        Ok(())
    })
    .unwrap_or_else(|| Err("system drag is not available here (not a Wayland session)".into()))
}

/// Is this drop just our own drag coming back to our window?
pub fn is_own_drop(paths: &[PathBuf]) -> bool {
    LAST.with(|l| {
        let l = l.borrow();
        !paths.is_empty() && paths.iter().all(|p| l.contains(p))
    })
}

/// `file://` URIs, one per line, with everything but unreserved characters and `/` escaped.
pub fn uri_list(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for p in paths {
        out.push_str("file://");
        for b in p.as_os_str().as_encoded_bytes() {
            match *b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => out.push(*b as char),
                other => out.push_str(&format!("%{other:02X}")),
            }
        }
        out.push_str("\r\n");
    }
    out
}

macro_rules! ignore_events {
    ($($t:ty),* $(,)?) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}

ignore_events!(WlSeat, WlDataDeviceManager, WlDataOffer, WlCompositor, WlShm, WlShmPool, WlBuffer, WlSurface);

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlPointer, ()> for State {
    fn event(state: &mut Self, _: &WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } = event {
            state.press_serial = Some(serial);
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(_: &mut Self, _: &WlDataDevice, _: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}

    wayland_client::event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataSource, ()> for State {
    fn event(state: &mut Self, source: &WlDataSource, event: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                let data = if mime_type == URI_LIST { &state.uris } else { &state.plain };
                let mut file = std::fs::File::from(fd);
                let _ = file.write_all(data);
            }
            wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                if state.source.as_ref() == Some(source) {
                    state.end_drag();
                } else {
                    source.destroy();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uris_are_escaped() {
        let s = uri_list(&[PathBuf::from("/tmp/a b/ç.txt")]);
        assert_eq!(s, "file:///tmp/a%20b/%C3%A7.txt\r\n");
    }

    /// `cargo test -p archivecraft-ui-egui save_drag_pictures -- --ignored` writes them to look at.
    #[test]
    #[ignore]
    fn save_drag_pictures() {
        let n = ICON as u32;
        let mut row = image::RgbaImage::new(n * 4, n);
        for (i, (look, count)) in [(Look::File, 1), (Look::Folder, 1), (Look::Archive, 1), (Look::File, 3)].into_iter().enumerate() {
            for (j, p) in icon_pixels(look, count).into_iter().enumerate() {
                let [a, r, g, b] = p.to_be_bytes();
                row.put_pixel(i as u32 * n + j as u32 % n, j as u32 / n, image::Rgba([r, g, b, a]));
            }
        }
        row.save(std::env::temp_dir().join("archivecraft-drag-pictures.png")).unwrap();
    }

    #[test]
    fn drag_picture_has_content() {
        for look in [Look::File, Look::Folder, Look::Archive] {
            let one = icon_pixels(look, 1);
            let many = icon_pixels(look, 5);
            assert_eq!(one.len(), (ICON * ICON) as usize);
            let opaque = |v: &Vec<u32>| v.iter().filter(|p| **p >> 24 > 0).count();
            assert!(opaque(&one) > 500, "{look:?}");
            assert!(opaque(&many) > opaque(&one), "{look:?}");
        }
    }
}
