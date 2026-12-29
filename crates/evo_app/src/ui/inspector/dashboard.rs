//! The organism card's contents under its name: the vitals as dials, whether it's thriving, a
//! wheel of its desires (its drives), its diet, four small cards for its body's workings
//! (`cards.rs`), and tiles for the longer things, saying the gist and unfolding for the detail.

use bevy_egui::egui::{self, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, vec2};
use evo_core::genome::{CHROMOSOMES, gene_info};
use evo_core::organism::Stage;
use evo_core::traits::format_game_duration;
use evo_core::{Organism, World};

use super::*;
use crate::render::{SHRINK_TIME, smooth};

/// Drives weaker than this do nothing (the simulation's own limit).
const MIN_DRIVE: f32 = 0.02;
/// Those weaker than this hardly show in what it does: drawn, but not named.
const FAINT: f32 = 0.1;
/// Said in place of the drives of one that can't act on them.
const STUCK: &str = "It can't move by itself, so its desires do nothing.";
/// Something bad for it, or that it keeps away from: a coral that sits well with the accent.
pub(super) const CORAL: Color32 = Color32::from_rgb(238, 140, 122);
const ENERGY: Color32 = Color32::from_rgb(225, 190, 80);
const HEALTH: Color32 = Color32::from_rgb(220, 95, 95);
const GROWTH: Color32 = Color32::from_rgb(95, 165, 225);
/// The part of its growth that becomes its young.
const YOUNG: Color32 = Color32::from_rgb(240, 125, 200);
const NUTRIENTS: Color32 = Color32::from_rgb(105, 195, 115);
const AGE: Color32 = Color32::from_rgb(150, 150, 195);

/// The drives, in the genome's order, and what each means.
const DRIVES: [(&str, &str); 9] = [
    ("Light", "Brighter water, and glowing lures. Stronger when it's hungry."),
    ("Warmth", "Warmer water."),
    ("Minerals", "Water richer in minerals. Stronger when it's hungry."),
    ("Carrion", "Carcasses and marine snow. Stronger when it's hungry."),
    ("Smaller", "Others less than 0.8× its size. Stronger when it's hungry."),
    ("Larger", "Others more than 1.25× its size."),
    ("Kin", "Those it takes for its own kind."),
    ("Crowds", "Bodies packed right around it, felt by touch."),
    ("Oxygen", "Water richer in oxygen."),
];

/// The things about an organism that take some reading, a tile for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Breathes,
    Company,
    Body,
    Genes,
}

/// The answer to one topic: the gist, and a line of small print.
struct Fact {
    topic: Topic,
    title: &'static str,
    gist: String,
    note: String,
    /// Something's wrong right now.
    alarm: bool,
}

fn facts(world: &World, o: &Organism) -> Vec<Fact> {
    let t = &o.traits;
    let pct = |x: f32| format!("{:.0}%", x * 100.0);
    let fact = |topic, title, gist: String, note: String| Fact { topic, title, gist, note, alarm: false };
    let mut out = Vec::new();

    let c = &o.chem;
    let (gist, alarm) = if c.shortfall > 0.01 {
        (format!("Suffocating ({} short)", pct(c.shortfall)), true)
    } else if t.aerobic > 0.85 {
        ("Oxygen".into(), false)
    } else if t.aerobic < 0.15 {
        ("Ferments".into(), false)
    } else {
        ("Oxygen or ferments".into(), false)
    };
    let mut note = vec![match t.aerobic {
        a if a > 0.85 => "needs it to live".to_string(),
        a if a < 0.15 => "oxygen is poison".to_string(),
        a => format!("{} on oxygen", pct(a)),
    }];
    if t.fixation >= 0.02 {
        note.push("fixes nitrogen".into());
    }
    out.push(Fact { alarm, ..fact(Topic::Breathes, "Breathes", gist, note.join(" · ")) });

    let survives = world.config.symbiosis.survival * t.resist_digestion;
    let gist = if let Some(host) = world.host_of(o.id) {
        format!("Lives in {}", species_title(world, host.species))
    } else if o.inclusions.is_empty() {
        "Lives alone".into()
    } else {
        format!("{} living inside it", o.inclusions.len())
    };
    let mut note = vec![if survives >= 0.01 {
        format!("survives {} of swallowings", pct(survives))
    } else {
        "digested if swallowed".into()
    }];
    if t.digest >= 0.02 {
        note.push("digests guests".into());
    }
    out.push(fact(Topic::Company, "Company", gist, note.join(" · ")));
    out
}

