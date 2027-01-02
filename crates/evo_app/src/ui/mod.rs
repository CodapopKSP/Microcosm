//! egui panels: HUD, organism inspector (chromosomes), species list, events, charts, help, and
//! the Acts of God tools.

pub(crate) mod acts;
mod alerts;
mod charts;
mod create;
pub(crate) mod god;
pub(crate) mod hud;
pub(crate) mod inspector;
mod notebook;
pub(crate) mod pause;
mod probe;
mod sketch;
mod species;

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPrimaryContextPass, egui};
use evo_core::World;
use evo_core::stats::EventKind;
use evo_core::traits::format_game_date;

use crate::camera::CameraState;
use crate::sim::{Selection, SimState};

/// Water overlay showing one chemical (key M cycles).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapMode {
    #[default]
    None = 0,
    Oxygen = 1,
    Co2 = 2,
    Nutrients = 3,
    Minerals = 4,
    Toxin = 5,
}

impl MapMode {
    pub fn next(self) -> MapMode {
        match self {
            MapMode::None => MapMode::Oxygen,
            MapMode::Oxygen => MapMode::Co2,
            MapMode::Co2 => MapMode::Nutrients,
            MapMode::Nutrients => MapMode::Minerals,
            MapMode::Minerals => MapMode::Toxin,
            MapMode::Toxin => MapMode::None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MapMode::None => "",
            MapMode::Oxygen => "Oxygen map: blue = rich, purple = dead zone",
            MapMode::Co2 => "CO₂ map: blue = low, gold = high",
            MapMode::Nutrients => "Nutrient map: brighter green = richer",
            MapMode::Minerals => "Mineral map: brighter cyan = richer (vents, upwellings)",
            MapMode::Toxin => "Toxin map: red = poisoned water",
        }
    }
}

#[derive(Resource)]
pub struct UiState {
    /// Hide everything except the minimal stream overlay.
    pub show_ui: bool,
    /// With the UI hidden, still show the clock and latest event (stream mode only; Tab
    /// otherwise hides everything).
    stream_overlay: bool,
    pub show_species: bool,
    pub show_charts: bool,
    pub show_help: bool,
    pub show_events: bool,
    /// The event ticker is expanded into the full history.
    pub ticker_expanded: bool,
    pub show_notebook: bool,
    notebook: notebook::NotebookState,
    /// The inspector's lower half (kept from one organism to the next).
    inspector_lower: inspector::Lower,
    /// A short message in the corner (e.g. "recorded in the notebook") and when it appeared.
    pub toast: Option<(String, std::time::Instant)>,
    history_filter: [bool; 4],
    pub show_senses: bool,
    pub map_mode: MapMode,
    /// The map button's list of overlays is open.
    map_menu: bool,
    /// Settings (main menu, help, rules, volume, UI size) are open.
    game_menu: bool,
    charts: charts::ChartState,
    fps: f64,
    /// The egui style has been set up (quicker tooltips, the handwriting font).
    styled: bool,
    /// The handwriting font is usable (fonts take effect the frame after they're set).
    fonts_ready: bool,
    /// Leaving the world: save, and go to this page of the menus.
    leave_to: Option<crate::menu::Page>,
    /// The Acts of God panel is open, and where its toolbar button is (it opens beside it).
    pub show_acts: bool,
    pub acts_button: Option<egui::Rect>,
    /// The rules editor is open (see rules.rs).
    pub show_rules: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            show_ui: true,
            stream_overlay: false,
            show_species: true,
            show_charts: false,
            show_help: false,
            show_events: true,
            ticker_expanded: false,
            show_notebook: false,
            notebook: Default::default(),
            inspector_lower: Default::default(),
            toast: None,
            history_filter: [true; 4],
            show_senses: true,
            map_mode: MapMode::None,
            map_menu: false,
            game_menu: false,
            charts: charts::ChartState::default(),
            fps: 0.0,
            styled: false,
            fonts_ready: false,
            leave_to: None,
            show_acts: false,
            acts_button: None,
            show_rules: false,
        }
    }
}

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiState>()
            .init_resource::<god::GodMode>()
            .init_resource::<acts::ActsOfGod>()
            .init_resource::<pause::PauseMenu>()
            .init_resource::<alerts::Alerts>()
            .add_systems(OnEnter(crate::AppState::Running), alerts::start)
            .add_systems(Startup, apply_stream_option)
            .add_systems(
                Update,
                (
                    pause::pause_keys,
                    (ui_keys, god::god_keys, acts::acts_keys).run_if(pause::closed),
                )
                    .chain()
                    .before(crate::sim::SimStep)
                    .run_if(in_state(crate::AppState::Running)),
            )
            .add_systems(OnExit(crate::AppState::Running), pause::reset)
            .add_systems(
                Update,
                (god::god_pointer, acts::acts_pointer)
                    .after(crate::sim::SimStep)
                    .before(crate::camera::camera_input)
                    .run_if(in_state(crate::AppState::Running)),
            )
            .add_systems(
                EguiPrimaryContextPass,
                (
                    draw_ui,
                    god::god_panel,
                    acts::acts_panel,
                    crate::rules::rules_panel,
                    alerts::draw.run_if(alerts::wanted).run_if(pause::closed),
                    pause::draw,
                )
                    .chain()
                    .run_if(in_state(crate::AppState::Running)),
            );
    }
}

