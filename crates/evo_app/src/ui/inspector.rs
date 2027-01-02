//! Organism inspector: a card beside the toolbar with the organism's name and actions, and what
//! it is and does (`inspector/dashboard.rs`): dials, drives, diet, and the rest below.

mod anatomy;
mod cards;
mod dashboard;
mod karyotype;
mod lower;

use dashboard::CORAL;
pub use lower::Lower;

use bevy_egui::egui::{self, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2, vec2};
use evo_core::genome::gene_info;
use evo_core::organism::Carcass;
use evo_core::species::MAX_NICKNAME;
use evo_core::traits::describe_gene;
use evo_core::{Organism, World};

use super::hud::{self, ACCENT, CARD_FILL, MUTED, TEXT, round_button};
use super::{DIET_NAMES, color32, diet_color};
use crate::sim::Selection;

/// Width of the inspector card.
pub const WIDTH: f32 = 380.0;

const MUTATED: Color32 = Color32::from_rgb(255, 170, 60);
/// Its modifiers, and whatever they change.
const MODIFIER: Color32 = Color32::from_rgb(250, 222, 120);
const TRACK: Color32 = Color32::from_rgba_premultiplied(14, 16, 18, 18);
const DANGER: Color32 = Color32::from_rgb(235, 105, 95);
/// The blotches of the plague.
const PLAGUE: Color32 = Color32::from_rgb(205, 215, 60);

/// What the viewer asked for from the inspector.
pub enum Action {
    /// Sketch this organism in the field notebook.
    Record,
    /// It's already in the notebook: open it there.
    OpenNotebook,
    /// Nickname a species (empty: none).
    Nickname(u32, String),
}

// ---- Icons ----

fn icon_close(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let stroke = Stroke::new(1.8, color);
    let d = s * 0.6;
    p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
    p.line_segment([c + vec2(d, -d), c + vec2(-d, d)], stroke);
}

/// Crosshair: follow with the camera.
fn icon_follow(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    p.circle_stroke(c, s * 0.6, stroke);
    for k in 0..4 {
        let d = Vec2::angled(k as f32 * std::f32::consts::FRAC_PI_2);
        p.line_segment([c + d * s * 0.35, c + d * s * 1.0], stroke);
    }
    p.circle_filled(c, s * 0.15, color);
}

/// A dot in a dashed ring: highlight the species on the map.
fn icon_highlight(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    p.circle_filled(c, s * 0.3, color);
    for k in 0..8 {
        let a = k as f32 / 8.0 * std::f32::consts::TAU;
        let (d0, d1) = (Vec2::angled(a), Vec2::angled(a + 0.45));
        p.line_segment(
            [c + d0 * s * 0.85, c + d1 * s * 0.85],
            Stroke::new(1.5, color),
        );
    }
}

/// A name tag on a string: nickname the species.
fn icon_tag(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let at = |x: f32, y: f32| c + vec2(x, y) * s;
    p.add(egui::Shape::closed_line(
        vec![at(-0.9, 0.0), at(-0.4, -0.6), at(0.9, -0.6), at(0.9, 0.6), at(-0.4, 0.6)],
        stroke,
    ));
    p.circle_filled(at(-0.35, 0.0), s * 0.16, color);
}

// ---- Widgets ----

