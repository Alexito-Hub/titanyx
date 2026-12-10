//! Pantallas «Plugins» (Explorar / Instalados) y «Catálogo homebrew».

use titanyx_launcher::{System, detect::clean_display_title};
use titanyx_plugins::registry::IndexEntry;
use titanyx_plugins::{License, MetadataProvider, PluginKind};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};

use super::home::system_title;
use super::theme::{self, font};
use crate::nav::Nav;
use crate::plugins::{
    IndexState, JobState, LocalCatalogState, game_key, game_target, install_key, local_item_key,
};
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
    OpenLocalPlugin(String),
    Remove(String),
    RemoveLocal(String),
    Download { plugin: String, game: usize },
    DownloadLocal(usize),
    None,
}

struct Row {
    badge: (&'static str, Color32),
    image_url: Option<String>,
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
        let installed = self.installed_plugins.len() + self.installed_local_plugins.len();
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
        // Botón para importar un paquete comprimido (.titanyx-plugin / .auralix-plugin / .zip) o local-plugin.toml.
        let install_local_rect =
            Rect::from_min_size(Pos2::new(area.right() - 56.0 - 186.0, area.top() + 104.0), Vec2::new(186.0, 40.0));
        if pill_button(ui, install_local_rect, "Importar plugin…", ButtonStyle::Quiet, egui::Id::unique("install-local-plugin")) {
            self.install_local_plugin();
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
            if self.message_card(
                ui,
                list,
                "No hay plugins instalados",
                "Instala plugins verificados desde Explorar o importa un paquete .titanyx-plugin, .auralix-plugin o .zip con «Importar plugin…».",
                Some("Importar plugin…"),
            ) {
                self.install_local_plugin();
            }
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
                    image_url: None,
                    title: clean_display_title(&game.title, &game.system),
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

    pub fn local_plugin_screen(&mut self, ui: &mut egui::Ui, plugin_id: &str, navs: &[Nav]) {
        let Some(plugin) = self.installed_local_plugins.iter().find(|p| p.manifest.id == plugin_id).cloned() else {
            self.screen = Screen::Plugins;
            return;
        };
        let state = self.plugins.local_catalog(plugin_id);
        let ready_items = match &state {
            LocalCatalogState::Ready(resp) => resp.items.as_slice(),
            _ => &[],
        };

        let rows: Vec<Row> = ready_items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let job = self.plugins.job(&local_item_key(plugin_id, item));
                let sys = item.system.as_deref().and_then(System::from_id);
                let sys_label = sys.map(|s| system_title(s).to_owned()).or_else(|| item.system.clone());
                let lang_tag = match (&item.language, &item.region) {
                    (Some(l), Some(r)) => Some(format!("{l} ({r})")),
                    (Some(l), None) => Some(l.clone()),
                    (None, Some(r)) => Some(r.clone()),
                    (None, None) => None,
                };
                let display_title = clean_display_title(&item.title, item.system.as_deref().unwrap_or(""));
                let variant_tags = extract_variant_tags(
                    &item.title,
                    item.system.as_deref(),
                    item.filename.as_deref(),
                    item.region.as_deref(),
                    item.language.as_deref(),
                );
                let mut parts: Vec<String> = Vec::new();
                if let Some(s) = sys_label {
                    parts.push(s);
                }
                if let Some(l) = lang_tag {
                    parts.push(l);
                }
                for tag in variant_tags {
                    parts.push(tag);
                }
                parts.push(item.detail.clone().unwrap_or_else(|| item.source_id.clone()));
                let default_detail = parts.join(" · ");

                let (label, style, action, progress, detail_color, detail) = match job {
                    Some(JobState::Running(fraction)) => {
                        ("Descargando…".to_owned(), ButtonStyle::Disabled, RowAction::None, Some(fraction), theme::muted(), None)
                    }
                    Some(JobState::Failed(error)) => (
                        "Reintentar".to_owned(),
                        ButtonStyle::Primary,
                        RowAction::DownloadLocal(index),
                        None,
                        theme::DANGER,
                        Some(error),
                    ),
                    Some(JobState::Done) => {
                        ("En tu biblioteca".to_owned(), ButtonStyle::Disabled, RowAction::None, None, theme::muted(), None)
                    }
                    None => (
                        "Descargar".to_owned(),
                        ButtonStyle::Primary,
                        RowAction::DownloadLocal(index),
                        None,
                        theme::muted(),
                        None,
                    ),
                };
                let badge_color = sys.map_or_else(|| Color32::from_rgb(0xE8, 0x9B, 0x3C), |s| theme::palette(s).top);
                Row {
                    badge: ("R", badge_color),
                    image_url: item.image.clone(),
                    title: display_title,
                    detail: detail.unwrap_or(default_detail),
                    detail_color,
                    meta: item.size.map(format_size).unwrap_or_else(|| item.source_id.clone()),
                    primary: (label, style, action),
                    secondary: None,
                    progress,
                }
            })
            .collect();

        let go_back = |app: &mut App| {
            if let Some(sys) = app.local_plugin_view.return_to {
                app.open_system(sys);
            } else {
                app.screen = Screen::Plugins;
            }
        };

        let mut action = None;
        if !self.local_plugin_view.show_add_source {
            for nav in navs {
                let selected = &mut self.local_plugin_view.selected;
                match nav {
                    Nav::Back => return go_back(self),
                    Nav::Up => *selected = selected.saturating_sub(1),
                    Nav::Down => *selected = (*selected + 1).min(rows.len().saturating_sub(1)),
                    Nav::Confirm => action = rows.get(*selected).map(|r| r.primary.2.clone()),
                    _ => {}
                }
            }
        } else if navs.contains(&Nav::Back) {
            self.local_plugin_view.show_add_source = false;
        }

        let area = ui.max_rect();
        let time = ui.input(|i| i.time);
        theme::aurora(ui.painter(), area, theme::accent(), time, 0.6);

        let subtitle = match &state {
            LocalCatalogState::Ready(resp) => format!(
                "{} recursos · {} fuentes activas · Se guardan automáticamente en tu biblioteca",
                resp.items.len(),
                resp.sources.len(),
            ),
            _ => "Búsqueda por consola e idioma · Se guardan automáticamente en tu biblioteca".to_owned(),
        };
        if self.header(ui, area, &plugin.manifest.name, &subtitle) {
            return go_back(self);
        }

        // Fila 1: barra de búsqueda, + Fuente, Refrescar y Abrir carpeta.
        let bar_top = area.top() + 98.0;
        let left = area.left() + 56.0;
        let right = area.right() - 56.0;
        let folder_rect = Rect::from_min_size(Pos2::new(right - 132.0, bar_top), Vec2::new(132.0, 38.0));
        let refresh_rect = Rect::from_min_size(Pos2::new(folder_rect.left() - 118.0, bar_top), Vec2::new(108.0, 38.0));
        let add_src_rect = Rect::from_min_size(Pos2::new(refresh_rect.left() - 120.0, bar_top), Vec2::new(110.0, 38.0));
        let search_btn_rect = Rect::from_min_size(Pos2::new(add_src_rect.left() - 108.0, bar_top), Vec2::new(98.0, 38.0));
        let input_rect = Rect::from_min_max(Pos2::new(left, bar_top), Pos2::new(search_btn_rect.left() - 10.0, bar_top + 38.0));

        ui.painter().rect_filled(input_rect, 19, theme::surface());
        ui.painter().rect_stroke(input_rect, 19, Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);
        let text_response = ui
            .scope_builder(egui::UiBuilder::new().max_rect(input_rect.shrink2(Vec2::new(16.0, 7.0))), |ui| {
                ui.add_sized(
                    ui.available_size(),
                    egui::TextEdit::singleline(&mut self.local_plugin_view.query)
                        .frame(egui::Frame::NONE)
                        .font(font(15.0))
                        .text_color(theme::text())
                        .hint_text("Buscar juego por título…"),
                )
            })
            .inner;

        let mut trigger_discover = (text_response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            || pill_button(ui, search_btn_rect, "Buscar", ButtonStyle::Primary, egui::Id::unique("local-search-btn"))
            || pill_button(ui, refresh_rect, "Refrescar", ButtonStyle::Quiet, egui::Id::unique("local-refresh-btn"));

        let add_label = if self.local_plugin_view.show_add_source { "Cerrar" } else { "+ Fuente" };
        if pill_button(ui, add_src_rect, add_label, ButtonStyle::Quiet, egui::Id::unique("local-add-source-btn")) {
            self.local_plugin_view.show_add_source = !self.local_plugin_view.show_add_source;
            if self.local_plugin_view.show_add_source && self.local_plugin_view.source_form.system.is_none() {
                self.local_plugin_view.source_form.system = self.local_plugin_view.system.clone();
            }
        }
        if pill_button(ui, folder_rect, "Mis juegos", ButtonStyle::Quiet, egui::Id::unique("local-folder-btn")) {
            self.open_library();
        }

        // Fila 2: chips de Consola / Arquitectura.
        let sys_top = bar_top + 48.0;
        let sys_options: &[(Option<&str>, &str)] = &[
            (None, "Todas"),
            (Some("arcade"), "Arcade"),
            (Some("nes"), "NES"),
            (Some("snes"), "SNES"),
            (Some("gba"), "GBA"),
            (Some("ps1"), "PS1"),
            (Some("ps2"), "PS2"),
            (Some("gamecube"), "GC"),
            (Some("wii"), "Wii"),
            (Some("ps3"), "PS3"),
            (Some("ps4"), "PS4"),
        ];
        ui.painter().text(Pos2::new(left, sys_top + 15.0), Align2::LEFT_CENTER, "Consola:", font(13.0), theme::muted());
        let mut cx = left + 68.0;
        for (opt, label) in sys_options {
            let active = self.local_plugin_view.system.as_deref() == *opt;
            let w = (label.len() as f32 * 8.5 + 24.0).max(56.0);
            let rect = Rect::from_min_size(Pos2::new(cx, sys_top), Vec2::new(w, 30.0));
            if filter_chip(ui, rect, label, active, egui::Id::unique(("sys-chip", *label))) {
                self.local_plugin_view.system = opt.map(str::to_owned);
                self.local_plugin_view.selected = 0;
                trigger_discover = true;
            }
            cx += w + 8.0;
        }

        // Fila 3: chips de Idioma.
        let lang_top = sys_top + 38.0;
        let lang_options: &[(Option<&str>, &str)] = &[
            (None, "Todos"),
            (Some("es"), "Español"),
            (Some("en"), "Inglés"),
            (Some("ja"), "Japonés"),
            (Some("multi"), "Multi"),
        ];
        ui.painter().text(Pos2::new(left, lang_top + 15.0), Align2::LEFT_CENTER, "Idioma:", font(13.0), theme::muted());
        let mut lx = left + 68.0;
        for (opt, label) in lang_options {
            let active = self.local_plugin_view.language.as_deref() == *opt;
            let w = (label.len() as f32 * 8.5 + 26.0).max(64.0);
            let rect = Rect::from_min_size(Pos2::new(lx, lang_top), Vec2::new(w, 30.0));
            if filter_chip(ui, rect, label, active, egui::Id::unique(("lang-chip", *label))) {
                self.local_plugin_view.language = opt.map(str::to_owned);
                self.local_plugin_view.selected = 0;
                trigger_discover = true;
            }
            lx += w + 8.0;
        }

        if trigger_discover {
            let q = self.local_plugin_view.query.trim().to_owned();
            self.plugins.discover_local(
                plugin.clone(),
                (!q.is_empty()).then_some(q),
                self.local_plugin_view.system.clone(),
                self.local_plugin_view.language.clone(),
            );
        }

        let list = Rect::from_min_max(Pos2::new(left, lang_top + 42.0), Pos2::new(right, area.bottom() - 12.0));

        if self.local_plugin_view.show_add_source {
            self.draw_add_source_card(ui, list, &plugin);
            return;
        }

        match &state {
            LocalCatalogState::Idle | LocalCatalogState::Loading => {
                self.message_card(ui, list, "Consultando fuentes del plugin…", "Ejecutando adaptadores locales con los filtros seleccionados.", None);
                return;
            }
            LocalCatalogState::Failed(error) => {
                if self.message_card(ui, list, "No se pudo consultar el plugin", error, Some("Reintentar")) {
                    let q = self.local_plugin_view.query.trim().to_owned();
                    self.plugins.discover_local(
                        plugin,
                        (!q.is_empty()).then_some(q),
                        self.local_plugin_view.system.clone(),
                        self.local_plugin_view.language.clone(),
                    );
                }
                return;
            }
            LocalCatalogState::Ready(resp) if resp.sources.is_empty() => {
                let body = "Todavía no has configurado ninguna fuente web externa. Pulsa «Añadir fuente» para registrar una URL y selectores CSS aquí mismo, o edita config.toml / custom_sources/ con «Abrir carpeta».";
                if self.message_card(ui, list, "Sin fuentes configuradas", body, Some("Añadir fuente")) {
                    self.local_plugin_view.show_add_source = true;
                    self.local_plugin_view.source_form.system = self.local_plugin_view.system.clone();
                }
                return;
            }
            LocalCatalogState::Ready(resp) if rows.is_empty() => {
                let body = if resp.warnings.is_empty() {
                    "Ninguna fuente devolvió juegos para esta búsqueda, consola o idioma. Prueba cambiando los filtros o el término de búsqueda.".to_owned()
                } else {
                    format!("Avisos: {}", resp.warnings.join(" · "))
                };
                if self.message_card(ui, list, "Sin resultados", &body, Some("Refrescar")) {
                    let q = self.local_plugin_view.query.trim().to_owned();
                    self.plugins.discover_local(
                        plugin,
                        (!q.is_empty()).then_some(q),
                        self.local_plugin_view.system.clone(),
                        self.local_plugin_view.language.clone(),
                    );
                }
                return;
            }
            LocalCatalogState::Ready(_) => {}
        }

        let clicked = self.draw_rows(ui, list, &rows, PluginsListKind::LocalCatalog, time);
        if let Some(RowAction::DownloadLocal(item)) = clicked.or(action)
            && let Some(resource) = ready_items.get(item).cloned()
        {
            self.plugins.download_local(plugin, resource);
        }
    }

    fn draw_add_source_card(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        plugin: &titanyx_plugins::local::InstalledLocalPlugin,
    ) {
        let card_w = area.width().min(820.0);
        let card_h = area.height().min(410.0);
        let card = Rect::from_center_size(
            Pos2::new(area.center().x, area.top() + card_h / 2.0 + 4.0),
            Vec2::new(card_w, card_h),
        );
        ui.painter().rect_filled(card, 22, theme::surface());
        ui.painter().rect_stroke(card, 22, Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);

        let inner = card.shrink2(Vec2::new(28.0, 22.0));
        let mut submit = false;
        let mut cancel = false;

        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.label(egui::RichText::new("Añadir fuente externa (web scraping)").font(font(20.0)).color(theme::text()));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Se guarda en config.toml del plugin. Usa {query}, {system}, {lang} y {page} en la URL de búsqueda.")
                    .font(font(13.0))
                    .color(theme::muted()),
            );
            ui.add_space(12.0);

            let f = &mut self.local_plugin_view.source_form;
            egui::ScrollArea::vertical().max_height((inner.height() - 108.0).max(160.0)).show(ui, |ui| {
                egui::Grid::new("add-source-grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    form_row(ui, "Nombre / ID *", &mut f.id, "mi-fuente");
                    form_row(ui, "URL catálogo *", &mut f.url, "https://mi-servidor.local/catalogo");
                    form_row(ui, "URL búsqueda", &mut f.search_url, "https://mi-servidor.local/buscar?q={query}&sys={system}&lang={lang}");
                    form_row(ui, "Selector tarjeta *", &mut f.item_selector, "article.game-card");
                    form_row(ui, "Selector título *", &mut f.title_selector, "h2.title");
                    form_row(ui, "Selector enlace *", &mut f.link_selector, "a.download-link");
                    form_row(ui, "Selector detalle", &mut f.detail_selector, "a#direct-file (opcional)");
                    form_row(ui, "Selector consola", &mut f.system_selector, "span.platform (opcional)");
                    form_row(ui, "Selector idioma", &mut f.language_selector, "span.lang (opcional)");
                });
            });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let (save_rect, _) = ui.allocate_exact_size(Vec2::new(172.0, 38.0), Sense::hover());
                if pill_button(ui, save_rect, "Guardar y buscar", ButtonStyle::Primary, egui::Id::unique("src-save-btn")) {
                    submit = true;
                }
                ui.add_space(12.0);
                let (cancel_rect, _) = ui.allocate_exact_size(Vec2::new(120.0, 38.0), Sense::hover());
                if pill_button(ui, cancel_rect, "Cancelar", ButtonStyle::Quiet, egui::Id::unique("src-cancel-btn")) {
                    cancel = true;
                }
            });
        });

        if cancel {
            self.local_plugin_view.show_add_source = false;
        } else if submit {
            let input = self.local_plugin_view.source_form.clone();
            let q = self.local_plugin_view.query.trim().to_owned();
            self.plugins.add_local_source(
                plugin.clone(),
                input,
                (!q.is_empty()).then_some(q),
                self.local_plugin_view.system.clone(),
                self.local_plugin_view.language.clone(),
            );
            self.local_plugin_view.show_add_source = false;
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
                    image_url: None,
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
        let mut rows: Vec<Row> = self
            .installed_plugins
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
                    image_url: None,
                    title: plugin.manifest.name.clone(),
                    detail: note.map_or_else(|| plugin.manifest.description.clone(), str::to_owned),
                    detail_color: theme::muted(),
                    meta: format!("v{}", plugin.manifest.version),
                    primary: (label, style, action),
                    secondary: Some(("Quitar".to_owned(), RowAction::Remove(id))),
                    progress: None,
                }
            })
            .collect();

        for local in &self.installed_local_plugins {
            let id = local.manifest.id.clone();
            let desc = if local.manifest.description.is_empty() {
                "Plugin local privado".to_owned()
            } else {
                format!("{} · Plugin local", local.manifest.description)
            };
            rows.push(Row {
                badge: kind_badge("local"),
                image_url: None,
                title: local.manifest.name.clone(),
                detail: desc,
                detail_color: theme::muted(),
                meta: format!("v{}", local.manifest.version),
                primary: ("Abrir".to_owned(), ButtonStyle::Primary, RowAction::OpenLocalPlugin(id.clone())),
                secondary: Some(("Quitar".to_owned(), RowAction::RemoveLocal(id))),
                progress: None,
            });
        }
        rows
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
            RowAction::OpenLocalPlugin(id) => self.open_local_plugin(id, None),
            RowAction::Remove(id) => self.remove_plugin(&id),
            RowAction::RemoveLocal(id) => self.remove_local_plugin(&id),
            RowAction::Download { .. } | RowAction::DownloadLocal(_) | RowAction::None => {}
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
            PluginsListKind::LocalCatalog => &mut self.local_plugin_view.selected,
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

            // Carátula del juego (si el plugin devolvió imagen) o insignia del tipo.
            let thumb_rect = Rect::from_min_size(
                Pos2::new(rect.left() + 16.0, rect.center().y - 33.0),
                Vec2::new(54.0, 66.0),
            );
            let painted_cover = if let Some(url) = row.image_url.as_deref()
                && let Some(texture) = self.remote_thumbs.get(ui.ctx(), url)
            {
                let uv = theme::cover_uv(texture.resolution_vec2(), thumb_rect.size());
                painter.rect_filled(thumb_rect, 10, theme::bg());
                painter.add(
                    egui::epaint::RectShape::filled(thumb_rect, 10, Color32::WHITE)
                        .with_texture(texture.id(), uv),
                );
                painter.rect_stroke(
                    thumb_rect,
                    10,
                    Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.14)),
                    egui::StrokeKind::Inside,
                );
                true
            } else {
                false
            };
            if !painted_cover {
                let badge = Pos2::new(rect.left() + 43.0, rect.center().y);
                painter.circle_filled(badge, 20.0, row.badge.1);
                painter.text(badge, Align2::CENTER_CENTER, row.badge.0, font(16.0), Color32::WHITE);
            }

            let text_left = rect.left() + 84.0;
            let buttons_w = if row.secondary.is_some() { 280.0 } else { 170.0 };
            let text_w = rect.width() - 84.0 - buttons_w - 90.0;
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
                PluginsListKind::LocalCatalog => self.local_plugin_view.selected = index,
            }
        }
        clicked
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PluginsListKind {
    Plugins,
    Catalog,
    LocalCatalog,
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
        "local" => ("L", Color32::from_rgb(0xE8, 0x9B, 0x3C)),
        _ => ("?", Color32::from_rgb(0x5E, 0x66, 0x78)),
    }
}

