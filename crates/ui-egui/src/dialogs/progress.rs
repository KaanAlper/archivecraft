//! One progress window for every job (packing, checking, unpacking…), the "file already there"
//! question shown over it, password prompts, the problems list and short messages.

use super::{Flow, ok_cancel};
use crate::state::App;
use crate::{icons, tf, tl};
use archivecraft_engine::model::util::{format_time, group_digits, human_size};
use archivecraft_engine::model::{Answer, Ctl, Diag, Question, Severity};
use std::path::PathBuf;

fn hms(secs: u64) -> String {
    format!("{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
}

/// Custom progress bar without egui's trailing spinner:
/// - Keeps the percentage label centered on the filled blue bar (clamped inside the track).
/// - Adds a very subtle, calm Knight Rider highlight sweep while active.
fn draw_progress_bar(ui: &mut egui::Ui, frac: Option<f32>, active: bool) {
    let height = 20.0;
    let width = ui.available_width().max(80.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let rounding = egui::CornerRadius::same((height * 0.5) as u8);
    let painter = ui.painter();
    let visuals = ui.visuals();

    // Track background + subtle border.
    painter.rect(rect, rounding, visuals.extreme_bg_color, visuals.widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);

    let fill_color = visuals.selection.bg_fill;
    let t = ui.input(|i| i.time) as f32;
    // Smooth ping-pong 0..1..0 with a calm ~4.2s full cycle.
    let sweep = 0.5 - 0.5 * (t * 1.5).cos();

    match frac {
        Some(raw) => {
            let f = raw.clamp(0.0, 1.0);
            let fill_w = rect.width() * f;
            let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_w, rect.height()));

            if fill_w > 0.5 {
                painter.rect_filled(fill_rect, rounding, fill_color);

                // Subtle Knight Rider glow inside the blue fill.
                if active && fill_w >= 28.0 {
                    let clip = painter.with_clip_rect(fill_rect);
                    let glow_w = (fill_w * 0.32).clamp(24.0, 96.0);
                    let travel = (fill_w - glow_w).max(0.0);
                    let gx = fill_rect.left() + travel * sweep;
                    // Layered translucent bands for a soft, non-eye-straining sheen.
                    const STEPS: usize = 5;
                    for s in 0..STEPS {
                        let frac_inset = s as f32 / (STEPS as f32 * 2.2);
                        let bx = gx + glow_w * frac_inset;
                        let bw = (glow_w * (1.0 - 2.0 * frac_inset)).max(2.0);
                        let band = egui::Rect::from_min_size(egui::pos2(bx, fill_rect.top()), egui::vec2(bw, fill_rect.height()));
                        let alpha = 5u8; // 5 layers * 5 ≈ 25/255 peak alpha
                        clip.rect_filled(band, rounding, egui::Color32::from_white_alpha(alpha));
                    }
                    ui.ctx().request_repaint();
                }
            }

            // Percentage text centered on the blue bar, clamped within track padding.
            let pct_text = format!("{}%", (f * 100.0).floor() as u32);
            let font_id = egui::TextStyle::Body.resolve(ui.style());
            let galley = painter.layout_no_wrap(pct_text, font_id, visuals.strong_text_color());
            let half_w = galley.size().x * 0.5;
            let pad = 8.0;
            let min_cx = rect.left() + pad + half_w;
            let max_cx = (rect.right() - pad - half_w).max(min_cx);
            let cx = fill_rect.center().x.clamp(min_cx, max_cx);
            let text_pos = egui::pos2(cx - half_w, rect.center().y - galley.size().y * 0.5);
            painter.galley(text_pos, galley, visuals.strong_text_color());
        }
        None => {
            // Indeterminate: gentle Knight Rider bar gliding across the track.
            let seg_w = (rect.width() * 0.28).clamp(48.0, 120.0);
            let travel = (rect.width() - seg_w).max(0.0);
            let x = rect.left() + travel * if active { sweep } else { 0.5 };
            let seg = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(seg_w, rect.height()));
            let clip = painter.with_clip_rect(rect);
            clip.rect_filled(seg, rounding, fill_color.linear_multiply(0.85));
            if active {
                ui.ctx().request_repaint();
            }
        }
    }
}

