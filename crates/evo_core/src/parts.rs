//! Body parts: the part catalog, decoding the P chromosome, and laying parts out on the body.
//!
//! A genome has eight part slots of four bytes each:
//!
//! - **kind**: low nibble = part type (0 = empty slot), high nibble = symmetry
//!   (0 single, 1 mirrored pair, 2–5 radial ×3–×6).
//! - **size**: 0–255; strength, length, and how elaborate the part looks.
//! - **place**: high 3 bits = where (0–5 a body segment, 6 every segment, 7 on the tip of the
//!   previous part), low 5 bits = angle around the attachment point (0 = forward, 16 = back).
//! - **form**: high 2 bits = a path to a related kind (see [`PartKind::paths`]), low 6 bits =
//!   how far along it the part has changed (0 = not at all, 63 = almost all the way). A part
//!   partway along does some of both kinds' jobs and looks like a mix of the two.
//!
//! Layout happens in body-local units: 1.0 = the body's radius, x points forward.
//! The simulation aggregates parts into traits once at birth; the renderer lays them out
//! to draw them.

use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

use crate::genome::{Genome, gene};

pub const SLOTS: usize = 8;
/// The longest and widest any part gets (body radii; see `PartKind::spec`).
pub const MAX_LENGTH: f32 = 3.2;
pub const MAX_WIDTH: f32 = 1.4;
/// Most part instances one organism can have (after symmetry and repetition).
pub const MAX_INSTANCES: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum PartKind {
    Flagellum = 1,
    Cilia,
    Tentacle,
    Frond,
    Fin,
    Fluke,
    Leg,
    Holdfast,
    Stalk,
    Eye,
    Antenna,
    Lure,
    Spine,
    Jaw,
    Shell,
}

/// Physical properties of a part kind at size 0 and size 1 (linear in between).
pub struct Spec {
    /// Length and width in body radii.
    pub length: (f32, f32),
    pub width: (f32, f32),
    /// Mass as a fraction of the body's, per unit of size.
    pub mass: f32,
    /// Running cost as a fraction of basal metabolism, per unit of size.
    pub upkeep: f32,
    /// Added drag per unit of size.
    pub drag: f32,
}

impl PartKind {
    pub const ALL: [PartKind; 15] = [
        PartKind::Flagellum,
        PartKind::Cilia,
        PartKind::Tentacle,
        PartKind::Frond,
        PartKind::Fin,
        PartKind::Fluke,
        PartKind::Leg,
        PartKind::Holdfast,
        PartKind::Stalk,
        PartKind::Eye,
        PartKind::Antenna,
        PartKind::Lure,
        PartKind::Spine,
        PartKind::Jaw,
        PartKind::Shell,
    ];

