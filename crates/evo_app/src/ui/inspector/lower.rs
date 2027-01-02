//! The lower half of the organism card: its body and parts, its abilities, its surroundings and
//! its relations, each a row that says the gist and unfolds into small cards, and its genome.

use bevy_egui::egui::{self, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, vec2};
use evo_core::genome::{gene, gene_code, gene_info};
use evo_core::traits::describe_gene;
use evo_core::{Organism, World};

use super::dashboard::{self, CORAL, fitted};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Topic {
    Body,
    Abilities,
    Environment,
    Relations,
    Genome,
}

const TOPICS: [(Topic, &str); 5] = [
    (Topic::Body, "Body"),
    (Topic::Abilities, "Abilities"),
    (Topic::Environment, "Environment"),
    (Topic::Relations, "Relations"),
    (Topic::Genome, "Genome"),
];

/// What's unfolded (kept from one organism to the next).
#[derive(Clone, Copy, Debug)]
pub struct Lower {
    /// The rows, in the order of `TOPICS`.
    open: [bool; 5],
}

impl Default for Lower {
    fn default() -> Self {
        Self { open: [true, true, false, false, false] }
    }
}

// ---- What there is to say ----

/// How the temperature suits it: in a word, how bad (1 = at the edge of what it tolerates), and
/// how warm it is here.
pub(super) fn climate(world: &World, o: &Organism) -> (&'static str, f32, f32) {
    let here = world.env.temperature.sample(o.pos);
    let off = (here - o.traits.temp_pref) / o.traits.temp_tol.max(1e-3);
    let word = match off {
        x if x > 1.0 => "Too warm",
        x if x > 0.5 => "A bit warm",
        x if x < -1.0 => "Too cold",
        x if x < -0.5 => "A bit cold",
        _ => "Comfortable",
    };
    (word, off.abs(), here)
}

pub(super) fn climate_color(off: f32) -> Color32 {
    match off {
        x if x > 1.0 => DANGER,
        x if x > 0.5 => CORAL,
        _ => ACCENT,
    }
}

/// What the temperature costs it, in words.
pub(super) fn climate_cost(world: &World, off: f32) -> String {
    // (As in `act`, world.rs.)
    let extra = world.config.metabolism.temp_stress_cost * (off * off).min(4.0);
    if extra < 0.005 {
        "No extra energy cost.".into()
    } else {
        format!("Uses {:.0}% more energy because of the temperature.", extra * 100.0)
    }
}

/// How it breathes just now, in a few words, and whether something's wrong.
pub(super) fn breathing(o: &Organism) -> (String, bool) {
    let c = &o.chem;
    let pct = |x: f32| format!("{:.0}%", x * 100.0);
    if c.shortfall > 0.01 {
        (format!("Suffocating, {} short", pct(c.shortfall)), true)
    } else if o.traits.aerobic > 0.995 {
        ("Breathes oxygen".into(), false)
    } else if o.traits.aerobic < 0.005 {
        ("Ferments".into(), false)
    } else {
        (format!("{} on oxygen", pct(o.traits.aerobic)), false)
    }
}

/// The share of its health it loses to poison a second, if it's enough to mention.
pub(super) fn poisoning(world: &World, o: &Organism) -> Option<f32> {
    let lost = o.chem.poisoned / o.update_secs(&world.config) / o.max_hp().max(1e-6);
    (lost >= 0.0005).then_some(lost)
}

/// Which kind of photosynthesis it uses, if it uses any.
pub(super) fn photosynthesis(o: &Organism) -> Option<String> {
    let t = &o.traits;
    let pct = |x: f32| format!("{:.0}%", x * 100.0);
    (t.photo >= 0.02).then(|| match t.oxygenic {
        x if x > 0.995 => "Its photosynthesis uses CO₂ and releases O₂.".into(),
        x if x < 0.005 => "Its photosynthesis uses minerals, and releases no O₂.".into(),
        x => format!(
            "{} of its photosynthesis uses CO₂ and releases O₂, {} uses minerals.",
            pct(x),
            pct(1.0 - x)
        ),
    })
}

/// "Green, spots": the nearest name for its hue, and its pattern.
pub(super) fn looks(o: &Organism) -> String {
    let name = |color: [f32; 3]| match egui::ecolor::Hsva::from(color32(color)).h * 360.0 {
        h if h < 15.0 => "Red",
        h if h < 45.0 => "Orange",
        h if h < 70.0 => "Yellow",
        h if h < 160.0 => "Green",
        h if h < 195.0 => "Cyan",
        h if h < 255.0 => "Blue",
        h if h < 290.0 => "Purple",
        h if h < 340.0 => "Pink",
        _ => "Red",
    };
    let pattern = ["plain", "spotted", "striped", "ringed"][(o.genome.get(gene::PATTERN) >> 6) as usize];
    let (body, parts) = (name(o.traits.color), name(o.traits.part_color));
    if parts == body || o.traits.part_count == 0 {
        format!("{body}, {pattern}")
    } else {
        format!("{body}, {pattern}, {} parts", parts.to_lowercase())
    }
}

