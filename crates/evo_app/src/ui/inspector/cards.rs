//! Small cards on the organism card, each a drawing with its numbers beside it: how it moves, how
//! far it senses, what guards it, how tough it is, its climate, the water, its young and its
//! company. Hovering says the rest in words. The drawings show the body from above, facing up.

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy_egui::egui::{self, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, vec2};
use evo_core::genome::{gene, gene_code};
use evo_core::parts::BodyShape;
use evo_core::{Organism, World};

use super::*;

/// The senses, in the colours of their rings on the map.
const SIGHT: Color32 = Color32::from_rgb(120, 185, 245);
const SMELL: Color32 = Color32::from_rgb(245, 165, 95);
const SHELL: Color32 = Color32::from_rgb(225, 205, 160);
const POISON: Color32 = Color32::from_rgb(190, 150, 240);
/// The empty part of a gauge.
const FAINT_TRACK: Color32 = Color32::from_rgb(34, 50, 56);

const HEIGHT: f32 = 74.0;
/// As many lines as fit under a card's title.
const MOST_LINES: usize = 4;
/// Room for the drawing, a square this wide at the left.
const DRAWING: f32 = 60.0;

/// A line of text on a card.
struct Line(String, Color32);

/// Cards side by side, two to a row, `gap` apart.
fn grid<const N: usize>(ui: &mut egui::Ui, gap: f32) -> [Rect; N] {
    let w = ui.available_width();
    let rows = N.div_ceil(2) as f32;
    let (all, _) = ui.allocate_exact_size(vec2(w, rows * (HEIGHT + gap) - gap), Sense::hover());
    let size = vec2((w - gap) / 2.0, HEIGHT);
    std::array::from_fn(|k| {
        let (col, row) = ((k % 2) as f32, (k / 2) as f32);
        Rect::from_min_size(all.min + vec2(col * (size.x + gap), row * (HEIGHT + gap)), size)
    })
}

/// What it can do and take: how it moves, senses, guards itself and how tough it is.
pub(super) fn show_abilities(ui: &mut egui::Ui, world: &World, o: &Organism, gap: f32) {
    let [a, b, c, d] = grid(ui, gap);
    moves(ui, a, world, o);
    senses(ui, b, world, o);
    defences(ui, c, world, o);
    health(ui, d, o);
}

/// Where it lives: the climate and the water, and its chemistry with that.
pub(super) fn show_environment(ui: &mut egui::Ui, world: &World, o: &Organism, gap: f32) {
    let [a, b] = grid(ui, gap);
    climate(ui, a, world, o);
    water(ui, b, world, o);
    let t = &o.traits;
    let genes = [
        (gene::RESPIRATION, t.aerobic),
        (gene::OXYGENIC, t.oxygenic),
        (gene::UPTAKE, t.uptake),
        (gene::FIXATION, t.fixation),
    ];
    gauges(ui, world, o, "Chemistry", &genes);
}

/// Its young, its host and its guests.
pub(super) fn show_relations(ui: &mut egui::Ui, world: &World, o: &Organism, gap: f32) {
    let [a, b] = grid(ui, gap);
    breeding(ui, a, world, o);
    company(ui, b, world, o);
    let t = &o.traits;
    let genes = [
        (gene::RESIST_DIGESTION, t.resist_digestion),
        (gene::SHARE, t.share),
        (gene::TAKE, t.take),
        (gene::DIGEST, t.digest),
    ];
    gauges(ui, world, o, "Symbiosis", &genes);
}