/// One of the vitals: how much it has of the most it can have, and more about it in words.
struct Vital {
    name: &'static str,
    now: f32,
    most: f32,
    /// An amount to mark on the dial, and the colour of what's beyond it.
    mark: Option<(f32, Color32)>,
    /// Said after the numbers.
    unit: &'static str,
    about: String,
    color: Color32,
    icon: fn(&egui::Painter, Pos2, Color32),
}

fn vitals(world: &World, o: &Organism) -> [Vital; 5] {
    let t = &o.traits;
    let tc = &world.config.time;
    let day = tc.day_length.max(1e-3);
    let year = tc.year_length.max(1e-3);
    // Its age, in the biggest unit its lifespan has at least one of.
    let (unit, span) = match t.lifespan / day {
        d if d >= year => ("y", day * year),
        d if d >= 1.0 => ("d", day),
        _ => ("h", day / 24.0),
    };
    let stage = o.stage();
    [
        Vital {
            name: "Energy",
            now: o.energy,
            most: o.max_energy(),
            mark: None,
            unit: "",
            about: "What it lives on, and breeds with.".into(),
            color: ENERGY,
            icon: icon_bolt,
        },
        Vital {
            name: "Health",
            now: o.hp,
            most: o.max_hp(),
            mark: None,
            unit: "",
            about: "In HP. It dies at 0.".into(),
            color: HEALTH,
            icon: icon_heart,
        },
        Vital {
            name: "Growth",
            now: o.mass,
            // (Always of the full-term mass, so the dial doesn't jump as it changes stage.)
            most: t.full_mass,
            mark: Some((t.adult_mass, YOUNG)),
            unit: "",
            about: match stage {
                _ if o.is_emaciated() => format!(
                    "Emaciated: it weighs {:.0}% of what a healthy body its size does. It has to \
                     fill out again before it can grow.",
                    o.condition() * 100.0
                ),
                Stage::Juvenile => format!(
                    "Growing up: it's an adult at {:.1} (the mark), and gives birth at {:.1}. Radius \
                     {:.1}; {:.1} as an adult.",
                    t.adult_mass, t.full_mass, o.radius, t.adult_radius
                ),
                _ => format!(
                    "Its young are {:.0}% grown (pink). What it grows beyond its adult mass ({:.1}, the \
                     mark) becomes its young; it gives birth at {:.1}, once it has the energy. \
                     Radius {:.1}; {:.1} as an adult.",
                    o.gestation() * 100.0, t.adult_mass, t.full_mass, o.radius, t.adult_radius
                ),
            },
            color: if stage == Stage::Reproductive { YOUNG } else { GROWTH },
            icon: if stage == Stage::Reproductive { icon_budding } else { icon_sprout },
        },
        Vital {
            name: "Age",
            now: o.age / span,
            most: t.lifespan / span,
            mark: None,
            unit,
            about: format!(
                "{} of about {}.",
                format_game_duration(o.age, tc),
                format_game_duration(t.lifespan, tc)
            ),
            color: AGE,
            icon: icon_hourglass,
        },
        Vital {
            name: "Nutrients",
            now: o.nutrients,
            most: o.max_nutrients(&world.config),
            mark: None,
            unit: "",
            about: "What it builds its body, and its young, from.".into(),
            color: NUTRIENTS,
            icon: icon_molecule,
        },
    ]
}

/// An amount of any size in at most five characters or so: 0.29, 24.0, 812, 9400, 63k, 1.2M.
pub(super) fn compact(x: f32) -> String {
    match x.abs() {
        a if a >= 9.995e8 => format!("{x:.1e}"),
        a if a >= 9.995e5 => format!("{:.1}M", x / 1e6),
        a if a >= 9_950.0 => format!("{:.0}k", x / 1000.0),
        a if a >= 99.5 => format!("{x:.0}"),
        a if a >= 9.95 => format!("{x:.1}"),
        a if a >= 0.1 || a < 0.0005 => format!("{x:.2}"),
        _ => format!("{x:.3}"),
    }
}