fn apply_stream_option(options: Res<crate::ViewerOptions>, mut ui: ResMut<UiState>) {
    if options.stream {
        ui.show_ui = false;
        ui.stream_overlay = true;
    }
    ui.show_charts = options.charts;
    ui.show_notebook = options.notebook;
    ui.map_mode = match options.map.as_deref() {
        Some("oxygen") => MapMode::Oxygen,
        Some("co2") => MapMode::Co2,
        Some("nutrients") => MapMode::Nutrients,
        Some("minerals") => MapMode::Minerals,
        Some("toxin") => MapMode::Toxin,
        _ => MapMode::None,
    };
    if options.tree {
        ui.charts.tab = charts::ChartTab::Tree;
    }
}

fn ui_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut ui: ResMut<UiState>,
    egui_input: Res<bevy_egui::input::EguiWantsInput>,
) {
    // (Ctrl combos are hidden commands, not these.)
    if egui_input.wants_any_keyboard_input()
        || keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
    {
        return;
    }
    if keys.just_pressed(KeyCode::Tab) {
        ui.show_ui = !ui.show_ui;
    }
    if keys.just_pressed(KeyCode::KeyM) {
        ui.map_mode = ui.map_mode.next();
    }
    if keys.just_pressed(KeyCode::KeyH) || keys.just_pressed(KeyCode::F1) {
        ui.show_help = !ui.show_help;
    }
    if keys.just_pressed(KeyCode::KeyG) {
        ui.show_charts = !ui.show_charts;
    }
    if keys.just_pressed(KeyCode::KeyL) {
        ui.show_species = !ui.show_species;
    }
    if keys.just_pressed(KeyCode::KeyE) {
        ui.ticker_expanded = !ui.ticker_expanded;
        if ui.ticker_expanded {
            ui.show_events = true;
        }
    }
    if keys.just_pressed(KeyCode::KeyT) {
        ui.show_events = !ui.show_events;
    }
    if keys.just_pressed(KeyCode::KeyN) {
        ui.show_notebook = !ui.show_notebook;
    }
}

/// How much of the window's sides the panels take up: the species list on the left, the toolbar
/// and the organism panel on the right (in the UI's own units).
pub const LEFT_PANEL: f32 = hud::GAP + species::WIDTH;
pub const RIGHT_PANEL: f32 = hud::TOOLBAR_WIDTH + inspector::WIDTH;

pub fn diet_color(i: usize) -> egui::Color32 {
    match i {
        0 => egui::Color32::from_rgb(90, 200, 90),
        1 => egui::Color32::from_rgb(70, 210, 230),
        2 => egui::Color32::from_rgb(190, 140, 80),
        _ => egui::Color32::from_rgb(235, 80, 70),
    }
}

pub const DIET_NAMES: [&str; 4] = ["Photosynthesis", "Chemosynthesis", "Scavenging", "Hunting"];

pub fn color32(rgb: [f32; 3]) -> egui::Color32 {
    egui::Color32::from_rgb(
        (rgb[0].clamp(0.0, 1.0) * 255.0) as u8,
        (rgb[1].clamp(0.0, 1.0) * 255.0) as u8,
        (rgb[2].clamp(0.0, 1.0) * 255.0) as u8,
    )
}