    pub fn from_code(code: u8) -> Option<PartKind> {
        let c = code & 0x0F;
        if c == 0 {
            None
        } else {
            Some(PartKind::ALL[c as usize - 1])
        }
    }

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        match self {
            PartKind::Flagellum => "flagellum",
            PartKind::Cilia => "cilia band",
            PartKind::Tentacle => "tentacle",
            PartKind::Frond => "frond",
            PartKind::Fin => "fin",
            PartKind::Fluke => "tail fluke",
            PartKind::Leg => "leg",
            PartKind::Holdfast => "holdfast",
            PartKind::Stalk => "stalk",
            PartKind::Eye => "eye",
            PartKind::Antenna => "antenna",
            PartKind::Lure => "lure",
            PartKind::Spine => "spine",
            PartKind::Jaw => "jaw",
            PartKind::Shell => "shell plate",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            PartKind::Flagellum => "flagella",
            PartKind::Cilia => "cilia bands",
            PartKind::Tentacle => "tentacles",
            PartKind::Frond => "fronds",
            PartKind::Fin => "fins",
            PartKind::Fluke => "tail flukes",
            PartKind::Leg => "legs",
            PartKind::Holdfast => "holdfasts",
            PartKind::Stalk => "stalks",
            PartKind::Eye => "eyes",
            PartKind::Antenna => "antennae",
            PartKind::Lure => "lures",
            PartKind::Spine => "spines",
            PartKind::Jaw => "jaws",
            PartKind::Shell => "shell plates",
        }
    }

    /// What the part does, for the inspector.
    pub fn role(self) -> &'static str {
        match self {
            PartKind::Flagellum => "whips the water to swim (best for small bodies)",
            PartKind::Cilia => "beats slowly: a little thrust and filter feeding",
            PartKind::Tentacle => "grabs food and prey near its base and pulls them to the mouth",
            PartKind::Frond => "catches sunlight over a wide area",
            PartKind::Fin => "swims and steers (best for larger bodies)",
            PartKind::Fluke => "powerful swimming stroke (best for larger bodies)",
            PartKind::Leg => "rows through the water, walks along rock, grips against currents",
            PartKind::Holdfast => "anchors to rock and draws nutrients from it",
            PartKind::Stalk => "raises the parts attached to it",
            PartKind::Eye => "sees light, creatures and carcasses from further away",
            PartKind::Antenna => "smells chemicals and feels temperature from further away",
            PartKind::Lure => "passes for a small creature; those drawn to smaller ones swim toward it",
            PartKind::Spine => "hurts attackers",
            PartKind::Jaw => "bites (works best facing forward)",
            PartKind::Shell => "armor that blocks damage but weighs you down",
        }
    }

    /// The kinds this one can gradually turn into, picked by the form byte's path bits.
    ///
    /// Every link is listed once from each end, and unused paths lead nowhere, so a kind with
    /// few relatives is as hard to leave as it is to reach: by drift alone, every kind would
    /// end up as common as any other, however many ways lead to it.
    pub fn paths(self) -> [Option<PartKind>; 4] {
        use PartKind::*;
        match self {
            Flagellum => [Some(Tentacle), Some(Cilia), None, None],
            Cilia => [Some(Flagellum), Some(Fin), None, None],
            Tentacle => [Some(Flagellum), Some(Antenna), Some(Holdfast), None],
            Frond => [Some(Fin), Some(Fluke), None, None],
            Fin => [Some(Frond), Some(Leg), Some(Cilia), Some(Fluke)],
            Fluke => [Some(Fin), Some(Frond), None, None],
            Leg => [Some(Fin), Some(Holdfast), None, None],
            Holdfast => [Some(Leg), Some(Tentacle), Some(Spine), None],
            Stalk => [Some(Antenna), Some(Spine), None, None],
            Eye => [Some(Lure), Some(Antenna), None, None],
            Antenna => [Some(Tentacle), Some(Stalk), Some(Eye), None],
            Lure => [Some(Eye), None, None, None],
            Spine => [Some(Jaw), Some(Shell), Some(Holdfast), Some(Stalk)],
            Jaw => [Some(Spine), None, None, None],
            Shell => [Some(Spine), None, None, None],
        }
    }

    /// Where path `path` (0–3) leads, if anywhere.
    pub fn path(self, path: u8) -> Option<PartKind> {
        self.paths()[(path & 3) as usize]
    }

    /// The path from this kind to `other`, if they're related.
    pub fn path_to(self, other: PartKind) -> Option<u8> {
        self.paths()
            .iter()
            .position(|&k| k == Some(other))
            .map(|p| p as u8)
    }

    /// Drawn on top of the body (the rest are drawn behind it).
    pub fn in_front(self) -> bool {
        matches!(self, PartKind::Eye | PartKind::Jaw | PartKind::Shell)
    }

    pub fn spec(self) -> Spec {
        let s = |length, width, mass, upkeep, drag| Spec {
            length,
            width,
            mass,
            upkeep,
            drag,
        };
        match self {
            PartKind::Flagellum => s((0.6, 2.4), (0.06, 0.1), 0.02, 0.12, 0.02),
            PartKind::Cilia => s((0.15, 0.4), (0.3, 0.8), 0.02, 0.1, 0.05),
            PartKind::Tentacle => s((0.7, 3.2), (0.08, 0.16), 0.05, 0.12, 0.12),
            PartKind::Frond => s((0.5, 2.7), (0.2, 0.7), 0.06, 0.05, 1.0),
            PartKind::Fin => s((0.35, 1.25), (0.3, 0.8), 0.06, 0.1, 0.04),
            PartKind::Fluke => s((0.35, 1.15), (0.5, 1.2), 0.1, 0.15, 0.03),
            PartKind::Leg => s((0.5, 1.8), (0.1, 0.16), 0.08, 0.12, 0.1),
            PartKind::Holdfast => s((0.3, 1.3), (0.3, 0.9), 0.06, 0.05, 0.15),
            // Next to nothing: a stalk does no job of its own, it only carries others.
            PartKind::Stalk => s((0.4, 2.0), (0.07, 0.11), 0.01, 0.002, 0.005),
            PartKind::Eye => s((0.16, 0.6), (0.16, 0.6), 0.02, 0.08, 0.01),
            PartKind::Antenna => s((0.5, 2.7), (0.05, 0.1), 0.02, 0.08, 0.03),
            PartKind::Lure => s((0.5, 2.1), (0.2, 0.4), 0.03, 0.12, 0.05),
            PartKind::Spine => s((0.2, 1.0), (0.12, 0.24), 0.04, 0.06, 0.08),
            PartKind::Jaw => s((0.25, 0.85), (0.18, 0.38), 0.06, 0.1, 0.04),
            PartKind::Shell => s((0.08, 0.33), (0.5, 1.4), 0.12, 0.12, 0.1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Segment(u8),
    EverySegment,
    OnPrevious,
}

/// One decoded part gene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub slot: usize,
    pub kind: PartKind,
    /// 1 (single), 2 (mirrored pair), 3–6 (radial).
    pub count: u8,
    /// 0..1
    pub size: f32,
    /// How much of it is there (0..1): less than all only while a modifier has it nearly shed.
    pub presence: f32,
    pub anchor: Anchor,
    /// Radians, body-local (0 = forward, π = back).
    pub angle: f32,
    /// Partway to a related kind: that kind, and how far (0..1).
    pub toward: Option<(PartKind, f32)>,
}

/// Each kind a part is made of, with its share (they add up to 1).
fn shares_of(kind: PartKind, toward: Option<(PartKind, f32)>) -> [(PartKind, f32); 2] {
    match toward {
        Some((other, t)) => [(kind, 1.0 - t), (other, t)],
        None => [(kind, 1.0), (kind, 0.0)],
    }
}

impl Part {
    /// The kind it's closer to: its own until it's more than halfway to the other.
    pub fn main_kind(&self) -> PartKind {
        match self.toward {
            Some((other, t)) if t > 0.5 => other,
            _ => self.kind,
        }
    }

    /// Each kind it's made of, with its share.
    pub fn shares(&self) -> [(PartKind, f32); 2] {
        shares_of(self.kind, self.toward)
    }

    pub fn symmetry_label(&self) -> &'static str {
        match self.count {
            1 => "single",
            2 => "pair",
            3 => "ring of 3",
            4 => "ring of 4",
            5 => "ring of 5",
            _ => "ring of 6",
        }
    }
}