/// Lays out bits of text (each with its size and colour) in a line, smaller if it would be wider
/// than `width`.
fn fitted(ui: &egui::Ui, bits: &[(String, f32, Color32)], width: f32) -> std::sync::Arc<egui::Galley> {
    let lay = |scale: f32| {
        let mut job = egui::text::LayoutJob::default();
        for (text, size, color) in bits {
            let font = FontId::proportional(size * scale);
            job.append(text, 0.0, egui::TextFormat::simple(font, *color));
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let galley = lay(1.0);
    if galley.size().x <= width { galley } else { lay(0.98 * width / galley.size().x) }
}

fn icon_bolt(p: &egui::Painter, c: Pos2, color: Color32) {
    let at = |x: f32, y: f32| c + vec2(x, y);
    for half in [
        vec![at(2.5, -9.0), at(-5.5, 1.5), at(0.5, 1.5)],
        vec![at(-2.5, 9.0), at(5.5, -1.5), at(-0.5, -1.5)],
    ] {
        p.add(egui::Shape::convex_polygon(half, color, Stroke::NONE));
    }
}

fn icon_heart(p: &egui::Painter, c: Pos2, color: Color32) {
    let at = |x: f32, y: f32| c + vec2(x, y);
    p.circle_filled(at(-3.6, -2.6), 4.3, color);
    p.circle_filled(at(3.6, -2.6), 4.3, color);
    let point = vec![at(-7.1, -0.1), at(0.0, -3.5), at(7.1, -0.1), at(0.0, 7.8)];
    p.add(egui::Shape::convex_polygon(point, color, Stroke::NONE));
}

fn icon_sprout(p: &egui::Painter, c: Pos2, color: Color32) {
    let at = |x: f32, y: f32| c + vec2(x, y);
    p.line_segment([at(0.0, 8.0), at(0.0, -1.0)], Stroke::new(1.8, color));
    // A leaf from the stem to its tip, bulging `wide` either side.
    let leaf = |from: Pos2, tip: Pos2, wide: f32| {
        let along = tip - from;
        let across = along.normalized().rot90() * wide;
        let edge = |t: f32, side: f32| {
            from + along * t + across * side * (std::f32::consts::PI * t).sin()
        };
        let mut points: Vec<Pos2> = (0..=8).map(|k| edge(k as f32 / 8.0, 1.0)).collect();
        points.extend((1..8).rev().map(|k| edge(k as f32 / 8.0, -1.0)));
        p.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    };
    leaf(at(0.0, 0.0), at(8.0, -7.5), 2.8);
    leaf(at(0.0, 3.5), at(-7.5, -3.0), 2.4);
}

/// A cell with a smaller one budding off it.
fn icon_budding(p: &egui::Painter, c: Pos2, color: Color32) {
    p.circle_filled(c + vec2(-2.0, 2.0), 6.0, color);
    p.circle_filled(c + vec2(5.0, -5.0), 3.4, color);
}

fn icon_hourglass(p: &egui::Painter, c: Pos2, color: Color32) {
    let at = |x: f32, y: f32| c + vec2(x, y);
    for y in [-8.0, 8.0] {
        p.line_segment([at(-6.0, y), at(6.0, y)], Stroke::new(1.8, color));
        let half = vec![at(-4.6, y * 0.8), at(4.6, y * 0.8), at(0.0, -y * 0.06)];
        p.add(egui::Shape::convex_polygon(half, color, Stroke::NONE));
    }
}

fn icon_molecule(p: &egui::Painter, c: Pos2, color: Color32) {
    let atoms = [(0.0, 0.5, 3.6), (-6.2, -5.0, 2.5), (6.6, -3.6, 2.5), (1.6, 8.0, 2.5)];
    for (x, y, r) in atoms {
        p.line_segment([c + vec2(0.0, 0.5), c + vec2(x, y)], Stroke::new(1.6, color));
        p.circle_filled(c + vec2(x, y), r, color);
    }
}

fn small(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(11.5).color(MUTED)).wrap());
}

/// The abilities that are for `what`, a line each.
fn ability_lines(ui: &mut egui::Ui, world: &World, o: &Organism, what: For) {
    for (kind, line) in abilities(world, o) {
        if kind == what {
            bullet(ui, line, ACCENT.gamma_multiply(0.8));
        }
    }
}

/// The genes of chromosome `letter`, with what each means.
fn chromosome_rows(ui: &mut egui::Ui, world: &World, o: &Organism, letter: char) {
    if let Some(c) = CHROMOSOMES.iter().find(|c| c.letter == letter) {
        for i in c.range() {
            gene_row(ui, world, o, i, gene_info(i).name);
        }
    }
}

/// The dials as last shown, so that they slide to their new amounts when it gives birth, as its
/// body shrinks back, instead of jumping.
#[derive(Clone, Copy)]
struct Dials {
    id: u64,
    tick: u64,
    budded_tick: u64,
    /// How full each was when it last gave birth, and is shown now.
    from: [f32; 5],
    shown: [f32; 5],
}