/// A rounded button with an icon and a label (if it has one), lit when `on`.
fn pill(
    ui: &mut egui::Ui,
    text: &str,
    on: bool,
    icon: impl FnOnce(&egui::Painter, Pos2, f32, Color32),
) -> egui::Response {
    let font = FontId::proportional(13.0);
    let width = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), TEXT)
        .size()
        .x;
    let (rect, response) = ui.allocate_exact_size(vec2(if text.is_empty() { 32.0 } else { width + 38.0 }, 28.0), Sense::click());
    crate::ui_sfx::hover_sound(&response);
    let hovered = response.hovered();
    let fill = if on {
        Color32::from_rgb(38, 86, 77)
    } else if hovered {
        Color32::from_rgb(32, 49, 56)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 8)
    };
    let stroke = if on {
        ACCENT
    } else {
        Color32::from_rgba_unmultiplied(150, 240, 210, if hovered { 110 } else { 45 })
    };
    let p = ui.painter();
    p.rect(
        rect,
        14.0,
        fill,
        Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    let color = if on || hovered { ACCENT } else { TEXT };
    icon(
        p,
        Pos2::new(rect.left() + 16.0, rect.center().y),
        7.0,
        color,
    );
    p.text(
        Pos2::new(rect.left() + 28.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        color,
    );
    response
}

/// A small tag: its text, and a coloured dot before it.
#[derive(Clone)]
struct Chip {
    text: &'static str,
    dot: Option<Color32>,
    /// Only the dot, with the text as a tooltip.
    folded: bool,
}

impl Chip {
    fn new(text: &'static str, dot: Option<Color32>) -> Self {
        Self { text, dot, folded: false }
    }

    fn width(&self, ui: &egui::Ui, scale: f32) -> f32 {
        if self.folded {
            return 20.0 * scale;
        }
        let font = FontId::proportional(12.0 * scale);
        let text = ui.painter().layout_no_wrap(self.text.into(), font, TEXT).size().x;
        text + if self.dot.is_some() { 25.0 } else { 14.0 } * scale
    }

    fn show(&self, ui: &mut egui::Ui, scale: f32) {
        let (rect, resp) = ui.allocate_exact_size(vec2(self.width(ui, scale), 20.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 10.0, Color32::from_rgba_unmultiplied(255, 255, 255, 12));
        let y = rect.center().y;
        if self.folded {
            p.circle_filled(rect.center(), 3.5, self.dot.unwrap_or(MUTED));
            resp.on_hover_text(self.text);
            return;
        }
        let mut x = rect.left() + 7.0 * scale;
        if let Some(c) = self.dot {
            p.circle_filled(Pos2::new(x + 3.0 * scale, y), 3.5 * scale, c);
            x += 11.0 * scale;
        }
        let font = FontId::proportional(12.0 * scale);
        p.text(Pos2::new(x, y), egui::Align2::LEFT_CENTER, self.text, font, TEXT);
    }
}

/// Something that changes back and forth, steadied so its label doesn't flicker.
#[derive(Clone)]
struct Steady<T> {
    /// Whose it is.
    of: u64,
    shown: T,
    /// How much of the last second or so it has been each of these (they add up to 1).
    shares: Vec<(T, f32)>,
}

impl<T: Copy + PartialEq> Steady<T> {
    /// How fast the past is forgotten (seconds).
    const MEMORY: f32 = 1.0;
    /// How much more than what's shown something must have been, to be shown instead.
    const LEAD: f32 = 0.3;

    fn new(of: u64, now: T) -> Self {
        Self { of, shown: now, shares: vec![(now, 1.0)] }
    }

    fn update(&mut self, now: T, dt: f32) -> T {
        let keep = (-dt / Self::MEMORY).exp();
        for (_, share) in &mut self.shares {
            *share *= keep;
        }
        match self.shares.iter_mut().find(|(x, _)| *x == now) {
            Some((_, share)) => *share += 1.0 - keep,
            None => self.shares.push((now, 1.0 - keep)),
        }
        self.shares.retain(|&(x, share)| share > 1e-3 || x == self.shown);
        let shown = self.shares.iter().find(|(x, _)| *x == self.shown).map_or(0.0, |x| x.1);
        if let Some(&(x, most)) = self.shares.iter().max_by(|a, b| a.1.total_cmp(&b.1))
            && most > shown + Self::LEAD
        {
            self.shown = x;
        }
        self.shown
    }
}

/// `now`, steadied from frame to frame (see [`Steady`]). `what` tells apart what's asked about
/// the same organism.
fn steady<T>(ui: &egui::Ui, o: &Organism, what: &str, now: T) -> T
where
    T: Copy + PartialEq + Send + Sync + 'static,
{
    let id = egui::Id::new(("steady", what));
    let dt = ui.input(|i| i.unstable_dt).min(0.1);
    let mut it = ui
        .data(|d| d.get_temp::<Steady<T>>(id))
        .filter(|it| it.of == o.id)
        .unwrap_or_else(|| Steady::new(o.id, now));
    let shown = it.update(now, dt);
    ui.data_mut(|d| d.insert_temp(id, it));
    shown
}

/// What it's doing and how it is, always on one line: if there's no room, its diet (also shown
/// below) is only a dot, then seeking a mate goes before what it does meanwhile, and then
/// they're all drawn smaller.
fn states(ui: &mut egui::Ui, world: &World, o: &Organism) {
    const GAP: f32 = 5.0;
    use evo_core::organism::Activity;
    let activity = steady(ui, o, "activity", o.activity);
    let courting = steady(ui, o, "courting", world.is_courting(o)) && activity != Activity::Courting;
    let diet = steady(ui, o, "diet", o.traits.main_diet());
    let stage = steady(ui, o, "stage", o.stage());
    let emaciated = steady(ui, o, "emaciated", o.is_emaciated());

    let mut chips = vec![Chip::new(activity.label(), None)];
    if courting {
        chips.push(Chip::new("Seeking a mate", None));
    }
    let diet_at = chips.len();
    chips.push(Chip::new(DIET_NAMES[diet], Some(diet_color(diet))));
    chips.push(Chip::new(stage.label(), None));
    if emaciated {
        chips.push(Chip::new("Emaciated", Some(DANGER)));
    }
    if world.has_plague(o) {
        chips.push(Chip::new("Plague", Some(PLAGUE)));
    }

    let room = ui.available_width();
    let width = |chips: &[Chip], scale: f32| {
        chips.iter().map(|c| c.width(ui, scale)).sum::<f32>() + GAP * (chips.len() - 1) as f32
    };
    if width(&chips, 1.0) > room {
        chips[diet_at].folded = true;
    }
    if courting && width(&chips, 1.0) > room {
        chips.remove(0);
    }
    let mut scale = 1.0;
    while width(&chips, scale) > room && scale > 0.5 {
        scale -= 0.02;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for chip in &chips {
            chip.show(ui, scale);
        }
    });
}

/// A section heading: small capitals and a faint rule.
fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(
        RichText::new(title.to_uppercase())
            .size(11.0)
            .color(MUTED)
            .strong(),
    );
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        0.0,
        Color32::from_rgba_unmultiplied(150, 240, 210, 30),
    );
    ui.add_space(4.0);
}