pub fn swatch(ui: &mut egui::Ui, rgb: [f32; 3], size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    crate::ui_sfx::silent(&response);
    ui.painter()
        .circle_filled(rect.center(), size * 0.5, color32(rgb));
    response
}

/// "Summer · Year 4 · Day 2 · 14:20".
pub fn clock_text(world: &World) -> String {
    let c = &world.env.clock;
    let (h, m) = c.time_of_day();
    format!(
        "{} · {h:02}:{m:02}",
        format_game_date(c.time, &world.config.time)
    )
}

pub fn event_color(kind: EventKind) -> egui::Color32 {
    match kind {
        EventKind::Species => egui::Color32::from_rgb(140, 220, 140),
        EventKind::Extinction => egui::Color32::from_rgb(230, 120, 110),
        EventKind::Environment => egui::Color32::from_rgb(120, 190, 240),
        EventKind::Disaster => egui::Color32::from_rgb(255, 120, 60),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_ui(
    mut contexts: EguiContexts,
    mut ui_state: ResMut<UiState>,
    mut sim: ResMut<SimState>,
    mut selection: ResMut<Selection>,
    mut cam: ResMut<CameraState>,
    time: Res<Time<Real>>,
    mut next: ResMut<NextState<crate::AppState>>,
    mut menu_page: ResMut<crate::menu::OpenPage>,
    mut sound: ResMut<crate::ui_sfx::UiSoundRequest>,
    mut settings: ResMut<crate::settings::Settings>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    if let Some(page) = ui_state.leave_to.take() {
        menu_page.0 = page;
        sim.save("autosave.bin");
        next.set(crate::AppState::Menu);
    }
    ui_state.fonts_ready = ui_state.styled;
    if !ui_state.styled {
        // Tooltips appear almost at once (the default waits half a second).
        ctx.all_styles_mut(|style| {
            style.interaction.tooltip_delay = 0.05;
            style.interaction.show_tooltips_only_when_still = false;
        });
        notebook::install_fonts(ctx);
        ui_state.styled = true;
    }
    let dt = time.delta_secs_f64();
    if dt > 0.0 {
        ui_state.fps = ui_state.fps * 0.95 + (1.0 / dt) * 0.05;
    }

    if !ui_state.show_ui {
        if ui_state.stream_overlay {
            stream_overlay(ctx, &sim, &selection);
        }
        return Ok(());
    }

    if let Some(pos) = selection.probe {
        let mut open = true;
        egui::Window::new("Water here")
            .title_bar(false)
            .frame(hud::panel())
            // (Clear of the species list.)
            .default_pos([2.0 * hud::GAP + species::WIDTH + 2.0, 110.0])
            .default_width(380.0)
            .resizable(false)
            .show(ctx, |ui| {
                open = hud::panel_title(ui, "Water here", hud::icon_drop, "Close");
                probe::draw(ui, &sim.world, pos)
            });
        if !open {
            selection.probe = None;
        }
    }

    // The world view. The inspector card sits beside the toolbar on the right, and the HUD
    // cards keep to what's left of it (`content`). The species list goes in the left column,
    // under the clock and above the event ticker.
    let view = ctx.content_rect();
    // (A carcass's card closes when an organism is picked, or nothing is left of the carcass.)
    let carcass = match selection.organism {
        Some(_) => None,
        None => selection.carcass.filter(|c| c.find(&sim.world).is_some()),
    };
    if selection.carcass != carcass {
        selection.carcass = carcass;
    }
    let inspector_rect = (selection.organism.is_some() || carcass.is_some()).then(|| {
        egui::Rect::from_min_max(
            egui::pos2(
                view.right() - hud::TOOLBAR_WIDTH - inspector::WIDTH,
                view.top() + hud::GAP,
            ),
            egui::pos2(view.right() - hud::TOOLBAR_WIDTH, view.bottom() - hud::GAP),
        )
    });
    let content = egui::Rect::from_min_max(
        view.min,
        egui::pos2(
            inspector_rect.map_or(view.right() - hud::TOOLBAR_WIDTH, |r| r.left() - hud::GAP),
            view.bottom(),
        ),
    );
    let column_right = if ui_state.show_species {
        view.left() + hud::GAP + species::WIDTH
    } else {
        view.left()
    };
    let left_bottom = hud::draw(
        ctx,
        view,
        content,
        column_right,
        &mut ui_state,
        &mut sim,
        &mut cam,
        &mut selection,
        &mut settings,
    );
    if ui_state.show_species {
        // Down to the event ticker (last frame's), or the bottom of the view.
        let ticker_top = (ui_state.show_events && !sim.world.events.entries.is_empty())
            .then(|| ctx.memory(|m| m.area_rect(egui::Id::new("events"))))
            .flatten()
            .map_or(view.bottom(), |r| r.top());
        let rect = egui::Rect::from_min_max(
            egui::pos2(view.left() + hud::GAP, left_bottom + hud::GAP),
            egui::pos2(
                view.left() + hud::GAP + species::WIDTH,
                ticker_top - hud::GAP,
            ),
        );
        if rect.height() > 80.0 && !species::show(ctx, rect, &sim.world, &mut selection, &mut cam) {
            ui_state.show_species = false;
        }
    }
    let corner = egui::pos2(column_right + hud::GAP, left_bottom + hud::GAP);
    species::show_card(ctx, corner, &sim.world, &mut selection);
    // (Only a list that's open now jumps to it.)
    selection.reveal_species = false;

    let mut record = None;
    if let (Some(id), Some(rect)) = (selection.organism, inspector_rect) {
        match inspector::show(
            ctx,
            rect,
            &sim.world,
            id,
            &mut selection,
            &mut ui_state.inspector_lower,
        ) {
            Some(inspector::Action::Record) => record = Some(id),
            Some(inspector::Action::OpenNotebook) => {
                if let Some(i) = sim.world.notebook_entry(id) {
                    ui_state.notebook.show_entry(i);
                }
                ui_state.show_notebook = true;
            }
            Some(inspector::Action::Nickname(species, name)) => {
                sim.world.species.set_nickname(species, &name);
            }
            None => {}
        }
    }

    if let (Some(c), Some(rect)) = (carcass.and_then(|c| c.find(&sim.world)), inspector_rect) {
        inspector::show_carcass(ctx, rect, &sim.world, c, &mut selection);
    }

    if ui_state.show_events && !sim.world.events.entries.is_empty() {
        let mut filter = ui_state.history_filter;
        event_ticker(
            ctx,
            content,
            &sim.world,
            &mut ui_state.ticker_expanded,
            &mut filter,
            &mut selection,
            &mut cam,
        );
        ui_state.history_filter = filter;
    }

    if ui_state.show_charts {
        let mut open = true;
        let charts_state = &mut ui_state.charts;
        // A card like the others (no window title bar): drag its background to move it, its
        // corner to resize it.
        egui::Window::new("Charts")
            .title_bar(false)
            .frame(hud::panel())
            .default_size([760.0, 560.0])
            .min_size([440.0, 320.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.style_mut().visuals.override_text_color = Some(hud::TEXT);
                open = charts::header(ui, &sim.world);
                charts::draw(ui, &sim.world, &mut selection, charts_state, &mut cam)
            });
        ui_state.show_charts = open;
    }

    if let Some(id) = record {
        use evo_core::notebook::Recorded;
        let result = sim.world.record_specimen(id);
        let notebook = &sim.world.notebook;
        if let Some(i) = sim.world.notebook_entry(id) {
            let entry = &notebook.entries[i];
            let name = sim.world.species.nickname(entry.species).unwrap_or(&entry.name);
            let msg = match result {
                Recorded::NewEntry => Some(format!("New notebook entry: {name} (N to open)")),
                Recorded::Specimen => Some(format!("Another {name} sketched in the notebook")),
                _ => None,
            };
            if let Some(msg) = msg {
                ui_state.toast = Some((msg, std::time::Instant::now()));
                sound.0 = Some(crate::ui_sfx::UiSound::NotebookLog);
            }
            ui_state.notebook.show_entry(i);
        }
    }

    if ui_state.show_notebook && ui_state.fonts_ready {
        let mut open = true;
        match notebook::draw(ctx, &sim.world, &mut ui_state.notebook, &mut open) {
            Some(notebook::Action::TearOut(species)) => sim.world.notebook.remove(species),
            Some(notebook::Action::Nickname(species, name)) => {
                sim.world.species.set_nickname(species, &name)
            }
            Some(notebook::Action::Note(species, note)) => {
                sim.world.notebook.set_note(species, &note)
            }
            None => {}
        }
        ui_state.show_notebook = open;
    }

    if ui_state.show_help {
        let mut open = true;
        egui::Window::new("Help")
            .title_bar(false)
            .frame(hud::panel())
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .default_size([HELP_WIDTH, ctx.content_rect().height()])
            .show(ctx, |ui| {
                ui.set_width(HELP_WIDTH);
                let icon = |p: &egui::Painter, c, s, color| hud::icon_text(p, c, s, color, "?");
                open = hud::panel_title(ui, "Help", icon, "Close (H)");
                // (It scrolls if it's taller than the view.)
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() - 100.0)
                    .show(ui, help)
            });
        ui_state.show_help = open;
    }
    Ok(())
}

/// The event ticker, bottom left: the latest few events. Hovering it shows a chevron beside its
/// top corner that expands it into the whole history (filters and the full log), larger; the
/// chevron stays while it's expanded, to shrink it back.
fn event_ticker(
    ctx: &egui::Context,
    view: egui::Rect,
    world: &World,
    expanded: &mut bool,
    filter: &mut [bool; 4],
    selection: &mut Selection,
    cam: &mut CameraState,
) {
    const CHEVRON: f32 = 26.0;
    let id = egui::Id::new("events");
    // Hovered: the pointer over last frame's ticker (chevron slot included).
    let hovered = ctx
        .memory(|m| m.area_rect(id))
        .zip(ctx.pointer_hover_pos())
        .is_some_and(|(r, p)| r.expand(6.0).contains(p));
    egui::Area::new(id)
        .fixed_pos(view.left_bottom() + egui::vec2(10.0, -10.0))
        .pivot(egui::Align2::LEFT_BOTTOM)
        .interactable(true)
        .show(ctx, |ui| {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let frame = if *expanded { hud::panel() } else { hud::card() };
                frame.show(ui, |ui| {
                    // (Rows top to bottom inside, though the card and its chevron sit side by side.)
                    ui.vertical(|ui| {
                        if *expanded {
                            let width = (view.width() - 120.0).clamp(360.0, 760.0);
                            let height = (view.height() * 0.5).clamp(200.0, 520.0);
                            ui.set_width(width);
                            history(ui, world, filter, height, selection, cam);
                        } else {
                            ui.set_max_width(600.0);
                            recent_events(ui, world, selection, cam);
                        }
                    });
                });
                // The chevron's slot is always there (so the ticker doesn't shift), drawn only
                // when it's wanted. It makes no sound, like the other expand/fold controls.
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(CHEVRON, CHEVRON), egui::Sense::click());
                crate::ui_sfx::silent(&response);
                if *expanded || hovered {
                    let lit = response.hovered();
                    let p = ui.painter();
                    p.circle(
                        rect.center(),
                        CHEVRON * 0.5,
                        if lit {
                            egui::Color32::from_rgb(32, 49, 56)
                        } else {
                            hud::CARD_FILL
                        },
                        egui::Stroke::new(
                            1.0,
                            hud::ACCENT.gamma_multiply(if lit { 0.6 } else { 0.25 }),
                        ),
                    );
                    // Up to expand, down to shrink back.
                    let c = rect.center();
                    let dir = if *expanded { 1.0 } else { -1.0 };
                    let color = if lit { hud::ACCENT } else { hud::TEXT };
                    let stroke = egui::Stroke::new(1.8, color);
                    let (w, h) = (5.0, 2.8 * dir);
                    p.line_segment([c + egui::vec2(-w, -h), c + egui::vec2(0.0, h)], stroke);
                    p.line_segment([c + egui::vec2(0.0, h), c + egui::vec2(w, -h)], stroke);
                    let tip = if *expanded {
                        "Shrink the history (E)"
                    } else {
                        "Show the whole history (E)"
                    };
                    if response.on_hover_text(tip).clicked() {
                        *expanded = !*expanded;
                    }
                }
            });
        });
}

