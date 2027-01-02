//! An organism's genome as a karyotype: each chromosome a pair of banded rods, a band to a gene,
//! coloured by its value. Hovering a band says which gene it is, its value and what it means.

use std::f32::consts::PI;

use bevy_egui::egui::{self, Color32, FontId, Mesh, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke, vec2};
use evo_core::genome::{CHROMOSOMES, gene, gene_code, gene_info};
use evo_core::parts::{self, Part};
use evo_core::traits::{describe_gene, describe_slot};
use evo_core::{Organism, World, modifiers};

use super::*;

/// Half as wide as a rod is thick.
const THICK: f32 = 6.5;
/// How tall a gene's band is.
const BAND: f32 = 11.0;
/// Under a chromosome, for its letter.
const LABEL: f32 = 17.0;
/// Around the picture.
const MARGIN: f32 = 10.0;
/// Between a row's letters and the next row.
const GAP: f32 = 8.0;
/// The picture of a part, under its chromosome.
const PICTURE: f32 = 22.0;
/// The longest chromosomes, then the shorter ones, which fit beside them one over the other.
const LONG: [char; 3] = ['N', 'B', 'G'];
const SHORT: [[char; 2]; 3] = [['C', 'D'], ['H', 'R'], ['T', 'S']];

/// How many chromosomes of parts and modifiers fit in a row.
const ACROSS: usize = parts::SLOTS;

const PART_GENES: std::ops::Range<usize> =
    gene::PARTS..gene::PARTS + parts::SLOTS * parts::SLOT_BYTES;

/// From the lowest value to the highest.
const SCALE: [Color32; 4] = [
    Color32::from_rgb(66, 58, 140),
    Color32::from_rgb(38, 128, 168),
    Color32::from_rgb(84, 200, 130),
    Color32::from_rgb(252, 226, 92),
];

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// The colour of a value from 0 to 1.
fn scale(x: f32) -> Color32 {
    let at = x.clamp(0.0, 1.0) * (SCALE.len() - 1) as f32;
    let k = (at as usize).min(SCALE.len() - 2);
    mix(SCALE[k], SCALE[k + 1], at - k as f32)
}

fn color(o: &Organism, i: usize) -> Color32 {
    scale(o.genome.0[i] as f32 / 255.0)
}

/// A chromosome as drawn: each part and modifier has one to itself.
struct Drawn {
    label: String,
    name: String,
    genes: std::ops::Range<usize>,
    /// What it grows, if it's a part's.
    part: Option<Part>,
}

fn whole(letter: char) -> Drawn {
    let c = CHROMOSOMES.iter().find(|c| c.letter == letter).expect("a chromosome of that letter");
    Drawn { label: letter.into(), name: c.name.into(), genes: c.range(), part: None }
}

/// Whether chromosome S (symbiosis) does anything. If not, it's left out, as empty slots are.
fn has_symbiosis(o: &Organism) -> bool {
    whole('S').genes.into_iter().any(|i| o.genome.0[i] != 0)
}

/// The chromosomes of its parts, in rows, and of its modifiers, in a row of their own if they
/// don't fit after the parts. Empty slots do nothing, and are left out.
fn slots(o: &Organism) -> Vec<Vec<Drawn>> {
    let mut grown: Vec<Drawn> = parts::decode_parts(&o.genome)
        .into_iter()
        .map(|part| {
            let first = parts::slot_offset(part.slot);
            Drawn {
                label: format!("P{}", part.slot + 1),
                name: format!("Part {}", part.slot + 1),
                genes: first..first + parts::SLOT_BYTES,
                part: Some(part),
            }
        })
        .collect();
    let modifiers: Vec<Drawn> = (0..modifiers::SLOTS)
        .filter(|&slot| o.traits.modifiers[slot].is_some())
        .map(|slot| {
            let first = gene::MODIFIERS + slot * modifiers::SLOT_BYTES;
            Drawn {
                label: format!("M{}", slot + 1),
                name: format!("Modifier {}", slot + 1),
                genes: first..first + modifiers::SLOT_BYTES,
                part: None,
            }
        })
        .collect();
    let mut rows = if grown.len() + modifiers.len() <= ACROSS {
        grown.extend(modifiers);
        vec![grown]
    } else {
        vec![grown, modifiers]
    };
    rows.retain(|row| !row.is_empty());
    rows
}

/// How tall a row of them is, without its labels and pictures.
fn row_height(row: &[Drawn]) -> f32 {
    row.iter().map(|c| c.genes.len()).max().unwrap_or(0) as f32 * BAND
}

/// One chromosome, drawn as a pair of rods down the page that bow toward each other.
struct Rods {
    /// The top, midway between the two.
    top: Pos2,
    length: f32,
    /// How far down the waist is.
    waist: f32,
}