/// A labelled meter: a rounded track, filled by `fraction`, with the value at its end.
fn meter(ui: &mut egui::Ui, label: &str, fraction: f32, value: &str, color: Color32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    let p = ui.painter();
    p.text(
        Pos2::new(rect.left(), rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        MUTED,
    );
    let track = Rect::from_min_max(
        Pos2::new(rect.left() + 74.0, rect.center().y - 6.0),
        Pos2::new(rect.right(), rect.center().y + 6.0),
    );
    p.rect_filled(track, 6.0, TRACK);
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        let mut fill = track;
        fill.set_width((track.width() * f).max(track.height()));
        p.rect_filled(fill, 6.0, color.gamma_multiply(0.85));
    }
    p.text(
        Pos2::new(track.right() - 6.0, track.center().y),
        egui::Align2::RIGHT_CENTER,
        value,
        FontId::proportional(11.5),
        TEXT,
    );
}

/// A bulleted line.
fn bullet(ui: &mut egui::Ui, text: impl Into<String>, color: Color32) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 2.5, color);
        ui.add(egui::Label::new(RichText::new(text.into()).size(12.5)).wrap());
    });
}

// ---- The card ----

/// Show the inspector for organism `id` inside `rect`, its lower half as `lower` says.
pub fn show(
    ctx: &egui::Context,
    rect: Rect,
    world: &World,
    id: u64,
    selection: &mut Selection,
    lower: &mut Lower,
) -> Option<Action> {
    let mut action = None;
    egui::Area::new(egui::Id::new("inspector"))
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            // An area's room is last frame's size; give it the whole card's space.
            ui.set_max_size(rect.size());
            hud::panel().show(ui, |ui| {
                ui.style_mut().visuals.override_text_color = Some(TEXT);
                ui.set_width(hud::inside(rect.width()));
                let Some(o) = world.find(id) else {
                    gone(ui, selection);
                    return;
                };
                action = header(ui, world, o, selection);
                ui.add_space(8.0);
                dashboard::gauges(ui, world, o);
                ui.add_space(4.0);
                hud::scroll_to_edge(ui, rect.bottom(), hud::PAD, |ui| {
                    dashboard::show(ui, world, o, selection, lower);
                });
            });
        });
    action
}

/// The card for a carcass: what it was, and how much is left in it to eat.
pub fn show_carcass(
    ctx: &egui::Context,
    rect: Rect,
    world: &World,
    c: &Carcass,
    selection: &mut Selection,
) {
    egui::Area::new(egui::Id::new("inspector"))
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            ui.set_max_size(rect.size());
            hud::panel().show(ui, |ui| {
                ui.style_mut().visuals.override_text_color = Some(TEXT);
                ui.set_width(hud::inside(rect.width()));
                let title = species_title(world, c.species);
                let who = with_name(world, c.species, "Carcass".into());
                if title_row(ui, c.color, &title, &who) {
                    selection.carcass = None;
                }
                ui.add_space(6.0);
                // Energy and nutrients go together, whether it's eaten or rots.
                let left = 1.0 - c.consumed();
                let of = |now: f32| format!("{} of {}", amount(now), amount(now / left.max(1e-3)));
                meter(ui, "Energy", left, &of(c.energy), ACCENT);
                meter(ui, "Nutrients", left, &of(c.nutrients), diet_color(2));
            });
        });
}