/// Its shape in words: "Round", "2.1× as long as wide, 3 segments".
pub(super) fn shape(o: &Organism) -> String {
    let t = &o.traits;
    let aspect = 1.0 + 3.0 * t.elongation;
    let form = if aspect < 1.15 { "Round".into() } else { format!("{aspect:.1}× as long as wide") };
    if t.segments > 1 { format!("{form}, {} segments", t.segments) } else { form }
}

/// Toughness, healing and resistance, a line each.
pub(super) fn sturdiness(o: &Organism) -> [String; 3] {
    let t = &o.traits;
    [
        format!("{:.2} HP/mass", t.hp_factor),
        format!("heals {:.1}%/s", t.regen * 100.0),
        format!("{:.0}% poisonproof", t.resistance * 100.0),
    ]
}

/// Whose company it keeps, in a few words.
pub(super) fn company(world: &World, o: &Organism) -> String {
    if let Some(host) = world.host_of(o.id) {
        format!("In {}", species_title(world, host.species))
    } else {
        match o.inclusions.len() {
            0 => "Lives alone".into(),
            1 => "1 guest inside".into(),
            n => format!("{n} guests inside"),
        }
    }
}

// ---- The rows ----

/// A thermometer on its side: what it tolerates as a band, what it likes best as a mark, and
/// how warm it is here as a dot.
fn climate_gauge(p: &egui::Painter, r: Rect, world: &World, o: &Organism) {
    let t = &o.traits;
    let most = world.config.genes.temp_max.max(1.0);
    let x = |temp: f32| r.left() + r.width() * (temp / most).clamp(0.0, 1.0);
    let y = r.center().y;
    let track = Rect::from_x_y_ranges(r.x_range(), y - 3.0..=y + 3.0);
    p.rect_filled(track, 3.0, TRACK);
    let band = x(t.temp_pref - t.temp_tol)..=x(t.temp_pref + t.temp_tol);
    p.rect_filled(Rect::from_x_y_ranges(band, track.y_range()), 3.0, ACCENT.gamma_multiply(0.4));
    p.vline(x(t.temp_pref), y - 5.0..=y + 5.0, Stroke::new(1.5, ACCENT));
    let (_, off, here) = climate(world, o);
    p.circle(Pos2::new(x(here), y), 4.5, climate_color(off), Stroke::new(1.5, CARD_FILL));
}

pub(super) fn tolerates(o: &Organism) -> String {
    let t = &o.traits;
    format!("{:.0} to {:.0} °C", t.temp_pref - t.temp_tol, t.temp_pref + t.temp_tol)
}

/// Something about this topic is wrong right now.
fn alarm(world: &World, o: &Organism, topic: Topic) -> bool {
    match topic {
        Topic::Environment => {
            breathing(o).1 || poisoning(world, o).is_some() || climate(world, o).1 > 1.0
        }
        _ => false,
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    world: &World,
    o: &Organism,
    gap: f32,
    selection: &mut Selection,
    state: &mut Lower,
) {
    ui.spacing_mut().item_spacing.y = gap;
    for ((topic, name), open) in TOPICS.into_iter().zip(&mut state.open) {
        if header(ui, world, o, topic, name, *open).clicked() {
            *open = !*open;
        }
        if !*open {
            continue;
        }
        match topic {
            Topic::Body => {
                cards::show_body(ui, o, gap);
                anatomy::tiles(ui, o, &dashboard::acting(world, o), gap);
            }
            Topic::Abilities => cards::show_abilities(ui, world, o, gap),
            Topic::Environment => cards::show_environment(ui, world, o, gap),
            Topic::Relations => {
                cards::show_relations(ui, world, o, gap);
                if !o.inclusions.is_empty() || world.host_of(o.id).is_some() {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        symbiosis(ui, world, o, selection);
                    });
                }
            }
            Topic::Genome => {
                lineage(ui, world, o);
                karyotype::show(ui, world, o);
            }
        }
    }
}

