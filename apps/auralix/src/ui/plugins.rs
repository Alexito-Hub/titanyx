//! Pantallas «Plugins» (Explorar / Instalados) y «Catálogo homebrew».

use auralix_launcher::System;
use auralix_plugins::registry::IndexEntry;
use auralix_plugins::{License, MetadataProvider, PluginKind};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};

use super::home::system_title;
use super::theme::{self, font};
use crate::nav::Nav;
use crate::plugins::{IndexState, JobState, game_key, game_target, install_key};
use crate::{App, PluginsTab, Screen};

const ROW_H: f32 = 86.0;
const ROW_GAP: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ButtonStyle {
    Primary,
    Quiet,
    Disabled,
}

/// Lo que puede hacerse con una fila (botón principal y, si hay, «Quitar»).
#[derive(Debug, Clone)]
enum RowAction {
    Install(IndexEntry),
    UseTheme(String),
    StopTheme,
    OpenCatalog(String),
    Remove(String),
    Download { plugin: String, game: usize },
    None,
}

struct Row {
    badge: (&'static str, Color32),
    title: String,
    detail: String,
    detail_color: Color32,
    meta: String,
    primary: (String, ButtonStyle, RowAction),
    secondary: Option<(String, RowAction)>,
    progress: Option<Option<f32>>,
}

impl App {
    pub fn plugins_screen(&mut self, ui: &mut egui::Ui, navs: &[Nav]) {
        let rows = match self.plugins_view.tab {
            PluginsTab::Explore => self.explore_rows(),
            PluginsTab::Installed => self.installed_rows(),
        };
        let mut action = None;
        for nav in navs {
            let selected = &mut self.plugins_view.selected;
            match nav {
                Nav::Back => return self.go_home(),
                Nav::Up => *selected = selected.saturating_sub(1),
                Nav::Down => *selected = (*selected + 1).min(rows.len().saturating_sub(1)),
                Nav::Left | Nav::Right => {
                    self.plugins_view.tab = match self.plugins_view.tab {
                        PluginsTab::Explore => PluginsTab::Installed,
                        PluginsTab::Installed => PluginsTab::Explore,
                    };
                    self.plugins_view.selected = 0;
                    return;
                }
                Nav::Confirm => action = rows.get(*selected).map(|r| r.primary.2.clone()),
                Nav::Secondary => action = rows.get(*selected).and_then(|r| r.secondary.as_ref().map(|s| s.1.clone())),
            }
        }

        let area = ui.max_rect();
        let time = ui.input(|i| i.time);
        theme::aurora(ui.painter(), area, theme::accent(), time, 0.6);
        if self.header(ui, area, "Plugins", "Temas, catálogos homebrew y fuentes de carátulas") {
            return self.go_home();
        }

        // Pestañas.
        let installed = self.installed_plugins.len();
        let tabs = [(PluginsTab::Explore, "Explorar".to_owned()), (PluginsTab::Installed, format!("Instalados ({installed})"))];
        let mut x = area.left() + 56.0;
        for (tab, label) in tabs {
            let width = 150.0;
            let rect = Rect::from_min_size(Pos2::new(x, area.top() + 104.0), Vec2::new(width, 40.0));
            let response = ui.interact(rect, egui::Id::unique(("plugins-tab", label.as_str())), Sense::click());
            let active = self.plugins_view.tab == tab;
            let t = ui.ctx().animate_bool_with_time(response.id, active, 0.15);
            let painter = ui.painter();
            painter.rect_filled(rect, 20, theme::lerp_color(theme::surface(), theme::accent(), t * 0.9));
            painter.text(rect.center(), Align2::CENTER_CENTER, label, font(15.0), theme::lerp_color(theme::text(), theme::bg(), t));
            if response.clicked() && !active {
                self.plugins_view.tab = tab;
                self.plugins_view.selected = 0;
            }
            x += width + 12.0;
        }

        let list = Rect::from_min_max(Pos2::new(area.left() + 56.0, area.top() + 164.0), Pos2::new(area.right() - 56.0, area.bottom() - 12.0));
        if self.plugins_view.tab == PluginsTab::Explore {
            let index = self.plugins.index();
            let message = match &index {
                IndexState::NotConfigured => Some((
                    "El registro de plugins aún no está publicado",
                    "Cuando lo esté, aquí aparecerán temas, catálogos de juegos homebrew con licencia libre y fuentes de carátulas, todos verificados con firma digital.".to_owned(),
                    false,
                )),
                IndexState::Loading => Some(("Cargando el registro…", String::new(), false)),
                IndexState::Failed(error) => Some(("No se pudo leer el registro", error.clone(), true)),
                IndexState::Ready(_) if rows.is_empty() => Some(("El registro está vacío", String::new(), false)),
                IndexState::Ready(_) => None,
            };
            if let Some((title, body, retry)) = message {
                if self.message_card(ui, list, title, &body, retry.then_some("Reintentar")) || (retry && action.is_some()) {
                    self.plugins.refresh();
                }
                return;
            }
        } else if rows.is_empty() {
            self.message_card(ui, list, "No hay plugins instalados", "Instálalos desde la pestaña Explorar.", None);
            return;
        }

        let clicked = self.draw_rows(ui, list, &rows, PluginsListKind::Plugins, time);
        if let Some(clicked) = clicked.or(action) {
            self.run_row_action(clicked);
        }
    }