/// A card as wide as two, with a gauge for each of these genes and how strong it is (0-1). All
/// are always there, at nothing too.
fn gauges(ui: &mut egui::Ui, world: &World, o: &Organism, title: &str, genes: &[(usize, f32)]) {
    const ROW: f32 = 22.0;
    const TOP: f32 = 22.0;
    let rows = genes.len().div_ceil(2) as f32;
    let size = vec2(ui.available_width(), TOP + rows * ROW + 6.0);
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(255, 255, 255, 8));
    let at = r.min + vec2(10.0, 5.0);
    p.text(at, egui::Align2::LEFT_TOP, title.to_uppercase(), FontId::proportional(10.0), MUTED);
    let wide = (r.width() - 34.0) / 2.0;
    for (k, &(i, x)) in genes.iter().enumerate() {
        let corner = vec2(10.0 + (k % 2) as f32 * (wide + 14.0), TOP + (k / 2) as f32 * ROW);
        let cell = Rect::from_min_size(r.min + corner, vec2(wide, ROW));
        let has = x >= 0.0005;
        let (name, number) = if has { (MUTED, TEXT) } else { (MUTED.gamma_multiply(0.6), MUTED.gamma_multiply(0.6)) };
        let y = cell.top() + 7.0;
        let font = FontId::proportional(12.0);
        p.text(Pos2::new(cell.left(), y), egui::Align2::LEFT_CENTER, gene_info(i).name, font.clone(), name);
        p.text(Pos2::new(cell.right(), y), egui::Align2::RIGHT_CENTER, pct(x), font, number);
        let track = Rect::from_min_size(Pos2::new(cell.left(), cell.top() + 15.0), vec2(wide, 3.0));
        p.rect_filled(track, 1.5, FAINT_TRACK);
        if has {
            let mut fill = track;
            fill.set_width((wide * x.min(1.0)).max(3.0));
            p.rect_filled(fill, 1.5, ACCENT);
        }
        ui.interact(cell, ui.id().with(("gauge", i)), Sense::hover()).on_hover_ui(|ui| {
            let means = describe_gene(i, &o.genome, &o.traits, &world.config);
            ui.label(format!("{} ({}): {means}.", gene_info(i).name, gene_code(i)));
        });
    }
}

/// How fast it goes, in a few words.
pub(super) fn speed(o: &Organism) -> String {
    let t = &o.traits;
    let speed = |coeff: f32| format!("{:.0} u/s", coeff * o.radius.sqrt());
    match (t.speed_coeff > 0.0, t.crawl_coeff > 0.0) {
        (true, _) => speed(t.speed_coeff),
        (false, true) => format!("Walks {}", speed(t.crawl_coeff)),
        (false, false) => "Can't move".into(),
    }
}

/// How far it sees and smells.
pub(super) fn ranges(world: &World, o: &Organism) -> (f32, f32) {
    let range = |radii: f32| (radii * o.radius).min(world.config.genes.sense_cap);
    (range(o.traits.sight_radii), range(o.traits.smell_radii))
}

/// How well its best guarded side is guarded: by shell, by spines.
fn guards(world: &World, o: &Organism) -> (f32, f32) {
    let most = |sides: &[f32; 4]| sides.iter().copied().fold(0.0, f32::max);
    let block = world.config.feeding.armor_protection;
    (most(&o.traits.armor_sides) * block, most(&o.traits.spikes_sides))
}

fn text_at(ui: &egui::Ui, at: Pos2, text: &str, color: Color32) -> f32 {
    let drawn = ui.painter().text(
        at,
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(12.5),
        color,
    );
    drawn.right()
}

/// An ability's sign, about 12 across.
#[derive(Clone, Copy)]
enum Sign {
    Speed,
    Sight,
    Smell,
    Shell,
    Spines,
    Poison,
}

fn sign(p: &Painter, c: Pos2, which: Sign, color: Color32) {
    let at = |x: f32, y: f32| c + vec2(x, y);
    let line = Stroke::new(1.5, color);
    match which {
        Sign::Speed => {
            for x in [-4.0, 1.0] {
                p.add(Shape::line(vec![at(x, -4.0), at(x + 4.0, 0.0), at(x, 4.0)], line));
            }
        }
        Sign::Sight => {
            let lid = |k: f32| (0..=8).map(move |i| i as f32 / 4.0 - 1.0).map(move |x| (x * 6.5, k * (1.0 - x * x)));
            for k in [-4.2, 4.2] {
                p.add(Shape::line(lid(k).map(|(x, y)| at(x, y)).collect(), Stroke::new(1.2, color)));
            }
            p.circle_filled(c, 2.0, color);
        }
        // Wafts of scent.
        Sign::Smell => {
            for x in [-4.0, 0.0, 4.0] {
                let waft = (0..=10).map(|i| i as f32).map(|i| at(x + (i * 0.75).sin() * 1.4, i - 5.0));
                p.add(Shape::line(waft.collect(), Stroke::new(1.2, color)));
            }
        }
        Sign::Shell => {
            let shield = [(-4.5, -5.0), (4.5, -5.0), (4.5, 0.5), (0.0, 5.5), (-4.5, 0.5)];
            p.add(Shape::convex_polygon(shield.map(|(x, y)| at(x, y)).to_vec(), color, Stroke::NONE));
        }
        Sign::Spines => {
            for x in [-4.0, 0.0, 4.0] {
                let tall = if x == 0.0 { 6.0 } else { 3.0 };
                let spike = vec![at(x - 1.9, 5.0), at(x, -tall), at(x + 1.9, 5.0)];
                p.add(Shape::convex_polygon(spike, color, Stroke::NONE));
            }
        }
        Sign::Poison => {
            p.circle_filled(at(0.0, 1.8), 3.6, color);
            let top = vec![at(-3.2, 0.2), at(0.0, -6.0), at(3.2, 0.2)];
            p.add(Shape::convex_polygon(top, color, Stroke::NONE));
        }
    }
}