/// Bytes per part slot: kind, size, place, form.
pub const SLOT_BYTES: usize = 4;
/// Steps of the form byte's "how far" (the part becomes the other kind at the last).
pub const FORM_STEPS: u8 = 64;

/// Byte offset of slot `k`'s kind byte.
#[inline]
pub fn slot_offset(k: usize) -> usize {
    gene::PARTS + SLOT_BYTES * k
}

/// The related kind a part of `kind` is partway to, and how far (0..1), from its form byte.
pub fn decode_form(kind: PartKind, form: u8) -> Option<(PartKind, f32)> {
    let amount = form % FORM_STEPS;
    if amount == 0 {
        return None;
    }
    kind.path(form >> 6)
        .map(|other| (other, amount as f32 / FORM_STEPS as f32))
}

pub fn symmetry_count(kind_byte: u8) -> u8 {
    1 + (kind_byte >> 4).min(5)
}

pub fn decode_anchor(place: u8) -> (Anchor, f32) {
    let where_ = place >> 5;
    let angle = (place & 31) as f32 / 32.0 * TAU;
    let anchor = match where_ {
        6 => Anchor::EverySegment,
        7 => Anchor::OnPrevious,
        k => Anchor::Segment(k),
    };
    (anchor, angle)
}

/// Whether there's a part before slot `slot` for one placed "on the previous part" to grow on.
/// (With none, it grows on the head: see [`layout`].)
pub fn has_previous(genome: &Genome, slot: usize) -> bool {
    (0..slot).any(|k| PartKind::from_code(genome.0[slot_offset(k)]).is_some())
}

/// The size byte of each part slot, as a body has them just now (see `remodel.rs`).
pub type PartSizes = [u8; SLOTS];