impl Dials {
    /// The dials to show for an organism whose vitals are this full, given those shown last.
    fn next(last: Option<Dials>, world: &World, o: &Organism, full: [f32; 5]) -> Dials {
        let (id, tick, budded_tick) = (o.id, world.tick, o.budded_tick);
        let Some(last) = last.filter(|l| l.id == id && l.tick <= tick) else {
            return Dials { id, tick, budded_tick, from: full, shown: full };
        };
        let from = if budded_tick != last.budded_tick { last.shown } else { last.from };
        let since = tick.saturating_sub(budded_tick) as f32 * world.config.time.dt;
        let k = if budded_tick > 0 { smooth(since / SHRINK_TIME) } else { 1.0 };
        // (Only down: whatever rises is shown as it is.)
        let shown = std::array::from_fn(|i| full[i] + (from[i] - full[i]).max(0.0) * (1.0 - k));
        Dials { id, tick, budded_tick, from, shown }
    }
}

/// The vitals as a row of dials, each with its icon inside and its amount below (hover for its
/// name and more).
pub(super) fn gauges(ui: &mut egui::Ui, world: &World, o: &Organism) {
    let vitals = vitals(world, o);
    let full = [0, 1, 2, 3, 4].map(|k: usize| {
        let v: &Vital = &vitals[k];
        (v.now / v.most.max(1e-6)).clamp(0.0, 1.0)
    });
    let key = egui::Id::new("inspector dials");
    let dials = Dials::next(ui.data(|d| d.get_temp(key)), world, o, full);
    ui.data_mut(|d| d.insert_temp(key, dials));
    let w = ui.available_width() / vitals.len() as f32;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::hover());
    for (k, v) in vitals.into_iter().enumerate() {
        let r = Rect::from_min_size(row.min + vec2(w * k as f32, 0.0), vec2(w, row.height()));
        let resp = ui.interact(r, ui.id().with(("gauge", k)), Sense::hover());
        let p = ui.painter().clone();
        let c = Pos2::new(r.center().x, r.top() + 25.0);
        let f = dials.shown[k];
        let sliding = f > full[k] + 1e-3;
        let (mut icon, mut color) = (v.icon, v.color);
        p.circle_stroke(c, 21.0, Stroke::new(5.0, TRACK));
        // Part of the ring, from one fraction of the way round to another.
        let ring = |from: f32, to: f32, color: Color32| {
            let steps = ((to - from) * 48.0).ceil().max(1.0) as usize;
            let arc: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let at = from + (to - from) * i as f32 / steps as f32;
                    c + egui::Vec2::angled(std::f32::consts::TAU * (at - 0.25)) * 21.0
                })
                .collect();
            p.add(egui::Shape::line(arc, Stroke::new(5.0, color)));
        };
        if let Some((mark, beyond)) = v.mark {
            let mark = (mark / v.most.max(1e-6)).clamp(0.0, 1.0);
            ring(mark, 1.0, beyond.gamma_multiply(0.22));
            ring(0.0, f.min(mark), GROWTH.gamma_multiply(0.95));
            if f > mark {
                ring(mark, f, beyond.gamma_multiply(0.95));
                // It still looks reproductive until it has slid down to its adult size.
                if sliding {
                    (icon, color) = (icon_budding, beyond);
                }
            }
            let out = egui::Vec2::angled(std::f32::consts::TAU * (mark - 0.25));
            p.line_segment([c + out * 17.5, c + out * 24.5], Stroke::new(2.0, TEXT));
        } else {
            ring(0.0, f, color.gamma_multiply(0.95));
        }
        icon(&p, c, color);

        let most = format!(" / {}{}", compact(v.most), v.unit);
        let now = if sliding { f * v.most } else { v.now };
        let bits = [(compact(now), 13.0, TEXT), (most, 10.5, MUTED)];
        let galley = fitted(ui, &bits, w - 5.0);
        let at = Pos2::new(c.x - galley.size().x * 0.5, r.bottom() - galley.size().y);
        p.galley(at, galley, TEXT);
        resp.on_hover_ui(|ui| {
            ui.label(RichText::new(format!("{}: {:.0}%", v.name, full[k] * 100.0)).color(v.color));
            ui.label(v.about);
        });
    }
}

