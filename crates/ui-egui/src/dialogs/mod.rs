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
pub mod update;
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
    pub update: Option<update::UpdateDialog>,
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
            || self.update.is_some()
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
    run!(app, ctx, update);
}

const STANDALONE: &str = "ac-standalone";
const STANDALONE_DRAWN: &str = "ac-standalone-drawn";
/// Smallest native window in standalone mode, so compact progress popups fit tightly.
const STANDALONE_MIN: egui::Vec2 = egui::vec2(440.0, 195.0);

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

/// Show a dialog in its own native OS window (freely movable outside the main ArchiveCraft window)
/// when running normally on desktop. Falls back to an embedded egui window in standalone mode
/// (where the app itself is already the dialog window) and in headless unit tests.
///
/// Returns `true` if the user clicked the native window's close (X) button.
pub fn show_dialog(
    ctx: &egui::Context,
    id: &str,
    title: impl Into<String>,
    default_size: [f32; 2],
    resizable: bool,
    open: Option<&mut bool>,
    mut add_contents: impl FnMut(&mut egui::Ui),
) -> bool {
    let title = title.into();
    if standalone(ctx) || ctx.embed_viewports() {
        if let Some(o) = open {
            window(ctx, title, id).resizable(resizable).default_size(default_size).open(o).show(ctx, |ui| add_contents(ui));
        } else if standalone(ctx) {
            window(ctx, title, id).resizable(resizable).default_size(default_size).show(ctx, |ui| add_contents(ui));
        } else {
            egui::Modal::new(egui::Id::unique(id)).show(ctx, |ui| add_contents(ui));
        }
        return false;
    }

    let vp_id = egui::ViewportId::from_hash_of(("ac-vp", id));
    let mut builder = egui::ViewportBuilder::default()
        .with_title(title.clone())
        .with_app_id("archivecraft")
        .with_inner_size(default_size)
        .with_resizable(resizable);
    if resizable {
        builder = builder.with_min_inner_size([default_size[0].min(320.0), default_size[1].min(140.0)]);
    } else {
        // Fixed-size dialogs float automatically on tiling compositors (Hyprland, Sway, etc.).
        builder = builder.with_min_inner_size(default_size).with_max_inner_size(default_size);
    }

    let mut open = open;
    let mut close_clicked = false;
    ctx.show_viewport_immediate(vp_id, builder, |ui, _class| {
        let vctx = ui.ctx().clone();
        if vctx.input(|i| i.viewport().close_requested()) {
            close_clicked = true;
            if let Some(o) = open.as_deref_mut() {
                *o = false;
            }
        }
        let frame = egui::Frame::central_panel(&vctx.global_style()).inner_margin(12.0);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            add_contents(ui);
        });
    });
    close_clicked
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

/// Escape pressed for the dialog drawn in `ui`. Only the front-most modal takes it, or, with no
/// modal open, the front-most window; and not while a drop-down or menu is open, which Escape
/// closes first. The key is consumed, so one press closes one dialog.
pub fn escape(ui: &egui::Ui) -> bool {
    let ctx = ui.ctx();
    let me = ui.layer_id();
    let front = if ctx.viewport_id() != egui::ViewportId::ROOT {
        match ctx.memory(|m| m.top_modal_layer()) {
            Some(top) => top == me,
            None => true,
        }
    } else {
        match ctx.memory(|m| m.top_modal_layer()) {
            Some(top) => top == me,
            None => ctx.memory(|m| m.areas().top_layer_id(egui::Order::Middle)) == Some(me),
        }
    };
    front && !egui::Popup::is_any_open(ctx) && take_escape(ctx)
}

const ESCAPE_SEEN: &str = "ac-escape-seen";

/// Notes whether this frame's raw input has an Escape press. The Craft runtime's key stage can take
/// Escape out of egui's input before the app's code runs, so `raw_input_hook` records it first.
pub fn note_escape(ctx: &egui::Context, raw: &egui::RawInput) {
    let pressed =
        raw.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Escape, pressed: true, modifiers, .. } if !modifiers.any()));
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(ESCAPE_SEEN), pressed));
}

/// Takes this frame's Escape press, once: from the note, or from egui's input when it is still there.
fn take_escape(ctx: &egui::Context) -> bool {
    let noted = ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique(ESCAPE_SEEN))).unwrap_or(false);
    let in_input = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    noted || in_input
}

