//! Four small cards on the organism card, each a drawing with its numbers beside it: how it
//! moves, how far it senses, what guards it and how it breeds. Everything is in view; hovering
//! says the rest in words. The drawings show the body from above, facing up.

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy_egui::egui::{self, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, vec2};
use evo_core::parts::BodyShape;
use evo_core::traits::format_game_duration;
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

/// The four cards, two to a row, `gap` apart.
pub(super) fn show(ui: &mut egui::Ui, world: &World, o: &Organism, gap: f32) {
    let w = ui.available_width();
    let (all, _) = ui.allocate_exact_size(vec2(w, HEIGHT * 2.0 + gap), Sense::hover());
    let size = vec2((w - gap) / 2.0, HEIGHT);
    let at = |col: f32, row: f32| {
        Rect::from_min_size(all.min + vec2(col * (size.x + gap), row * (HEIGHT + gap)), size)
    };
    moves(ui, at(0.0, 0.0), world, o);
    senses(ui, at(1.0, 0.0), world, o);
    defences(ui, at(0.0, 1.0), world, o);
    breeding(ui, at(1.0, 1.0), world, o);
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
    let (swims, walks) = (t.speed_coeff > 0.0, t.crawl_coeff > 0.0);
    let speed = |coeff: f32| format!("{:.0} u/s", coeff * o.radius.sqrt());
    let mut lines = vec![Line(
        match (swims, walks) {
            (true, _) => speed(t.speed_coeff),
            (false, true) => format!("Walks {}", speed(t.crawl_coeff)),
            (false, false) => "Can't move".into(),
        },
        TEXT,
    )];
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
        "Buoyancy {:+.0}% (above 0 it floats, below it sinks).",
        t.buoyancy * 100.0
    ));
    if t.is_motile() {
        about.push("The gauges show how fast it goes each way; ahead is up.".into());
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
    let cap = world.config.genes.sense_cap;
    let range = |radii: f32| (radii * o.radius).min(cap);
    let (sight, smell) = (range(t.sight_radii), range(t.smell_radii));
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

/// Its health, and the shell and spines on each of its sides.
fn defences(ui: &mut egui::Ui, r: Rect, world: &World, o: &Organism) {
    let t = &o.traits;
    let block = world.config.feeding.armor_protection;
    let most = |sides: &[f32; 4]| sides.iter().copied().fold(0.0, f32::max);
    let (shell, spines) = (most(&t.armor_sides) * block, most(&t.spikes_sides));
    let mut lines = vec![Line(format!("{} HP", dashboard::compact(o.max_hp())), TEXT)];
    if shell > 0.01 {
        lines.push(Line(format!("shell {}", pct(shell)), SHELL));
    }
    if spines > 0.01 {
        lines.push(Line(format!("spines {}", pct(spines)), CORAL));
    }
    if shell <= 0.01 && spines <= 0.01 {
        lines.push(Line("no shell or spines".into(), MUTED));
    }
    if t.toxin >= 0.02 {
        lines.push(Line(format!("poison {}", pct(t.toxin)), POISON));
    } else if lines.len() < 4 {
        lines.push(Line("not poisonous".into(), MUTED));
    }
    let mut about = words(world, o, For::Defence);
    if t.toxin >= 0.02 {
        about.push(format!("Leaks poison ({}).", pct(t.toxin)));
    }
    about.push(format!("Ignores {} of poison.", pct(t.resistance)));
    about.push(format!("Heals {:.1}% of its health a second.", t.regen * 100.0));
    if shell > 0.01 || spines > 0.01 {
        about.push("Numbers are for its best guarded side; its front is up.".into());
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
    let life = format_game_duration(t.lifespan, &world.config.time);
    // ("5 years, 1 day" is too long for the card.)
    let years = t.lifespan / (world.config.time.day_length * world.config.time.year_length);
    let short = if years >= 1.0 { format!("{years:.1} years") } else { life.clone() };
    let lines = [
        Line(format!("{} young", t.brood), TEXT),
        Line(format!("born {} grown", pct(t.birth_fraction)), MUTED),
        Line(format!("at {} energy", pct(t.repro_threshold)), MUTED),
        Line(format!("lives ~{short}"), MUTED),
    ];
    let about = vec![
        format!(
            "Has up to {} at a time, each born with {} of its adult mass, whenever its energy \
             reaches {}.",
            t.brood,
            pct(t.birth_fraction),
            pct(t.repro_threshold)
        ),
        format!("Lives about {life}."),
    ];
    let c = card(ui, r, "Breeds", &lines, about);
    let p = ui.painter();
    let shown = t.brood.clamp(1, 16) as usize;
    let parent = 10.0;
    // To scale, unless they'd overlap.
    let around = parent + 11.0;
    let room = if shown > 2 { around * (TAU / shown as f32 * 0.5).sin() - 0.8 } else { 8.0 };
    let child = (parent * t.birth_fraction.sqrt()).clamp(1.5, room.clamp(1.5, 8.0));
    let color = color32(t.color);
    p.circle_filled(c, parent, color);
    for k in 0..shown {
        let at = c + toward(k as f32 / shown as f32 * TAU) * around;
        p.circle_filled(at, child, color.gamma_multiply(0.7));
    }
}
