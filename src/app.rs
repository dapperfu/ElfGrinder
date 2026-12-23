//! egui front end: loading screen and calibration parameter editor.

use std::path::PathBuf;

use eframe::egui;

use crate::model::Scalar;
use crate::project::Project;

#[derive(Default)]
pub struct App {
    project: Option<Project>,
    /// Edit text per parameter element, kept in step with `project.values`.
    texts: Vec<Vec<String>>,
    filter: String,
    status: String,
    error: Option<String>,
}

impl App {
    pub fn with_file(path: Option<PathBuf>) -> Self {
        let mut app = Self::default();
        if let Some(p) = path {
            app.open(p);
        }
        app
    }

    fn open(&mut self, path: PathBuf) {
        match Project::open(&path, None) {
            Ok(p) => {
                self.status = format!(
                    "Loaded {} parameters from {}{}",
                    p.params.len(),
                    path.display(),
                    p.a2l_path.as_ref().map(|a| format!(" + {}", a.display())).unwrap_or_default()
                );
                self.error = None;
                self.project = Some(p);
                self.sync_texts();
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    fn sync_texts(&mut self) {
        self.texts = self
            .project
            .as_ref()
            .map(|p| p.values.iter().map(|v| v.iter().map(Scalar::to_string).collect()).collect())
            .unwrap_or_default();
    }

    fn pick_elf(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Open ELF")
            .add_filter("ELF", &["elf", "out", "axf", "abs"])
            .add_filter("All files", &["*"])
            .pick_file()
        {
            self.open(p);
        }
    }

    /// Purpose: Loading screen with the Open ELF button.
    /// Rationale: The request asks for an ELF chosen from an open dialog launched by a button on the loading screen.
    /// Reference: plans/20261223_094846_elf-calibration-editor.md
    fn loading_screen(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.3);
            ui.heading("ElfGrinder");
            ui.label("Open an ELF to edit its XCP calibration parameters.");
            ui.label("A sibling .a2l with the same name is loaded automatically.");
            ui.add_space(16.0);
            if ui.add(egui::Button::new("Open ELF…").min_size(egui::vec2(160.0, 36.0))).clicked() {
                self.pick_elf();
            }
            if let Some(e) = &self.error {
                ui.add_space(12.0);
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Open ELF…").clicked() {
                self.pick_elf();
            }
            let Some(p) = self.project.as_mut() else { return };
            if ui.button("Import DCM…").clicked() {
                if let Some(f) = rfd::FileDialog::new().add_filter("DCM", &["dcm"]).pick_file() {
                    match std::fs::read_to_string(&f) {
                        Ok(text) => {
                            let (n, errs) = p.import_dcm(&text);
                            self.status = format!("Applied {n} parameters from {}", f.display());
                            self.error = (!errs.is_empty()).then(|| errs.join("\n"));
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                    self.sync_texts();
                    return;
                }
            }
            if ui.button("Export…").on_hover_text("Write patched ELF, HEX, S19, A2L, DCM and CHANGES.md").clicked() {
                if let Some(dir) = rfd::FileDialog::new().set_title("Export folder").pick_folder() {
                    match p.export(&dir) {
                        Ok(files) => {
                            self.status = format!("Exported {} files to {}", files.len(), dir.display());
                            self.error = None;
                        }
                        Err(e) => self.error = Some(format!("{e:#}")),
                    }
                }
            }
            if ui.button("Revert all").clicked() {
                p.revert_all();
                self.sync_texts();
                return;
            }
            ui.separator();
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.filter);
            ui.separator();
            ui.label(format!("{} changed", p.changed_count()));
        });
    }

    /// Purpose: Table of every calibration parameter with raw value editing.
    /// Rationale: Answer 5 edits raw values and answer 6 does not enforce limits, so only type range is checked when parsing.
    /// Reference: plans/20261223_094846_elf-calibration-editor.md
    fn editor(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else { return };
        let filter = self.filter.to_lowercase();
        let changed_color = egui::Color32::from_rgb(230, 160, 40);
        let err_color = ui.visuals().error_fg_color;
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("params").striped(true).num_columns(6).spacing([16.0, 4.0]).show(ui, |ui| {
                for h in ["Name", "Address", "Type", "Dims", "Origin", "Value"] {
                    ui.strong(h);
                }
                ui.end_row();
                for i in 0..p.params.len() {
                    let par = &p.params[i];
                    if !filter.is_empty() && !par.name.to_lowercase().contains(&filter) {
                        continue;
                    }
                    let name = egui::RichText::new(&par.name).monospace();
                    ui.label(if p.original[i] != p.values[i] { name.color(changed_color) } else { name });
                    ui.monospace(format!("0x{:08X}", par.address));
                    ui.label(par.ty.a2l_name());
                    ui.label(if par.dims.is_empty() {
                        "-".to_string()
                    } else {
                        par.dims.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("×")
                    });
                    ui.label(par.origin);
                    let cols = par.dims.last().copied().unwrap_or(1).clamp(1, 16);
                    let ty = par.ty;
                    let mut edit = |ui: &mut egui::Ui, j: usize, texts: &mut Vec<Vec<String>>, values: &mut Vec<Vec<Scalar>>, orig: &[Vec<Scalar>]| {
                        let parsed = Scalar::parse(&texts[i][j], ty);
                        let color = match &parsed {
                            Err(_) => err_color,
                            Ok(v) if *v != orig[i][j] => changed_color,
                            Ok(_) => ui.visuals().text_color(),
                        };
                        let r = ui.add(egui::TextEdit::singleline(&mut texts[i][j]).desired_width(90.0).text_color(color));
                        if r.changed() {
                            if let Ok(v) = Scalar::parse(&texts[i][j], ty) {
                                values[i][j] = v;
                            }
                        }
                        if r.lost_focus() && parsed.is_err() {
                            texts[i][j] = values[i][j].to_string();
                        }
                    };
                    if par.dims.is_empty() {
                        edit(ui, 0, &mut self.texts, &mut p.values, &p.original);
                    } else {
                        let count = p.values[i].len();
                        egui::CollapsingHeader::new(format!("{count} values")).id_salt(("blk", i)).show(ui, |ui| {
                            egui::Grid::new(("blk_grid", i)).show(ui, |ui| {
                                for j in 0..count {
                                    edit(ui, j, &mut self.texts, &mut p.values, &p.original);
                                    if (j + 1) % cols == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                        });
                    }
                    ui.end_row();
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(&self.status);
            if let Some(e) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        });
        if let Some(p) = &self.project {
            if !p.warnings.is_empty() {
                egui::CollapsingHeader::new(format!("{} warnings", p.warnings.len())).show(ui, |ui| {
                    for w in &p.warnings {
                        ui.label(w);
                    }
                });
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.project.is_none() {
            egui::CentralPanel::default().show_inside(ui, |ui| self.loading_screen(ui));
            return;
        }
        egui::Panel::top("toolbar").show_inside(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").show_inside(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default().show_inside(ui, |ui| self.editor(ui));
    }
}