/// An amount, with fewer decimals the bigger it is.
fn amount(x: f32) -> String {
    match x {
        x if x >= 100.0 => format!("{x:.0}"),
        x if x >= 10.0 => format!("{x:.1}"),
        x => format!("{x:.2}"),
    }
}

fn gone(ui: &mut egui::Ui, selection: &mut Selection) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Gone").size(18.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if round_button(ui, false, 14.0, icon_close)
                .on_hover_text("Close (Esc)")
                .clicked()
            {
                selection.organism = None;
                selection.follow = false;
            }
        });
    });
    ui.label(RichText::new("This organism has died.").color(MUTED));
}

/// Name, who it is, and the actions.
fn header(
    ui: &mut egui::Ui,
    world: &World,
    o: &Organism,
    selection: &mut Selection,
) -> Option<Action> {
    let who = format!("#{}  ·  generation {}", o.id, o.generation);
    let who = with_name(world, o.species, who);
    if title_row(ui, o.traits.color, &species_title(world, o.species), &who) {
        selection.organism = None;
        selection.follow = false;
    }
    ui.add_space(4.0);
    states(ui, world, o);
    ui.add_space(6.0);
    actions(ui, world, o, selection)
}

/// Its colour, species and what it is, and the button that closes the card. Returns whether
/// that was clicked.
fn title_row(ui: &mut egui::Ui, color: [f32; 3], title: &str, who: &str) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        // The body colour, as a cell.
        let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
        let p = ui.painter();
        p.circle_filled(r.center(), 12.0, color32(color));
        p.circle_stroke(
            r.center(),
            15.0,
            Stroke::new(1.2, ACCENT.gamma_multiply(0.5)),
        );
        p.circle_filled(
            r.center() + vec2(-3.0, 1.0),
            3.5,
            Color32::from_black_alpha(70),
        );
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - 40.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(title).size(17.0).strong());
            ui.label(RichText::new(who).size(12.0).color(MUTED));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            close = round_button(ui, false, 14.0, icon_close)
                .on_hover_text("Close (Esc)")
                .clicked();
        });
    });
    close
}

/// The buttons: follow it, highlight its species, sketch it in the notebook.
fn actions(
    ui: &mut egui::Ui,
    world: &World,
    o: &Organism,
    selection: &mut Selection,
) -> Option<Action> {
    let species = world.species.get(o.species);
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        if pill(
            ui,
            if selection.follow {
                "Following"
            } else {
                "Follow"
            },
            selection.follow,
            icon_follow,
        )
        .on_hover_text("Follow it with the camera (F)")
        .clicked()
        {
            selection.follow = !selection.follow;
        }
        if let Some(s) = species {
            let on = selection.species == Some(s.id);
            if pill(ui, "Species", on, icon_highlight)
                .on_hover_text("Highlight its species on the map")
                .clicked()
            {
                selection.species = if on { None } else { Some(s.id) };
                selection.reveal_species = !on;
            }
        }
        // A species' entry holds only so many sketches: once it's full, the rest of the
        // species shows as recorded too.
        let recorded = !world.can_record(o.id);
        let label = if recorded { "In notebook" } else { "Record" };
        let tip = if world.notebook.has_organism(o.id) {
            "In your notebook. Click to open."
        } else if recorded {
            "This species' page is full. Click to open."
        } else {
            "Sketch it in your notebook"
        };
        if pill(ui, label, recorded, hud::icon_book)
            .on_hover_text(tip)
            .clicked()
        {
            action = Some(if recorded {
                Action::OpenNotebook
            } else {
                Action::Record
            });
        }
        let named = world.notebook_species(o.species);
        let tip = format!("Give {} a nickname", world.species.name(named));
        let naming = naming_id();
        let open = ui.data(|d| d.get_temp::<Naming>(naming)).is_some_and(|n| n.species == named);
        if pill(ui, "", open, icon_tag).on_hover_text(tip).clicked() {
            ui.data_mut(|d| {
                if open {
                    d.remove::<Naming>(naming);
                } else {
                    d.insert_temp(naming, Naming { species: named, started: false });
                }
            });
        }
    });
    nickname_field(ui, world, o).or(action)
}