fn filter_chip(ui: &mut egui::Ui, rect: Rect, label: &str, active: bool, id: egui::Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
    let painter = ui.painter();
    let radius = (rect.height() / 2.0) as u8;
    if active {
        painter.rect_filled(rect, radius, theme::accent());
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font(13.0), Color32::from_rgb(0x0E, 0x10, 0x16));
    } else {
        painter.rect_filled(rect, radius, theme::lerp_color(theme::surface(), theme::surface_hi(), hover));
        painter.rect_stroke(rect, radius, Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font(13.0), theme::text());
    }
    response.clicked()
}

fn form_row(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(egui::RichText::new(label).font(font(14.0)).color(theme::muted()));
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(540.0)
            .font(font(14.0))
            .hint_text(hint),
    );
    ui.end_row();
}

fn format_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1_048_576 => format!("{:.1} MB", b as f64 / 1_048_576.0),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}

/// Extrae etiquetas de versión/región/idioma entre `(...)` o `[...]` para mostrarlas
/// únicamente en el subtítulo al momento de descargar (sin ensuciar el título principal).
fn extract_variant_tags(
    raw: &str,
    system: Option<&str>,
    filename: Option<&str>,
    region: Option<&str>,
    language: Option<&str>,
) -> Vec<String> {
    let is_arcade = system.is_some_and(|s| s.eq_ignore_ascii_case("arcade"));
    let file_stem = filename
        .and_then(|f| std::path::Path::new(f).file_stem())
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    let mut tags = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' | '[' => {
                if depth == 0 {
                    current.clear();
                } else {
                    current.push(ch);
                }
                depth += 1;
            }
            ')' | ']' => {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        let tag = current.trim();
                        if !tag.is_empty() {
                            let lower = tag.to_ascii_lowercase();
                            let is_romset_slug = is_arcade
                                && (file_stem.as_deref() == Some(lower.as_str())
                                    || (lower.len() <= 12
                                        && lower.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')));
                            let dup_region = region.is_some_and(|r| r.eq_ignore_ascii_case(tag));
                            let dup_lang = language.is_some_and(|l| l.eq_ignore_ascii_case(tag));
                            let dup_existing = tags.iter().any(|t: &String| t.eq_ignore_ascii_case(tag));
                            if !is_romset_slug && !dup_region && !dup_lang && !dup_existing {
                                tags.push(tag.to_owned());
                            }
                        }
                    } else {
                        current.push(ch);
                    }
                }
            }
            _ if depth > 0 => current.push(ch),
            _ => {}
        }
    }
    tags
}