/// The ticker's latest few events.
fn recent_events(
    ui: &mut egui::Ui,
    world: &World,
    selection: &mut Selection,
    cam: &mut CameraState,
) {
    for e in world.events.entries.iter().rev().take(6).rev() {
        event_row(ui, world, e, selection, cam);
    }
}

/// One event: its date, and what happened (click to go there).
fn event_row(
    ui: &mut egui::Ui,
    world: &World,
    e: &evo_core::stats::Event,
    selection: &mut Selection,
    cam: &mut CameraState,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(format_game_date(e.time, &world.config.time))
                .weak()
                .monospace(),
        );
        let response = ui.add(
            egui::Label::new(egui::RichText::new(&e.text).color(event_color(e.kind)))
                .sense(egui::Sense::click()),
        );
        crate::ui_sfx::silent(&response);
        if response.clicked() {
            goto_event(e, world, selection, cam);
        }
    });
}

const EVENT_KINDS: [(EventKind, &str); 4] = [
    (EventKind::Species, "New species"),
    (EventKind::Extinction, "Extinctions"),
    (EventKind::Disaster, "Disasters"),
    (EventKind::Environment, "Environment"),
];

/// The expanded ticker: the whole event log, `height` tall, with filters.
fn history(
    ui: &mut egui::Ui,
    world: &World,
    filter: &mut [bool; 4],
    height: f32,
    selection: &mut Selection,
    cam: &mut CameraState,
) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("History").size(17.0).color(hud::TEXT));
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!(
                "{} events so far (the oldest are trimmed) · click one to go there",
                world.events.count
            ))
            .size(12.0)
            .weak(),
        );
    });
    ui.horizontal_wrapped(|ui| {
        for (i, (kind, name)) in EVENT_KINDS.iter().enumerate() {
            ui.checkbox(
                &mut filter[i],
                egui::RichText::new(*name).color(event_color(*kind)),
            );
        }
    });
    ui.separator();
    egui::ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            for e in &world.events.entries {
                let shown = EVENT_KINDS
                    .iter()
                    .position(|(k, _)| *k == e.kind)
                    .map(|i| filter[i])
                    .unwrap_or(true);
                if shown {
                    event_row(ui, world, e, selection, cam);
                }
            }
        });
}

