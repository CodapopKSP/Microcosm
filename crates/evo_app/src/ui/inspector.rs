//! Organism inspector: a card beside the toolbar with the organism's name and actions, and
//! tabs for an overview (vitals, stats, diet), its body plan, its chemistry and its genome.

use bevy_egui::egui::{self, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2, vec2};
use evo_core::genome::{CHROMOSOMES, gene_code, gene_info};
use evo_core::parts::{self, BodyShape};
use evo_core::traits::{describe_gene, describe_slot, format_game_duration};
use evo_core::{Organism, World};

use super::hud::{self, ACCENT, CARD_FILL, MUTED, TEXT, round_button};
use super::{DIET_NAMES, color32, diet_color};
use crate::sim::Selection;

/// Width of the inspector card.
pub const WIDTH: f32 = 380.0;

const MUTATED: Color32 = Color32::from_rgb(255, 170, 60);
const TRACK: Color32 = Color32::from_rgba_premultiplied(14, 16, 18, 18);
const DANGER: Color32 = Color32::from_rgb(235, 105, 95);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Overview,
    Body,
    Chemistry,
    Genome,
}

const TABS: [(Tab, &str); 4] = [
    (Tab::Overview, "Overview"),
    (Tab::Body, "Body"),
    (Tab::Chemistry, "Chemistry"),
    (Tab::Genome, "Genome"),
];

/// What the viewer asked for from the inspector.
pub enum Action {
    /// Sketch this organism in the field notebook.
    Record,
    /// It's already in the notebook: open it there.
    OpenNotebook,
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

// ---- Widgets ----

/// A rounded button with an icon and a label, lit when `on`.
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
    let (rect, response) = ui.allocate_exact_size(vec2(width + 38.0, 28.0), Sense::click());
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

/// A small tag with a coloured dot.
fn chip(ui: &mut egui::Ui, text: &str, dot: Option<Color32>) {
    let font = FontId::proportional(12.0);
    let width = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), TEXT)
        .size()
        .x;
    let pad = if dot.is_some() { 25.0 } else { 14.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width + pad, 20.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(
        rect,
        10.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, 12),
    );
    let mut x = rect.left() + 7.0;
    if let Some(c) = dot {
        p.circle_filled(Pos2::new(x + 3.0, rect.center().y), 3.5, c);
        x += 11.0;
    }
    p.text(
        Pos2::new(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        TEXT,
    );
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

/// Pairs of (label, value) in two columns.
fn stats(ui: &mut egui::Ui, id: &str, rows: &[(&str, String)]) {
    egui::Grid::new(id)
        .num_columns(4)
        .spacing([10.0, 3.0])
        .min_col_width(40.0)
        .show(ui, |ui| {
            for pair in rows.chunks(2) {
                for (label, value) in pair {
                    ui.label(RichText::new(*label).size(12.5).color(MUTED));
                    ui.label(RichText::new(value).size(12.5));
                }
                ui.end_row();
            }
        });
}

/// A bulleted line.
fn bullet(ui: &mut egui::Ui, text: impl Into<String>, color: Color32) {
    ui.horizontal_wrapped(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 2.5, color);
        ui.label(RichText::new(text.into()).size(12.5));
    });
}

/// The tab bar: one rounded track with the open tab lit.
fn tabs(ui: &mut egui::Ui, tab: &mut Tab) {
    hud::tab_bar(ui, tab, &TABS);
}

// ---- The card ----