/// The species being nicknamed, and whether its text box has had the cursor yet.
#[derive(Clone, Copy)]
struct Naming {
    species: u32,
    started: bool,
}

/// The nickname's text box, and where its `Naming` is kept.
fn naming_id() -> egui::Id {
    egui::Id::new("nickname field")
}

/// A box to type its species' nickname in, if it was asked for. It closes when it's left.
fn nickname_field(ui: &mut egui::Ui, world: &World, o: &Organism) -> Option<Action> {
    let (id, species) = (naming_id(), world.notebook_species(o.species));
    let naming = ui
        .data(|d| d.get_temp::<Naming>(id))
        .filter(|n| n.species == species)?;
    // (The click that asked for it would count as one outside it: it opens once that's over.)
    if !naming.started && ui.input(|i| i.pointer.any_released()) {
        return None;
    }
    ui.add_space(6.0);
    let mut text = world.species.nicknames.get(&species).cloned().unwrap_or_default();
    let r = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(id)
            .char_limit(MAX_NICKNAME)
            .hint_text(format!("Nickname for {}", world.species.name(species)))
            .desired_width(f32::INFINITY),
    );
    if !naming.started {
        r.request_focus();
        ui.data_mut(|d| d.insert_temp(id, Naming { started: true, ..naming }));
    } else if !r.has_focus()
        // (Clicking the button again closes it too.)
        && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released())
    {
        ui.data_mut(|d| d.remove::<Naming>(id));
    }
    r.changed().then_some(Action::Nickname(species, text))
}

/// `who`, after its species' scientific name if the title is a nickname.
fn with_name(world: &World, species: u32, who: String) -> String {
    let named = world.notebook_species(species);
    match world.species.nickname(named) {
        Some(_) => format!("{}\n{who}", world.species.name(named)),
        None => who,
    }
}

/// A species' name, or what it's a variant of.
fn species_title(world: &World, species: u32) -> String {
    let named = world.species.get(species).map(|s| s.established).unwrap_or(false);
    if named {
        world.species.called(species).to_string()
    } else {
        match world.species.established_ancestor(species) {
            Some(a) => format!("Variant of {}", world.species.called(a)),
            None => "Unnamed variant".into(),
        }
    }
}

/// An energy rate, with more decimals when it's small.
fn rate(x: f32) -> String {
    if x.abs() >= 0.01 {
        format!("{x:.3}")
    } else {
        format!("{x:.4}")
    }
}

/// Energy one inclusion gives its host (or takes from it), in words.
fn host_flow(flow: f32) -> String {
    if flow >= 0.00005 {
        format!("gives +{}/s", rate(flow))
    } else if flow <= -0.00005 {
        format!("takes {}/s", rate(-flow))
    } else {
        "neither gives nor takes".into()
    }
}

/// Nutrients one inclusion gives its host (or draws from it), in words, if any.
fn host_nutrient_flow(flow: f32) -> Option<String> {
    if flow >= 0.00005 {
        Some(format!("nutrients: gives +{}/s", rate(flow)))
    } else if flow <= -0.00005 {
        Some(format!("nutrients: takes {}/s", rate(-flow)))
    } else {
        None
    }
}

/// A clickable row naming an organism: its colour, `text`, and `detail` at the right, with an
/// optional `note` in small print under the name.
fn organism_row(
    ui: &mut egui::Ui,
    color: [f32; 3],
    text: &str,
    detail: &str,
    note: Option<String>,
) -> egui::Response {
    let w = ui.available_width();
    let height = if note.is_some() { 36.0 } else { 22.0 };
    let (full, resp) = ui.allocate_exact_size(vec2(w, height), Sense::click());
    let r = Rect::from_min_size(full.min, vec2(w, 22.0));
    crate::ui_sfx::hover_sound(&resp);
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(full, 6.0, Color32::from_rgba_unmultiplied(255, 255, 255, 12));
    }
    if let Some(note) = &note {
        p.text(
            Pos2::new(r.right() - 4.0, r.bottom() + 5.0),
            egui::Align2::RIGHT_CENTER,
            note,
            FontId::proportional(11.5),
            MUTED,
        );
    }
    let c = Pos2::new(r.left() + 9.0, r.center().y);
    p.circle_filled(c, 5.0, color32(color));
    p.circle_stroke(c, 7.0, Stroke::new(1.0, ACCENT.gamma_multiply(0.4)));
    let detail_w = p
        .layout_no_wrap(detail.to_string(), FontId::proportional(12.0), MUTED)
        .size()
        .x;
    let room = r.width() - 26.0 - detail_w - 12.0;
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_string(),
        FontId::proportional(12.5),
        if resp.hovered() { ACCENT } else { TEXT },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(20.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    p.galley(
        Pos2::new(r.left() + 22.0, r.center().y - galley.size().y * 0.5),
        galley,
        TEXT,
    );
    p.text(
        Pos2::new(r.right() - 4.0, r.center().y),
        egui::Align2::RIGHT_CENTER,
        detail,
        FontId::proportional(12.0),
        MUTED,
    );
    resp.on_hover_text("Select it")
}