    pub fn catalog_screen(&mut self, ui: &mut egui::Ui, plugin_id: &str, navs: &[Nav]) {
        let Some(plugin) = self.installed_plugins.iter().find(|p| p.manifest.id == plugin_id).cloned() else {
            self.screen = Screen::Plugins;
            return;
        };
        let Some(PluginKind::HomebrewCatalog(catalog)) = plugin.manifest.kind() else { return };
        let rows: Vec<Row> = catalog
            .games
            .iter()
            .enumerate()
            .map(|(index, game)| {
                let target = game_target(&self.plugins.homebrew_root, plugin_id, game);
                let job = self.plugins.job(&game_key(&target));
                let exists = target.is_file();
                let license = match &game.license {
                    License::Spdx(id) => id.clone(),
                    License::AuthorPermission(_) => "permiso del autor".into(),
                };
                let system = System::from_id(&game.system).map_or_else(|| game.system.clone(), |s| system_title(s).to_owned());
                let (label, style, action, progress, detail_color, detail) = match job {
                    Some(JobState::Running(fraction)) => {
                        ("Descargando…".to_owned(), ButtonStyle::Disabled, RowAction::None, Some(fraction), theme::muted(), None)
                    }
                    Some(JobState::Failed(error)) => (
                        "Reintentar".to_owned(),
                        ButtonStyle::Primary,
                        RowAction::Download { plugin: plugin_id.to_owned(), game: index },
                        None,
                        theme::DANGER,
                        Some(error),
                    ),
                    _ if exists => ("En tu biblioteca".to_owned(), ButtonStyle::Disabled, RowAction::None, None, theme::muted(), None),
                    _ => (
                        "Descargar".to_owned(),
                        ButtonStyle::Primary,
                        RowAction::Download { plugin: plugin_id.to_owned(), game: index },
                        None,
                        theme::muted(),
                        None,
                    ),
                };
                Row {
                    badge: ("J", theme::palette(System::from_id(&game.system).unwrap_or(System::Nes)).top),
                    title: game.title.clone(),
                    detail: detail.unwrap_or_else(|| format!("{system} · {} · {license}", game.author)),
                    detail_color,
                    meta: format_size(game.download.size),
                    primary: (label, style, action),
                    secondary: None,
                    progress,
                }
            })
            .collect();

        let mut action = None;
        for nav in navs {
            let selected = &mut self.catalog_view.selected;
            match nav {
                Nav::Back => {
                    self.screen = Screen::Plugins;
                    return;
                }
                Nav::Up => *selected = selected.saturating_sub(1),
                Nav::Down => *selected = (*selected + 1).min(rows.len().saturating_sub(1)),
                Nav::Confirm => action = rows.get(*selected).map(|r| r.primary.2.clone()),
                _ => {}
            }
        }

        let area = ui.max_rect();
        let time = ui.input(|i| i.time);
        theme::aurora(ui.painter(), area, theme::accent(), time, 0.6);
        let subtitle = format!("{} juegos con licencia que permite descargarlos · se añaden solos a tu biblioteca", catalog.games.len());
        if self.header(ui, area, &plugin.manifest.name, &subtitle) {
            self.screen = Screen::Plugins;
            return;
        }
        let list = Rect::from_min_max(Pos2::new(area.left() + 56.0, area.top() + 112.0), Pos2::new(area.right() - 56.0, area.bottom() - 12.0));
        let clicked = self.draw_rows(ui, list, &rows, PluginsListKind::Catalog, time);
        if let Some(RowAction::Download { plugin, game }) = clicked.or(action)
            && let Some(game) = catalog.games.get(game).cloned()
        {
            self.plugins.download_game(&plugin, game);
        }
    }