/// A topic's row: its name, and while it's folded, the gist.
fn header(ui: &mut egui::Ui, world: &World, o: &Organism, topic: Topic, name: &str, open: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    crate::ui_sfx::silent(&resp);
    let p = ui.painter().clone();
    let fill = if resp.hovered() { 40 } else { 22 };
    p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(150, 240, 210, fill));
    let y = r.center().y;
    chevron(&p, Pos2::new(r.left() + 13.0, y), open);
    p.text(Pos2::new(r.left() + 25.0, y), egui::Align2::LEFT_CENTER, name, FontId::proportional(13.0), TEXT);
    let wrong = alarm(world, o, topic);
    if open {
        if wrong {
            p.circle_filled(Pos2::new(r.right() - 12.0, y), 3.5, DANGER);
        }
        return resp;
    }
    let mut x = r.left() + 118.0;
    let gist = match topic {
        Topic::Body => {
            let parts = Rect::from_min_max(Pos2::new(x, r.top() + 3.0), r.max - vec2(6.0, 3.0));
            anatomy::strip(&p, parts, o);
            if o.traits.part_count == 0 { format!("{}, no parts", shape(o)) } else { String::new() }
        }
        Topic::Abilities | Topic::Relations => {
            let room = Rect::from_min_max(Pos2::new(x, r.top()), r.max - vec2(6.0, 0.0));
            let about = if topic == Topic::Abilities {
                cards::abilities_gist(ui, room, world, o)
            } else {
                cards::relations_gist(ui, room, world, o)
            };
            return resp.on_hover_ui(|ui| {
                for line in about {
                    ui.label(line);
                }
            });
        }
        Topic::Genome => {
            let n = o.mutations.count_ones();
            let color = if n > 0 { MUTATED } else { MUTED.gamma_multiply(0.6) };
            let mark = [vec2(0.0, -4.0), vec2(7.0, 0.0), vec2(0.0, 4.0)];
            let mark = mark.map(|d| Pos2::new(x, y) + d).to_vec();
            p.add(egui::Shape::convex_polygon(mark, color, Stroke::NONE));
            let font = FontId::proportional(12.5);
            let count = Pos2::new(x + 11.0, y);
            let count = p.text(count, egui::Align2::LEFT_CENTER, n.to_string(), font, color);
            if let Some(drift) = world.species.drift(o.species, &o.genome, &world.config) {
                let gauge = Rect::from_min_max(
                    Pos2::new(count.right() + 12.0, r.top()),
                    Pos2::new(r.right() - 8.0, r.bottom()),
                );
                drift_gauge(ui, gauge, drift);
            }
            return resp.on_hover_ui(|ui| {
                about_mutations(ui, world, o);
                about_drift(ui);
            });
        }
        Topic::Environment => {
            let gauge = Rect::from_min_max(Pos2::new(x, r.top()), Pos2::new(x + 84.0, r.bottom()));
            climate_gauge(&p, gauge, world, o);
            x = gauge.right() + 10.0;
            let (word, off, here) = climate(world, o);
            // Whatever is wrong, or else the climate.
            if off <= 1.0 && breathing(o).1 {
                breathing(o).0
            } else if off <= 1.0 && wrong {
                "Being poisoned".into()
            } else {
                format!("{here:.0} °C, {}", word.to_lowercase())
            }
        }
    };
    let color = if wrong { DANGER } else { MUTED };
    let galley = fitted(ui, &[(gist, 12.5, color)], r.right() - x - 8.0);
    p.galley(Pos2::new(x, y - galley.size().y * 0.5), galley, color);
    resp
}