/// Its body: a sketch of it, and beside that its shape, colours and size, and what it costs to run.
pub(super) fn show_body(ui: &mut egui::Ui, o: &Organism, gap: f32) {
    let t = &o.traits;
    let [sketch, r] = grid(ui, gap);
    anatomy::portrait(ui, o, sketch);
    let p = ui.painter().clone();
    p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(255, 255, 255, 8));
    let lines = [
        (lower::shape(o), 13.5, TEXT),
        (lower::looks(o), 11.5, MUTED),
        (format!("radius {:.1} of {:.1}", o.radius, t.full_radius), 11.5, MUTED),
        (format!("upkeep ×{:.2}", t.upkeep), 11.5, MUTED),
    ];
    let height = 15.5;
    let mut y = r.center().y - height * lines.len() as f32 * 0.5;
    for (text, size, color) in lines {
        let galley = dashboard::fitted(ui, &[(text, size, color)], r.width() - 20.0);
        p.galley(Pos2::new(r.left() + 10.0, y + (height - galley.size().y) * 0.5), galley, color);
        y += height;
    }
    ui.interact(r, ui.id().with("shape"), Sense::hover()).on_hover_ui(|ui| {
        let hue = t.hue as f32 / 256.0 * 360.0;
        let saturation = 20.0 + 80.0 * t.saturation as f32 / 255.0;
        ui.label(format!("Hue {hue:.0}°, saturation {saturation:.0}%."));
        ui.label(format!(
            "Radius {:.1} now, {:.1} as an adult, {:.1} when giving birth.",
            o.radius, t.adult_radius, t.full_radius
        ));
        ui.label(format!(
            "Its parts and abilities make it use {:.2}× as much energy.",
            t.upkeep
        ));
    });
}

/// Its abilities at a glance, in `r`: how fast it goes, how far it senses and whatever guards it,
/// each a sign and a number. Returns them in words, to hover.
pub(super) fn abilities_gist(ui: &egui::Ui, r: Rect, world: &World, o: &Organism) -> Vec<String> {
    let t = &o.traits;
    let (sight, smell) = ranges(world, o);
    let (shell, spines) = guards(world, o);
    let fast = match (t.speed_coeff > 0.0, t.crawl_coeff > 0.0) {
        (true, _) => t.speed_coeff * o.radius.sqrt(),
        (false, true) => t.crawl_coeff * o.radius.sqrt(),
        _ => 0.0,
    };
    let goes_without = MUTED.gamma_multiply(0.6);
    let goes = if t.is_motile() { ACCENT } else { goes_without };
    let share = |x: f32| format!("{:.0}", x * 100.0);
    let mut items = vec![
        (Sign::Speed, format!("{fast:.0}"), " u/s", goes),
        (Sign::Sight, format!("{sight:.0}"), " u", SIGHT),
        (Sign::Smell, format!("{smell:.0}"), " u", SMELL),
        // (Always there, like the senses, but dim with no poison.)
        (Sign::Poison, share(t.toxin), "%", if t.toxin >= 0.02 { POISON } else { goes_without }),
    ];
    let mut about = vec![speed(o), format!("Sees {sight:.0} u"), format!("Smells {smell:.0} u")];
    about.push(if t.toxin >= 0.02 {
        format!("Leaks poison: {}", pct(t.toxin))
    } else {
        "Not poisonous".into()
    });
    for (which, amount, least, color, name) in [
        (Sign::Spines, spines, 0.01, CORAL, "Spines"),
        (Sign::Shell, shell, 0.01, SHELL, "Shell blocks"),
    ] {
        if amount >= least {
            items.push((which, share(amount), "%", color));
            about.push(format!("{name} {}", pct(amount)));
        }
    }
    // With their units if there's room.
    let width = |units: bool| -> f32 {
        let font = FontId::proportional(12.5);
        items
            .iter()
            .map(|(_, n, unit, _)| {
                let text = if units { format!("{n}{unit}") } else { n.clone() };
                let g = ui.painter().layout_no_wrap(text, font.clone(), TEXT);
                g.size().x + 27.0
            })
            .sum()
    };
    let units = width(true) <= r.width();
    let mut x = r.left();
    for (which, number, unit, color) in items {
        sign(ui.painter(), Pos2::new(x + 7.0, r.center().y), which, color);
        let text = if units { number + unit } else { number };
        x = text_at(ui, Pos2::new(x + 17.0, r.center().y), &text, MUTED) + 10.0;
    }
    about
}