    fn explore_rows(&self) -> Vec<Row> {
        let IndexState::Ready(index) = self.plugins.index() else { return Vec::new() };
        index
            .available()
            .into_iter()
            .map(|entry| {
                let installed = self.installed_plugins.iter().find(|p| p.manifest.id == entry.id);
                let job = self.plugins.job(&install_key(&entry.id));
                let (label, style, action, progress, detail) = match (&job, installed) {
                    (Some(JobState::Running(_)), _) => ("Instalando…".to_owned(), ButtonStyle::Disabled, RowAction::None, Some(None), None),
                    (Some(JobState::Failed(error)), _) => {
                        ("Reintentar".to_owned(), ButtonStyle::Primary, RowAction::Install(entry.clone()), None, Some(error.clone()))
                    }
                    (_, Some(p)) if p.manifest.version >= entry.version => {
                        ("Instalado".to_owned(), ButtonStyle::Disabled, RowAction::None, None, None)
                    }
                    (_, Some(_)) => ("Actualizar".to_owned(), ButtonStyle::Primary, RowAction::Install(entry.clone()), None, None),
                    (_, None) => ("Instalar".to_owned(), ButtonStyle::Primary, RowAction::Install(entry.clone()), None, None),
                };
                Row {
                    badge: kind_badge(&entry.kind),
                    title: entry.name.clone(),
                    detail_color: if detail.is_some() { theme::DANGER } else { theme::muted() },
                    detail: detail.unwrap_or_else(|| entry.description.clone()),
                    meta: format!("v{}", entry.version),
                    primary: (label, style, action),
                    secondary: None,
                    progress,
                }
            })
            .collect()
    }

    fn installed_rows(&self) -> Vec<Row> {
        self.installed_plugins
            .iter()
            .map(|plugin| {
                let id = plugin.manifest.id.clone();
                let (kind, label, style, action, note) = match plugin.manifest.kind() {
                    Some(PluginKind::Theme(_)) if self.settings.active_theme.as_deref() == Some(id.as_str()) => {
                        ("theme", "En uso".to_owned(), ButtonStyle::Quiet, RowAction::StopTheme, Some("Pulsa para volver al tema de serie"))
                    }
                    Some(PluginKind::Theme(_)) => ("theme", "Usar".to_owned(), ButtonStyle::Primary, RowAction::UseTheme(id.clone()), None),
                    Some(PluginKind::HomebrewCatalog(_)) => {
                        ("homebrew-catalog", "Abrir".to_owned(), ButtonStyle::Primary, RowAction::OpenCatalog(id.clone()), None)
                    }
                    Some(PluginKind::MetadataSource(source)) => {
                        let note = match source.provider {
                            MetadataProvider::LibretroThumbnails => "Ya integrado: las carátulas se descargan solas",
                            MetadataProvider::Screenscraper | MetadataProvider::Igdb => "Este proveedor llegará en una próxima versión",
                        };
                        ("metadata-source", "Activo".to_owned(), ButtonStyle::Disabled, RowAction::None, Some(note))
                    }
                    None => ("", "—".to_owned(), ButtonStyle::Disabled, RowAction::None, None),
                };
                Row {
                    badge: kind_badge(kind),
                    title: plugin.manifest.name.clone(),
                    detail: note.map_or_else(|| plugin.manifest.description.clone(), str::to_owned),
                    detail_color: theme::muted(),
                    meta: format!("v{}", plugin.manifest.version),
                    primary: (label, style, action),
                    secondary: Some(("Quitar".to_owned(), RowAction::Remove(id))),
                    progress: None,
                }
            })
            .collect()
    }

    fn run_row_action(&mut self, action: RowAction) {
        match action {
            RowAction::Install(entry) => self.plugins.install(entry),
            RowAction::UseTheme(id) => self.use_theme(Some(id)),
            RowAction::StopTheme => self.use_theme(None),
            RowAction::OpenCatalog(id) => {
                self.catalog_view = Default::default();
                self.screen = Screen::Catalog(id);
            }
            RowAction::Remove(id) => self.remove_plugin(&id),
            RowAction::Download { .. } | RowAction::None => {}
        }
    }