/// OK / Cancel buttons at the bottom right; returns (ok, cancel). Escape counts as Cancel.
pub fn ok_cancel(ui: &mut egui::Ui, ok_label: &str, ok_enabled: bool) -> (bool, bool) {
    let mut out = (false, false);
    let btn_size = egui::vec2(88.0, 26.0);
    ui.separator();
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        out.1 = ui.add(egui::Button::new(crate::tl!("Cancel")).min_size(btn_size)).clicked() || escape(ui);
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
        let mut app = App::new(&ctx, Launch { headless: true, ..Launch::default() });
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
        let mut app = App::new(&ctx, Launch { headless: true, ..Launch::default() });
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

    fn frame(ctx: &egui::Context, app: &mut App, escape: bool) {
        let key = |pressed| egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            events: if escape { vec![key(true), key(false)] } else { vec![] },
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| show_all(app, &ui.ctx().clone()));
        out.textures_delta.clear();
    }

    #[test]
    fn escape_closes_only_the_front_dialog() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Launch { headless: true, ..Launch::default() });
        app.ui_state.convert = Some(tools::ConvertDialog::new(vec![PathBuf::from("/tmp/a.zip")], PathBuf::from("/tmp")));
        app.ui_state.confirm = Some(tools::Confirm::recycle(vec![PathBuf::from("/tmp/does-not-matter")]));
        for _ in 0..3 {
            frame(&ctx, &mut app, false);
        }
        // The question is a modal over the window: the first Escape answers it, and only it.
        frame(&ctx, &mut app, true);
        assert!(app.ui_state.confirm.is_none(), "Escape should close the modal question");
        assert!(app.ui_state.convert.is_some(), "the window under the modal must stay open");
        for _ in 0..2 {
            frame(&ctx, &mut app, false);
        }
        // The next Escape reaches the window.
        frame(&ctx, &mut app, true);
        assert!(app.ui_state.convert.is_none(), "a second Escape should close the window");
    }

    #[test]
    fn escape_cancels_every_kind_of_dialog() {
        type Setup = fn(&mut App);
        type IsOpen = fn(&App) -> bool;
        let cases: &[(&str, Setup, IsOpen)] = &[
            ("add", |a| a.ui_state.add = Some(add::AddDialog::new(a, vec![PathBuf::from("/tmp/a.txt")])), |a| a.ui_state.add.is_some()),
            (
                "extract",
                |a| a.ui_state.extract = Some(extract::ExtractDialog::new(a, vec![PathBuf::from("/tmp/a.zip")], vec![], String::new())),
                |a| a.ui_state.extract.is_some(),
            ),
            ("find", |a| a.ui_state.find = Some(find::FindDialog::new(PathBuf::from("/tmp"))), |a| a.ui_state.find.is_some()),
            ("repair", |a| a.ui_state.repair = Some(tools::RepairDialog::new(PathBuf::from("/tmp/a.zip"))), |a| a.ui_state.repair.is_some()),
            ("bench", |a| a.ui_state.bench = Some(tools::BenchWindow::default()), |a| a.ui_state.bench.is_some()),
            ("bookmarks", |a| a.ui_state.bookmarks = Some(tools::BookmarksWindow::default()), |a| a.ui_state.bookmarks.is_some()),
            ("wizard", |a| a.ui_state.wizard = Some(wizard::Wizard::default()), |a| a.ui_state.wizard.is_some()),
            ("prefs", |a| a.ui_state.prefs = Some(prefs::PrefsDialog::new(a)), |a| a.ui_state.prefs.is_some()),
        ];
        let mut failures = Vec::new();
        for (name, setup, is_open) in cases {
            let ctx = egui::Context::default();
            let mut app = App::new(&ctx, Launch { headless: true, ..Launch::default() });
            setup(&mut app);
            for _ in 0..3 {
                frame(&ctx, &mut app, false);
            }
            assert!(is_open(&app), "{name} did not open");
            frame(&ctx, &mut app, true);
            if is_open(&app) {
                failures.push(*name);
            }
        }
        assert!(failures.is_empty(), "Escape did not close: {failures:?}");
    }

    #[test]
    fn help_check_for_updates_opens_its_window() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Launch { headless: true, ..Launch::default() });
        app.run_command("help.updates");
        assert!(app.ui_state.update.is_some());
        frame(&ctx, &mut app, false);
        // Escape closes it like any other dialog, also while it is still looking.
        for _ in 0..2 {
            frame(&ctx, &mut app, false);
        }
        frame(&ctx, &mut app, true);
        assert!(app.ui_state.update.is_none());
    }

    #[test]
    fn opening_archive_entry_runs_in_background_with_progress_popup() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("hello.txt");
        std::fs::write(&src, b"hello from archive").unwrap();
        let zip = tmp.path().join("sample.zip");
        archivecraft_engine::ops::create(
            &[src],
            &zip,
            &archivecraft_engine::model::CreateOptions::default(),
            &archivecraft_engine::model::Ctl::default(),
        )
        .unwrap();

        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Launch { headless: true, ..Launch::default() });
        app.prefs.update(|p| p.viewer.kind = crate::settings::ViewerKind::Internal);
        app.open_archive(zip);
        app.view_entry("hello.txt".into());

        assert_eq!(app.job.as_ref().map(|j| j.kind), Some(crate::jobs::JobKind::Open));
        frame(&ctx, &mut app, false);
        assert!(ctx.memory(|m| m.area_rect(egui::Id::unique("ac-progress"))).is_some(), "loading popup should be drawn");

        for _ in 0..200 {
            app.poll_job();
            if app.job.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.job.is_none(), "open job should finish");
        assert_eq!(app.ui_state.viewers.len(), 1, "viewer should open after job completes");
    }

    #[test]
    fn cancelling_open_popup_stops_job_without_opening() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Launch { headless: true, ..Launch::default() });
        app.job = Some(crate::jobs::Job::spawn(crate::jobs::JobKind::Open, "Opening big.bin".into(), ctx.clone(), false, |ctl| {
            while !ctl.is_cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            crate::state::Outcome::Opened(PathBuf::from("a.zip"), Err(archivecraft_engine::model::Error::Cancelled))
        }));
        let ctl = app.job.as_ref().unwrap().ctl.clone();
        for _ in 0..3 {
            frame(&ctx, &mut app, false);
        }
        frame(&ctx, &mut app, true);
        assert!(ctl.is_cancelled(), "Escape should cancel the open popup");
        assert!(app.job.is_none(), "cancelling the open popup should dismiss it immediately");
        assert!(app.ui_state.viewers.is_empty(), "cancelled open must not open a viewer");
    }
}