/// The energy it gains or loses by its host (if it's `hosted`) or its guests: in short, its colour,
/// and in words.
fn gains(o: &Organism, hosted: bool) -> (String, Color32, String) {
    let whom = if hosted { "its host" } else { "its guests" };
    let gains = if hosted { -o.host_flow } else { o.inclusions.iter().map(|i| i.host_flow).sum() };
    match gains {
        g if g >= 0.00005 => (format!("+{}/s", rate(g)), ACCENT, format!("Gains {} energy/s from {whom}.", rate(g))),
        g if g <= -0.00005 => (format!("−{}/s", rate(-g)), CORAL, format!("Loses {} energy/s to {whom}.", rate(-g))),
        _ => ("±0".into(), MUTED, format!("Gains no energy from {whom}.")),
    }
}

/// Its relations at a glance, in `r`: itself beside one of its young, to scale, and how many it
/// has at a time; then whoever lives inside it, or whom it lives in, and the energy it gains or
/// loses by it. Returns them in words, to hover.
pub(super) fn relations_gist(ui: &egui::Ui, r: Rect, world: &World, o: &Organism) -> Vec<String> {
    let t = &o.traits;
    let p = ui.painter();
    let (y, own) = (r.center().y, color32(t.color));
    let born = t.child_mass / t.adult_mass;
    p.circle_filled(Pos2::new(r.left() + 7.0, y), 7.0, own);
    // (Area goes with mass.)
    let young = (7.0 * born.sqrt()).clamp(1.5, 7.0);
    p.circle_filled(Pos2::new(r.left() + 17.0 + young, y), young, own.gamma_multiply(0.7));
    let after = r.left() + 23.0 + young * 2.0;
    text_at(ui, Pos2::new(after, y), &format!("×{}, {} size", t.brood, pct(born)), MUTED);
    let mut about =
        vec![format!("Has {} offspring at a time, born at {} of adult mass.", t.brood, pct(born))];

    let mut x = r.left() + 121.0;
    let hosted = if let Some(host) = world.host_of(o.id) {
        let skin = color32(host.traits.color);
        let c = Pos2::new(x + 9.0, y);
        p.circle(c, 9.0, skin.gamma_multiply(0.3), Stroke::new(1.5, skin));
        p.circle_filled(c + vec2(2.0, 2.0), 3.5, own);
        x += 24.0;
        true
    } else if o.inclusions.is_empty() {
        return about;
    } else {
        // Up to three, then how many more.
        for guest in o.inclusions.iter().take(3) {
            p.circle_filled(Pos2::new(x + 4.0, y), 4.0, color32(guest.traits.color));
            x += 10.0;
        }
        if o.inclusions.len() > 3 {
            x = text_at(ui, Pos2::new(x, y), &format!("+{}", o.inclusions.len() - 3), MUTED);
        }
        x += 5.0;
        false
    };
    about.push(format!("{}.", lower::company(world, o)));
    let (text, color, words) = gains(o, hosted);
    text_at(ui, Pos2::new(x, y), &text, color);
    about.push(words);
    about
}

/// A thermometer: what it tolerates, what it likes best, and how warm it is here.
fn climate(ui: &mut egui::Ui, r: Rect, world: &World, o: &Organism) {
    let t = &o.traits;
    let (word, off, here) = lower::climate(world, o);
    let color = lower::climate_color(off);
    let lines = [
        Line(format!("{here:.0} °C here"), TEXT),
        Line(word.into(), color),
        Line(format!("likes {:.0} °C", t.temp_pref), MUTED),
        Line(format!("stands ±{:.0}°", t.temp_tol), MUTED),
    ];
    let about = vec![
        format!("Prefers {:.0} °C, tolerates {}.", t.temp_pref, lower::tolerates(o)),
        lower::climate_cost(world, off),
    ];
    let c = card(ui, r, "Climate", &lines, about);
    let p = ui.painter();
    let (top, bottom) = (c.y - 26.0, c.y + 26.0);
    let most = world.config.genes.temp_max.max(1.0);
    let y = |temp: f32| bottom - (bottom - top) * (temp / most).clamp(0.0, 1.0);
    let tube = |from: f32, to: f32| Rect::from_x_y_ranges(c.x - 5.0..=c.x + 5.0, from..=to);
    p.rect_filled(tube(top, bottom), 5.0, FAINT_TRACK);
    let band = tube(y(t.temp_pref + t.temp_tol), y(t.temp_pref - t.temp_tol));
    p.rect_filled(band, 4.0, ACCENT.gamma_multiply(0.4));
    p.hline(c.x - 8.0..=c.x + 8.0, y(t.temp_pref), Stroke::new(1.5, ACCENT));
    p.circle(Pos2::new(c.x, y(here)), 5.0, color, Stroke::new(1.5, CARD_FILL));
}

