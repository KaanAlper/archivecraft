//! The windows the main window opens. Each one is taken out of `Open` while it is drawn, gets
//! the whole `App` to act on, and says whether it stays open.

pub mod add;
pub mod extract;
pub mod find;
pub mod info;
pub mod naming;
pub mod prefs;
pub mod progress;
pub mod tools;
pub mod viewer;
pub mod wizard;

use crate::state::App;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Keep,
    Close,
}

#[derive(Default)]
pub struct Open {
    pub add: Option<add::AddDialog>,
    pub extract: Option<extract::ExtractDialog>,
    pub info: Option<info::InfoDialog>,
    pub viewers: Vec<viewer::Viewer>,
    pub find: Option<find::FindDialog>,
    pub found: Option<find::FoundWindow>,
    pub wizard: Option<wizard::Wizard>,
    pub prefs: Option<prefs::PrefsDialog>,
    pub repair: Option<tools::RepairDialog>,
    pub convert: Option<tools::ConvertDialog>,
    pub recovery: Option<tools::RecoveryDialog>,
    pub bench: Option<tools::BenchWindow>,
    pub bookmarks: Option<tools::BookmarksWindow>,
    pub confirm: Option<tools::Confirm>,
    pub pattern: Option<tools::PatternPrompt>,
    pub name_prompt: Option<naming::NamePrompt>,
    pub offer: Option<naming::IntegrationOffer>,
    pub unlock: Option<progress::PasswordPrompt>,
    pub session_pw: Option<progress::PasswordPrompt>,
    pub message: Option<progress::MessageBox>,
    pub diags: Option<progress::DiagWindow>,
    pub last_diags: Option<progress::DiagWindow>,
}

impl Open {
    /// Windows that take the keyboard from the main list.
    pub fn any_modal(&self) -> bool {
        self.add.is_some()
            || self.extract.is_some()
            || self.confirm.is_some()
            || self.unlock.is_some()
            || self.session_pw.is_some()
            || self.message.is_some()
            || self.wizard.is_some()
            || self.prefs.is_some()
            || self.pattern.is_some()
            || self.name_prompt.is_some()
            || self.offer.is_some()
            || self.find.is_some()
            || self.repair.is_some()
            || self.convert.is_some()
            || self.recovery.is_some()
            || self.info.as_ref().is_some_and(|i| i.tab == 1)
    }

    /// Any dialog or message window currently visible on screen.
    pub fn any_open(&self) -> bool {
        self.any_modal()
            || self.info.is_some()
            || !self.viewers.is_empty()
            || self.found.is_some()
            || self.bench.is_some()
            || self.bookmarks.is_some()
            || self.diags.is_some()
    }
}

macro_rules! run {
    ($app:ident, $ctx:ident, $field:ident) => {
        if let Some(mut d) = $app.ui_state.$field.take() {
            if d.show($app, $ctx) == Flow::Keep && $app.ui_state.$field.is_none() {
                $app.ui_state.$field = Some(d);
            }
        }
    };
}

/// Draw every open window, then the job's progress on top.
pub fn show_all(app: &mut App, ctx: &egui::Context) {
    let mut viewers = std::mem::take(&mut app.ui_state.viewers);
    viewers.retain_mut(|v| v.show(app, ctx) == Flow::Keep);
    if !app.ui_state.viewers.is_empty() {
        viewers.extend(std::mem::take(&mut app.ui_state.viewers));
    }
    app.ui_state.viewers = viewers;
    run!(app, ctx, found);
    run!(app, ctx, info);
    run!(app, ctx, bench);
    run!(app, ctx, bookmarks);
    run!(app, ctx, find);
    run!(app, ctx, repair);
    run!(app, ctx, convert);
    run!(app, ctx, recovery);
    run!(app, ctx, add);
    run!(app, ctx, extract);
    run!(app, ctx, wizard);
    run!(app, ctx, prefs);
    run!(app, ctx, pattern);
    run!(app, ctx, name_prompt);
    run!(app, ctx, offer);
    run!(app, ctx, confirm);
    run!(app, ctx, unlock);
    run!(app, ctx, session_pw);
    progress::show_job(app, ctx);
    run!(app, ctx, diags);
    run!(app, ctx, message);
}

const STANDALONE: &str = "ac-standalone";
const STANDALONE_DRAWN: &str = "ac-standalone-drawn";
/// Smallest native window in standalone mode, so the questions a job can ask still fit.
const STANDALONE_MIN: egui::Vec2 = egui::vec2(460.0, 320.0);

/// Started from the file manager (`--add`, `--extract`, …): the app is only its dialog, so each
/// dialog is drawn as the native window itself rather than as a window floating inside one.
pub fn set_standalone(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STANDALONE), on));
}

pub fn standalone(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique(STANDALONE))).unwrap_or(false)
}