impl Rods {
    /// The middle of the rod on `side` (−1 left, 1 right) and its half thickness, `y` down it.
    fn at(&self, side: f32, y: f32) -> (Pos2, f32) {
        let from_waist = (y - self.waist) / self.length;
        let bow = (self.length * 0.16).min(13.0);
        // (The two aren't quite alike, as no two ever are.)
        let sway = (y / self.length * PI * 2.0 + side).sin() * (self.length * 0.008);
        let x = side * (THICK + 1.5 + bow * from_waist * from_waist) + sway;
        // Round ends, and a pinch at the waist.
        let end = y.min(self.length - y).clamp(0.0, THICK);
        let round = (THICK * THICK - (THICK - end) * (THICK - end)).sqrt();
        let pinch = 1.0 - 0.38 * (-((y - self.waist) / 2.6).powi(2)).exp();
        (self.top + vec2(x, y), round * pinch)
    }

    fn draw(&self, p: &Painter, colors: &[Color32]) {
        // Across a rod: how far out, and how bright, to look round.
        const PROFILE: [(f32, f32); 7] =
            [(-1.0, 0.0), (-0.9, 0.5), (-0.5, 0.86), (-0.15, 1.12), (0.3, 0.95), (0.9, 0.42), (1.0, 0.0)];
        let rows = (self.length * 1.5) as usize;
        for side in [-1.0, 1.0] {
            let mut mesh = Mesh::default();
            for row in 0..=rows {
                let y = row as f32 / rows as f32 * self.length;
                let (c, half) = self.at(side, y);
                let k = ((y / BAND) as usize).min(colors.len() - 1);
                // A dark seam between genes.
                let seam = (y / BAND).round() as usize;
                let off = (y - seam as f32 * BAND).abs();
                let inner = seam > 0 && seam < colors.len();
                let dark = if inner { 0.35 * (1.0 - off / 1.1).max(0.0) } else { 0.0 };
                for (x, light) in PROFILE {
                    let edge = light == 0.0;
                    let lit = if light > 1.0 {
                        mix(colors[k], Color32::WHITE, light - 1.0)
                    } else {
                        mix(Color32::BLACK, colors[k], if edge { 0.42 } else { light })
                    };
                    let shade = mix(lit, Color32::BLACK, dark);
                    let shade = if edge { Color32::TRANSPARENT } else { shade };
                    mesh.colored_vertex(c + vec2(x * (half + 0.4), 0.0), shade);
                }
                if row > 0 {
                    let n = PROFILE.len() as u32;
                    let here = row as u32 * n;
                    for k in 0..n - 1 {
                        mesh.add_triangle(here + k, here + k + 1, here + k - n);
                        mesh.add_triangle(here + k + 1, here + k + 1 - n, here + k - n);
                    }
                }
            }
            p.add(Shape::mesh(mesh));
        }
    }

    /// Ring the band from `from` to `to` down both rods.
    fn ring(&self, p: &Painter, from: f32, to: f32, color: Color32) {
        for side in [-1.0, 1.0] {
            let edge = |out: f32| {
                (0..=8).map(move |k| {
                    let (c, half) = self.at(side, from + (to - from) * k as f32 / 8.0);
                    c + vec2(out * (half + 0.6), 0.0)
                })
            };
            let outline: Vec<Pos2> = edge(-1.0).chain(edge(1.0).rev()).collect();
            p.add(Shape::closed_line(outline, Stroke::new(1.5, color)));
        }
    }
}

/// What a gene is, its value and what it means.
fn about(ui: &mut egui::Ui, world: &World, o: &Organism, i: usize) {
    ui.set_width(230.0);
    let value = o.genome.0[i];
    ui.horizontal(|ui| {
        ui.label(RichText::new(gene_code(i)).monospace().color(MUTED));
        ui.label(RichText::new(gene_info(i).name).size(14.0).color(TEXT));
    });
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        ui.painter().rect_filled(r, 3.0, color(o, i));
        ui.label(RichText::new(format!("{value:02X}")).monospace().color(TEXT));
        ui.label(RichText::new(format!("{value} of 255")).color(MUTED));
    });
    ui.label(describe_gene(i, &o.genome, &o.traits, &world.config));
    if PART_GENES.contains(&i) {
        let slot = (i - gene::PARTS) / parts::SLOT_BYTES;
        let grows = describe_slot(&o.genome, slot).unwrap_or_else(|| "Empty".into());
        ui.label(RichText::new(format!("Part {}: {grows}", slot + 1)).color(MUTED));
    }
    if let Some(k) = i.checked_sub(gene::MODIFIERS) {
        let slot = k / modifiers::SLOT_BYTES;
        // (The last of its genes, its value, is already described so.)
        let last = k % modifiers::SLOT_BYTES == modifiers::SLOT_BYTES - 1;
        if let Some(m) = o.traits.modifiers[slot].as_ref().filter(|_| !last) {
            let text = format!("When {}, {}.", m.when(), m.effect(&o.genome));
            ui.label(RichText::new(text).color(MUTED));
        }
    }
    if o.mutations & (1 << i) != 0 {
        ui.label(RichText::new("Mutated").color(MUTATED));
    }
}

