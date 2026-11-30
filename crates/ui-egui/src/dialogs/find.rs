//! Search: names and contents, in a folder and inside the archives there.

use super::{Flow, group};
use crate::rows::RowRef;
use crate::state::{App, Pick};
use crate::{tf, tl};
use archivecraft_engine::find::{FindQuery, Hit};
use archivecraft_engine::model::util::{human_size, parse_patterns};
use std::path::PathBuf;

pub struct FindDialog {
    pub names: String,
    pub text: String,
    pub match_case: bool,
    pub all_tables: bool,
    pub hex: bool,
    pub root: String,
    pub archive: Option<(PathBuf, String)>,
    pub types: String,
    pub subfolders: bool,
    pub in_files: bool,
    pub inside: bool,
    pub skip_locked: bool,
    focus_names: bool,
    help: bool,
}

impl FindDialog {
    #[cfg(test)]
    pub fn new(root: PathBuf) -> Self {
        Self::from_saved(root, &crate::settings::FindDefaults::default())
    }

    pub fn from_saved(root: PathBuf, saved: &crate::settings::FindDefaults) -> Self {
        FindDialog {
            names: saved.names.clone(),
            text: saved.text.clone(),
            match_case: saved.match_case,
            all_tables: saved.all_tables,
            hex: saved.hex,
            root: root.display().to_string(),
            archive: None,
            types: saved.types.clone(),
            subfolders: saved.subfolders,
            in_files: saved.in_files,
            inside: saved.inside,
            skip_locked: saved.skip_locked,
            focus_names: true,
            help: false,
        }
    }

    pub fn for_archive(archive: PathBuf, folder: String, saved: &crate::settings::FindDefaults) -> Self {
        let mut d = Self::from_saved(archive.parent().unwrap_or(&archive).to_path_buf(), saved);
        d.archive = Some((archive, folder));
        d
    }

    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> Flow {
        let mut flow = Flow::Keep;
        let mut open = true;
        super::show_dialog(ctx, "ac-find", tl!("Search"), [625.0, 320.0], false, Some(&mut open), |ui| {
            ui.set_width(ui.available_width().max(580.0));
            let mut enter_pressed = false;
            ui.columns(2, |c| {
                group(&mut c[0], &tl!("Look for"), |ui| {
                    ui.set_min_height(195.0);
                    ui.label(tl!("Names like"));
                    let name_id = ui.make_persistent_id("ac-find-names");
                    let r = ui.add(egui::TextEdit::singleline(&mut self.names).id(name_id).desired_width(f32::INFINITY));
                    if self.focus_names {
                        r.request_focus();
                        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), name_id) {
                            let len = self.names.chars().count();
                            state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(len))));
                            state.store(ui.ctx(), name_id);
                        }
                        self.focus_names = false;
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        enter_pressed = true;
                    }
                    ui.add_space(4.0);
                    ui.label(tl!("Containing the text"));
                    let tr = ui.add(egui::TextEdit::singleline(&mut self.text).desired_width(f32::INFINITY));
                    if tr.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        enter_pressed = true;
                    }
                    ui.add_space(6.0);
                    ui.checkbox(&mut self.match_case, tl!("Capital letters must match"));
                    ui.checkbox(&mut self.all_tables, tl!("Search all encoding tables"));
                    ui.checkbox(&mut self.hex, tl!("The text is bytes in hexadecimal"));
                });
                group(&mut c[1], &tl!("Look in"), |ui| {
                    ui.set_min_height(195.0);
                    if let Some((arch, folder)) = self.archive.clone() {
                        ui.label(tl!("Current archive"));
                        let arch_name = arch.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| arch.display().to_string());
                        let place = if folder.is_empty() { arch_name } else { format!("{arch_name} / {folder}") };
                        ui.add(egui::Label::new(egui::RichText::new(place).strong()).truncate());
                        ui.add_space(4.0);
                        ui.checkbox(&mut self.subfolders, tl!("Also the folders inside"));
                        ui.checkbox(&mut self.skip_locked, tl!("Skip locked items"));
                        ui.add_space(8.0);
                        if ui.button(tl!("Search on disk instead…")).clicked() {
                            self.archive = None;
                        }
                    } else {
                        ui.label(tl!("Folder"));
                        super::text_row(ui, &mut self.root, None, |ui, root| {
                            if ui.button(tl!("Browse…")).clicked() {
                                app.pick(
                                    Pick::FindFolder,
                                    craft_dialogs::Kind::Folder,
                                    tl!("Search in which folder?"),
                                    Some(PathBuf::from(root)),
                                    None,
                                    false,
                                );
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(tl!("Archive types to open"));
                        ui.add(egui::TextEdit::singleline(&mut self.types).desired_width(f32::INFINITY));
                        ui.add_space(6.0);
                        ui.checkbox(&mut self.subfolders, tl!("Also the folders inside"));
                        ui.checkbox(&mut self.in_files, tl!("Find in files"));
                        ui.checkbox(&mut self.inside, tl!("Also inside archives"));
                        ui.checkbox(&mut self.skip_locked, tl!("Skip locked items"));
                    }
                });
            });
            if self.help {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(tl!("Type part of a name or wildcards like *.txt or report*; separate several with spaces.")).weak());
            }
            ui.separator();
            let btn_size = egui::vec2(88.0, 26.0);
            let can_search = self.archive.is_some() || !self.root.trim().is_empty();
            let mut start = enter_pressed && can_search;
            let mut save = false;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new(tl!("Help")).min_size(btn_size)).clicked() {
                    self.help = !self.help;
                }
                ui.add_space(8.0);
                if ui.add(egui::Button::new(tl!("Save")).min_size(btn_size)).clicked() {
                    save = true;
                }
                if ui.add(egui::Button::new(tl!("Cancel")).min_size(btn_size)).clicked() || super::escape(ui) {
                    flow = Flow::Close;
                }
                if ui.add_enabled(can_search, egui::Button::new(tl!("Search")).min_size(btn_size)).clicked() {
                    start = true;
                }
            });
            if save {
                let saved = crate::settings::FindDefaults {
                    names: self.names.clone(),
                    text: self.text.clone(),
                    match_case: self.match_case,
                    all_tables: self.all_tables,
                    hex: self.hex,
                    types: self.types.clone(),
                    subfolders: self.subfolders,
                    in_files: self.in_files,
                    inside: self.inside,
                    skip_locked: self.skip_locked,
                };
                app.prefs.update(|p| p.saved.find = saved);
                app.note(tl!("Search settings saved."));
            }
            if start {
                let q = FindQuery {
                    names: parse_patterns(&self.names),
                    text: self.text.clone(),
                    match_case: self.match_case,
                    all_tables: self.all_tables,
                    hex: self.hex,
                    subfolders: self.subfolders,
                    in_files: self.in_files,
                    inside_archives: self.inside,
                    archive_types: parse_patterns(&self.types),
                    skip_locked: self.skip_locked,
                };
                if let Some((arch, folder)) = &self.archive {
                    app.start_find_in_archive(arch.clone(), folder.clone(), q);
                } else {
                    app.start_find(PathBuf::from(self.root.trim()), q);
                }
                flow = Flow::Close;
            }
        });
        if !open { Flow::Close } else { flow }
    }
}