/// A dialog window in the app's style. In standalone mode it has no title bar or frame of its
/// own and sits at the top left; [`fit_standalone`] then sizes and names the native window after it.
pub fn window(ctx: &egui::Context, title: impl Into<egui::WidgetText>, id: &str) -> egui::Window<'static> {
    let title = title.into();
    let win_id = egui::Id::unique(id);
    if standalone(ctx) {
        let name = title.text().to_string();
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<(egui::Id, String)>>(egui::Id::unique(STANDALONE_DRAWN)).push((win_id, name)));
        let frame =
            egui::Frame::window(&ctx.global_style()).shadow(egui::Shadow::NONE).stroke(egui::Stroke::NONE).corner_radius(0.0).inner_margin(12.0);
        return egui::Window::new(title)
            .id(win_id)
            .title_bar(false)
            .collapsible(false)
            .movable(false)
            .resizable(false)
            .anchor(egui::Align2::LEFT_TOP, egui::Vec2::ZERO)
            .frame(frame);
    }
    egui::Window::new(title).id(win_id).collapsible(false).resizable(true).pivot(egui::Align2::CENTER_CENTER).default_pos(egui::pos2(480.0, 330.0))
}

/// Standalone mode, after every window has been drawn this frame: give the native window the
/// title of the front dialog and resize it to that dialog. Returns the title, if any was drawn.
pub fn fit_standalone(ctx: &egui::Context) -> Option<String> {
    let drawn: Vec<(egui::Id, String)> = ctx.data_mut(|d| d.remove_temp(egui::Id::unique(STANDALONE_DRAWN))).unwrap_or_default();
    let (id, title) = drawn.last()?.clone();
    ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
    if let Some(rect) = ctx.memory(|m| m.area_rect(id)) {
        let want = rect.size().max(STANDALONE_MIN).ceil();
        let have = ctx.content_rect().size();
        // A dialog takes a few frames to lay itself out; fit only once its size has settled.
        let (seen_id, steady_id) = (egui::Id::unique("ac-standalone-seen"), egui::Id::unique("ac-standalone-steady"));
        let steady = ctx.data_mut(|d| {
            let same = d.get_temp::<egui::Vec2>(seen_id) == Some(want);
            d.insert_temp(seen_id, want);
            let n = if same { d.get_temp::<u32>(steady_id).unwrap_or(0) + 1 } else { 0 };
            d.insert_temp(steady_id, n);
            n
        });
        let sent_id = egui::Id::unique("ac-standalone-size");
        if steady >= 2 && (want - have).abs().max_elem() > 1.0 && ctx.data(|d| d.get_temp::<egui::Vec2>(sent_id)) != Some(want) {
            // The window is fixed-size (min = max), and some compositors (Hyprland) resize such a
            // window only by its limits. Move them in an order that keeps min <= max at each step.
            ctx.data_mut(|d| d.insert_temp(sent_id, want));
            ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(want.max(have)));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(want));
            ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(want));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
        }
    }
    Some(title)
}

/// A row of tabs; returns the chosen index.
pub fn tabs(ui: &mut egui::Ui, current: &mut usize, labels: &[String]) {
    ui.horizontal(|ui| {
        for (i, l) in labels.iter().enumerate() {
            ui.selectable_value(current, i, l.as_str());
        }
    });
    ui.separator();
}

/// A titled group box.
pub fn group<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::group(ui.style())
        .show(ui, |ui| {
            ui.label(egui::RichText::new(title).strong());
            ui.add_space(2.0);
            add(ui)
        })
        .inner
}

/// OK / Cancel buttons at the bottom right; returns (ok, cancel).
pub fn ok_cancel(ui: &mut egui::Ui, ok_label: &str, ok_enabled: bool) -> (bool, bool) {
    let mut out = (false, false);
    let btn_size = egui::vec2(88.0, 26.0);
    ui.separator();
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        out.1 = ui.add(egui::Button::new(crate::tl!("Cancel")).min_size(btn_size)).clicked();
        out.0 = ui.add_enabled(ok_enabled, egui::Button::new(ok_label).min_size(btn_size)).clicked();
    });
    out
}