/// The nine drives round a wheel, each a slim gauge like the dials': the stronger the drive, the
/// further it fills toward the rim, mint for toward and coral for away.
fn wheel(ui: &mut egui::Ui, world: &World, o: &Organism) {
    let (drives, restless) = world.drives_now(o);
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 168.0), Sense::hover());
    let c = rect.center();
    let (hub, rim, thick) = (20.0, 64.0, 5.0);
    let p = ui.painter().clone();
    // A line with round ends.
    let bar = |from: Pos2, to: Pos2, color: Color32| {
        p.line_segment([from, to], Stroke::new(thick, color));
        p.circle_filled(from, thick * 0.5, color);
        p.circle_filled(to, thick * 0.5, color);
    };
    p.circle_stroke(c, rim + 6.0, Stroke::new(1.0, ACCENT.gamma_multiply(0.12)));
    p.circle_filled(c, 8.0, color32(o.traits.color));
    p.circle_stroke(c, 11.5, Stroke::new(1.2, ACCENT.gamma_multiply(0.5)));
    if restless > MIN_DRIVE {
        let r = p.text(
            rect.left_top() + vec2(0.0, 3.0),
            egui::Align2::LEFT_TOP,
            format!("{:.0}% restless", restless * 100.0),
            FontId::proportional(11.5),
            MUTED,
        );
        ui.interact(r.expand(3.0), ui.id().with("restless"), Sense::hover())
            .on_hover_text("How much it wanders about when nothing draws it.");
    }
    for (i, (name, about)) in DRIVES.iter().enumerate() {
        let (d, own) = (drives[i], o.traits.drives[i]);
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU / DRIVES.len() as f32 * i as f32;
        let dir = egui::Vec2::angled(a);
        // (Opaque, as its round ends overlap it.)
        bar(c + dir * hub, c + dir * rim, Color32::from_rgb(26, 40, 46));
        let color = if d > 0.0 { ACCENT } else { CORAL };
        if d.abs() > MIN_DRIVE {
            let reach = hub + (rim - hub) * d.abs().min(1.0);
            bar(c + dir * hub, c + dir * reach, color);
        }
        let mut job = egui::text::LayoutJob::default();
        let mut add = |text: &str, size: f32, color: Color32| {
            let format = egui::TextFormat::simple(FontId::proportional(size), color);
            job.append(text, 0.0, format);
        };
        if d.abs() >= FAINT {
            add(name, 12.5, TEXT);
            add(&format!("  {:.0}%", d * 100.0).replace('-', "−"), 11.0, color);
        } else {
            add(name, 11.5, MUTED.gamma_multiply(0.6));
        }
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let align = match dir.x {
            x if x > 0.2 => egui::Align2::LEFT_CENTER,
            x if x < -0.2 => egui::Align2::RIGHT_CENTER,
            _ => egui::Align2::CENTER_CENTER,
        };
        let r = align.anchor_size(c + dir * (rim + 14.0), galley.size());
        p.galley(r.min, galley, TEXT);
        ui.interact(r.expand(3.0), ui.id().with(("drive", i)), Sense::hover())
            .on_hover_ui(|ui| {
                ui.label(*about);
                if (d - own).abs() > 0.005 {
                    let now = format!("{:.0}% just now, {:.0}% otherwise.", d * 100.0, own * 100.0);
                    ui.label(RichText::new(now.replace('-', "−")).color(ACCENT));
                }
            });
    }
}

/// Its modifiers in words, those that are on lit up.
fn modifiers(ui: &mut egui::Ui, world: &World, o: &Organism) {
    if !o.traits.modified {
        return;
    }
    let state = world.modifier_state(o);
    section(ui, "Modifiers");
    // (Wrapped to the card by hand: a row would sooner widen it.)
    let room = ui.available_width() - 16.0;
    for m in o.traits.modifiers.iter().flatten() {
        let on = m.activation(&state) >= 0.5;
        let (when, effect) = if on { (ACCENT, TEXT) } else { (MUTED, MUTED.gamma_multiply(0.8)) };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (r, _) = ui.allocate_exact_size(vec2(9.0, 16.0), Sense::hover());
            if on {
                ui.painter().circle_filled(r.center(), 3.5, ACCENT);
            } else {
                ui.painter().circle_stroke(r.center(), 3.0, Stroke::new(1.0, MUTED));
            }
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = room;
            for (text, color) in [(format!("When {}: ", m.when()), when), (m.effect(&o.genome), effect)] {
                job.append(&text, 0.0, egui::TextFormat::simple(FontId::proportional(12.0), color));
            }
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            ui.label(galley).on_hover_text(if on {
                "On just now: it replaces what its gene says."
            } else {
                "Off just now: its gene has its way."
            });
        });
    }
}

/// How long (seconds of the world) the energy it gains and spends is averaged over: food comes in
/// bites.
const AVERAGED: f32 = 30.0;