/// Button with a crisp vector chevron instead of Unicode triangles (which can render as tofu).
fn details_button(ui: &mut egui::Ui, expanded: bool) -> egui::Response {
    let text = tl!("Details");
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_galley = ui.painter().layout_no_wrap(text, font_id, ui.visuals().text_color());
    let pad_x = 10.0;
    let gap = 6.0;
    let chevron_w = 8.0;
    let desired = egui::vec2(pad_x * 2.0 + text_galley.size().x + gap + chevron_w, 26.0);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let painter = ui.painter();
        painter.rect(rect, visuals.corner_radius, visuals.weak_bg_fill, visuals.bg_stroke, egui::StrokeKind::Inside);

        let text_pos = egui::pos2(rect.left() + pad_x, rect.center().y - text_galley.size().y * 0.5);
        painter.galley(text_pos, text_galley, visuals.text_color());

        // Crisp vector chevron pointing up (expanded) or down (collapsed).
        let cx = rect.right() - pad_x - chevron_w * 0.5;
        let cy = rect.center().y;
        let dx = 3.5;
        let dy = 2.0;
        let stroke = egui::Stroke::new(1.5, visuals.text_color());
        let (p0, p1, p2) = if expanded {
            (egui::pos2(cx - dx, cy + dy), egui::pos2(cx, cy - dy), egui::pos2(cx + dx, cy + dy))
        } else {
            (egui::pos2(cx - dx, cy - dy), egui::pos2(cx, cy + dy), egui::pos2(cx + dx, cy - dy))
        };
        painter.line_segment([p0, p1], stroke);
        painter.line_segment([p1, p2], stroke);
    }
    response
}