/// Show the inspector for organism `id` inside `rect`.
pub fn show(
    ctx: &egui::Context,
    rect: Rect,
    world: &World,
    id: u64,
    selection: &mut Selection,
    tab: &mut Tab,
) -> Option<Action> {
    let mut action = None;
    egui::Area::new(egui::Id::new("inspector"))
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            // An area's room is last frame's size; give it the whole card's space.
            ui.set_max_size(rect.size());
            hud::card().show(ui, |ui| {
                ui.style_mut().visuals.override_text_color = Some(TEXT);
                let inner_w = rect.width() - 24.0;
                ui.set_width(inner_w);
                let Some(o) = world.find(id) else {
                    gone(ui, selection);
                    return;
                };
                action = header(ui, world, o, selection);
                ui.add_space(8.0);
                tabs(ui, tab);
                ui.add_space(4.0);
                // Down to the bottom of the card's space, less its margin.
                let room = rect.bottom() - ui.cursor().top() - 10.0;
                egui::ScrollArea::vertical()
                    .max_height(room.max(120.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(inner_w - 10.0);
                        match tab {
                            Tab::Overview => overview(ui, world, o, selection),
                            Tab::Body => body(ui, world, o),
                            Tab::Chemistry => chemistry(ui, world, o),
                            Tab::Genome => genome(ui, world, o),
                        }
                        ui.add_space(4.0);
                    });
            });
        });
    action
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
    let t = &o.traits;
    let species = world.species.get(o.species);
    let title = species_title(world, o.species);
    let mut action = None;
    ui.horizontal(|ui| {
        // The body colour, as a cell.
        let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
        let p = ui.painter();
        p.circle_filled(r.center(), 12.0, color32(t.color));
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
            ui.label(RichText::new(&title).size(17.0).strong());
            ui.label(
                RichText::new(format!("#{}  ·  generation {}", o.id, o.generation))
                    .size(12.0)
                    .color(MUTED),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if round_button(ui, false, 14.0, icon_close)
                .on_hover_text("Close (Esc)")
                .clicked()
            {
                selection.organism = None;
                selection.follow = false;
            }
        });
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        chip(ui, o.activity.label(), None);
        let diet = t.main_diet();
        chip(ui, DIET_NAMES[diet], Some(diet_color(diet)));
        chip(ui, if o.is_adult() { "Adult" } else { "Juvenile" }, None);
    });
    ui.add_space(6.0);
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
        .on_hover_text("Keep the camera on it (F)")
        .clicked()
        {
            selection.follow = !selection.follow;
        }
        if let Some(s) = species {
            let on = selection.species == Some(s.id);
            if pill(ui, "Highlight species", on, icon_highlight)
                .on_hover_text("Ring every member of its species on the map")
                .clicked()
            {
                selection.species = if on { None } else { Some(s.id) };
            }
        }
        // A species' entry holds only so many sketches: once it's full, the rest of the
        // species shows as recorded too.
        let recorded = !world.can_record(o.id);
        let label = if recorded { "In notebook" } else { "Record" };
        let tip = if world.notebook.has_organism(o.id) {
            "Sketched in your Field Notebook: click to open it there"
        } else if recorded {
            "Its species' page in your Field Notebook is full: click to open it there"
        } else {
            "Sketch it in your Field Notebook, under its species"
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
    });
    action
}