/// Jump the camera to where an event happened (or to a member of its species).
fn goto_event(
    e: &evo_core::stats::Event,
    world: &World,
    selection: &mut Selection,
    cam: &mut CameraState,
) {
    if let Some(p) = e.pos {
        selection.follow = false;
        cam.director = false;
        cam.focus(Vec2::new(p.x, p.y), Some(2.0));
    } else if let Some(sp) = e.species {
        selection.species = Some(sp);
        if let Some(o) = world.organisms.iter().find(|o| o.species == sp) {
            selection.organism = Some(o.id);
            selection.follow = true;
            cam.focus(Vec2::new(o.pos.x, o.pos.y), None);
        }
    }
}

/// Minimal overlay for stream mode (UI hidden).
fn stream_overlay(ctx: &egui::Context, sim: &SimState, selection: &Selection) {
    let world = &sim.world;
    egui::Area::new(egui::Id::new("stream_top"))
        .anchor(egui::Align2::LEFT_TOP, egui::vec2(14.0, 12.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .fill(egui::Color32::from_black_alpha(140))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(clock_text(world)).size(18.0).strong());
                    ui.label(
                        egui::RichText::new(format!(
                            "{} organisms · {} species",
                            world.organisms.len(),
                            world.species.living().count()
                        ))
                        .size(15.0),
                    );
                });
        });
    egui::Area::new(egui::Id::new("stream_events"))
        .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(14.0, -12.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .fill(egui::Color32::from_black_alpha(140))
                .show(ui, |ui| {
                    ui.set_max_width(560.0);
                    for e in world.events.entries.iter().rev().take(4).rev() {
                        ui.label(
                            egui::RichText::new(&e.text)
                                .color(event_color(e.kind))
                                .size(15.0),
                        );
                    }
                });
        });
    if let Some(o) = selection.organism.and_then(|id| world.find(id)) {
        egui::Area::new(egui::Id::new("stream_card"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-14.0, -12.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(egui::Color32::from_black_alpha(140))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            swatch(ui, o.traits.color, 16.0);
                            ui.label(
                                egui::RichText::new(world.species.name(o.species))
                                    .size(17.0)
                                    .strong(),
                            );
                        });
                        ui.label(
                            egui::RichText::new(format!(
                                "{} · {} · generation {}",
                                o.activity.label(),
                                DIET_NAMES[o.traits.main_diet()],
                                o.generation
                            ))
                            .size(14.0),
                        );
                        ui.label(
                            egui::RichText::new(o.genome.to_string())
                                .monospace()
                                .size(13.0),
                        );
                    });
            });
    }
}