pub struct FoundWindow {
    pub hits: Vec<Hit>,
    pub selected: Option<usize>,
}

impl FoundWindow {
    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> Flow {
        let mut flow = Flow::Keep;
        let mut open = true;
        let mut go: Option<Hit> = None;
        super::show_dialog(ctx, "ac-found", tf!("Found {n}", n = self.hits.len()), [640.0, 380.0], false, Some(&mut open), |ui| {
            if self.hits.is_empty() {
                ui.label(egui::RichText::new(tl!("No matching files were found.")).weak());
            } else {
                ui.label(egui::RichText::new(tl!("Double-click a result to go there.")).weak());
            }
            egui::ScrollArea::vertical().auto_shrink(false).max_height(300.0).show(ui, |ui| {
                for (i, h) in self.hits.iter().enumerate() {
                    let label = match &h.inner {
                        Some(inner) => format!("{} / {}   ({})", h.file.display(), inner, human_size(h.size, false)),
                        None => format!("{}   ({})", h.file.display(), human_size(h.size, false)),
                    };
                    let r = ui.selectable_label(self.selected == Some(i), label);
                    if r.clicked() {
                        self.selected = Some(i);
                    }
                    if r.double_clicked() {
                        go = Some(h.clone());
                    }
                }
            });
            ui.separator();
            if ui.button(tl!("Close")).clicked() || super::escape(ui) {
                flow = Flow::Close;
            }
        });
        if let Some(h) = go {
            match h.inner {
                Some(inner) => {
                    app.open_archive(h.file.clone());
                    let folder = inner.rsplit_once('/').map(|(a, _)| a.to_string()).unwrap_or_default();
                    app.enter_folder(folder);
                    app.select_target(&RowRef::Entry(inner));
                }
                None => {
                    if let Some(dir) = h.file.parent() {
                        app.go_disk(dir.to_path_buf());
                        app.select_target(&RowRef::Disk(h.file.clone()));
                    }
                }
            }
        }
        if !open { Flow::Close } else { flow }
    }
}