/// A species' name, or what it's a variant of.
fn species_title(world: &World, species: u32) -> String {
    let named = world.species.get(species).map(|s| s.established).unwrap_or(false);
    if named {
        world.species.name(species).to_string()
    } else {
        match world.species.established_ancestor(species) {
            Some(a) => format!("Variant of {}", world.species.name(a)),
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

fn overview(ui: &mut egui::Ui, world: &World, o: &Organism, selection: &mut Selection) {
    let t = &o.traits;
    let tc = &world.config.time;
    section(ui, "Vitals");
    meter(
        ui,
        "Energy",
        o.energy / o.max_energy().max(1e-6),
        &format!("{:.2} / {:.2}", o.energy, o.max_energy()),
        Color32::from_rgb(225, 190, 80),
    );
    meter(
        ui,
        "Health",
        o.hp / o.max_hp().max(1e-6),
        &format!("{:.2} / {:.2}", o.hp, o.max_hp()),
        Color32::from_rgb(220, 95, 95),
    );
    meter(
        ui,
        "Growth",
        o.mass / t.adult_mass,
        &format!("radius {:.1} / {:.1}", o.radius, t.adult_radius),
        Color32::from_rgb(95, 165, 225),
    );
    let max_n = o.max_nutrients(&world.config).max(1e-6);
    meter(
        ui,
        "Nutrients",
        o.nutrients / max_n,
        &format!("{:.2} / {:.2}", o.nutrients, max_n),
        Color32::from_rgb(105, 195, 115),
    );
    meter(
        ui,
        "Age",
        o.age / t.lifespan,
        &format!(
            "{} / {}",
            format_game_duration(o.age, tc),
            format_game_duration(t.lifespan, tc)
        ),
        Color32::from_rgb(150, 150, 195),
    );

    section(ui, "Now");
    stats(
        ui,
        "inspector_stats",
        &[
            ("Gaining", format!("{:.3}/s", o.gain_rate)),
            ("Spending", format!("{:.3}/s", o.cost_rate)),
            ("Water", format!("{:.1} °C", o.temperature)),
            (
                "Comfort",
                format!("{:.0} ± {:.0} °C", t.temp_pref, t.temp_tol),
            ),
            (
                "Depth",
                format!("{:.0}", world.sea_level() - o.pos.y),
            ),
            ("Upkeep", format!("×{:.2}", t.upkeep)),
            ("Offspring", o.offspring.to_string()),
            ("Kills", o.kills.to_string()),
        ],
    );
    symbiosis(ui, world, o, selection);

    section(ui, "Diet");
    let caps = [t.photo, t.chemo, t.scavenge, t.hunt];
    let names = ["Sunlight", "Minerals", "Dead matter", "Prey"];
    for (i, cap) in caps.iter().enumerate() {
        meter(
            ui,
            names[i],
            *cap,
            &format!("{:.0}%", cap * 100.0),
            diet_color(i),
        );
    }
}

pub(crate) fn body(ui: &mut egui::Ui, world: &World, o: &Organism) {
    let t = &o.traits;
    let shape = BodyShape::from_genome(&o.genome);
    let list = parts::decode_parts(&o.genome);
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

    section(ui, "Parts");
    if list.is_empty() {
        ui.label(
            RichText::new("No body parts: it drifts, sensing only what's right around it.")
                .size(12.5)
                .color(MUTED),
        );
    }
    for p in &list {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(26.0, 18.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(r, 5.0, Color32::from_rgba_unmultiplied(150, 240, 210, 28));
            painter.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                format!("P{}", p.slot + 1),
                FontId::monospace(11.0),
                ACCENT,
            );
            ui.add(egui::Label::new(RichText::new(parts::describe(p, &shape)).size(12.5)).wrap())
                .on_hover_text(p.kind.role());
        });
    }

    section(ui, "Abilities");
    for line in abilities(world, o) {
        bullet(ui, line, ACCENT.gamma_multiply(0.8));
    }
}

/// What its body lets it do, one line each.
fn abilities(world: &World, o: &Organism) -> Vec<String> {
    let t = &o.traits;
    let mut out: Vec<String> = Vec::new();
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
        out.push(format!("Swims {}", directions(&|a| t.swim_toward(a))));
    }
    if t.crawl_coeff > 0.0 {
        out.push(format!(
            "Walks on rock {}",
            directions(&|a| t.crawl_toward(a))
        ));
    }
    if t.turn_rate > 0.0 {
        out.push(format!("Turns {:.0}°/s", t.turn_rate.to_degrees()));
    } else if t.walk_turn > 0.0 {
        out.push(format!(
            "Turns {:.0}°/s while walking",
            t.walk_turn.to_degrees()
        ));
    } else if t.is_motile() {
        out.push("Can't turn".into());
    }
    if t.anchor > 0.0 {
        out.push(if o.latch.is_some() {
            "Latched onto a bigger organism".into()
        } else if o.anchored {
            "Anchored to rock".into()
        } else {
            "Anchors to rock, or to much bigger organisms, when it touches them".into()
        });
    } else if t.grip > 0.05 {
        out.push(format!("Grips rock ({:.0}%)", t.grip * 100.0));
    }
    let cap = world.config.genes.sense_cap;
    let widened = |n: u8, one: &str, many: &str| match n {
        0 => String::new(),
        1 => format!(", widened by 1 {one}"),
        n => format!(", widened by {n} {many}"),
    };
    // (The rings are drawn by `draw_overlays` in render/mod.rs.)
    out.push(format!(
        "Sees light, creatures and carcasses {:.0} u around (blue ring){}",
        (t.sight_radii * o.radius).min(cap),
        widened(t.eye_count, "eye", "eyes"),
    ));
    out.push(format!(
        "Smells chemicals and feels temperature {:.0} u around (dashed orange ring){}",
        (t.smell_radii * o.radius).min(cap),
        widened(t.antenna_count, "antenna", "antennae"),
    ));
    if t.grasp_count > 0 {
        let reach = t.grasps[..t.grasp_count as usize]
            .iter()
            .map(|z| z.radius)
            .fold(0.0, f32::max);
        out.push(format!(
            "Tentacles grab within {:.0} u and pull to the mouth",
            reach * o.radius
        ));
    }
    if t.light_span > 1.01 {
        out.push(format!("Catches light ×{:.1} wide", t.light_span));
    }
    if t.filter > 0.01 {
        out.push(format!("Filters marine snow ×{:.1}", 1.0 + t.filter));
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
        out.push(format!(
            "Shell blocks {}",
            sides(&t.armor_sides, world.config.feeding.armor_protection)
        ));
    }
    if t.spikes > 0.01 {
        out.push(format!(
            "Spines hurt attackers: {}",
            sides(&t.spikes_sides, 1.0)
        ));
    }
    if t.jaws > 0.01 {
        out.push(format!("Bite ×{:.1}", 0.2 + 1.8 * t.jaws));
    }
    if t.lure > 0.01 {
        out.push(format!("Glowing lure ({:.0}%)", t.lure * 100.0));
    }
    let survive = world.config.symbiosis.survival * t.resist_digestion;
    if survive >= 0.01 {
        out.push(format!(
            "Survives {:.0}% of swallowings, to live inside the hunter",
            survive * 100.0
        ));
    }
    if t.digest > 0.02 {
        out.push(format!("Digests what lives inside it ({:.0}%)", t.digest * 100.0));
    }
    out
}

