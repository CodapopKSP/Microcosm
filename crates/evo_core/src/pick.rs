//! What's under the pointer: organisms and carcasses by the shape they're drawn with (long
//! bodies, parts and all), where they're drawn between ticks.

use glam::Vec2;

use crate::organism::Carcass;
use crate::parts::{self, BodyShape, Instance, SEGMENT_OVERLAP};
use crate::symbiosis::guest_place;
use crate::world::World;

/// Something in the world that can be clicked.
#[derive(Clone, Copy, Debug)]
pub enum Picked<'a> {
    Organism(u64),
    Carcass(&'a Carcass),
}

/// How well a spot hits something, the best first.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
enum Hit {
    /// On its body. Of several, the smallest, and the one it's nearest the middle of.
    Body(f32),
    /// On one of its parts.
    Part(f32),
    /// Beside it, this far off.
    Near(f32),
}

/// How far `p` is outside an ellipse with these half axes, roughly (negative inside), and where
/// it is from its middle (0) to its edge (1).
fn ellipse(p: Vec2, a: f32, b: f32) -> (f32, f32) {
    let k = Vec2::new(p.x / a, p.y / b).length();
    let gap = if k > 1e-3 { p.length() * (1.0 - 1.0 / k) } else { -a.min(b) };
    (gap, k)
}

/// The same for a whole body (`p` in its own frame and radius).
fn body(p: Vec2, shape: &BodyShape) -> (f32, f32) {
    if shape.segments <= 1 {
        return ellipse(p, shape.half_length, shape.width_at(p.x));
    }
    let gap = (0..shape.segments)
        .map(|k| {
            let (x, half) = shape.segment(k);
            ellipse(p - Vec2::new(x, 0.0), half * SEGMENT_OVERLAP, shape.segment_width(k)).0
        })
        .fold(f32::MAX, f32::min);
    (gap, ellipse(p, shape.half_length, shape.half_width).1)
}

/// How far `p` is outside a part.
fn part(p: Vec2, inst: &Instance) -> f32 {
    let along = inst.tip() - inst.base;
    let t = ((p - inst.base).dot(along) / along.length_squared().max(1e-9)).clamp(0.0, 1.0);
    // (A little room for how it sways.)
    (p - inst.base - along * t).length() - 0.5 * inst.width - 0.08
}

/// How `pos` hits something at `at`, if it's within `slack` of it. `instances` lays out its parts.
fn hit(
    pos: Vec2,
    at: Vec2,
    heading: f32,
    radius: f32,
    shape: &BodyShape,
    slack: f32,
    instances: impl FnOnce() -> Option<Vec<Instance>>,
) -> Option<Hit> {
    // Nothing's parts reach further than this (radius units).
    const REACH: f32 = 8.0;
    let off = pos - at;
    if radius <= 0.0 || off.length() > radius * (shape.half_length * 1.2 + REACH) + slack {
        return None;
    }
    let p = Vec2::from_angle(-heading).rotate(off) / radius;
    let (gap, middle) = body(p, shape);
    let rank = radius * (0.5 + middle);
    if gap <= 0.0 {
        return Some(Hit::Body(rank));
    }
    let to_part = instances().map_or(f32::MAX, |all| {
        all.iter().map(|i| part(p, i)).fold(f32::MAX, f32::min)
    });
    if to_part <= 0.0 {
        return Some(Hit::Part(rank));
    }
    let gap = gap.min(to_part) * radius;
    (gap <= slack).then_some(Hit::Near(gap))
}

impl World {
    /// The organism at `pos`, or else the nearest within `slack`, as drawn `alpha` of the way
    /// from the last tick to this one. What lives inside a host comes before the host.
    pub fn pick(&self, pos: Vec2, slack: f32, alpha: f32) -> Option<u64> {
        self.pick_organism(pos, slack, alpha).map(|(_, id)| id)
    }

    /// The same for organisms and carcasses. Where both are, the organism: carcasses often lie
    /// under the living. But one that's hit comes before an organism that's only near.
    pub fn pick_any(&self, pos: Vec2, slack: f32, alpha: f32) -> Option<Picked<'_>> {
        let living = self.pick_organism(pos, slack, alpha);
        let carcass = self.pick_carcass(pos, slack, alpha);
        match (living, carcass) {
            (Some((a, _)), Some((b, c))) => {
                let first = match (a, b) {
                    (Hit::Near(a), Hit::Near(b)) => a <= b,
                    (Hit::Body(_), _) | (_, Hit::Near(_)) | (Hit::Part(_), Hit::Part(_)) => true,
                    _ => false,
                };
                Some(if first { Picked::Organism(living?.1) } else { Picked::Carcass(c) })
            }
            (Some((_, id)), None) => Some(Picked::Organism(id)),
            (None, Some((_, c))) => Some(Picked::Carcass(c)),
            (None, None) => None,
        }
    }

    fn pick_organism(&self, pos: Vec2, slack: f32, alpha: f32) -> Option<(Hit, u64)> {
        let mut best: Option<(Hit, u64)> = None;
        let mut offer = |hit: Option<Hit>, id: u64| {
            if let Some(hit) = hit
                && best.is_none_or(|(b, _)| hit < b)
            {
                best = Some((hit, id));
            }
        };
        for o in &self.organisms {
            let at = o.prev_pos.lerp(o.pos, alpha);
            let shape = BodyShape::new(o.traits.elongation, o.traits.segments);
            let instances = || {
                (o.traits.part_count > 0).then(|| {
                    let mut all = Vec::new();
                    let parts = parts::decode_body_parts(&o.genome, o.part_sizes.as_ref());
                    parts::layout(&parts, &shape, &mut all);
                    all
                })
            };
            let on = hit(pos, at, o.heading, o.radius, &shape, slack, instances);
            offer(on, o.id);
            if !matches!(on, Some(Hit::Body(_))) {
                continue;
            }
            for (k, i) in o.inclusions.iter().enumerate() {
                let inner = BodyShape::new(i.traits.elongation, i.traits.segments);
                let (to, radius) = guest_place(k, o.heading, o.radius, &shape, i.radius, &inner);
                // (It drifts about a little in there, and lies every way: as a circle.)
                let room = radius * inner.half_length.min(1.5) + 0.05 * o.radius + 0.2 * slack;
                let off = pos.distance(at + to);
                if off <= room {
                    offer(Some(Hit::Body(radius.min(0.4 * o.radius) * off / room)), i.id);
                }
            }
        }
        best
    }

    fn pick_carcass(&self, pos: Vec2, slack: f32, alpha: f32) -> Option<(Hit, &Carcass)> {
        self.carcasses
            .iter()
            .filter_map(|c| {
                let shape = BodyShape::from_genome(&c.genome);
                let instances = || {
                    // (Its parts are gone once it's been eaten this far.)
                    (c.consumed() < 0.6).then(|| {
                        let mut all = Vec::new();
                        let parts = parts::decode_body_parts(&c.genome, c.part_sizes.as_ref());
                        parts::layout(&parts, &shape, &mut all);
                        all
                    })
                };
                let at = c.prev_pos.lerp(c.pos, alpha);
                hit(pos, at, c.heading, c.radius, &shape, slack, instances).map(|h| (h, c))
            })
            .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
    }
}