/// Whose inside it lives, or what lives inside it, with clickable rows to go to them.
fn symbiosis(ui: &mut egui::Ui, world: &World, o: &Organism, selection: &mut Selection) {
    if let Some(host) = world.host_of(o.id) {
        section(ui, "Living inside");
        let name = format!("{} #{}", species_title(world, host.species), host.id);
        let note = host_nutrient_flow(o.host_nutrient_flow);
        if organism_row(ui, host.traits.color, &name, &host_flow(o.host_flow), note).clicked() {
            selection.organism = Some(host.id);
        }
    }
    if !o.inclusions.is_empty() {
        section(ui, "Living inside it");
        for inc in &o.inclusions {
            let name = format!("{} #{}", species_title(world, inc.species), inc.id);
            let note = host_nutrient_flow(inc.host_nutrient_flow);
            if organism_row(ui, inc.traits.color, &name, &host_flow(inc.host_flow), note)
                .clicked()
            {
                selection.organism = Some(inc.id);
            }
        }
        if o.inclusions.len() > 1 {
            let total: f32 = o.inclusions.iter().map(|i| i.host_flow).sum();
            let mut text = if total >= 0.00005 {
                format!("In all, they give it +{} energy/s", rate(total))
            } else if total <= -0.00005 {
                format!("In all, they take {} energy/s from it", rate(-total))
            } else {
                "In all, they neither give it energy nor take any".into()
            };
            let nutrients: f32 = o.inclusions.iter().map(|i| i.host_nutrient_flow).sum();
            if nutrients >= 0.00005 {
                text += &format!(", and give it +{} nutrients/s", rate(nutrients));
            } else if nutrients <= -0.00005 {
                text += &format!(", and take {} nutrients/s", rate(-nutrients));
            }
            text += ".";
            ui.label(RichText::new(text).size(12.0).color(MUTED));
        }
    }
}

pub(crate) fn body(ui: &mut egui::Ui, world: &World, o: &Organism) {
    let t = &o.traits;
    let aspect = 1.0 + 3.0 * t.elongation;
    let form = if aspect < 1.15 {
        "Round".to_string()
    } else {
        format!("Elongated ({aspect:.1}:1)")
    };
    let segments = if t.segments > 1 {
        format!(" in {} segments", t.segments)
    } else {
        String::new()
    };
    let count = match t.part_count {
        0 => "no parts".to_string(),
        1 => "1 part".to_string(),
        n => format!("{n} parts"),
    };
    section(ui, "Shape");
    ui.label(RichText::new(format!("{form} body{segments}, with {count}.")).size(12.5));

    if t.part_count > 0 {
        section(ui, "Parts");
    }
    anatomy::tiles(ui, o, &[], 5.0);

    section(ui, "Abilities");
    for (_, line) in abilities(world, o) {
        bullet(ui, line, ACCENT.gamma_multiply(0.8));
    }
}

/// What an ability is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    Moving,
    Sensing,
    Feeding,
    Defence,
    /// Living inside others, or having others inside.
    Company,
}

