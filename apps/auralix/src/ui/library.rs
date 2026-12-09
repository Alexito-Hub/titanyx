//! Ventana de Biblioteca: carpetas de juegos del usuario.

use eframe::egui::{self, RichText};

use super::theme;
use crate::App;
use crate::nav::Nav;

impl App {
    pub fn library_modal(&mut self, ui: &mut egui::Ui, navs: &[Nav]) {
        if navs.contains(&Nav::Back) {
            self.show_library = false;
            return;
        }
        let ctx = ui.ctx().clone();
        let modal = egui::Modal::new(egui::Id::unique("library")).frame(
            egui::Frame::NONE
                .fill(theme::surface())
                .corner_radius(24)
                .inner_margin(28)
                .stroke(egui::Stroke::new(1.0, theme::line())),
        );
        let response = modal.show(&ctx, |ui| {
            ui.set_width(620.0);
            ui.label(RichText::new("Biblioteca").size(28.0).color(theme::text()));
            ui.label(
                RichText::new("Auralix no descarga juegos: añade las carpetas donde guardas los tuyos y detectará el sistema de cada uno.")
                    .color(theme::muted()),
            );
            ui.add_space(12.0);

            let mut to_remove = None;
            if self.folders.is_empty() {
                ui.label(RichText::new("Todavía no hay carpetas.").color(theme::muted()));
            }
            for folder in &self.folders {
                egui::Frame::NONE.fill(theme::surface_hi()).corner_radius(14).inner_margin(12).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(folder.display().to_string()).color(theme::text()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Quitar").clicked() {
                                to_remove = Some(folder.clone());
                            }
                        });
                    });
                });
            }
            if let Some(folder) = to_remove {
                self.remove_folder(&folder);
            }

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let add = egui::Button::new(RichText::new("Añadir carpeta…").color(theme::bg())).fill(theme::accent());
                if ui.add(add).clicked() {
                    self.add_folder();
                }
                if ui.add_enabled(!self.scanning && !self.folders.is_empty(), egui::Button::new("Reescanear")).clicked() {
                    self.scanner.scan_all();
                    self.scanning = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Cerrar").clicked() {
                        self.show_library = false;
                    }
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if self.scanning {
                    ui.spinner();
                }
                ui.label(RichText::new(&self.scan_status).color(theme::muted()).small());
            });
        });
        if response.should_close() {
            self.show_library = false;
        }
    }
}