/// What it takes from the water and gives to it, as arrows in and out of the body.
fn water(ui: &mut egui::Ui, r: Rect, world: &World, o: &Organism) {
    let (t, chem, env) = (&o.traits, &o.chem, &world.env);
    let dt = o.update_secs(&world.config);
    let (breath, alarm) = lower::breathing(o);
    let mut lines = vec![Line(breath, if alarm { DANGER } else { TEXT })];
    let i = env.oxygen.index_at(o.pos);
    lines.push(Line(format!("O₂ here {}", pct(env.oxygen.data[i])), MUTED));
    lines.push(Line(format!("CO₂ here {}", pct(env.co2.data[i])), MUTED));
    lines.push(Line(format!("nutrients {:.2}", env.nutrients.data[i]), MUTED));
    let mut about = Vec::new();
    about.extend(lower::photosynthesis(o));
    about.push(format!("Absorbs nutrients at {} of the top rate.", pct(t.uptake)));
    about.push(match t.aerobic {
        x if x > 0.995 => "Gets its energy by breathing oxygen.".into(),
        x if x < 0.005 => "Gets its energy by fermenting, without oxygen.".into(),
        x => format!("Breathes oxygen for {} of its energy, ferments the rest.", pct(x)),
    });
    let gases = [
        ("O₂", chem.oxygen, Color32::from_rgb(120, 190, 240)),
        ("CO₂", chem.co2, Color32::from_rgb(190, 195, 200)),
        ("Min", chem.minerals, Color32::from_rgb(235, 190, 95)),
    ];
    let trades = [gases[0], gases[1], ("Minerals", chem.minerals, MUTED), ("Poison", chem.toxin, MUTED), ("Waste", chem.waste, MUTED)];
    for (name, amount, _) in trades {
        if (amount / dt).abs() >= 1e-5 {
            let verb = if amount > 0.0 { "Gives" } else { "Takes" };
            about.push(format!("{verb} {name}: {}/s", rate(amount.abs() / dt)));
        }
    }
    about.push(format!(
        "Minerals here {:.2}, poison here {:.3}.",
        env.minerals.data[i],
        env.toxin.data[i]
    ));
    if let Some(lost) = lower::poisoning(world, o) {
        about.push(format!("Poisoned: losing {:.1}% health/s.", lost * 100.0));
    }
    let c = card(ui, r, "Water", &lines, about);
    let p = ui.painter();
    for (k, (name, amount, color)) in gases.into_iter().enumerate() {
        let y = c.y + (k as f32 - 1.0) * 20.0;
        let on = (amount / dt).abs() >= 1e-5;
        let color = if on { color } else { FAINT_TRACK };
        p.text(
            Pos2::new(c.x - 26.0, y),
            egui::Align2::LEFT_CENTER,
            name,
            FontId::proportional(10.5),
            if on { color } else { MUTED.gamma_multiply(0.6) },
        );
        // Out to the right, or in to the left.
        let (from, to) = (Pos2::new(c.x + 2.0, y), Pos2::new(c.x + 26.0, y));
        let (tail, tip) = if amount >= 0.0 { (from, to) } else { (to, from) };
        p.line_segment([tail, tip], Stroke::new(2.0, color));
        if on {
            let back = (tail - tip).normalized() * 6.0;
            for side in [-1.0, 1.0] {
                p.line_segment([tip, tip + back + vec2(0.0, 4.0 * side)], Stroke::new(2.0, color));
            }
        }
    }
}