/// Breathing, what it trades with the water, and the water around it.
fn chemistry(ui: &mut egui::Ui, world: &World, o: &Organism) {
    let c = &o.chem;
    let dt = world.config.time.dt;
    section(ui, "Breathing");
    let (text, color) = if c.shortfall > 0.01 {
        (
            format!(
                "Suffocating: {:.0}% of its needs unmet (not enough oxygen)",
                c.shortfall * 100.0
            ),
            DANGER,
        )
    } else if c.aerobic_share > 0.99 {
        ("Breathing oxygen".into(), TEXT)
    } else if c.aerobic_share < 0.01 {
        ("Fermenting (no oxygen used)".into(), TEXT)
    } else {
        (
            format!(
                "Breathing {:.0}%, fermenting {:.0}%",
                c.aerobic_share * 100.0,
                (1.0 - c.aerobic_share) * 100.0
            ),
            TEXT,
        )
    };
    ui.label(RichText::new(text).size(12.5).color(color));
    meter(
        ui,
        "Oxygen",
        c.aerobic_share,
        &format!("{:.0}%", c.aerobic_share * 100.0),
        Color32::from_rgb(120, 190, 240),
    );
    let poison_rate = c.poisoned / dt / o.max_hp().max(1e-6);
    if poison_rate >= 0.0005 {
        bullet(
            ui,
            format!("Poisoned: losing {:.1}% HP/s", poison_rate * 100.0),
            DANGER,
        );
    }

    section(ui, "Exchange with the water");
    let rate = |amount: f32| amount / dt;
    let mut rows: Vec<(&str, String)> = Vec::new();
    let mut add = |label: &'static str, r: f32, out_word: &str, in_word: &str| {
        if r.abs() >= 1e-5 {
            rows.push((
                label,
                if r > 0.0 {
                    format!("{out_word} {r:.3}/s")
                } else {
                    format!("{in_word} {:.3}/s", -r)
                },
            ));
        }
    };
    add("O₂", rate(c.oxygen), "gives", "takes");
    add("CO₂", rate(c.co2), "gives", "takes");
    add("Minerals", rate(c.minerals), "gives", "takes");
    add("Toxin", rate(c.toxin), "leaks", "takes");
    add("Waste", rate(c.waste), "leaks", "takes");
    if rows.is_empty() {
        ui.label(RichText::new("Nothing right now.").size(12.5).color(MUTED));
    } else {
        egui::Grid::new("exchange")
            .num_columns(2)
            .spacing([14.0, 3.0])
            .show(ui, |ui| {
                for (label, value) in rows {
                    ui.label(RichText::new(label).size(12.5).color(MUTED));
                    ui.label(RichText::new(value).size(12.5));
                    ui.end_row();
                }
            });
    }

    section(ui, "The water here");
    let env = &world.env;
    let i = env.oxygen.index_at(o.pos);
    let mut rows = vec![
        ("Oxygen", format!("{:.0}%", env.oxygen.data[i] * 100.0)),
        ("CO₂", format!("{:.0}%", env.co2.data[i] * 100.0)),
        ("Nutrients", format!("{:.2}", env.nutrients.data[i])),
        ("Minerals", format!("{:.2}", env.minerals.data[i])),
    ];
    if env.toxin.data[i] > 0.001 {
        rows.push(("Toxin", format!("{:.3}", env.toxin.data[i])));
    }
    stats(ui, "water_here", &rows);
}