/// Below this size byte a part whose size a modifier changes dwindles to nothing, so that size 0
/// is no part at all. (Others are as they always were: even the smallest is there.)
const DWINDLES: f32 = 16.0;

/// The non-empty parts of a genome, in slot order.
pub fn decode_parts(genome: &Genome) -> Vec<Part> {
    decode_body_parts(genome, None)
}

/// The parts of a body with this genome, at the sizes they have just now if they aren't as the
/// genome says. One that has been shed is still listed, with a presence of 0.
pub fn decode_body_parts(genome: &Genome, sizes: Option<&PartSizes>) -> Vec<Part> {
    let mut parts = Vec::with_capacity(SLOTS);
    for slot in 0..SLOTS {
        let o = slot_offset(slot);
        let Some(kind) = PartKind::from_code(genome.0[o]) else {
            continue;
        };
        let (anchor, angle) = decode_anchor(genome.0[o + 2]);
        let size = sizes.map_or(genome.0[o + 1], |s| s[slot]) as f32;
        let changes = sizes.is_some() && crate::modifiers::changes_part(genome, slot);
        parts.push(Part {
            slot,
            kind,
            count: symmetry_count(genome.0[o]),
            size: size / 255.0,
            presence: if changes { (size / DWINDLES).min(1.0) } else { 1.0 },
            anchor,
            angle,
            toward: decode_form(kind, genome.0[o + 3]),
        });
    }
    parts
}

/// Extra body length per additional segment, as a fraction of a one-segment body.
/// (`organism.wgsl` repeats these three constants to draw the body.)
pub const SEGMENT_LENGTH: f32 = 0.5;
/// Segments are drawn as overlapping beads this much longer than their share of the body,
/// which leaves a narrow waist between them.
pub const SEGMENT_OVERLAP: f32 = 1.12;
/// The head segment is this much wider than its neighbors.
pub const HEAD_WIDTH: f32 = 1.08;

/// How far apart (in distance over a bead's own half-axes) two beads start to run together at
/// the waist between them, as drawn.
pub const WAIST_BLEND: f32 = 0.4;

/// Body shape in body-local units (1.0 = the body's radius, x = forward).
///
/// Elongation stretches the body (keeping its area) and tapers it toward the tail; each extra
/// segment adds length, so a four-segment worm is much longer than a one-segment blob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyShape {
    /// 0..1 from the elongation gene.
    pub elongation: f32,
    pub segments: u8,
    /// Half-length along x and half-width (at the front) along y.
    pub half_length: f32,
    pub half_width: f32,
    /// How much narrower the tail end is than the front (0..1).
    pub taper: f32,
}

impl BodyShape {
    pub fn new(elongation: f32, segments: u8) -> BodyShape {
        let segments = segments.clamp(1, 6);
        let aspect = 1.0 + 3.0 * elongation;
        let extra = (segments - 1) as f32;
        BodyShape {
            elongation,
            segments,
            half_length: aspect.sqrt() * (1.0 + SEGMENT_LENGTH * extra),
            half_width: 1.0 / aspect.sqrt(),
            taper: 0.3 * elongation + if segments > 1 { 0.15 } else { 0.0 },
        }
    }

    pub fn from_genome(genome: &Genome) -> BodyShape {
        let elongation = genome.frac(gene::ELONGATION);
        let segments = 1 + (genome.get(gene::SEGMENTS) as u32 * 6 / 256) as u8;
        BodyShape::new(elongation, segments)
    }

    /// Half-width of the body at position `x` along it (narrower toward the tail).
    pub fn width_at(&self, x: f32) -> f32 {
        let x = x.clamp(-self.half_length, self.half_length);
        self.half_width * (1.0 - self.taper * (self.half_length - x) / (2.0 * self.half_length))
    }

    /// Center (x) and half-length of segment `k` (0 = head).
    pub fn segment(&self, k: u8) -> (f32, f32) {
        let n = self.segments.max(1) as f32;
        let half = self.half_length / n;
        let k = (k as f32).min(n - 1.0);
        (self.half_length - (2.0 * k + 1.0) * half, half)
    }

    /// Half-width of segment `k`'s bead.
    pub fn segment_width(&self, k: u8) -> f32 {
        let (cx, _) = self.segment(k);
        let head = if k == 0 && self.segments > 1 {
            HEAD_WIDTH
        } else {
            1.0
        };
        self.width_at(cx) * head
    }