/// What it gains and spends per second, averaged over the last while it has been watched.
fn energy_rates(ui: &egui::Ui, world: &World, o: &Organism) -> (f32, f32) {
    // Kept with the UI, for the organism shown: (its id, tick, gain, cost).
    let key = egui::Id::new("inspector energy rates");
    let seen: Option<(u64, u64, f32, f32)> = ui.data(|d| d.get_temp(key));
    let (gain, cost) = match seen {
        Some((id, tick, gain, cost)) if id == o.id && tick <= world.tick => {
            let passed = (world.tick - tick) as f32 * world.config.time.dt;
            let k = 1.0 - (-passed / AVERAGED).exp();
            (gain + (o.gain_rate - gain) * k, cost + (o.cost_rate - cost) * k)
        }
        _ => (o.gain_rate, o.cost_rate),
    };
    ui.data_mut(|d| d.insert_temp(key, (o.id, world.tick, gain, cost)));
    (gain, cost)
}

/// A share as a percentage, with a decimal when it's small.
fn percent(x: f32) -> String {
    if x >= 0.995 { compact(x * 100.0) } else if x >= 0.0995 { format!("{:.0}", x * 100.0) } else { format!("{:.1}", x * 100.0) }
}

/// How it's faring, in a word, from the energy it gains and spends and how full it is (0..1).
fn faring(gain: f32, cost: f32, full: f32) -> &'static str {
    let share = (gain - cost) / (gain + cost).max(1e-9);
    match share {
        x if x > 0.25 => "Thriving",
        x if x > 0.03 => "Gaining",
        x if x > -0.03 => "Steady",
        _ if full < 0.2 => "Starving",
        _ => "Losing energy",
    }
}

/// A slim strip: whether it's thriving or stressed now (the energy it gains less what it spends,
/// as a bar either side of the middle), and how it has done so far (its offspring).
fn fortunes(ui: &mut egui::Ui, world: &World, o: &Organism) {
    let (gain, cost) = energy_rates(ui, world, o);
    let net = gain - cost;
    let color = if net >= 0.0 { ACCENT } else { CORAL };
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(255, 255, 255, 8));
    let split = r.right() - 96.0;
    p.vline(split, r.y_range().shrink(8.0), Stroke::new(1.0, ACCENT.gamma_multiply(0.15)));

    // Now.
    let left = Rect::from_min_max(r.min, Pos2::new(split, r.bottom())).shrink2(vec2(10.0, 0.0));
    let y = r.top() + 14.0;
    // Also as a share of a full store, to go by the energy dial, over an hour of the world's day.
    let sign = if net >= 0.0 { "+" } else { "−" };
    let hour = world.config.time.day_length / 24.0;
    let share = percent(net.abs() * hour / o.max_energy().max(1e-6));
    let word = faring(gain, cost, o.energy / o.max_energy().max(1e-6));
    let said = fitted(ui, &[(word.into(), 13.0, if word == "Steady" { TEXT } else { color })], left.width());
    let room = left.width() - said.size().x - 8.0;
    p.galley(Pos2::new(left.left(), y - said.size().y * 0.5), said, TEXT);
    let speed = if net.abs() < 1.0 { rate(net.abs()) } else { compact(net.abs()) };
    let rates = format!("{sign}{speed}/s  ·  {sign}{share}%/hour");
    let rates = fitted(ui, &[(rates, 12.0, TEXT)], room);
    let at = Pos2::new(left.right(), y) - vec2(rates.size().x, rates.size().y * 0.5);
    p.galley(at, rates, TEXT);
    let track = Rect::from_min_max(
        Pos2::new(left.left(), r.bottom() - 13.0),
        Pos2::new(left.right(), r.bottom() - 8.0),
    );
    p.rect_filled(track, 2.5, TRACK);
    let mid = track.center().x;
    let x = mid + (net / (gain + cost).max(1e-9)).clamp(-1.0, 1.0) * track.width() * 0.5;
    let fill = Rect::from_x_y_ranges(mid.min(x)..=mid.max(x), track.y_range());
    p.rect_filled(fill, 2.5, color);
    p.vline(mid, track.y_range().expand(2.0), Stroke::new(1.0, MUTED));
    let mut about = format!("Gains {}/s, spends {}/s on average. The percentage is how far the energy dial moves in an hour of the world's day.", rate(gain), rate(cost));
    let time = |energy: f32| format_game_duration(energy / net.abs(), &world.config.time);
    if net < -1e-6 {
        about += &format!(" At this rate it runs out in {}.", time(o.energy));
    } else if net > 1e-6 && o.energy < 0.99 * o.max_energy() {
        about += &format!(" At this rate it's full in {}.", time(o.max_energy() - o.energy));
    }
    ui.interact(left, ui.id().with("faring"), Sense::hover()).on_hover_text(about);

    // So far.
    let right = Rect::from_min_max(Pos2::new(split, r.top()), r.max);
    p.text(
        right.center_top() + vec2(0.0, 14.0),
        egui::Align2::CENTER_CENTER,
        if o.offspring < 100_000 { o.offspring.to_string() } else { compact(o.offspring as f32) },
        FontId::proportional(16.0),
        if o.offspring > 0 { ACCENT } else { MUTED },
    );
    p.text(
        right.center_bottom() - vec2(0.0, 10.0),
        egui::Align2::CENTER_CENTER,
        "offspring",
        FontId::proportional(11.0),
        MUTED,
    );
    ui.interact(right, ui.id().with("offspring"), Sense::hover())
        .on_hover_text("Young it has had so far");
}