    /// Cabecera con «volver»; devuelve `true` si se pulsó.
    fn header(&self, ui: &mut egui::Ui, area: Rect, title: &str, subtitle: &str) -> bool {
        let painter = ui.painter().clone();
        let back_center = Pos2::new(area.left() + 64.0, area.top() + 52.0);
        let back = ui.interact(Rect::from_center_size(back_center, Vec2::splat(44.0)), egui::Id::unique(("back", title)), Sense::click());
        let hover = ui.ctx().animate_bool_with_time(back.id, back.hovered(), 0.12);
        painter.circle_filled(back_center, 22.0, theme::lerp_color(theme::surface(), theme::surface_hi(), hover));
        let chevron = Stroke::new(2.4, theme::text());
        painter.line_segment([back_center + Vec2::new(4.0, -8.0), back_center + Vec2::new(-4.0, 0.0)], chevron);
        painter.line_segment([back_center + Vec2::new(-4.0, 0.0), back_center + Vec2::new(4.0, 8.0)], chevron);
        painter.text(back_center + Vec2::new(40.0, -12.0), Align2::LEFT_CENTER, title, font(30.0), theme::text());
        let subtitle = theme::elide(&painter, subtitle, &font(14.0), area.width() - 200.0);
        painter.text(back_center + Vec2::new(41.0, 18.0), Align2::LEFT_CENTER, subtitle, font(14.0), theme::muted());
        back.clicked()
    }

    /// Tarjeta informativa centrada; devuelve `true` si se pulsó su botón.
    fn message_card(&self, ui: &mut egui::Ui, area: Rect, title: &str, body: &str, button: Option<&str>) -> bool {
        let painter = ui.painter().clone();
        let galley = painter.layout(body.to_owned(), font(15.0), theme::muted(), 560.0);
        let height = 96.0 + galley.size().y + if button.is_some() { 64.0 } else { 0.0 };
        let card = Rect::from_center_size(Pos2::new(area.center().x, area.top() + 40.0 + height / 2.0), Vec2::new(640.0, height));
        painter.rect_filled(card, 24, theme::surface());
        painter.text(Pos2::new(card.center().x, card.top() + 40.0), Align2::CENTER_CENTER, title, font(21.0), theme::text());
        painter.galley(Pos2::new(card.center().x - galley.size().x / 2.0, card.top() + 70.0), galley.clone(), theme::muted());
        let Some(label) = button else { return false };
        let rect = Rect::from_center_size(Pos2::new(card.center().x, card.bottom() - 40.0), Vec2::new(170.0, 42.0));
        pill_button(ui, rect, label, ButtonStyle::Primary, egui::Id::unique(("message-button", title)))
    }