/// How sturdy it is.
fn health(ui: &mut egui::Ui, r: Rect, o: &Organism) {
    let [tough, heals, resists] = lower::sturdiness(o);
    let lines = [Line(tough, TEXT), Line(heals, MUTED), Line(resists, MUTED)];
    let about = vec![
        format!("Max HP: {:.1}.", o.max_hp()),
        "More HP per mass means it takes more bites to kill.".into(),
    ];
    let c = card(ui, r, "Toughness", &lines, about);
    let p = ui.painter();
    // A heart, filled as far as it's tough.
    let share = o.genome.frac(evo_core::genome::gene::TOUGHNESS);
    let heart = |p: &Painter, color: Color32| {
        p.circle_filled(c + vec2(-9.0, -6.5), 10.8, color);
        p.circle_filled(c + vec2(9.0, -6.5), 10.8, color);
        let point = [(-17.8, -0.2), (0.0, -8.8), (17.8, -0.2), (0.0, 19.5)];
        let point = point.map(|(x, y)| c + vec2(x, y)).to_vec();
        p.add(Shape::convex_polygon(point, color, Stroke::NONE));
    };
    heart(p, FAINT_TRACK);
    let (top, bottom) = (c.y - 17.3, c.y + 19.5);
    let level = bottom - (bottom - top) * share;
    let filled = Rect::from_x_y_ranges(c.x - 30.0..=c.x + 30.0, level..=bottom + 1.0);
    heart(&p.with_clip_rect(filled.intersect(p.clip_rect())), Color32::from_rgb(220, 95, 95));
}

/// What lives inside it, or that it lives inside another.
fn company(ui: &mut egui::Ui, r: Rect, world: &World, o: &Organism) {
    let t = &o.traits;
    let host = world.host_of(o.id);
    let mut lines = vec![Line(lower::company(world, o), TEXT)];
    let mut about = vec!["Organisms living inside it, or the host it lives in.".into()];
    if host.is_some() || !o.inclusions.is_empty() {
        let (text, color, words) = gains(o, host.is_some());
        lines.push(Line(text, color));
        about.push(words);
    }
    let c = card(ui, r, "Company", &lines, about);
    let p = ui.painter();
    let own = color32(t.color);
    match host {
        Some(h) => {
            p.circle(c, 25.0, color32(h.traits.color).gamma_multiply(0.3), Stroke::new(1.5, color32(h.traits.color)));
            p.circle_filled(c + vec2(5.0, 5.0), 9.0, own);
        }
        None => {
            p.circle(c, 22.0, own.gamma_multiply(0.3), Stroke::new(1.5, own));
            let n = o.inclusions.len();
            for (k, guest) in o.inclusions.iter().enumerate() {
                let out = if n == 1 { 0.0 } else { 11.0 };
                p.circle_filled(c + toward(k as f32 / n as f32 * TAU) * out, 6.0, color32(guest.traits.color));
            }
        }
    }
}

/// A card's frame, title and text (the first line biggest), and its tooltip. Returns where the
/// middle of its drawing goes.
fn card(ui: &mut egui::Ui, r: Rect, title: &str, lines: &[Line], about: Vec<String>) -> Pos2 {
    debug_assert!(lines.len() <= MOST_LINES, "{title} overflows its card");
    let p = ui.painter().clone();
    p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(255, 255, 255, 8));
    let x = r.left() + DRAWING + 6.0;
    let mut y = r.top() + 5.0;
    let title = Line(title.to_uppercase(), MUTED);
    for (k, Line(text, color)) in std::iter::once(&title).chain(lines.iter().take(MOST_LINES)).enumerate() {
        let size = [10.0, 13.5, 11.5][k.min(2)];
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.clone(),
            FontId::proportional(size),
            *color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(r.right() - x - 4.0);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let h = galley.size().y;
        p.galley(Pos2::new(x, y), galley, *color);
        y += h;
    }
    ui.interact(r, ui.id().with(("card", &title.0)), Sense::hover()).on_hover_ui(|ui| {
        for line in about {
            ui.label(line);
        }
    });
    Pos2::new(r.left() + 6.0 + DRAWING * 0.5, r.center().y)
}

/// Which way on screen a direction relative to the body is (0 = ahead, counterclockwise), with
/// the body facing up.
fn toward(angle: f32) -> egui::Vec2 {
    vec2(-angle.sin(), -angle.cos())
}

/// The body in outline, facing up, about `r` in radius.
fn body_oval(p: &Painter, c: Pos2, r: f32, o: &Organism) -> egui::Vec2 {
    let shape = BodyShape::from_genome(&o.genome);
    let k = r / shape.half_length.max(shape.half_width).max(1e-3);
    let half = vec2((shape.half_width * k).max(r * 0.4), shape.half_length * k);
    p.add(Shape::ellipse_filled(c, half, color32(o.traits.color)));
    half
}

/// A line with round ends.
fn bar(p: &Painter, from: Pos2, to: Pos2, thick: f32, color: Color32) {
    p.line_segment([from, to], Stroke::new(thick, color));
    p.circle_filled(from, thick * 0.5, color);
    p.circle_filled(to, thick * 0.5, color);
}

fn words(world: &World, o: &Organism, what: For) -> Vec<String> {
    abilities(world, o).into_iter().filter(|a| a.0 == what).map(|a| a.1).collect()
}

