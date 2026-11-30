//! Help ▸ Check for updates: looks for a newer release, offers it, downloads it with a progress
//! bar in the background, installs it and starts the new version.

use super::Flow;
use crate::state::App;
use crate::{tf, tl};
use archivecraft_engine::update::{self, AfterInstall, Check, InstallKind, Latest, Progress};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

type Slot<T> = Arc<Mutex<Option<archivecraft_engine::Result<T>>>>;

enum Stage {
    Checking(Slot<Check>),
    UpToDate(String),
    Offer { current: String, latest: Latest, kind: InstallKind },
    Downloading { latest: Latest, kind: InstallKind, progress: Arc<Progress>, result: Slot<PathBuf> },
    Failed(String),
}

pub struct UpdateDialog {
    stage: Stage,
}

/// Runs `work` on its own thread and wakes the window when it is done.
fn spawn<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce() -> archivecraft_engine::Result<T> + Send + 'static) -> Slot<T> {
    let slot: Slot<T> = Arc::new(Mutex::new(None));
    let (out, ctx) = (slot.clone(), ctx.clone());
    std::thread::spawn(move || {
        let r = work();
        if let Ok(mut s) = out.lock() {
            *s = Some(r);
        }
        ctx.request_repaint();
    });
    slot
}

fn take<T>(slot: &Slot<T>) -> Option<archivecraft_engine::Result<T>> {
    slot.lock().ok().and_then(|mut s| s.take())
}

impl UpdateDialog {
    pub fn start(ctx: &egui::Context) -> Self {
        let current = update::current_version();
        UpdateDialog { stage: Stage::Checking(spawn(ctx, move || update::check(&current))) }
    }

    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> Flow {
        self.advance(app, ctx);
        let mut flow = Flow::Keep;
        let mut next = None;
        let closed = super::show_dialog(ctx, "ac-update", tl!("Updates"), [450.0, 200.0], false, None, |ui| {
            ui.set_width(ui.available_width().max(400.0));
            ui.heading(tl!("Updates"));
            ui.add_space(6.0);
            let btn = egui::vec2(88.0, 26.0);
            match &self.stage {
                Stage::Checking(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tl!("Looking for a newer version…"));
                    });
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(tl!("Cancel")).min_size(btn)).clicked() || super::escape(ui) {
                            flow = Flow::Close;
                        }
                    });
                }
                Stage::UpToDate(current) => {
                    ui.label(tf!("ArchiveCraft {v} is the newest version.", v = current));
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(tl!("OK")).min_size(btn)).clicked() || super::escape(ui) {
                            flow = Flow::Close;
                        }
                    });
                }
                Stage::Offer { current, latest, kind } => {
                    ui.label(egui::RichText::new(tf!("ArchiveCraft {new} is available.", new = latest.version)).strong());
                    ui.label(tf!("You have {v}.", v = current));
                    let asset = update::asset_for(kind, latest);
                    let can_install = kind.can_self_update() && asset.is_some();
                    ui.add_space(4.0);
                    if can_install {
                        let size = asset.map(|a| archivecraft_engine::model::util::human_size(a.size, false)).unwrap_or_default();
                        ui.label(egui::RichText::new(tf!("Download ({size}), install, and start ArchiveCraft again?", size = size)).weak());
                    } else {
                        ui.label(egui::RichText::new(tl!("This copy is updated by your system's package manager or the ArtCraft Launcher; the download page has the new version.")).weak());
                    }
                    let busy = app.job.is_some();
                    if can_install && busy {
                        ui.label(egui::RichText::new(tl!("Finish the running task first.")).weak());
                    }
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(tl!("Later")).min_size(btn)).clicked() || super::escape(ui) {
                            flow = Flow::Close;
                        }
                        if can_install {
                            if ui.add_enabled(!busy, egui::Button::new(tl!("Download and install")).min_size(egui::vec2(150.0, 26.0))).clicked()
                                && let Some(asset) = asset.cloned()
                            {
                                let progress = Arc::new(Progress::default());
                                let (p, l) = (progress.clone(), latest.clone());
                                let result = spawn(ctx, move || update::download(&l, &asset, &update::download_dir(), &p));
                                next = Some(Stage::Downloading { latest: latest.clone(), kind: kind.clone(), progress, result });
                            }
                        } else if ui.add(egui::Button::new(tl!("Open the download page")).min_size(egui::vec2(170.0, 26.0))).clicked() {
                            let _ = super::viewer::open_outside(std::path::Path::new(&latest.url), "");
                            flow = Flow::Close;
                        }
                    });
                }
                Stage::Downloading { latest, progress, .. } => {
                    let (done, total) = (progress.done.load(Ordering::Relaxed), progress.total.load(Ordering::Relaxed));
                    ui.label(tf!("Downloading ArchiveCraft {v}…", v = latest.version));
                    let fraction = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                    ui.add(egui::ProgressBar::new(fraction).show_percentage());
                    let human = |n| archivecraft_engine::model::util::human_size(n, false);
                    ui.label(egui::RichText::new(tf!("{a} of {b}", a = human(done), b = human(total))).weak());
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(tl!("Cancel")).min_size(btn)).clicked() || super::escape(ui) {
                            progress.cancel.store(true, Ordering::Relaxed);
                            flow = Flow::Close;
                        }
                    });
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                Stage::Failed(msg) => {
                    ui.add(egui::Label::new(tf!("The update did not work: {e}", e = msg)).wrap());
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(tl!("Close")).min_size(btn)).clicked() || super::escape(ui) {
                            flow = Flow::Close;
                        }
                    });
                }
            }
        });
        if let Some(s) = next {
            self.stage = s;
        }
        if closed { Flow::Close } else { flow }
    }

    /// Moves on when the background work of the current stage has finished.
    fn advance(&mut self, app: &mut App, ctx: &egui::Context) {
        match &self.stage {
            Stage::Checking(slot) => match take(slot) {
                Some(Ok(Check::UpToDate { current })) => self.stage = Stage::UpToDate(current),
                Some(Ok(Check::Newer { current, latest })) => self.stage = Stage::Offer { current, latest, kind: update::install_kind() },
                Some(Err(e)) => self.stage = Stage::Failed(e.to_string()),
                None => {}
            },
            Stage::Downloading { kind, result, .. } => match take(result) {
                Some(Ok(file)) => match update::install(kind, &file) {
                    Ok(after) => {
                        let started = match after {
                            AfterInstall::Relaunch(program) => update::relaunch(&program),
                            AfterInstall::Quit => Ok(()),
                        };
                        match started {
                            Ok(()) => {
                                let _ = app.prefs.flush();
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            Err(e) => self.stage = Stage::Failed(tf!("installed, but it could not be started again: {e}", e = e)),
                        }
                    }
                    Err(e) => self.stage = Stage::Failed(e.to_string()),
                },
                Some(Err(archivecraft_engine::Error::Cancelled)) => {}
                Some(Err(e)) => self.stage = Stage::Failed(e.to_string()),
                None => {}
            },
            _ => {}
        }
    }
}