/// What its body lets it do, one line each.
fn abilities(world: &World, o: &Organism) -> Vec<(For, String)> {
    let t = &o.traits;
    let mut out: Vec<(For, String)> = Vec::new();
    // Organs only allow movement in some directions relative to the body.
    let directions = |at: &dyn Fn(f32) -> f32| {
        let pi = std::f32::consts::PI;
        let sides = at(pi * 0.5).max(at(-pi * 0.5));
        let speed = |x: f32| x * o.radius.sqrt();
        let mut v = vec![format!("forward {:.0}", speed(at(0.0)))];
        if at(pi) > 0.05 {
            v.push(format!("back {:.0}", speed(at(pi))));
        }
        if sides > 0.05 {
            v.push(format!("sideways {:.0}", speed(sides)));
        }
        format!("{} u/s", v.join(", "))
    };
    if t.speed_coeff > 0.0 {
        out.push((For::Moving, format!("Swims {}", directions(&|a| t.swim_toward(a)))));
    }
    if t.crawl_coeff > 0.0 {
        out.push((For::Moving, format!(
            "Walks on rock {}",
            directions(&|a| t.crawl_toward(a))
        )));
    }
    if t.turn_rate > 0.0 {
        out.push((For::Moving, format!("Turns {:.0}°/s", t.turn_rate.to_degrees())));
    } else if t.walk_turn > 0.0 {
        out.push((For::Moving, format!(
            "Turns {:.0}°/s while walking",
            t.walk_turn.to_degrees()
        )));
    } else if t.is_motile() {
        out.push((For::Moving, "Can't turn".into()));
    }
    if t.anchor > 0.0 {
        out.push((For::Moving, if o.latch.is_some() {
            "Latched onto a bigger organism".into()
        } else if o.anchored {
            "Anchored to rock".into()
        } else {
            "Anchors to rock or much bigger organisms".into()
        }));
    } else if t.grip > 0.05 {
        out.push((For::Moving, format!("Grips rock ({:.0}%)", t.grip * 100.0)));
    }
    let cap = world.config.genes.sense_cap;
    let widened = |n: u8, one: &str, many: &str| match n {
        0 => String::new(),
        1 => format!(", thanks to 1 {one}"),
        n => format!(", thanks to {n} {many}"),
    };
    // (The rings are drawn by `draw_overlays` in render/mod.rs.)
    out.push((For::Sensing, format!(
        "Sees organisms, carcasses and light within {:.0} u (blue ring){}",
        (t.sight_radii * o.radius).min(cap),
        widened(t.eye_count, "eye", "eyes"),
    )));
    out.push((For::Sensing, format!(
        "Smells chemicals and feels temperature within {:.0} u (orange ring){}",
        (t.smell_radii * o.radius).min(cap),
        widened(t.antenna_count, "antenna", "antennae"),
    )));
    if t.grasp_count > 0 {
        let reach = t.grasps[..t.grasp_count as usize]
            .iter()
            .map(|z| z.radius)
            .fold(0.0, f32::max);
        out.push((For::Feeding, format!(
            "Tentacles grab food within {:.0} u",
            reach * o.radius
        )));
    }
    if t.light_span > 1.01 {
        out.push((For::Feeding, format!("Catches light over {:.1}× the width", t.light_span)));
    }
    if t.filter > 0.01 {
        out.push((For::Feeding, format!("Eats marine snow {:.1}× as fast", 1.0 + t.filter)));
    }
    // Plates and spines guard the side they're on.
    let sides = |v: &[f32; 4], scale: f32| {
        let names = ["front", "left", "back", "right"];
        let max = v.iter().cloned().fold(0.0, f32::max);
        if v.iter().all(|x| (x - max).abs() < 0.05) {
            format!("{:.0}% all round", max * scale * 100.0)
        } else {
            names
                .iter()
                .zip(v)
                .map(|(n, x)| format!("{n} {:.0}%", x * scale * 100.0))
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    if t.armor > 0.01 {
        out.push((For::Defence, format!(
            "Shell blocks {}",
            sides(&t.armor_sides, world.config.feeding.armor_protection)
        )));
    }
    if t.spikes > 0.01 {
        out.push((For::Defence, format!(
            "Spines hurt attackers: {}",
            sides(&t.spikes_sides, 1.0)
        )));
    }
    if t.jaws > 0.01 {
        out.push((For::Feeding, format!("Bite ×{:.1}", 0.2 + 1.8 * t.jaws)));
    }
    if let Some(bulb) = t.decoys.first() {
        out.push((For::Feeding, format!(
            "Lure looks like an organism of radius {:.1}",
            bulb.z * o.radius
        )));
    }
    let survive = world.config.symbiosis.survival * t.resist_digestion;
    if survive >= 0.01 {
        out.push((For::Company, format!(
            "{:.0}% chance to survive being swallowed and live inside the predator",
            survive * 100.0
        )));
    }
    if t.digest > 0.02 {
        out.push((For::Company, format!("Digests what lives inside it ({:.0}%)", t.digest * 100.0)));
    }
    out
}

/// An open/closed chevron.
fn chevron(p: &egui::Painter, c: Pos2, open: bool) {
    let pts = if open {
        vec![c + vec2(-4.0, -2.0), c + vec2(0.0, 2.5), c + vec2(4.0, -2.0)]
    } else {
        vec![c + vec2(-2.0, -4.0), c + vec2(2.5, 0.0), c + vec2(-2.0, 4.0)]
    };
    p.add(egui::Shape::line(pts, Stroke::new(1.5, MUTED)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_change_but_dont_flicker() {
        const DT: f32 = 1.0 / 60.0;
        let mut it = Steady::new(1, 'a');
        // Back and forth, evenly, for a few frames each: it stays what it was.
        for k in 0..1000 {
            assert_eq!(it.update(if k / 6 % 2 == 0 { 'b' } else { 'a' }, DT), 'a', "frame {k}");
        }
        // A real change shows within a second.
        let frames = (0..).find(|_| it.update('b', DT) == 'b').unwrap();
        assert!((5..60).contains(&frames), "{frames}");
        // Mostly one, with blinks of another.
        for k in 0..1000 {
            assert_eq!(it.update(if k % 10 == 0 { 'c' } else { 'b' }, DT), 'b');
        }
    }

    /// However much there is to say of it, the labels keep to one line inside the card.
    #[test]
    fn the_labels_fit_on_one_line() {
        use evo_core::organism::Activity;
        let mut config = evo_core::Config::default();
        config.population.initial = 1;
        let mut world = World::new(config);
        let species = world.organisms[0].species;
        for (activity, worst) in [(Activity::Inside, true), (Activity::Grazing, true), (Activity::Drifting, false)] {
            let o = &mut world.organisms[0];
            (o.activity, o.grown) = (activity, true);
            if worst {
                (o.mass, o.frame) = (o.traits.adult_mass * 0.5, o.traits.adult_mass * 1.5);
                world.act_plague(species);
                assert!(world.has_plague(&world.organisms[0]) && world.organisms[0].is_emaciated());
            }
            let (ctx, mut size) = (egui::Context::default(), Vec2::ZERO);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, 300.0))),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                ui.set_width(hud::inside(WIDTH));
                size = ui.scope(|ui| states(ui, &world, &world.organisms[0])).response.rect.size();
            });
            assert!(size.x <= hud::inside(WIDTH) + 0.5 && size.y < 25.0, "{activity:?}: {size:?}");
        }
    }

    #[test]
    fn a_species_can_be_nicknamed() {
        let mut config = evo_core::Config::default();
        config.population.initial = 1;
        let mut world = World::new(config);
        let id = world.organisms[0].id;
        let (ctx, mut selection) = (egui::Context::default(), Selection::default());
        let mut frame = |world: &mut World, events: Vec<egui::Event>| {
            let card = Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, 700.0));
            let input = egui::RawInput {
                screen_rect: Some(card),
                events,
                ..Default::default()
            };
            let mut action = None;
            let out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                action = show(&ctx, card, world, id, &mut selection, &mut Lower::default()).or(action.take());
            });
            if let Some(Action::Nickname(species, name)) = action {
                world.species.set_nickname(species, &name);
            }
            let mut at = None;
            for s in out.shapes {
                if let egui::Shape::Text(t) = s.shape
                    && ["Record", "In notebook"].contains(&t.galley.text())
                {
                    // (The nickname's has no words: it's the next one along.)
                    at = Some(t.visual_bounding_rect().right_center() + vec2(32.0, 0.0));
                }
            }
            at
        };
        frame(&mut world, vec![]);
        // (The card's first frame only measures it.)
        let pos = frame(&mut world, vec![]).expect("the button");
        let mut click = |world: &mut World, pos| {
            for pressed in [true, false] {
                let button = egui::PointerButton::Primary;
                let modifiers = Default::default();
                let press = egui::Event::PointerButton { pos, button, pressed, modifiers };
                frame(world, vec![egui::Event::PointerMoved(pos), press]);
            }
            frame(world, vec![]);
            for c in "Bob".chars() {
                frame(world, vec![egui::Event::Text(c.to_string())]);
            }
        };
        click(&mut world, pos);
        assert_eq!(world.species.called(0), "Bob");
        // Again closes the box: nothing more is typed.
        click(&mut world, pos);
        assert_eq!(world.species.called(0), "Bob");
    }
}