    /// Point on segment `k`'s outline at angle `theta`, and the outward direction there.
    pub fn attach(&self, k: u8, theta: f32) -> (Vec2, f32) {
        let (cos, sin) = (theta.cos(), theta.sin());
        if self.segments <= 1 {
            let hl = self.half_length;
            let x = hl * cos;
            let w = self.width_at(x);
            return (Vec2::new(x, w * sin), (sin / w).atan2(cos / hl));
        }
        let (cx, half) = self.segment(k);
        let a = half * SEGMENT_OVERLAP;
        let b = self.segment_width(k);
        // Outward normal of an ellipse at parametric angle theta.
        (Vec2::new(cx + a * cos, b * sin), (sin / b).atan2(cos / a))
    }

    /// How far back from a line touching the body at `at` (facing `dir`) its outline curves, half
    /// a plate's width `across` from there: how much the plate has to bend to lie on it.
    pub fn sag(&self, at: Vec2, dir: f32, across: f32) -> f32 {
        let (a, b) = if self.segments <= 1 {
            (self.half_length, self.width_at(at.x))
        } else {
            let (_, half) = self.segment(0);
            let k = ((self.half_length - at.x) / (2.0 * half)).max(0.0) as u8;
            (half * SEGMENT_OVERLAP, self.segment_width(k.min(self.segments - 1)))
        };
        // The ellipse's radius of curvature where its outline faces `dir`.
        let support = ((a * dir.cos()).powi(2) + (b * dir.sin()).powi(2)).sqrt();
        let radius = (a * b).powi(2) / support.powi(3).max(1e-6);
        // (Around a pointed end it can't bend all the way.)
        (across * across / (2.0 * radius.max(1e-3))).min(1.5 * across)
    }

    /// The front of the head (distance from the center along x).
    pub fn nose(&self) -> f32 {
        if self.segments <= 1 {
            self.half_length
        } else {
            let (cx, half) = self.segment(0);
            cx + half * SEGMENT_OVERLAP
        }
    }

    /// Half-width of the head.
    pub fn head_width(&self) -> f32 {
        if self.segments <= 1 {
            self.width_at(self.half_length * 0.5)
        } else {
            self.segment_width(0)
        }
    }
}

/// One drawn/functional copy of a part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub kind: PartKind,
    /// Partway to a related kind: that kind, and how far (0..1).
    pub toward: Option<(PartKind, f32)>,
    pub slot: usize,
    pub size: f32,
    /// How much of it is there (see [`Part::presence`]); its length and width allow for it.
    pub presence: f32,
    /// Attachment point and direction (body-local).
    pub base: Vec2,
    pub dir: f32,
    pub length: f32,
    pub width: f32,
    /// +1 or −1 for mirrored copies (animation phase and curl direction).
    pub mirror: f32,
    /// Index among the copies of this part (animation phase).
    pub index: u8,
    /// Kind of the part this one is attached to, if any (the kind it's closer to).
    pub parent: Option<PartKind>,
    /// Index (in the laid-out instances) of the part this one is attached to, if any: it sits
    /// on that part's tip and moves with it.
    pub attached_to: Option<usize>,
}

impl Instance {
    pub fn tip(&self) -> Vec2 {
        self.base + Vec2::from_angle(self.dir) * self.length
    }

    /// The kind it's closer to: its own until it's more than halfway to the other.
    pub fn main_kind(&self) -> PartKind {
        match self.toward {
            Some((other, t)) if t > 0.5 => other,
            _ => self.kind,
        }
    }

    /// Each kind it's made of, with its share.
    pub fn shares(&self) -> [(PartKind, f32); 2] {
        shares_of(self.kind, self.toward)
    }

    /// How much of it is `kind` (0..1).
    pub fn share(&self, kind: PartKind) -> f32 {
        self.shares()
            .iter()
            .filter(|s| s.0 == kind)
            .map(|s| s.1)
            .sum()
    }
}

fn lerp((a, b): (f32, f32), t: f32) -> f32 {
    a + (b - a) * t
}