pub fn show_job(app: &mut App, ctx: &egui::Context) {
    let Some(job) = &mut app.job else { return };
    if job.kind == crate::jobs::JobKind::Open {
        let p = job.ctl.progress.lock().map(|p| p.clone()).unwrap_or_default();
        let mut cancel = false;
        let closed = super::show_dialog(ctx, "ac-progress", job.title.clone(), [390.0, 150.0], false, None, |ui| {
            ui.set_width(ui.available_width().max(350.0));
            if !p.archive.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(&p.archive).weak()).truncate());
            }
            let status = if p.stage.is_empty() { tl!("Opening…") } else { p.stage.clone() };
            ui.label(status);
            if !p.current.is_empty() {
                ui.add(egui::Label::new(&p.current).truncate());
            }
            ui.add_space(4.0);
            let known_total = p.total_bytes > 0 || p.item_total > 0;
            let frac = if known_total { Some(if p.total_bytes > 0 { p.fraction() } else { p.item_fraction() }) } else { None };
            draw_progress_bar(ui, frac, true);
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_sized([88.0, 26.0], egui::Button::new(tl!("Cancel"))).clicked() {
                    cancel = true;
                }
            });
            if job.asking.is_none() && super::escape(ui) {
                cancel = true;
            }
        });
        if closed {
            cancel = true;
        }
        if cancel {
            job.ctl.cancel();
            job.answer(Answer::Cancel);
            app.job = None;
            app.note(tl!("Opening cancelled."));
            return;
        }
    } else if !job.background {
        let p = job.ctl.progress.lock().map(|p| p.clone()).unwrap_or_default();
        let paused = job.ctl.is_paused();
        let cancelling = job.ctl.is_cancelled();
        let is_standalone = super::standalone(ctx);
        let mut cancel = false;
        let mut pause = None;
        let mut background = false;
        let elapsed_secs = job.ctl.started.elapsed().as_secs_f64();
        let speed_bps = if p.done_bytes > 0 && elapsed_secs >= 0.2 { Some(p.done_bytes as f64 / elapsed_secs) } else { None };
        let remaining_secs = match speed_bps {
            Some(bps) if bps > 1.0 && p.total_bytes > p.done_bytes => Some(((p.total_bytes - p.done_bytes) as f64 / bps).ceil() as u64),
            _ => None,
        };
        let extra_row = p.running_ratio().is_some();
        let want_h = if job.show_details { 365.0 } else { 205.0 } + if extra_row { 24.0 } else { 0.0 };
        let closed = super::show_dialog(ctx, "ac-progress", job.title.clone(), [480.0, want_h], false, None, |ui| {
            ui.set_width(ui.available_width().max(430.0));
            egui::Grid::new("ac-prog-stats").num_columns(4).spacing([16.0, 4.0]).min_col_width(80.0).show(ui, |ui| {
                ui.label(egui::RichText::new(tl!("Elapsed time:")).weak());
                ui.label(hms(elapsed_secs as u64));
                ui.label(egui::RichText::new(tl!("Total size:")).weak());
                ui.label(if p.total_bytes > 0 { human_size(p.total_bytes, false) } else { "—".into() });
                ui.end_row();

                ui.label(egui::RichText::new(tl!("Remaining time:")).weak());
                ui.label(remaining_secs.map(hms).unwrap_or_else(|| "—".into()));
                ui.label(egui::RichText::new(tl!("Speed:")).weak());
                ui.label(speed_bps.map(|bps| format!("{}/s", human_size(bps as u64, false))).unwrap_or_else(|| "—".into()));
                ui.end_row();

                ui.label(egui::RichText::new(tl!("Files:")).weak());
                ui.label(if p.total_items > 0 { format!("{} / {}", p.done_items, p.total_items) } else { p.done_items.to_string() });
                ui.label(egui::RichText::new(tl!("Processed:")).weak());
                ui.label(human_size(p.done_bytes, false));
                ui.end_row();

                if let Some(r) = p.running_ratio() {
                    ui.label(egui::RichText::new(tl!("Compression ratio:")).weak());
                    ui.label(format!("{r}%"));
                    ui.label(egui::RichText::new(tl!("Compressed size:")).weak());
                    ui.label(human_size(p.out_bytes, false));
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            let status_line = if cancelling {
                tl!("Cancelling…")
            } else if paused {
                tl!("Paused")
            } else if !p.current.is_empty() {
                p.current.clone()
            } else if !p.stage.is_empty() {
                format!("{}…", p.stage)
            } else {
                p.archive.clone()
            };
            ui.add(egui::Label::new(status_line).truncate());
            ui.add_space(4.0);
            let known_total = p.total_bytes > 0 || p.total_items > 0;
            draw_progress_bar(ui, known_total.then(|| p.fraction()), !paused && !cancelling);
            if job.show_details {
                ui.add_space(6.0);
                let diags = job.ctl.diags.lock().map(|d| d.clone()).unwrap_or_default();
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().max_height(140.0).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                        if !p.archive.is_empty() {
                            ui.label(egui::RichText::new(&p.archive).monospace().strong());
                        }
                        if !p.stage.is_empty() {
                            ui.label(egui::RichText::new(format!("{}...", p.stage)).monospace());
                        }
                        if !p.current.is_empty() {
                            ui.label(egui::RichText::new(format!("---> {}", p.current)).monospace().weak());
                        }
                        for d in &diags {
                            let prefix = match d.severity {
                                Severity::Info => "   ",
                                Severity::Warning => " ! ",
                                Severity::Error => " × ",
                            };
                            let line =
                                if d.archive.is_empty() { format!("{prefix}{}", d.message) } else { format!("{prefix}{}: {}", d.archive, d.message) };
                            let rt = egui::RichText::new(line).monospace();
                            let rt = match d.severity {
                                Severity::Error => rt.color(icons::RED),
                                Severity::Warning => rt.color(icons::AMBER_DARK),
                                Severity::Info => rt,
                            };
                            ui.label(rt);
                        }
                    });
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if !is_standalone && ui.add_sized([92.0, 26.0], egui::Button::new(tl!("Background"))).clicked() {
                    background = true;
                }
                if ui
                    .add_enabled(!cancelling, egui::Button::new(if paused { tl!("Resume") } else { tl!("Pause") }).min_size(egui::vec2(76.0, 26.0)))
                    .clicked()
                {
                    pause = Some(!paused);
                }
                if ui
                    .add_enabled(
                        !cancelling,
                        egui::Button::new(if cancelling { tl!("Cancelling…") } else { tl!("Cancel") }).min_size(egui::vec2(84.0, 26.0)),
                    )
                    .clicked()
                {
                    cancel = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if details_button(ui, job.show_details).clicked() {
                        job.show_details = !job.show_details;
                        let new_h = if job.show_details { 365.0 } else { 205.0 } + if extra_row { 24.0 } else { 0.0 };
                        if ui.ctx().viewport_id() != egui::ViewportId::ROOT {
                            let have = ui.ctx().content_rect().size();
                            let want = egui::vec2(480.0, new_h);
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(want.max(have)));
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::MinInnerSize(want));
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(want));
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
                        }
                    }
                });
            });
            if !cancelling && job.asking.is_none() && super::escape(ui) {
                cancel = true;
            }
        });
        if closed {
            cancel = true;
        }
        if let Some(pz) = pause {
            job.ctl.set_paused(pz);
        }
        if cancel {
            job.ctl.cancel();
            job.answer(Answer::Cancel);
        }
        if background {
            job.background = true;
        }
    }
    let Some((q, _)) = &job.asking else { return };
    let q = q.clone();
    let mut answer: Option<Answer> = None;
    match q {
        Question::Replace { path, old_size, old_time, new_size, new_time } => {
            let closed = super::show_dialog(ctx, "ac-replace", tl!("This file is already there"), [460.0, 230.0], false, None, |ui| {
                ui.set_width(ui.available_width().max(420.0));
                ui.heading(tl!("This file is already there"));
                ui.add(egui::Label::new(egui::RichText::new(&path).monospace()).wrap());
                ui.add_space(6.0);
                ui.columns(2, |c| {
                    for (i, (title, size, time)) in
                        [(tl!("Already there"), old_size, old_time), (tl!("From the archive"), Some(new_size), new_time)].into_iter().enumerate()
                    {
                        egui::Frame::group(c[i].style()).show(&mut c[i], |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                icons::show(ui, icons::Icon::File, 28.0);
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new(title).strong());
                                    ui.label(tf!("{n} bytes", n = size.map(group_digits).unwrap_or_default()));
                                    ui.label(tf!("changed {t}", t = format_time(time, true)));
                                });
                            });
                        });
                    }
                });
                ui.add_space(6.0);
                egui::Grid::new("ac-replace-btns").num_columns(4).show(ui, |ui| {
                    let mut b = |ui: &mut egui::Ui, l: String, a: Answer| {
                        if ui.add_sized([100.0, 24.0], egui::Button::new(l)).clicked() {
                            answer = Some(a);
                        }
                    };
                    b(ui, tl!("Replace"), Answer::Yes);
                    b(ui, tl!("Replace all"), Answer::YesToAll);
                    b(ui, tl!("Keep both"), Answer::Rename);
                    b(ui, tl!("Keep both, all"), Answer::RenameAll);
                    ui.end_row();
                    b(ui, tl!("Skip"), Answer::No);
                    b(ui, tl!("Skip all"), Answer::NoToAll);
                    b(ui, tl!("Stop"), Answer::Cancel);
                    ui.end_row();
                });
                // Escape stops the whole task, never silently skips or replaces a file.
                if super::escape(ui) {
                    answer = Some(Answer::Cancel);
                }
            });
            if closed {
                answer = Some(Answer::Cancel);
            }
        }
        Question::Password { archive, item, wrong } => {
            let prompt = app.ui_state.unlock.get_or_insert_with(|| PasswordPrompt::new(archive.clone(), item.clone(), wrong, None).for_job());
            let _ = prompt;
        }
    }
    if let Some(a) = answer
        && let Some(j) = &mut app.job
    {
        if a == Answer::Cancel {
            j.ctl.cancel();
        }
        j.answer(a);
    }
}