/// One piece of a shortcut in the help window.
enum Key {
    /// A keyboard key.
    K(&'static str),
    /// A mouse action.
    Mouse(&'static str),
    /// "or" between alternatives.
    Or,
    /// "+" between keys held together.
    Plus,
    /// A range of keys ("1 – 7").
    To,
}

const HELP_CAMERA: egui::Color32 = egui::Color32::from_rgb(110, 180, 245);
const HELP_WATCH: egui::Color32 = egui::Color32::from_rgb(120, 210, 120);
const HELP_TIME: egui::Color32 = egui::Color32::from_rgb(240, 205, 100);
const HELP_PANELS: egui::Color32 = egui::Color32::from_rgb(190, 150, 240);
const HELP_EVENTS: egui::Color32 = egui::Color32::from_rgb(240, 120, 110);
const HELP_GENOME: egui::Color32 = egui::Color32::from_rgb(255, 170, 60);
/// Width of the shortcut column.
const HELP_WIDTH: f32 = 992.0;
const HELP_KEYS_WIDTH: f32 = 172.0;

/// A key drawn as a keycap: a raised face over a darker edge.
fn key_cap(ui: &mut egui::Ui, text: &str, mouse: bool) {
    let font = egui::FontId::monospace(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font, egui::Color32::WHITE);
    let pad = egui::vec2(6.0, 2.0);
    let size = egui::vec2(
        (galley.size().x + 2.0 * pad.x).max(22.0),
        galley.size().y + 2.0 * pad.y + 3.0,
    );
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let (face, edge, border) = if mouse {
        (
            egui::Color32::from_rgb(45, 62, 82),
            egui::Color32::from_rgb(20, 28, 38),
            egui::Color32::from_rgb(90, 125, 160),
        )
    } else {
        (
            egui::Color32::from_gray(66),
            egui::Color32::from_gray(26),
            egui::Color32::from_gray(115),
        )
    };
    let radius = if mouse { 9.0 } else { 4.0 };
    let painter = ui.painter();
    painter.rect_filled(rect, radius, edge);
    let top = egui::Rect::from_min_max(rect.min, rect.max - egui::vec2(0.0, 3.0));
    painter.rect(
        top,
        radius,
        face,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        top.center() - galley.size() / 2.0,
        galley,
        egui::Color32::WHITE,
    );
}

fn help_section(ui: &mut egui::Ui, title: &str, color: egui::Color32) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(4.0, 18.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 2.0, color);
        ui.label(egui::RichText::new(title).strong().size(15.0).color(color));
    });
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 0.0, color.gamma_multiply(0.35));
    ui.add_space(4.0);
}