fn wrap_angle(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

/// Directions of a part's copies around `theta` (mirrored pair or radial ring).
fn copy_angles(count: u8, theta: f32) -> impl Iterator<Item = (f32, f32, u8)> {
    (0..count).map(move |i| {
        if count == 2 {
            let m = if i == 0 { 1.0 } else { -1.0 };
            (theta * m, m, i)
        } else {
            (theta + i as f32 * TAU / count as f32, 1.0, i)
        }
    })
}

/// Lay out `parts` on `body`, appending instances to `out` (cleared first).
pub fn layout(parts: &[Part], body: &BodyShape, out: &mut Vec<Instance>) {
    out.clear();
    let mut previous: Option<(usize, usize)> = None; // range of the previous part's instances
    for part in parts {
        // A part between two kinds takes its shape from both.
        let (mut length, mut width, mut sink) = (0.0, 0.0, 0.0);
        for (kind, share) in part.shares() {
            let spec = kind.spec();
            length += share * lerp(spec.length, part.size);
            width += share * lerp(spec.width, part.size);
            // Eyes and shell plates sit on the surface; everything else grows outward.
            if matches!(kind, PartKind::Eye | PartKind::Shell) {
                sink += share * 0.35;
            }
        }
        length *= part.presence;
        width *= part.presence;
        let start = out.len();
        let push = |out: &mut Vec<Instance>,
                    base: Vec2,
                    dir: f32,
                    mirror: f32,
                    index: u8,
                    parent: Option<usize>| {
            if out.len() < MAX_INSTANCES {
                let base = base - Vec2::from_angle(dir) * length * sink;
                out.push(Instance {
                    kind: part.kind,
                    toward: part.toward,
                    slot: part.slot,
                    size: part.size,
                    presence: part.presence,
                    base,
                    dir: wrap_angle(dir),
                    length,
                    width,
                    mirror,
                    index,
                    parent: parent.map(|p| out[p].main_kind()),
                    attached_to: parent,
                });
            }
        };
        match part.anchor {
            Anchor::Segment(_) | Anchor::EverySegment => {
                let segments: Vec<u8> = match part.anchor {
                    Anchor::Segment(k) => vec![k.min(body.segments - 1)],
                    _ => (0..body.segments).collect(),
                };
                for &k in &segments {
                    for (theta, mirror, index) in copy_angles(part.count, part.angle) {
                        let (point, dir) = body.attach(k, theta);
                        push(out, point, dir, mirror, index, None);
                    }
                }
            }
            Anchor::OnPrevious => {
                // Attach to every copy of the previous part (or the head if there is none).
                let theta = wrap_angle(part.angle);
                match previous {
                    Some((a, b)) if b > a => {
                        for p in a..b {
                            let parent = out[p];
                            let tip = parent.tip();
                            for (t, mirror, index) in copy_angles(part.count, theta) {
                                let dir = parent.dir + t * parent.mirror;
                                push(out, tip, dir, mirror * parent.mirror, index, Some(p));
                            }
                        }
                    }
                    _ => {
                        for (t, mirror, index) in copy_angles(part.count, theta) {
                            let (point, dir) = body.attach(0, t);
                            push(out, point, dir, mirror, index, None);
                        }
                    }
                }
            }
        }
        if out.len() > start {
            previous = Some((start, out.len()));
        }
    }
}

/// Plain-English description of one part of `genome` (for the inspector).
pub fn describe(part: &Part, genome: &Genome, body: &BodyShape) -> String {
    let a = |name: &str| {
        let vowel = name.starts_with(['a', 'e', 'i', 'o', 'u']);
        format!("{} {name}", if vowel { "an" } else { "a" })
    };
    let name = |k: PartKind| {
        if part.count == 1 {
            a(k.name())
        } else {
            k.plural().to_string()
        }
    };
    let mut what = if part.count == 1 {
        a(part.kind.name())
    } else if part.count == 2 {
        format!("a pair of {}", part.kind.plural())
    } else {
        format!("a ring of {} {}", part.count, part.kind.plural())
    };
    if let Some((other, t)) = part.toward {
        what += &format!(" {:.0}% of the way to {}", t * 100.0, name(other));
    }
    let deg = part.angle.to_degrees().round() as i32;
    let facing = match deg {
        0..=20 | 340..=360 => "facing forward".to_string(),
        160..=200 => "facing back".to_string(),
        d if d < 180 => format!("angled {d}°"),
        d => format!("angled {}°", 360 - d),
    };
    let place = match part.anchor {
        Anchor::Segment(k) if body.segments > 1 => {
            format!("on segment {}", k.min(body.segments - 1) + 1)
        }
        Anchor::Segment(_) => "on the body".to_string(),
        Anchor::EverySegment if body.segments > 1 => "on every segment".to_string(),
        Anchor::EverySegment => "on the body".to_string(),
        Anchor::OnPrevious if has_previous(genome, part.slot) => {
            "on the tip of the previous part".to_string()
        }
        Anchor::OnPrevious if body.segments > 1 => "on segment 1".to_string(),
        Anchor::OnPrevious => "on the body".to_string(),
    };
    if part.presence <= 0.0 {
        return format!("{what}, {place}, shed for now");
    }
    format!("{what}, size {:.0}%, {place}, {facing}", part.size * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shell plates bend to the body they're on: hardly along a long flank, a lot round its end.
    #[test]
    fn plates_bend_to_the_body() {
        use std::f32::consts::{FRAC_PI_2, PI};
        let bend = |elongation: f32, segments: u8, theta: f32, across: f32| {
            let body = BodyShape::new(elongation, segments);
            let (at, dir) = body.attach(segments - 1, theta);
            body.sag(at, dir, across)
        };
        // A round body of radius 1: as a circle curves.
        for theta in [0.0, 1.0, FRAC_PI_2, PI] {
            assert!((bend(0.0, 1, theta, 0.2) - 0.02).abs() < 1e-3);
        }
        assert!(bend(1.0, 1, FRAC_PI_2, 0.2) < 0.005);
        assert!(bend(1.0, 1, 0.0, 0.2) > 0.1);
        // Segments are beads of their own.
        assert!(bend(0.0, 6, FRAC_PI_2, 0.2) > 0.03);
        // A wide one can't go all the way round a point.
        assert!(bend(1.0, 1, 0.0, 0.7) <= 1.5 * 0.7);
    }

    #[test]
    fn a_part_with_none_before_it_is_said_to_be_on_the_body() {
        let shell = PartKind::Shell.code() | 1 << 4;
        let place = 7 << 5;
        let said = |g: &Genome| {
            let shape = BodyShape::from_genome(g);
            describe(decode_parts(g).last().unwrap(), g, &shape)
        };
        let mut g = Genome::parse(&crate::config::Config::default().population.ancestor).unwrap();
        for slot in 0..SLOTS {
            g.0[slot_offset(slot)] = 0;
        }
        // Alone, in a later slot: there's no part to grow on, whatever slot it's in.
        let o = slot_offset(2);
        (g.0[o], g.0[o + 1], g.0[o + 2]) = (shell, 128, place);
        assert!(said(&g).contains("on the body"), "{}", said(&g));
        // Once there's a part before it, it's on that.
        let o = slot_offset(0);
        (g.0[o], g.0[o + 1]) = (PartKind::Stalk.code(), 128);
        assert!(said(&g).contains("previous part"), "{}", said(&g));
    }

    fn genome_with(parts: &[(u8, u8, u8)]) -> Genome {
        let mut g = Genome::parse(&crate::config::Config::default().population.ancestor).unwrap();
        for (k, &(kind, size, place)) in parts.iter().enumerate() {
            let o = slot_offset(k);
            g.0[o] = kind;
            g.0[o + 1] = size;
            g.0[o + 2] = place;
        }
        g
    }

    #[test]
    fn paths_lead_both_ways_once() {
        for kind in PartKind::ALL {
            let paths = kind.paths();
            for (p, other) in paths.iter().enumerate() {
                let Some(other) = *other else { continue };
                assert_ne!(other, kind);
                assert_eq!(
                    paths.iter().filter(|&&k| k == Some(other)).count(),
                    1,
                    "{kind:?} lists {other:?} once"
                );
                assert!(other.path_to(kind).is_some(), "{other:?} leads back to {kind:?}");
                assert_eq!(kind.path(p as u8), Some(other));
            }
            assert!(paths.iter().any(|k| k.is_some()), "{kind:?} leads somewhere");
        }
    }

    #[test]
    fn forms_blend_two_kinds() {
        let mut g = genome_with(&[(PartKind::Flagellum.code(), 0x80, 16)]);
        let o = slot_offset(0);
        assert_eq!(decode_parts(&g)[0].toward, None);
        // Path 0 of a flagellum leads to the tentacle; 16 of 64 steps is a quarter of the way.
        g.0[o + 3] = 16;
        let p = decode_parts(&g)[0];
        assert_eq!(p.toward, Some((PartKind::Tentacle, 0.25)));
        assert_eq!(p.main_kind(), PartKind::Flagellum);
        g.0[o + 3] = 40;
        assert_eq!(decode_parts(&g)[0].main_kind(), PartKind::Tentacle);
        // Its shape is between the two.
        let body = BodyShape::from_genome(&g);
        let mut out = Vec::new();
        layout(&decode_parts(&g), &body, &mut out);
        let len = |k: PartKind| lerp(k.spec().length, 128.0 / 255.0);
        assert!(out[0].length > len(PartKind::Flagellum) && out[0].length < len(PartKind::Tentacle));
        assert!((out[0].share(PartKind::Tentacle) - 40.0 / 64.0).abs() < 1e-6);
        // A path that leads nowhere is just the part itself.
        g.0[o + 3] = 3 << 6 | 40;
        assert_eq!(decode_parts(&g)[0].toward, None);
    }

    #[test]
    fn empty_slots_decode_to_nothing() {
        let g = genome_with(&[]);
        assert!(decode_parts(&g).is_empty());
    }

    #[test]
    fn symmetry_and_repetition_multiply_instances() {
        // A pair of legs on every segment of a 4-segment body = 8 legs.
        let mut g = genome_with(&[(0x10 | PartKind::Leg.code(), 0x80, 6 << 5 | 8)]);
        g.0[gene::SEGMENTS] = 0x90; // 1 + 0x90*6/256 = 4 segments
        let body = BodyShape::from_genome(&g);
        assert_eq!(body.segments, 4);
        let mut out = Vec::new();
        layout(&decode_parts(&g), &body, &mut out);
        assert_eq!(out.len(), 8);
        assert!(out.iter().all(|i| i.kind == PartKind::Leg));
        // Mirrored: half point up, half down.
        assert_eq!(out.iter().filter(|i| i.dir > 0.0).count(), 4);
    }

    #[test]
    fn parts_can_attach_to_parts() {
        // A stalk facing forward with an eye on its tip.
        let g = genome_with(&[
            (PartKind::Stalk.code(), 0x80, 0),
            (PartKind::Eye.code(), 0x80, 7 << 5),
        ]);
        let body = BodyShape::from_genome(&g);
        let mut out = Vec::new();
        layout(&decode_parts(&g), &body, &mut out);
        assert_eq!(out.len(), 2);
        let (stalk, eye) = (out[0], out[1]);
        assert_eq!(eye.parent, Some(PartKind::Stalk));
        assert_eq!(eye.attached_to, Some(0), "it rides on the stalk's tip");
        assert_eq!(stalk.attached_to, None);
        assert!(eye.base.x > stalk.base.x, "eye sits out on the stalk");
    }

    #[test]
    fn elongated_bodies_keep_their_area() {
        let mut g = genome_with(&[]);
        g.0[gene::ELONGATION] = 0xFF;
        let b = BodyShape::from_genome(&g);
        assert!((b.half_length * b.half_width - 1.0).abs() < 1e-5);
        assert!(b.half_length > 1.9);
        assert!(
            b.width_at(-b.half_length) < b.width_at(b.half_length),
            "tapers to the tail"
        );
        // Front attachment is at the nose.
        let (p, dir) = b.attach(0, 0.0);
        assert!((p.x - b.half_length).abs() < 1e-5 && dir.abs() < 1e-5);
    }

    #[test]
    fn no_part_outgrows_the_limits() {
        for code in 1..=15 {
            let spec = PartKind::from_code(code).unwrap().spec();
            assert!(spec.length.1 <= MAX_LENGTH && spec.width.1 <= MAX_WIDTH);
        }
    }

    #[test]
    fn segments_lengthen_the_body() {
        let one = BodyShape::new(0.3, 1);
        let two = BodyShape::new(0.3, 2);
        let four = BodyShape::new(0.3, 4);
        assert!(two.half_length > one.half_length * 1.4);
        assert!(four.half_length > two.half_length * 1.5);
        // Parts on the sides of each segment sit on that segment.
        let (p0, _) = four.attach(0, std::f32::consts::FRAC_PI_2);
        let (p3, _) = four.attach(3, std::f32::consts::FRAC_PI_2);
        assert!(
            p0.x > 0.0 && p3.x < 0.0 && p0.y > p3.y,
            "head is wider than the tail"
        );
        assert!(four.nose() > four.half_length);
    }
}