    fn draw_rows(&mut self, ui: &mut egui::Ui, area: Rect, rows: &[Row], kind: PluginsListKind, time: f64) -> Option<RowAction> {
        let selected = match kind {
            PluginsListKind::Plugins => &mut self.plugins_view.selected,
            PluginsListKind::Catalog => &mut self.catalog_view.selected,
        };
        *selected = (*selected).min(rows.len().saturating_sub(1));
        let selected_index = *selected;
        let visible = ((area.height() / (ROW_H + ROW_GAP)).floor() as usize).max(1);
        let first = selected_index.saturating_sub(visible.saturating_sub(1));
        let scroll = ui.ctx().animate_value_with_time(egui::Id::unique(("rows-scroll", kind as u8)), first as f32 * (ROW_H + ROW_GAP), 0.2);
        let painter = ui.painter().with_clip_rect(area.expand2(Vec2::new(16.0, 4.0)));
        let mut clicked = None;
        let mut new_selection = None;

        for (index, row) in rows.iter().enumerate() {
            let top = area.top() + 8.0 + index as f32 * (ROW_H + ROW_GAP) - scroll;
            if top > area.bottom() || top + ROW_H < area.top() {
                continue;
            }
            let rect = Rect::from_min_size(Pos2::new(area.left(), top), Vec2::new(area.width(), ROW_H));
            let is_selected = index == selected_index;
            let t = ui.ctx().animate_bool_with_time(egui::Id::unique(("row", kind as u8, index)), is_selected, 0.15);
            if is_selected {
                theme::selection_glow(&painter, rect, 20.0, t * 0.7, time);
            }
            painter.rect_filled(rect, 20, theme::lerp_color(theme::surface(), theme::surface_hi(), t * 0.6));
            if is_selected {
                theme::selection_ring(&painter, rect.shrink(4.0), 18.0, t * 0.8, time);
            }
            let hit = ui.interact(rect.intersect(area), egui::Id::unique(("row-hit", kind as u8, index)), Sense::click());
            if hit.clicked() {
                new_selection = Some(index);
            }

            // Insignia del tipo.
            let badge = Pos2::new(rect.left() + 42.0, rect.center().y);
            painter.circle_filled(badge, 20.0, row.badge.1);
            painter.text(badge, Align2::CENTER_CENTER, row.badge.0, font(16.0), Color32::WHITE);

            let text_left = rect.left() + 80.0;
            let buttons_w = if row.secondary.is_some() { 280.0 } else { 170.0 };
            let text_w = rect.width() - 80.0 - buttons_w - 90.0;
            let title = theme::elide(&painter, &row.title, &font(18.0), text_w);
            painter.text(Pos2::new(text_left, rect.top() + 28.0), Align2::LEFT_CENTER, title, font(18.0), theme::text());
            let detail = theme::elide(&painter, &row.detail, &font(14.0), text_w);
            painter.text(Pos2::new(text_left, rect.top() + 56.0), Align2::LEFT_CENTER, detail, font(14.0), row.detail_color);
            painter.text(
                Pos2::new(rect.right() - buttons_w - 24.0, rect.center().y),
                Align2::RIGHT_CENTER,
                &row.meta,
                font(13.0),
                theme::muted(),
            );

            let mut x = rect.right() - 24.0;
            if let Some((label, action)) = &row.secondary {
                let button = Rect::from_min_size(Pos2::new(x - 100.0, rect.center().y - 19.0), Vec2::new(100.0, 38.0));
                if pill_button(ui, button, label, ButtonStyle::Quiet, egui::Id::unique(("secondary", kind as u8, index))) {
                    clicked = Some(action.clone());
                }
                x -= 112.0;
            }
            let button = Rect::from_min_size(Pos2::new(x - 158.0, rect.center().y - 19.0), Vec2::new(158.0, 38.0));
            let (label, style, action) = &row.primary;
            match row.progress {
                Some(fraction) => {
                    painter.text(Pos2::new(button.center().x, button.top() + 8.0), Align2::CENTER_CENTER, label, font(13.0), theme::muted());
                    let bar = Rect::from_min_size(Pos2::new(button.left(), button.center().y + 6.0), Vec2::new(button.width(), 6.0));
                    theme::progress_bar(&painter, bar, fraction, time);
                }
                None => {
                    if pill_button(ui, button, label, *style, egui::Id::unique(("primary", kind as u8, index))) {
                        clicked = Some(action.clone());
                    }
                }
            }
        }
        if let Some(index) = new_selection {
            match kind {
                PluginsListKind::Plugins => self.plugins_view.selected = index,
                PluginsListKind::Catalog => self.catalog_view.selected = index,
            }
        }
        clicked
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PluginsListKind {
    Plugins,
    Catalog,
}

fn pill_button(ui: &mut egui::Ui, rect: Rect, label: &str, style: ButtonStyle, id: egui::Id) -> bool {
    let sense = if style == ButtonStyle::Disabled { Sense::hover() } else { Sense::click() };
    let response = ui.interact(rect, id, sense);
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered() && style != ButtonStyle::Disabled, 0.12);
    let painter = ui.painter();
    let radius = (rect.height() / 2.0) as u8;
    match style {
        ButtonStyle::Primary => {
            theme::gradient_rect(painter, rect, rect.height() / 2.0, theme::lerp_color(theme::accent(), Color32::WHITE, 0.12 * hover), theme::accent_deep());
            painter.text(rect.center(), Align2::CENTER_CENTER, label, font(15.0), Color32::from_rgb(0x0E, 0x10, 0x16));
        }
        ButtonStyle::Quiet => {
            painter.rect_filled(rect, radius, theme::lerp_color(theme::surface_hi(), theme::line(), hover));
            painter.text(rect.center(), Align2::CENTER_CENTER, label, font(15.0), theme::text());
        }
        ButtonStyle::Disabled => {
            painter.rect_stroke(rect, radius, Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);
            painter.text(rect.center(), Align2::CENTER_CENTER, label, font(15.0), theme::muted());
        }
    }
    response.clicked()
}

fn kind_badge(kind: &str) -> (&'static str, Color32) {
    match kind {
        "theme" => ("T", Color32::from_rgb(0x9A, 0x6B, 0xF0)),
        "homebrew-catalog" => ("C", Color32::from_rgb(0x2F, 0xA8, 0x6B)),
        "metadata-source" => ("M", Color32::from_rgb(0x1C, 0x8E, 0xF2)),
        _ => ("?", Color32::from_rgb(0x5E, 0x66, 0x78)),
    }
}

fn format_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1_048_576 => format!("{:.1} MB", b as f64 / 1_048_576.0),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}