/// A chromosome around `x`, standing on `foot`, with its label underneath.
fn chromosome(ui: &mut egui::Ui, world: &World, o: &Organism, c: &Drawn, x: f32, foot: f32) {
    let n = c.genes.len();
    let top = Pos2::new(x, foot - n as f32 * BAND);
    // The waist falls between two genes, a little above the middle.
    let waist = ((n as f32 * 0.42).round() as usize).clamp(1, n - 1);
    let rods = Rods { top, length: n as f32 * BAND, waist: waist as f32 * BAND };
    let colors: Vec<Color32> = c.genes.clone().map(|i| color(o, i)).collect();
    let p = ui.painter().clone();
    rods.draw(&p, &colors);

    let mut any_mutated = false;
    for (k, i) in c.genes.clone().enumerate() {
        let (from, to) = (k as f32 * BAND, (k + 1) as f32 * BAND);
        let middle = top.y + (from + to) * 0.5;
        if o.mutations & (1 << i) != 0 {
            any_mutated = true;
            let (at, half) = rods.at(-1.0, (from + to) * 0.5);
            let tip = at - vec2(half + 1.5, 0.0);
            let mark = vec![tip, tip + vec2(-5.0, -3.2), tip + vec2(-5.0, 3.2)];
            p.add(Shape::convex_polygon(mark, MUTATED, Stroke::NONE));
        }
        let r = Rect::from_center_size(Pos2::new(top.x, middle), vec2(38.0, BAND));
        let resp = ui.interact(r, ui.id().with(("gene", i)), Sense::hover());
        if resp.hovered() {
            rods.ring(&p, from, to, Color32::WHITE);
            // Beside the card, at once, so as not to cover the other genes or catch the pointer.
            egui::Area::new(egui::Id::new("gene about"))
                .order(egui::Order::Tooltip)
                .interactable(false)
                .pivot(egui::Align2::RIGHT_CENTER)
                .fixed_pos(Pos2::new(ui.max_rect().left() - 24.0, middle))
                .constrain(true)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| about(ui, world, o, i));
                });
        }
    }
    let r = Rect::from_center_size(Pos2::new(x, foot + LABEL * 0.65), vec2(30.0, 15.0));
    let plain = if c.label.starts_with('M') { MODIFIER } else { MUTED };
    let text = if any_mutated { MUTATED } else { plain };
    p.text(r.center(), egui::Align2::CENTER_CENTER, &c.label, FontId::proportional(12.0), text);
    ui.interact(r, ui.id().with(("chromosome", &c.label)), Sense::hover()).on_hover_text(&c.name);
}

/// What the colours mean.
fn key(p: &Painter, r: Rect) {
    let y = r.center().y;
    let text = |x: f32, text: &str| {
        let font = FontId::proportional(10.5);
        p.text(Pos2::new(x, y), egui::Align2::LEFT_CENTER, text, font, MUTED).right()
    };
    let gradient = |x: f32, of: &dyn Fn(f32) -> Color32| {
        const STEPS: u32 = 16;
        let mut mesh = Mesh::default();
        for k in 0..=STEPS {
            let t = k as f32 / STEPS as f32;
            for dy in [-3.5, 3.5] {
                mesh.colored_vertex(Pos2::new(x + 36.0 * t, y + dy), of(t));
            }
            if k > 0 {
                let at = k * 2;
                mesh.add_triangle(at - 2, at - 1, at);
                mesh.add_triangle(at - 1, at, at + 1);
            }
        }
        p.add(Shape::mesh(mesh));
        x + 40.0
    };
    let x = text(r.left(), "low") + 4.0;
    let x = text(gradient(x, &scale), "high") + 11.0;
    let mark = vec![Pos2::new(x, y - 3.5), Pos2::new(x + 6.0, y), Pos2::new(x, y + 3.5)];
    p.add(Shape::convex_polygon(mark, MUTATED, Stroke::NONE));
    text(x + 10.0, "mutated");
}