fn genome(ui: &mut egui::Ui, world: &World, o: &Organism) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let mutated = o.mutations.count_ones();
        if mutated > 0 {
            let (r, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, MUTATED);
            ui.label(
                RichText::new(format!(
                    "{mutated} gene{} mutated from its parent",
                    if mutated == 1 { "" } else { "s" }
                ))
                .size(12.5)
                .color(MUTATED),
            );
        } else {
            ui.label(
                RichText::new("Same genes as its parent")
                    .size(12.5)
                    .color(MUTED),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if pill(ui, "Copy", false, |p, c, s, col| {
                let r = Rect::from_center_size(c + vec2(1.5, 1.5), vec2(s * 1.3, s * 1.5));
                p.rect_stroke(r, 2.0, Stroke::new(1.3, col), egui::StrokeKind::Middle);
                let r2 = r.translate(vec2(-3.0, -3.0));
                p.rect_filled(r2, 2.0, CARD_FILL);
                p.rect_stroke(r2, 2.0, Stroke::new(1.3, col), egui::StrokeKind::Middle);
            })
            .on_hover_text("Copy the genome as text")
            .clicked()
            {
                ui.ctx().copy_text(o.genome.to_string());
            }
        });
    });

    for c in &CHROMOSOMES {
        let is_parts = c.letter == 'P';
        // Part slots are several bytes each: group them, as the genome is written elsewhere.
        let groups: Vec<String> = c
            .range()
            .collect::<Vec<_>>()
            .chunks(if is_parts { parts::SLOT_BYTES } else { 1 })
            .map(|k| {
                k.iter()
                    .map(|&i| format!("{:02X}", o.genome.0[i]))
                    .collect::<String>()
            })
            .collect();
        let any_mutated = c.range().any(|i| o.mutations & (1 << i) != 0);
        let id = ui.make_persistent_id(("chromosome", c.letter));
        let mut state =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
        ui.add_space(4.0);
        let width = ui.available_width();
        // The bytes go at the end of the name's row when they fit there; otherwise on lines of
        // their own below it, broken between groups.
        let row_font = FontId::monospace(11.5);
        let line_font = FontId::monospace(10.5);
        let glyph = |font: &FontId| {
            ui.painter()
                .layout_no_wrap("0".into(), font.clone(), TEXT)
                .size()
                .x
        };
        let name_w = ui
            .painter()
            .layout_no_wrap(c.name.into(), FontId::proportional(13.0), TEXT)
            .size()
            .x;
        let joined = groups.join(" ");
        let row_room = width - (30.0 + name_w + 14.0 + 22.0);
        let lines: Vec<String> = if joined.len() as f32 * glyph(&row_font) <= row_room {
            Vec::new()
        } else {
            // As few lines as fit, with the groups shared evenly between them.
            let per_line = (((width - 12.0) / glyph(&line_font)) as usize).max(8);
            let group_len = groups[0].len() + 1;
            let fit = ((per_line + 1) / group_len).max(1);
            let rows = groups.len().div_ceil(fit);
            groups
                .chunks(groups.len().div_ceil(rows))
                .map(|g| g.join(" "))
                .collect()
        };
        let header = ui.horizontal(|ui| {
            let height = 24.0 + 14.0 * lines.len() as f32;
            let (r, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
            let p = ui.painter();
            let hovered = resp.hovered();
            p.rect_filled(
                r,
                8.0,
                Color32::from_rgba_unmultiplied(255, 255, 255, if hovered { 16 } else { 8 }),
            );
            let badge = Rect::from_min_size(r.min + vec2(4.0, 3.0), vec2(18.0, 18.0));
            p.rect_filled(
                badge,
                5.0,
                if any_mutated {
                    MUTATED.gamma_multiply(0.35)
                } else {
                    Color32::from_rgba_unmultiplied(150, 240, 210, 35)
                },
            );
            p.text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                c.letter.to_string(),
                FontId::monospace(12.0),
                if any_mutated { MUTATED } else { ACCENT },
            );
            let row_y = badge.center().y;
            p.text(
                Pos2::new(badge.right() + 8.0, row_y),
                egui::Align2::LEFT_CENTER,
                c.name,
                FontId::proportional(13.0),
                TEXT,
            );
            let byte_color = if any_mutated { MUTATED } else { MUTED };
            if lines.is_empty() {
                p.text(
                    Pos2::new(r.right() - 22.0, row_y),
                    egui::Align2::RIGHT_CENTER,
                    &joined,
                    row_font.clone(),
                    byte_color,
                );
            } else {
                for (n, line) in lines.iter().enumerate() {
                    p.text(
                        Pos2::new(badge.left() + 2.0, row_y + 17.0 + 14.0 * n as f32),
                        egui::Align2::LEFT_CENTER,
                        line,
                        line_font.clone(),
                        byte_color,
                    );
                }
            }
            chevron(p, Pos2::new(r.right() - 10.0, row_y), state.is_open());
            resp
        });
        crate::ui_sfx::silent(&header.inner);
        if header.inner.clicked() {
            state.toggle(ui);
        }
        state.show_body_unindented(ui, |ui| {
            if is_parts {
                part_slots(ui, world, o);
            } else {
                for i in c.range() {
                    gene_row(ui, world, o, i, gene_info(i).name);
                }
            }
            ui.add_space(2.0);
        });
    }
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