/// A percentage, with decimals only when it would round to nothing.
fn pct(x: f32) -> String {
    match x * 100.0 {
        x if x > 0.0 && x < 0.1 => "<0.1%".into(),
        x if x > 0.0 && x < 0.95 => format!("{x:.1}%"),
        x => format!("{x:.0}%"),
    }
}

/// How fast it goes, and a gauge for each direction, as a share of its best.
fn moves(ui: &mut egui::Ui, r: Rect, world: &World, o: &Organism) {
    let t = &o.traits;
    let swims = t.speed_coeff > 0.0;
    let mut lines = vec![Line(speed(o), TEXT)];
    let mut say = |text: String| lines.push(Line(text, MUTED));
    if t.turn_rate.max(t.walk_turn) > 0.0 {
        say(format!("turns {:.0}°/s", t.turn_rate.max(t.walk_turn).to_degrees()));
    } else if t.is_motile() {
        say("can't turn".into());
    }
    if t.anchor > 0.0 {
        say(if o.latch.is_some() {
            "latched to a host".into()
        } else if o.anchored {
            "anchored".into()
        } else {
            "has a holdfast".into()
        });
    }
    say(match t.buoyancy {
        b if b >= 0.05 => "floats up".into(),
        b if b <= -0.05 => "sinks".into(),
        _ => "stays level".into(),
    });
    let mut about = words(world, o, For::Moving);
    about.push(format!(
        "Buoyancy {:+.0}% (+ floats, − sinks).",
        t.buoyancy * 100.0
    ));
    if t.is_motile() {
        about.push("Bars show its speed in each direction. Up is forward.".into());
    }
    let c = card(ui, r, "Moves", &lines, about);
    let p = ui.painter();
    let dirs = if swims { &t.swim_dirs } else { &t.crawl_dirs };
    let best = dirs.iter().copied().fold(0.0, f32::max);
    for (k, d) in dirs.iter().enumerate() {
        let dir = toward(k as f32 / 8.0 * TAU);
        bar(p, c + dir * 14.0, c + dir * 26.0, 3.5, FAINT_TRACK);
        let share = if best > 0.0 { d / best } else { 0.0 };
        if share > 0.03 {
            bar(p, c + dir * 14.0, c + dir * (14.0 + 12.0 * share.min(1.0)), 3.5, ACCENT);
        }
    }
    body_oval(p, c, 8.0, o);
}