/// The whole genome: the long chromosomes and the short ones, then those of its parts and
/// modifiers.
pub(super) fn show(ui: &mut egui::Ui, world: &World, o: &Organism) {
    let long = LONG.iter().map(|&l| whole(l).genes.len()).max().unwrap_or(0) as f32 * BAND;
    let rows = slots(o);
    let pictures = |row: &[Drawn]| if row.iter().any(|c| c.part.is_some()) { PICTURE } else { 0.0 };
    let below: f32 = rows.iter().map(|r| GAP + row_height(r) + LABEL + pictures(r)).sum();
    let height = MARGIN * 2.0 + long + LABEL + below + 24.0;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(r, 8.0, Color32::from_rgb(8, 13, 17));
    let inside = r.shrink(MARGIN);

    let foot = inside.top() + long;
    let step = inside.width() / (LONG.len() + SHORT.len()) as f32;
    let column = |k: usize| inside.left() + step * (k as f32 + 0.5);
    for (k, &letter) in LONG.iter().enumerate() {
        chromosome(ui, world, o, &whole(letter), column(k), foot);
    }
    for (k, pair) in SHORT.iter().enumerate() {
        let [upper, lower] = pair.map(whole);
        let x = column(LONG.len() + k);
        if lower.label == "S" && !has_symbiosis(o) {
            chromosome(ui, world, o, &upper, x, foot);
            continue;
        }
        chromosome(ui, world, o, &lower, x, foot);
        chromosome(ui, world, o, &upper, x, foot - lower.genes.len().max(4) as f32 * BAND - LABEL - 5.0);
    }

    let mut y = foot + LABEL;
    let step = inside.width() / ACROSS as f32;
    for row in &rows {
        let foot = y + GAP + row_height(row);
        for (k, c) in row.iter().enumerate() {
            let x = inside.left() + step * (k as f32 + 0.5);
            chromosome(ui, world, o, c, x, foot);
            if let Some(part) = &c.part {
                let at = Pos2::new(x, foot + LABEL + 1.0 + PICTURE * 0.5);
                anatomy::slip(ui.painter(), Rect::from_center_size(at, vec2(PICTURE, PICTURE)), part, o);
            }
        }
        y = foot + LABEL + pictures(row);
    }
    key(ui.painter(), Rect::from_min_max(Pos2::new(inside.left(), inside.bottom() - 14.0), inside.max));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chromosome_is_shown_once() {
        let mut shown: Vec<char> = LONG.iter().chain(SHORT.iter().flatten()).copied().chain(['P', 'M']).collect();
        let mut all: Vec<char> = CHROMOSOMES.iter().map(|c| c.letter).collect();
        shown.sort();
        all.sort();
        assert_eq!(shown, all);
    }

    /// Running the pointer over the picture names every gene, with its value, but for those of
    /// empty part and modifier slots, and of chromosome S if it's all 00.
    #[test]
    fn hovering_a_band_says_its_value() {
        for (parts, modifiers, symbiosis) in [(0, 0, 0), (3, 1, 1), (8, 3, 0)] {
            hover_over_all(parts, modifiers, symbiosis);
        }
    }

    fn hover_over_all(parts: usize, modifiers: usize, symbiosis: u8) {
        let mut config = evo_core::Config::default();
        config.population.initial = 1;
        let mut world = World::new(config);
        let config = world.config.clone();
        let o = &mut world.organisms[0];
        for slot in 0..parts::SLOTS {
            o.details.genome.0[parts::slot_offset(slot)] = if slot < parts { 0x15 } else { 0 };
        }
        for slot in 0..modifiers::SLOTS {
            let at = gene::MODIFIERS + slot * modifiers::SLOT_BYTES;
            o.details.genome.0[at] = if slot < modifiers { 0x31 } else { 0 };
        }
        let s = whole('S').genes;
        o.details.genome.0[s.clone()].fill(0);
        o.details.genome.0[s.end - 1] = symbiosis;
        o.decode_traits(&config);
        let o = &world.organisms[0];
        let mut found = vec![false; o.genome.0.len()];
        let ctx = egui::Context::default();
        for x in (10..350).step_by(12) {
            for y in (10..320).step_by(5) {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))),
                    events: vec![egui::Event::PointerMoved(Pos2::new(x as f32, y as f32))],
                    ..Default::default()
                };
                let out = ctx.run_ui(input, |ui| {
                    ui.set_width(346.0);
                    show(ui, &world, o);
                });
                let texts: Vec<&str> = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Text(t) => Some(t.galley.text()),
                        _ => None,
                    })
                    .collect();
                for (i, found) in found.iter_mut().enumerate() {
                    *found |= texts.contains(&gene_code(i).as_str())
                        && texts.contains(&format!("{:02X}", o.genome.0[i]).as_str());
                }
            }
        }
        for (i, found) in found.into_iter().enumerate() {
            let shown = if PART_GENES.contains(&i) {
                i < parts::slot_offset(parts)
            } else if s.contains(&i) {
                symbiosis > 0
            } else {
                i < gene::MODIFIERS + modifiers * modifiers::SLOT_BYTES
            };
            assert_eq!(found, shown, "{} with {parts} parts, {modifiers} modifiers", gene_code(i));
        }
    }
}