/// Everything under the dials. `open` is the unfolded tile.
pub(super) fn show(
    ui: &mut egui::Ui,
    world: &World,
    o: &Organism,
    selection: &mut Selection,
    open: &mut Option<Topic>,
) {
    // Close together, so that it all fits a 900-point window with the tiles folded.
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.add_space(4.0);
    fortunes(ui, world, o);
    section(ui, "Desires");
    if o.traits.is_motile() {
        wheel(ui, world, o);
    } else {
        small(ui, STUCK);
    }
    modifiers(ui, world, o);

    section(ui, "Diet");
    let t = &o.traits;
    let caps = [t.photo, t.chemo, t.scavenge, t.hunt];
    for (i, name) in ["Sunlight", "Minerals", "Dead matter", "Prey"].into_iter().enumerate() {
        meter(ui, name, caps[i], &format!("{:.0}%", caps[i] * 100.0), diet_color(i));
    }
    ability_lines(ui, world, o, For::Feeding);
    ui.add_space(4.0);
    let mut tiles = facts(world, o);
    let plain = |topic, title, gist, note| Fact { topic, title, gist, note, alarm: false };
    tiles.push(plain(
        Topic::Body,
        "Body",
        format!("Radius {:.1}", o.radius),
        match t.part_count {
            0 => "no parts".into(),
            1 => "1 part".into(),
            n => format!("{n} parts"),
        },
    ));
    let mutated = o.mutations.count_ones();
    tiles.push(plain(
        Topic::Genes,
        "Genes",
        if mutated == 0 { "As its parent".into() } else { format!("{mutated} mutated") },
        format!("generation {}", o.generation),
    ));
    let gap = 5.0;
    cards::show(ui, world, o, gap);
    ui.add_space(gap - 1.0);
    let w = (ui.available_width() - gap) / 2.0;
    ui.spacing_mut().item_spacing.y = gap;
    for row in tiles.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for f in row {
                if tile(ui, w, f, *open == Some(f.topic)).clicked() {
                    *open = if *open == Some(f.topic) { None } else { Some(f.topic) };
                }
            }
        });
        if let Some(f) = row.iter().find(|f| *open == Some(f.topic)) {
            egui::Frame::new()
                .fill(Color32::from_rgba_unmultiplied(150, 240, 210, 10))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.0;
                    detail(ui, world, o, f, selection);
                });
        }
    }
}

/// A tile: a topic's title, the gist and the small print, lit when open.
fn tile(ui: &mut egui::Ui, width: f32, f: &Fact, open: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 51.0), Sense::click());
    crate::ui_sfx::hover_sound(&resp);
    let (fill, line) = match (open, resp.hovered()) {
        (true, _) => (Color32::from_rgb(28, 62, 58), ACCENT.gamma_multiply(0.7)),
        (false, true) => (Color32::from_rgb(32, 49, 56), ACCENT.gamma_multiply(0.45)),
        (false, false) => (
            Color32::from_rgba_unmultiplied(255, 255, 255, 8),
            Color32::from_rgba_unmultiplied(150, 240, 210, 30),
        ),
    };
    ui.painter().rect(r, 8.0, fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    let mut y = r.top() + 4.0;
    let gist = if f.alarm { DANGER } else { TEXT };
    for (text, size, color) in [
        (f.title.to_uppercase(), 10.0, MUTED),
        (f.gist.clone(), 13.0, gist),
        (f.note.clone(), 11.0, MUTED),
    ] {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text, FontId::proportional(size), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width - 18.0);
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        let h = galley.size().y;
        ui.painter().galley(Pos2::new(r.left() + 9.0, y), galley, color);
        y += h;
    }
    resp
}