/// The part slots, each folded to a line saying what it grows ("Pair of fins on segment 2");
/// opened, its genes.
fn part_slots(ui: &mut egui::Ui, world: &World, o: &Organism) {
    for slot in 0..parts::SLOTS {
        let first = parts::slot_offset(slot);
        let genes = first..first + parts::SLOT_BYTES;
        let mutated = genes.clone().any(|i| o.mutations & (1 << i) != 0);
        let summary = describe_slot(&o.genome, slot);
        let id = ui.make_persistent_id(("part slot", slot));
        let mut state =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
        ui.add_space(3.0);
        let color = if mutated {
            MUTATED
        } else if summary.is_some() {
            TEXT
        } else {
            MUTED
        };
        let width = ui.available_width();
        let text_x = 28.0 + ui.spacing().item_spacing.x;
        let galley = ui.painter().layout(
            summary.unwrap_or_else(|| "Empty".into()),
            FontId::proportional(12.5),
            color,
            width - text_x - 22.0,
        );
        let height = galley.size().y.max(16.0) + 6.0;
        let (r, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(255, 255, 255, 10));
        }
        let first_line = r.top() + 3.0 + galley.rows.first().map_or(8.0, |row| row.height() * 0.5);
        p.text(
            Pos2::new(r.left(), first_line),
            egui::Align2::LEFT_CENTER,
            (slot + 1).to_string(),
            FontId::monospace(11.0),
            MUTED,
        );
        p.galley(Pos2::new(r.left() + text_x, r.top() + 3.0), galley, color);
        chevron(p, Pos2::new(r.right() - 10.0, first_line), state.is_open());
        crate::ui_sfx::silent(&resp);
        if resp.clicked() {
            state.toggle(ui);
        }
        state.show_body_unindented(ui, |ui| {
            for i in genes {
                // "Part 3 size" reads as just "Size" under its slot's line.
                let name = gene_info(i).name;
                let name = name.splitn(3, ' ').nth(2).unwrap_or(name);
                let mut c = name.chars();
                let name: String =
                    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
                ui.indent(("part slot genes", slot), |ui| gene_row(ui, world, o, i, &name));
            }
            ui.add_space(2.0);
        });
    }
}