/// A small button.
fn small_button(ui: &mut egui::Ui, size: egui::Vec2, text: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    crate::ui_sfx::hover_sound(&resp);
    let (fill, line) = if resp.hovered() {
        (Color32::from_rgb(32, 49, 56), ACCENT.gamma_multiply(0.45))
    } else {
        (
            Color32::from_rgba_unmultiplied(255, 255, 255, 8),
            Color32::from_rgba_unmultiplied(150, 240, 210, 30),
        )
    };
    let p = ui.painter();
    p.rect(r, 7.0, fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    p.text(r.center(), egui::Align2::CENTER_CENTER, text, FontId::proportional(12.5), TEXT);
    resp
}

/// How far it has drifted toward being a new species, as a bar and in words.
fn drift_gauge(ui: &egui::Ui, r: Rect, drift: f32) {
    let text = format!("{:.0}% to new species", (drift * 100.0).min(100.0));
    let galley = fitted(ui, &[(text, 12.5, anatomy::CHANGE)], r.width() * 0.75);
    let p = ui.painter();
    let track = Rect::from_x_y_ranges(
        r.left()..=r.right() - galley.size().x - 8.0,
        r.center().y - 3.0..=r.center().y + 3.0,
    );
    p.rect_filled(track, 3.0, TRACK);
    if drift > 0.0 {
        let mut fill = track;
        fill.set_width((track.width() * drift.min(1.0)).max(6.0));
        p.rect_filled(fill, 3.0, anatomy::CHANGE);
    }
    let at = Pos2::new(r.right() - galley.size().x, r.center().y - galley.size().y * 0.5);
    p.galley(at, galley, anatomy::CHANGE);
}

fn about_drift(ui: &mut egui::Ui) {
    ui.label(
        RichText::new(
            "How different it is from the first of its species. Offspring past 100% are a new \
             species. A new diet or a big new part also makes one.",
        )
        .color(anatomy::CHANGE),
    );
}

/// The genes that differ from its parent's, and what they mean now.
fn about_mutations(ui: &mut egui::Ui, world: &World, o: &Organism) {
    if o.mutations == 0 {
        ui.label("No mutations: same genes as its parent.");
        return;
    }
    ui.label("Mutated genes:");
    for i in (0..o.genome.0.len()).filter(|i| o.mutations & (1 << i) != 0) {
        let means = describe_gene(i, &o.genome, &o.traits, &world.config);
        ui.label(
            RichText::new(format!("{} {}: {means}", gene_code(i), gene_info(i).name)).color(MUTATED),
        );
    }
}

/// Over the genome: how many genes mutated, how far it is from being a new species, and a
/// button to copy it.
fn lineage(ui: &mut egui::Ui, world: &World, o: &Organism) {
    ui.horizontal(|ui| {
        let (text, color) = match o.mutations.count_ones() {
            0 => ("As its parent".into(), MUTED),
            n => (format!("{n} mutated"), MUTATED),
        };
        ui.label(RichText::new(text).size(12.5).color(color))
            .on_hover_ui(|ui| about_mutations(ui, world, o));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if small_button(ui, vec2(56.0, 24.0), "Copy")
                .on_hover_text("Copy the genome as text")
                .clicked()
            {
                ui.ctx().copy_text(o.genome.to_string());
            }
            if let Some(drift) = world.species.drift(o.species, &o.genome, &world.config) {
                let room = vec2(ui.available_width(), 24.0);
                let (r, resp) = ui.allocate_exact_size(room, Sense::hover());
                drift_gauge(ui, r.shrink2(vec2(4.0, 0.0)), drift);
                resp.on_hover_ui(about_drift);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use evo_core::parts::{self, PartKind};

    /// Every row draws for any organism, folded or not, and stays as wide as the card.
    #[test]
    fn every_row_draws_for_all_sorts() {
        let mut config = evo_core::Config::default();
        config.population.initial = 3;
        let mut world = World::new(config);
        world.step();
        // One with parts, one of them able to change; one that carries another.
        let g = &mut world.organisms[1].details.genome.0;
        for (slot, kind) in [PartKind::Fin, PartKind::Eye, PartKind::Shell].into_iter().enumerate() {
            let at = parts::slot_offset(slot);
            (g[at], g[at + 1], g[at + 3]) = (0x10 | kind.code(), 0xC0, slot as u8 * 20);
        }
        let guest = world.organisms[2].clone();
        world.organisms[0].inclusions.push(guest);
        world.organisms.truncate(2);
        world.organisms[0].chem.shortfall = 0.5;
        let config = world.config.clone();
        for o in &mut world.organisms {
            o.decode_traits(&config);
        }
        let ids = [world.organisms[0].id, world.organisms[1].id, world.organisms[0].inclusions[0].id];
        for open in [true, false] {
            let mut state = Lower { open: [open; 5] };
            for id in ids {
                let ctx = egui::Context::default();
                let mut selection = Selection::default();
                let o = world.find(id).unwrap();
                for _ in 0..2 {
                    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                        let width = hud::inside(WIDTH);
                        let used = ui.scope(|ui| {
                            ui.set_width(width);
                            show(ui, &world, o, 5.0, &mut selection, &mut state);
                        });
                        let wide = used.response.rect.width();
                        assert!(wide <= width + 1.0, "{open}: {wide}");
                    });
                }
            }
        }
    }

    #[test]
    fn the_climate_is_judged_by_what_it_tolerates() {
        let mut config = evo_core::Config::default();
        config.population.initial = 1;
        let mut world = World::new(config);
        let here = world.env.temperature.sample(world.organisms[0].pos);
        world.organisms[0].traits.temp_tol = 5.0;
        for (away, word) in [(0.0, "Comfortable"), (-4.0, "A bit warm"), (-6.0, "Too warm"), (6.0, "Too cold")] {
            world.organisms[0].traits.temp_pref = here + away;
            let o = &world.organisms[0];
            assert_eq!(climate(&world, o).0, word);
            assert_eq!(alarm(&world, o, Topic::Environment), word.starts_with("Too"));
        }
    }
}