/// Asks for a password: for a running job, to open an archive with locked names, to look at a
/// locked item, or to set the session password.
pub struct PasswordPrompt {
    archive: String,
    item: String,
    wrong: bool,
    text: String,
    show: bool,
    remember: bool,
    open_after: Option<PathBuf>,
    job: bool,
}

impl PasswordPrompt {
    pub fn new(archive: String, item: String, wrong: bool, open_after: Option<PathBuf>) -> Self {
        PasswordPrompt { archive, item, wrong, text: String::new(), show: false, remember: true, open_after, job: false }
    }
    fn for_job(mut self) -> Self {
        self.job = true;
        self
    }

    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> Flow {
        let mut result: Option<Option<String>> = None;
        let title = if self.archive.is_empty() { tl!("Password for this session") } else { tl!("This is locked") };
        let id = if self.job { "ac-pw-job" } else { "ac-pw" };
        let closed = super::show_dialog(ctx, id, title, [390.0, 210.0], false, None, |ui| {
            ui.set_width(ui.available_width().max(350.0));
            if self.archive.is_empty() {
                ui.heading(tl!("Password for this session"));
                ui.label(tl!("Tried first on every locked archive until ArchiveCraft closes. It is never saved to disk."));
            } else {
                ui.heading(tl!("This is locked"));
                if self.item.is_empty() {
                    ui.label(tf!("Enter the password for {a}", a = self.archive));
                } else {
                    ui.label(tf!("Enter the password for \"{i}\" in {a}", i = self.item, a = self.archive));
                }
            }
            if self.wrong {
                ui.colored_label(icons::RED, tl!("That password did not work. Try again."));
            }
            let r = ui.add(egui::TextEdit::singleline(&mut self.text).password(!self.show).desired_width(f32::INFINITY));
            r.request_focus();
            ui.checkbox(&mut self.show, tl!("Show the password"));
            if !self.archive.is_empty() {
                ui.checkbox(&mut self.remember, tl!("Use it for other archives until I close ArchiveCraft"));
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let (ok, cancel) = ok_cancel(ui, &tl!("OK"), !self.text.is_empty());
            if (ok || enter) && !self.text.is_empty() {
                result = Some(Some(self.text.clone()));
            } else if cancel {
                result = Some(None);
            }
        });
        if closed && result.is_none() {
            result = Some(None);
        }
        let Some(res) = result else { return Flow::Keep };
        if self.job
            && let Some(j) = &mut app.job
        {
            j.answer(match &res {
                Some(p) => Answer::Password(p.clone()),
                None => Answer::Cancel,
            });
        }
        if let Some(p) = res {
            if self.remember || self.archive.is_empty() {
                app.session_password = Some(p.clone());
            }
            if let Some(path) = self.open_after.take() {
                app.open_archive_with(path, Some(p.clone()));
            }
        }
        Flow::Close
    }
}

/// The list of problems a job found: one window instead of many pop-ups.
#[derive(Clone)]
pub struct DiagWindow {
    title: String,
    items: Vec<Diag>,
}

impl DiagWindow {
    pub fn from_ctl(ctl: &Ctl, title: String) -> Self {
        DiagWindow { title, items: ctl.diags.lock().map(|d| d.clone()).unwrap_or_default() }
    }

    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> Flow {
        let mut flow = Flow::Keep;
        let mut open = true;
        super::show_dialog(ctx, "ac-diags", self.title.clone(), [580.0, 340.0], false, Some(&mut open), |ui| {
            egui_extras::TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .max_scroll_height(260.0)
                .column(egui_extras::Column::initial(330.0).clip(true))
                .column(egui_extras::Column::remainder().clip(true))
                .header(20.0, |mut h| {
                    h.col(|ui| {
                        ui.strong(tl!("What happened"));
                    });
                    h.col(|ui| {
                        ui.strong(tl!("Archive"));
                    });
                })
                .body(|body| {
                    body.rows(20.0, self.items.len(), |mut r| {
                        let d = &self.items[r.index()];
                        r.col(|ui| {
                            let (c, s) = match d.severity {
                                Severity::Info => (icons::SKY, "i"),
                                Severity::Warning => (icons::AMBER_DARK, "!"),
                                Severity::Error => (icons::RED, "×"),
                            };
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 7.5, c);
                            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, s, egui::FontId::proportional(11.0), egui::Color32::WHITE);
                            ui.add(egui::Label::new(&d.message).truncate()).on_hover_text(&d.message);
                        });
                        r.col(|ui| {
                            ui.add(egui::Label::new(&d.archive).truncate());
                        });
                    });
                });
            ui.separator();
            ui.horizontal(|ui| {
                let errors = self.items.iter().filter(|d| d.severity == Severity::Error).count();
                ui.label(tf!("{e} problem(s), {n} note(s) in total", e = errors, n = self.items.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tl!("Close")).clicked() || super::escape(ui) {
                        flow = Flow::Close;
                    }
                    if ui.button(tl!("Copy all")).clicked() {
                        let text =
                            self.items.iter().map(|d| format!("{:?}\t{}\t{}", d.severity, d.message, d.archive)).collect::<Vec<_>>().join("\n");
                        ui.ctx().copy_text(text);
                    }
                    if let Some(j) = &app.job
                        && ui.button(tl!("Stop the task")).clicked()
                    {
                        j.ctl.cancel();
                    }
                });
            });
        });
        if !open { Flow::Close } else { flow }
    }
}

/// A short message with one button.
pub struct MessageBox {
    text: String,
}

impl MessageBox {
    pub fn info(text: String) -> Self {
        MessageBox { text }
    }

    pub fn show(&mut self, _app: &mut App, ctx: &egui::Context) -> Flow {
        let mut flow = Flow::Keep;
        let closed = super::show_dialog(ctx, "ac-msg", tl!("ArchiveCraft"), [440.0, 150.0], false, None, |ui| {
            ui.set_max_width(ui.available_width().max(380.0));
            ui.horizontal(|ui| {
                icons::show(ui, icons::Icon::Info, 30.0);
                ui.add(egui::Label::new(&self.text).wrap());
            });
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tl!("OK")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) || super::escape(ui) {
                    flow = Flow::Close;
                }
            });
        });
        if closed { Flow::Close } else { flow }
    }
}