/// What an open tile shows under it.
fn detail(ui: &mut egui::Ui, world: &World, o: &Organism, f: &Fact, selection: &mut Selection) {
    // The tile may have had to cut these short.
    if !matches!(f.topic, Topic::Body | Topic::Genes) {
        ui.add(egui::Label::new(RichText::new(&f.gist).size(13.0)).wrap());
        small(ui, &f.note);
    }
    match f.topic {
        Topic::Breathes => chemistry(ui, world, o),
        Topic::Company => {
            symbiosis(ui, world, o, selection);
            chromosome_rows(ui, world, o, 'S');
        }
        Topic::Body => body(ui, world, o),
        Topic::Genes => genome(ui, world, o),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evo_core::Config;

    #[test]
    fn amounts_of_any_size_stay_short() {
        let cases = [
            (0.0, "0.00"),
            (0.0123, "0.012"),
            (0.291, "0.29"),
            (24.0, "24.0"),
            (99.7, "100"),
            (812.4, "812"),
            (9_400.0, "9400"),
            (62_757.0, "63k"),
            (1_240_000.0, "1.2M"),
        ];
        for (x, said) in cases {
            assert_eq!(compact(x), said);
        }
        let mut x = 1e-6;
        while x < 1e30 {
            assert!(compact(x).len() <= 6, "{x} is {}", compact(x));
            x *= 1.07;
        }
    }

    #[test]
    fn dials_slide_down_as_the_body_shrinks_back_after_a_birth() {
        let mut config = Config::default();
        config.population.initial = 1;
        let mut world = World::new(config);
        let mut o = world.organisms[0].clone();
        let dt = world.config.time.dt;
        world.tick = 1000;
        let before = Dials::next(None, &world, &o, [1.0; 5]);
        assert_eq!(before.shown, [1.0; 5]);
        // It gives birth: everything halves, but for one that rises.
        let after = [0.5, 0.5, 0.5, 0.5, 1.0];
        o.budded_tick = 1000;
        let mut dials = before;
        let mut last = 1.0;
        for tick in 1000..1000 + (SHRINK_TIME / dt).ceil() as u64 {
            world.tick = tick;
            dials = Dials::next(Some(dials), &world, &o, after);
            assert!(dials.shown[0] <= last && last - dials.shown[0] < 0.05, "no jumps");
            assert_eq!(dials.shown[4], 1.0);
            last = dials.shown[0];
        }
        assert!(last > 0.5, "it takes as long as the body does");
        world.tick += 1;
        dials = Dials::next(Some(dials), &world, &o, after);
        assert_eq!(dials.shown, after);
        // Another organism's dials don't slide from this one's.
        o.id += 1;
        assert_eq!(Dials::next(Some(before), &world, &o, after).shown, after);
    }

    #[test]
    fn growth_is_measured_the_same_at_every_stage() {
        let mut config = Config::default();
        config.population.initial = 1;
        let world = World::new(config);
        let mut o = world.organisms[0].clone();
        let (adult, full) = (o.traits.adult_mass, o.traits.full_mass);
        let mut last = 0.0;
        for mass in [0.5 * adult, adult, 1.01 * adult, 1.1 * adult, full] {
            o.set_mass(mass);
            o.grown |= o.is_adult_size();
            let v = vitals(&world, &o).into_iter().find(|v| v.name == "Growth").unwrap();
            assert_eq!((v.most, v.mark.map(|m| m.0)), (full, Some(adult)));
            assert!(v.now / v.most > last, "it only goes up as it grows");
            last = v.now / v.most;
        }
    }

    #[test]
    fn how_it_fares_follows_what_it_gains_and_spends() {
        assert_eq!(faring(0.3, 0.1, 0.1), "Thriving");
        assert_eq!(faring(0.1, 0.1, 0.5), "Steady");
        assert_eq!(faring(0.0, 0.0, 0.5), "Steady");
        assert_eq!(faring(0.0, 0.1, 0.9), "Losing energy");
        assert_eq!(faring(0.0, 0.1, 0.1), "Starving");
    }

    #[test]
    fn every_topic_says_something_and_warns_when_its_wrong() {
        let mut config = Config::default();
        config.population.initial = 5;
        let world = World::new(config);
        let mut o = world.organisms[0].clone();
        assert!(
            facts(&world, &o).iter().all(|f| !f.gist.is_empty() && !f.note.is_empty() && !f.alarm)
        );
        o.chem.shortfall = 0.5;
        let warned: Vec<Topic> =
            facts(&world, &o).iter().filter(|f| f.alarm).map(|f| f.topic).collect();
        assert_eq!(warned, [Topic::Breathes]);
    }
}