/// Single-line text edit filling the remaining width to the left of `right_controls`.
/// Controls are added right-to-left (rightmost first) so the row never overflows `available_width`.
pub fn text_row(ui: &mut egui::Ui, text: &mut String, hint: Option<&str>, right_controls: impl FnOnce(&mut egui::Ui, &str)) -> egui::Response {
    let row_size = egui::vec2(ui.available_width().max(0.0), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(row_size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        right_controls(ui, text.as_str());
        let mut edit = egui::TextEdit::singleline(text).desired_width(ui.available_width().max(0.0));
        if let Some(h) = hint {
            edit = edit.hint_text(h);
        }
        ui.add(edit)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Launch;
    use std::path::PathBuf;

    fn run_dialog_frames<F: FnMut(&mut App, &egui::Context)>(name: &str, id_str: &str, mut draw: F) -> Option<String> {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Launch::default());
        let id = egui::Id::unique(id_str);
        let mut sizes = Vec::new();
        for _ in 0..10 {
            let input =
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                draw(&mut app, &ctx);
            });
            out.textures_delta.clear();
            let sz = ctx.memory(|m| m.area_rect(id)).map(|r| r.size());
            sizes.push(sz);
        }
        if let (Some(Some(f)), Some(Some(l))) = (sizes.get(2), sizes.last())
            && ((l.x - f.x).abs() >= 2.0 || (l.y - f.y).abs() >= 2.0)
        {
            return Some(format!("{name} grew! frame2={f:?} frame9={l:?}"));
        }
        None
    }

    #[test]
    fn windows_do_not_grow_unbounded() {
        let mut failures = Vec::new();
        for tab in 0..5 {
            let name = format!("add-tab-{tab}");
            if let Some(e) = run_dialog_frames(&name, "ac-add", |app, ctx| {
                let mut d = add::AddDialog::new(app, vec![PathBuf::from("/tmp/a.txt")]);
                d.tab = tab;
                d.show(app, ctx);
            }) {
                failures.push(e);
            }
        }
        for tab in 0..3 {
            let name = format!("extract-tab-{tab}");
            if let Some(e) = run_dialog_frames(&name, "ac-extract", |app, ctx| {
                let mut d = extract::ExtractDialog::new(app, vec![PathBuf::from("/tmp/a.zip")], vec![], String::new());
                d.tab = tab;
                d.show(app, ctx);
            }) {
                failures.push(e);
            }
        }
        if let Some(e) = run_dialog_frames("find", "ac-find", |app, ctx| {
            let mut d = find::FindDialog::new(PathBuf::from("/tmp"));
            d.show(app, ctx);
        }) {
            failures.push(e);
        }
        if let Some(e) = run_dialog_frames("found", "ac-found", |app, ctx| {
            let mut d = find::FoundWindow { hits: vec![], selected: None };
            d.show(app, ctx);
        }) {
            failures.push(e);
        }
        if let Some(e) = run_dialog_frames("repair", "ac-repair", |app, ctx| {
            let mut d = tools::RepairDialog::new(PathBuf::from("/tmp/a.zip"));
            d.show(app, ctx);
        }) {
            failures.push(e);
        }
        if let Some(e) = run_dialog_frames("convert", "ac-convert", |app, ctx| {
            let mut d = tools::ConvertDialog::new(vec![PathBuf::from("/tmp/a.zip")], PathBuf::from("/tmp"));
            d.show(app, ctx);
        }) {
            failures.push(e);
        }
        if let Some(e) = run_dialog_frames("bench", "ac-bench", |app, ctx| {
            let mut d = tools::BenchWindow::default();
            d.show(app, ctx);
        }) {
            failures.push(e);
        }
        if let Some(e) = run_dialog_frames("bookmarks", "ac-bookmarks", |app, ctx| {
            let mut d = tools::BookmarksWindow::default();
            d.show(app, ctx);
        }) {
            failures.push(e);
        }
        if let Some(e) = run_dialog_frames("viewer", "ac-viewer", |app, ctx| {
            let mut d = viewer::Viewer::new(ctx, "test.txt".into(), b"hello world\nline2\n".to_vec(), app.prefs.get().viewer.clone(), false);
            d.show(app, ctx);
        }) {
            failures.push(e);
        }
        for page in 0..8 {
            let name = format!("prefs-page-{page}");
            if let Some(e) = run_dialog_frames(&name, "ac-prefs", |app, ctx| {
                let mut d = prefs::PrefsDialog::new(app);
                d.page = page;
                d.show(app, ctx);
            }) {
                failures.push(e);
            }
        }
        if let Some(e) = run_dialog_frames("wizard", "ac-wizard", |app, ctx| {
            let mut d = wizard::Wizard::default();
            d.show(app, ctx);
        }) {
            failures.push(e);
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn standalone_dialog_is_the_window_itself() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Launch::default());
        set_standalone(&ctx, true);
        let id = egui::Id::unique("ac-add");
        let mut title = None;
        let mut commands = Vec::new();
        for _ in 0..5 {
            let input =
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                let mut d = add::AddDialog::new(&app, vec![PathBuf::from("/tmp/a.txt")]);
                d.show(&mut app, &ctx);
                title = fit_standalone(&ctx);
            });
            out.textures_delta.clear();
            for vp in out.viewport_output.values() {
                commands.extend(vp.commands.iter().cloned());
            }
        }
        // Pinned to the top left corner of the native window, not floating in the middle of it.
        let rect = ctx.memory(|m| m.area_rect(id)).expect("the dialog was drawn");
        assert_eq!(rect.min, egui::Pos2::ZERO);
        // The native window carries the dialog's title and is resized to the dialog.
        let title = title.expect("a standalone dialog names the window");
        assert!(!title.is_empty());
        assert!(commands.iter().any(|c| matches!(c, egui::ViewportCommand::Title(t) if *t == title)));
        assert!(commands.iter().any(|c| matches!(c, egui::ViewportCommand::InnerSize(_))));
    }
}