/// One shortcut: its keys in a fixed-width column, then what it does.
fn help_row(ui: &mut egui::Ui, keys: &[Key], what: &str) {
    help_row_width(ui, keys, what, HELP_KEYS_WIDTH);
}

fn help_row_width(ui: &mut egui::Ui, keys: &[Key], what: &str, width: f32) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(width, 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(width);
                ui.spacing_mut().item_spacing.x = 3.0;
                for k in keys {
                    match k {
                        Key::K(t) => key_cap(ui, t, false),
                        Key::Mouse(t) => key_cap(ui, t, true),
                        Key::Or => {
                            ui.label(egui::RichText::new("/").weak());
                        }
                        Key::Plus => {
                            ui.label(egui::RichText::new("+").weak());
                        }
                        Key::To => {
                            ui.label(egui::RichText::new("–").weak());
                        }
                    }
                }
            },
        );
        ui.add(egui::Label::new(what).wrap());
    });
}

fn help(ui: &mut egui::Ui) {
    use Key::*;
    ui.set_width(HELP_WIDTH);
    ui.columns(2, |cols| {
        let ui = &mut cols[0];
        help_section(ui, "Camera", HELP_CAMERA);
        help_row(ui, &[Mouse("Drag")], "Pan (any mouse button)");
        help_row(
            ui,
            &[K("W"), K("A"), K("S"), K("D"), Or, K("Arrows")],
            "Pan",
        );
        help_row(ui, &[Mouse("Scroll")], "Zoom");
        help_row(ui, &[K("Home")], "Show the whole world");
        help_row(ui, &[K("C")], "Auto camera: follows the action on its own");

        help_section(ui, "Watching", HELP_WATCH);
        help_row(
            ui,
            &[Mouse("Left click")],
            "Inspect an organism and follow it",
        );
        help_row(ui, &[K("F")], "Follow on / off");
        help_row(
            ui,
            &[Mouse("Right click")],
            "Inspect the water there: light, temperature, oxygen and more",
        );

        help_section(ui, "Time", HELP_TIME);
        help_row(ui, &[K("Space")], "Pause / resume");
        help_row(ui, &[K("1"), To, K("7")], "Speed, from ½× up to 64×");
        help_row(ui, &[K("+"), Or, K("-")], "Faster / slower");
        help_row(ui, &[K("F5")], "Quicksave");
        help_row(ui, &[K("Esc")], "Pause, with a menu: save, load, new world, rules…");

        let ui = &mut cols[1];
        // Short keys here, so a narrower key column.
        let help_row =
            |ui: &mut egui::Ui, keys: &[Key], what: &str| help_row_width(ui, keys, what, 100.0);
        help_section(ui, "Panels", HELP_PANELS);
        help_row(ui, &[K("Tab")], "Hide all the UI");
        help_row(ui, &[K("F11")], "Fullscreen");
        help_row(ui, &[K("Ctrl"), K("+"), Or, K("-")], "UI size (Ctrl 0: normal)");
        help_row(ui, &[K("L")], "Species list");
        help_row(ui, &[K("G")], "Charts and family tree");
        help_row(ui, &[K("E")], "History (expand the events)");
        help_row(ui, &[K("N")], "Field notebook");
        help_row(ui, &[K("T")], "Events");
        help_row(
            ui,
            &[K("M")],
            "Chemistry map: oxygen, CO2, nutrients, minerals, toxin, off",
        );
        help_row(ui, &[K("H"), Or, K("F1")], "This help");

        help_section(ui, "Acts of God", HELP_EVENTS);
        help_row(
            ui,
            &[Mouse("Bolt button")],
            "Acts of God: aim events, move or kill organisms, pour substances (Esc puts a tool down)",
        );
        help_row(ui, &[K("Ctrl"), Plus, K("1")], "Aim a plague");
        help_row(ui, &[K("Ctrl"), Plus, K("2")], "Aim an upwelling");
        help_row(ui, &[K("Ctrl"), Plus, K("3")], "Aim a meteor");
        help_row(ui, &[K("Ctrl"), Plus, K("4")], "Aim a rock wall");
        help_row(ui, &[K("Ctrl"), Plus, K("5")], "Aim a heat wave");
        help_row(ui, &[K("Ctrl"), Plus, K("6")], "Aim a cold snap");
        help_row(ui, &[K("Ctrl"), Plus, K("7")], "Aim a storm");
        help_row(ui, &[K("Ctrl"), Plus, K("8")], "Lower the sea");
    });

    help_section(ui, "Genome", HELP_GENOME);
    ui.label(
        "Each organism's genome is 84 bytes in eleven chromosomes. Every byte is one gene; \
         the inspector shows each gene's value and what it does.",
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for c in &evo_core::genome::CHROMOSOMES {
            // Keep each letter with its name when the row wraps.
            ui.horizontal(|ui| {
                key_cap(ui, &c.letter.to_string(), false);
                ui.label(c.name);
            });
            ui.add_space(6.0);
        }
    });
    ui.add_space(4.0);
    help_row_width(
        ui,
        &[K("P")],
        "Holds up to eight body parts (type and symmetry, size, placement). Parts can be \
         copied, lost, or turn into related kinds, so body plans evolve.",
        30.0,
    );
    help_row_width(
        ui,
        &[K("G")],
        "Chemistry: breathing oxygen or fermenting, oxygen- or mineral-based photosynthesis, \
         nutrient uptake, nitrogen fixation, toxins and resistance.",
        30.0,
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label("Genes shown in ");
        ui.label(egui::RichText::new("orange").color(HELP_GENOME).strong());
        ui.label(" mutated in this organism (they differ from its parent).");
    });
}