/// A gene on two lines: its code, name, a bar and its value; then what it means underneath
/// (descriptions can be long, so they get the card's whole width).
fn gene_row(ui: &mut egui::Ui, world: &World, o: &Organism, i: usize, name: &str) {
    let info = gene_info(i);
    let value = o.genome.0[i];
    let mutated = o.mutations & (1 << i) != 0;
    let color = if mutated { MUTATED } else { TEXT };
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.add_sized(
            [28.0, 16.0],
            egui::Label::new(
                RichText::new(gene_code(i))
                    .monospace()
                    .size(11.0)
                    .color(MUTED),
            ),
        );
        ui.label(RichText::new(name).size(12.5).color(color));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("{value:02X}"))
                    .monospace()
                    .size(12.0)
                    .color(color),
            );
            let (rect, _) = ui.allocate_exact_size(vec2(56.0, 6.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, 3.0, TRACK);
            if info.signed() {
                let mid = rect.center().x;
                let v = o.genome.signed(i);
                let x = mid + v * rect.width() * 0.5;
                let r = Rect::from_min_max(
                    egui::pos2(mid.min(x), rect.top()),
                    egui::pos2(mid.max(x), rect.bottom()),
                );
                let c = if v >= 0.0 {
                    Color32::from_rgb(110, 200, 130)
                } else {
                    DANGER
                };
                painter.rect_filled(r, 3.0, c);
            } else {
                let mut r = rect;
                r.set_width(rect.width() * value as f32 / 255.0);
                painter.rect_filled(r, 3.0, ACCENT.gamma_multiply(0.75));
            }
        });
    });
    let desc = describe_gene(i, &o.genome, &o.traits, &world.config);
    ui.horizontal(|ui| {
        // Lined up under the gene's name (after its code and the gap).
        ui.add_space(28.0 + ui.spacing().item_spacing.x);
        ui.add(egui::Label::new(RichText::new(desc).size(11.5).color(MUTED)).wrap());
    });
}