/// How far it sees and smells, as rings round it (as on the map, but drawn closer the farther
/// they are, so that any range fits).
fn senses(ui: &mut egui::Ui, r: Rect, world: &World, o: &Organism) {
    let t = &o.traits;
    let (sight, smell) = ranges(world, o);
    let count = |n: u8, one: &str, many: &str| match n {
        0 => format!("no {many}"),
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    let lines = [
        Line(format!("Sees {sight:.0} u"), SIGHT),
        Line(format!("Smells {smell:.0} u"), SMELL),
        Line(count(t.eye_count, "eye", "eyes"), MUTED),
        Line(count(t.antenna_count, "antenna", "antennae"), MUTED),
    ];
    let c = card(ui, r, "Senses", &lines, words(world, o, For::Sensing));
    let p = ui.painter();
    body_oval(p, c, 6.0, o);
    let ring = |units: f32| {
        let radii = (units / o.radius.max(1e-3)).max(1.0);
        9.0 + 18.0 * (radii.ln() / 60f32.ln()).min(1.0)
    };
    p.circle_stroke(c, ring(sight), Stroke::new(1.8, SIGHT));
    let a = ring(smell);
    let circle: Vec<Pos2> =
        (0..=48).map(|k| c + egui::Vec2::angled(k as f32 / 48.0 * TAU) * a).collect();
    p.extend(Shape::dashed_line(&circle, Stroke::new(1.8, SMELL), 3.5, 3.5));
}

/// The shell and spines on each of its sides, and its poison.
fn defences(ui: &mut egui::Ui, r: Rect, world: &World, o: &Organism) {
    let t = &o.traits;
    let block = world.config.feeding.armor_protection;
    let (shell, spines) = guards(world, o);
    let mut lines = Vec::new();
    if shell > 0.01 {
        lines.push(Line(format!("shell {}", pct(shell)), SHELL));
    }
    if spines > 0.01 {
        lines.push(Line(format!("spines {}", pct(spines)), CORAL));
    }
    if t.toxin >= 0.02 {
        lines.push(Line(format!("poison {}", pct(t.toxin)), POISON));
    }
    if lines.is_empty() {
        lines.push(Line("None".into(), MUTED));
    }
    // (The first line is the card's headline.)
    lines[0].0[..1].make_ascii_uppercase();
    let mut about = words(world, o, For::Defence);
    if t.toxin >= 0.02 {
        about.push(format!("Leaks poison ({}).", pct(t.toxin)));
    }
    about.push(format!("Resists {} of poison.", pct(t.resistance)));
    about.push(format!("Heals {:.1}% health/s.", t.regen * 100.0));
    if shell > 0.01 || spines > 0.01 {
        about.push("Numbers are for its best protected side. Up is its front.".into());
    }
    let c = card(ui, r, "Defences", &lines, about);
    let p = ui.painter();
    if t.toxin >= 0.02 {
        // A haze of poison round it, thicker the more it leaks.
        let n = 6 + (t.toxin * 18.0) as usize;
        for k in 0..n {
            let a = k as f32 * 2.4;
            let d = 24.0 + 4.0 * ((k * 7 % 5) as f32 / 4.0);
            p.circle_filled(c + egui::Vec2::angled(a) * d, 1.2, POISON.gamma_multiply(0.8));
        }
    }
    let half = body_oval(p, c, 11.0, o);
    for side in 0..4 {
        // Points on an oval a little outside the body, across this side.
        let at = |spread: f32, out: f32| {
            let d = toward(side as f32 * FRAC_PI_2 + spread);
            c + vec2(d.x * (half.x + out), d.y * (half.y + out))
        };
        let arc: Vec<Pos2> = (0..=10).map(|k| at((k as f32 / 10.0 - 0.5) * 1.25, 4.0)).collect();
        let guard = (t.armor_sides[side] * block).min(1.0);
        p.add(Shape::line(arc.clone(), Stroke::new(1.5, FAINT_TRACK)));
        if guard > 0.02 {
            p.add(Shape::line(arc, Stroke::new(1.5 + 3.0 * guard, SHELL)));
        } else {
            p.add(Shape::line(arc, Stroke::new(1.0, FAINT_TRACK)));
        }
        let spike = t.spikes_sides[side].min(1.0);
        if spike > 0.02 {
            for spread in [-0.45, -0.15, 0.15, 0.45] {
                let ends = [at(spread, 7.0), at(spread, 9.0 + 7.0 * spike)];
                p.line_segment(ends, Stroke::new(1.6, CORAL));
            }
        }
    }
}

/// How many young it has at once and how big they're born, drawn round it to scale.
fn breeding(ui: &mut egui::Ui, r: Rect, world: &World, o: &Organism) {
    let t = &o.traits;
    let sex = world.sex_now(o);
    let mates = sex > 0.0 || t.sex > 0.0;
    let born = t.child_mass / t.adult_mass;
    let lines = [
        Line(format!("{} young", t.brood), TEXT),
        Line(format!("born {} grown", pct(born)), MUTED),
        Line(format!("given {} energy", pct(t.newborn_energy)), MUTED),
        if mates {
            Line(format!("at {}, mates {}", pct(t.repro_threshold), pct(sex)), MUTED)
        } else {
            Line(format!("breeds at {}", pct(t.repro_threshold)), MUTED)
        },
    ];
    let mut about = vec![
        format!(
            "Breeds when the pink growth bar is full and energy is at {}.",
            pct(t.repro_threshold)
        ),
        format!(
            "Has up to {} offspring at a time, born at {} of adult mass with {} energy.",
            t.brood,
            pct(born),
            pct(t.newborn_energy)
        ),
    ];
    about.push(if mates {
        format!(
            "{} of the time it looks for a mate, and their offspring mix both parents' genes. If \
             it can't find one, it breeds alone.",
            pct(sex)
        )
    } else {
        "Breeds alone: offspring copy its genes, with mutations.".into()
    });
    if o.other_parent != 0 {
        about.push(format!("Its parents: #{} and #{}.", o.parent, o.other_parent));
    }
    let c = card(ui, r, "Breeds", &lines, about);
    let p = ui.painter();
    let shown = t.brood.clamp(1, 16) as usize;
    let parent = 10.0;
    // To scale, unless they'd overlap.
    let around = parent + 11.0;
    let room = if shown > 2 { around * (TAU / shown as f32 * 0.5).sin() - 0.8 } else { 8.0 };
    let child = (parent * born.sqrt()).clamp(1.5, room.clamp(1.5, 8.0));
    let color = color32(t.color);
    p.circle_filled(c, parent, color);
    for k in 0..shown {
        let at = c + toward(k as f32 / shown as f32 * TAU) * around;
        p.circle_filled(at, child, color.gamma_multiply(0.7));
    }
}
