//! The organism card's contents under its name: the vitals as dials, whether it's thriving, a
//! wheel of its desires (its drives), its diet, four small cards for its body's workings
//! (`cards.rs`), and the rest in the lower half (`lower.rs`).

use bevy_egui::egui::{self, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, vec2};
use evo_core::modifiers::{self, Modifier};
use evo_core::organism::Stage;
use evo_core::parts;
use evo_core::traits::format_game_duration;
use evo_core::{Organism, World};

use super::*;
use crate::render::{SHRINK_TIME, smooth};

/// Drives weaker than this do nothing (the simulation's own limit).
const MIN_DRIVE: f32 = 0.02;
/// Those weaker than this hardly show in what it does: drawn, but not named.
const FAINT: f32 = 0.1;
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
    ("Light", "Brighter water. Stronger when it's hungry."),
    ("Warmth", "Warmer water."),
    ("Minerals", "Water richer in minerals. Stronger when it's hungry."),
    ("Carrion", "Carcasses and marine snow. Stronger when it's hungry."),
    ("Smaller", "Others less than 0.8× its size, or lures that look like them. Stronger when it's hungry."),
    ("Larger", "Others more than 1.25× its size."),
    ("Kin", "Those it takes for its own kind."),
    ("Crowds", "Bodies packed right around it, felt by touch."),
    ("Oxygen", "Water richer in oxygen."),
];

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
            about: format!("What it lives on, and breeds with. It can store {:.1}× its body mass.", t.reserve_factor),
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
                     {:.1}; {:.1} as an adult, and {:.1} when about to give birth.",
                    t.adult_mass, t.full_mass, o.radius, t.adult_radius, t.full_radius
                ),
                _ => format!(
                    "Its young are {:.0}% grown (pink). What it grows beyond its adult mass ({:.1}, the \
                     mark) becomes its young; it gives birth at {:.1}, once it has the energy. \
                     Radius {:.1}; {:.1} as an adult, and {:.1} when about to give birth.",
                    o.gestation() * 100.0, t.adult_mass, t.full_mass, o.radius, t.adult_radius, t.full_radius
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
pub(super) fn fitted(ui: &egui::Ui, bits: &[(String, f32, Color32)], width: f32) -> std::sync::Arc<egui::Galley> {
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
fn wheel(ui: &mut egui::Ui, world: &World, o: &Organism, acting: &[Acting]) {
    // (The modifiers of a drive, or past the last, of its restlessness.)
    let changing = |i: usize| acting.iter().filter(move |a| a.modifier.target as usize == i);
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
    let wandering = || changing(DRIVES.len());
    if restless > MIN_DRIVE || wandering().next().is_some() {
        let marked = wandering().next().is_some();
        if marked {
            diamond(&p, rect.left_top() + vec2(6.0, 10.0), wandering().any(Acting::is_on));
        }
        let r = p.text(
            rect.left_top() + vec2(if marked { 15.0 } else { 0.0 }, 3.0),
            egui::Align2::LEFT_TOP,
            format!("{:.0}% restless", restless * 100.0),
            FontId::proportional(11.5),
            MUTED,
        );
        ui.interact(r.expand(3.0), ui.id().with("restless"), Sense::hover())
            .on_hover_ui(|ui| {
                ui.label("How much it wanders about when nothing draws it.");
                for a in wandering() {
                    ui.label(RichText::new(a.says(o)).color(MODIFIER));
                }
            });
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
        // Modifiers that change it, and where it would be without them.
        if changing(i).next().is_some() {
            diamond(&p, c + dir * (rim + 6.0), changing(i).any(Acting::is_on));
        }
        if (d - own).abs() > 0.005 {
            let at = c + dir * (hub + (rim - hub) * own.abs().min(1.0));
            let across = dir.rot90() * 5.5;
            p.line_segment([at - across, at + across], Stroke::new(2.0, MODIFIER));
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
        let r = align.anchor_size(c + dir * (rim + if changing(i).next().is_some() { 18.0 } else { 14.0 }), galley.size());
        p.galley(r.min, galley, TEXT);
        ui.interact(r.expand(3.0), ui.id().with(("drive", i)), Sense::hover())
            .on_hover_ui(|ui| {
                ui.label(*about);
                if (d - own).abs() > 0.005 {
                    let now = format!("{:.0}% just now, {:.0}% otherwise.", d * 100.0, own * 100.0);
                    ui.label(RichText::new(now.replace('-', "−")).color(MODIFIER));
                }
                for a in changing(i) {
                    ui.label(RichText::new(a.says(o)).color(MODIFIER));
                }
            });
    }
}

/// One of its modifiers, as things are now.
pub(super) struct Acting {
    pub modifier: Modifier,
    /// How far on it is (0-1).
    pub on: f32,
    /// Whether it makes any difference to this body: one that can't move can't act on a desire,
    /// and a part it hasn't got can't grow.
    pub matters: bool,
}

impl Acting {
    pub fn is_on(&self) -> bool {
        self.matters && self.on >= 0.5
    }

    /// In words: "When hungry (energy below 30%): seeks light (80%)."
    pub fn says(&self, o: &Organism) -> String {
        let now = if self.is_on() { "on now" } else { "off now" };
        format!("When {}: {} ({now}).", self.modifier.when(), self.modifier.effect(&o.genome))
    }
}

pub(super) fn acting(world: &World, o: &Organism) -> Vec<Acting> {
    if !o.traits.modified {
        return Vec::new();
    }
    let state = world.modifier_state(o);
    let all = o.traits.modifiers.iter().flatten();
    all.map(|m| Acting {
        modifier: *m,
        on: m.activation(&state),
        matters: match m.part_slot() {
            Some(_) => modifiers::has_target(&o.genome, m.target),
            None => o.traits.is_motile(),
        },
    })
    .collect()
}

/// The mark of a modifier: a small diamond, filled while it's on.
pub(super) fn diamond(p: &egui::Painter, c: Pos2, on: bool) {
    let corners = [vec2(0.0, -4.5), vec2(4.5, 0.0), vec2(0.0, 4.5), vec2(-4.5, 0.0)];
    let corners = corners.map(|d| c + d).to_vec();
    p.add(if on {
        egui::Shape::convex_polygon(corners, MODIFIER, Stroke::NONE)
    } else {
        egui::Shape::closed_line(corners, Stroke::new(1.2, MODIFIER.gamma_multiply(0.7)))
    });
}

/// Its modifiers, a card each: what sets it off, what that does and what it does otherwise, and
/// whether it's on now.
fn show_modifiers(ui: &mut egui::Ui, o: &Organism, all: &[Acting]) {
    if all.is_empty() {
        return;
    }
    section(ui, "Modifiers");
    ui.spacing_mut().item_spacing.y = 5.0;
    let w = ui.available_width();
    for (k, a) in all.iter().enumerate() {
        let (m, on) = (&a.modifier, a.is_on());
        // What its own gene says: the same, for that gene's value.
        let own = match m.part_slot() {
            Some(slot) => {
                format!("otherwise {:.0}% size", o.genome.0[parts::slot_offset(slot) + 1] as f32 / 2.55)
            }
            None => {
                let value = o.traits.drives.get(m.target as usize).copied();
                let own = Modifier { value: value.unwrap_or(o.traits.restlessness), ..*m };
                format!("otherwise {}", own.effect(&o.genome))
            }
        };
        let (strong, plain) = if on { (MODIFIER, TEXT) } else { (MUTED, MUTED) };
        let when = m.when();
        // (The threshold, in brackets, matters less.)
        let (state, level) = when.split_once(" (").map_or((when.as_str(), String::new()), |(s, l)| (s, format!("  ({l}")));
        let effect = m.effect(&o.genome);
        let effect = effect[..1].to_uppercase() + &effect[1..];
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = w - 26.0 - 58.0;
        for (text, size, color) in [
            (format!("When {state}"), 13.5, strong),
            (level, 11.0, MUTED),
            (format!("\n{effect}"), 13.0, plain),
            (if a.matters { format!("\n{own}") } else { String::new() }, 11.0, MUTED.gamma_multiply(0.8)),
        ] {
            job.append(&text, 0.0, egui::TextFormat::simple(FontId::proportional(size), color));
        }
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let (r, resp) = ui.allocate_exact_size(vec2(w, galley.size().y + 12.0), Sense::hover());
        let p = ui.painter().clone();
        let fill = if on { MODIFIER.gamma_multiply(0.13) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 8) };
        let edge = if on { MODIFIER.gamma_multiply(0.75) } else { Color32::TRANSPARENT };
        p.rect(r, 8.0, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        diamond(&p, r.min + vec2(14.0, 15.0), on);
        p.galley(r.min + vec2(26.0, 6.0), galley, TEXT);

        let pill = Rect::from_center_size(Pos2::new(r.right() - 29.0, r.center().y), vec2(42.0, 19.0));
        let (text, ink) = match a.on {
            _ if !a.matters => ("idle".into(), MUTED.gamma_multiply(0.7)),
            x if x >= 0.995 => ("ON".into(), CARD_FILL),
            x if x <= 0.005 => ("off".to_string(), MUTED),
            x => (format!("{:.0}%", x * 100.0), if on { CARD_FILL } else { TEXT }),
        };
        if on {
            p.rect_filled(pill, 9.5, MODIFIER);
        } else {
            p.rect_stroke(pill, 9.5, Stroke::new(1.0, MUTED.gamma_multiply(0.5)), egui::StrokeKind::Inside);
        }
        p.text(pill.center(), egui::Align2::CENTER_CENTER, text, FontId::proportional(11.5), ink);
        resp.on_hover_ui(|ui| {
            ui.label(format!("Modifier {} of its genome (M{}).", k + 1, k + 1));
            ui.label(if !a.matters {
                "It makes no difference to this body: it can't act on it, or hasn't got the part."
            } else if on {
                "On just now: this replaces what its own gene says."
            } else {
                "Off just now: its own gene has its way."
            });
            if m.part_slot().is_some() {
                ui.label("Parts take a while to grow or shrink.");
            }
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

/// Everything under the dials.
pub(super) fn show(
    ui: &mut egui::Ui,
    world: &World,
    o: &Organism,
    selection: &mut Selection,
    state: &mut Lower,
) {
    // Close together, so that it all fits a 900-point window with the tiles folded.
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.add_space(4.0);
    fortunes(ui, world, o);
    section(ui, "Diet");
    let t = &o.traits;
    let caps = [t.photo, t.chemo, t.scavenge, t.hunt];
    let meters = ui.scope(|ui| {
        for (i, name) in ["Sunlight", "Minerals", "Dead matter", "Prey"].into_iter().enumerate() {
            meter(ui, name, caps[i], &format!("{:.0}%", caps[i] * 100.0), diet_color(i));
        }
    });
    let help: Vec<String> =
        abilities(world, o).into_iter().filter(|a| a.0 == For::Feeding).map(|a| a.1).collect();
    if !help.is_empty() {
        ui.interact(meters.response.rect, ui.id().with("diet"), Sense::hover()).on_hover_ui(|ui| {
            ui.label("Its parts help it feed:");
            for line in help {
                ui.label(line);
            }
        });
    }

    let acting = acting(world, o);
    // (One that can't move can't act on them.)
    if o.traits.is_motile() {
        section(ui, "Desires");
        wheel(ui, world, o, &acting);
    }
    show_modifiers(ui, o, &acting);
    ui.add_space(4.0);
    lower::show(ui, world, o, 5.0, selection, state);
}

#[cfg(test)]
mod tests {
    use super::*;
    use evo_core::Config;

    /// Every modifier draws, on or off, whatever it changes, and keeps to the card's width.
    #[test]
    fn all_sorts_of_modifiers_draw() {
        use evo_core::parts::PartKind;
        let mut config = Config::default();
        config.population.initial = 1;
        let mut world = World::new(config);
        let config = world.config.clone();
        for trigger in modifiers::Trigger::ALL {
            // A drive, its restlessness, a part it has and one it hasn't.
            for targets in [[4, 9, 10], [4, 4, 17]] {
                let o = &mut world.organisms[0];
                let g = &mut o.details.genome.0;
                let at = parts::slot_offset(0);
                (g[at], g[at + 1]) = (PartKind::Flagellum.code(), 0xC0);
                for (slot, target) in targets.into_iter().enumerate() {
                    let at = modifiers::slot_offset(slot);
                    (g[at], g[at + 1], g[at + 2]) = (0x50 | trigger.code(), target, 0xE0);
                }
                o.decode_traits(&config);
                let o = &world.organisms[0];
                let all = acting(&world, o);
                assert_eq!(all.len(), 3);
                assert_eq!(all[2].matters, targets[2] == 10, "{targets:?}");
                let ctx = egui::Context::default();
                for _ in 0..2 {
                    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                        let width = WIDTH - 34.0;
                        let used = ui.scope(|ui| {
                            ui.set_width(width);
                            show(ui, &world, o, &mut Selection::default(), &mut Lower::default());
                        });
                        let wide = used.response.rect.width();
                        assert!(wide <= width + 1.0, "{trigger:?}: {wide}");
                    });
                }
            }
        }
    }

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
}
