//! Pencil sketches of organisms for the field notebook. They trace the same shapes the game
//! draws (`organism.wgsl`): the body's five-lobed membrane, its nucleus and organelles, the
//! mouth, and each part kind's own outline, posed at rest. Graphite lines and hatching over
//! watercolour washes in the colours the game gives the body and each part.
//!
//! Every stroke is wobbled by a seeded random generator, so a sketch looks hand-drawn but
//! stays exactly the same from frame to frame.

use bevy_egui::egui::{self, Color32, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use evo_core::Traits;
use evo_core::genome::Genome;
use evo_core::parts::{self, BodyShape, Instance, PartKind};
use evo_core::rng::Rng;
use glam::Vec3;
use std::f32::consts::{PI, TAU};

/// Pencil graphite on paper.
pub const GRAPHITE: Color32 = Color32::from_rgb(52, 50, 58);
/// How far the membrane bulges in and out (the game uses 0.035; a line drawing needs a
/// little more to show the same five-sided look).
const WOBBLE: f32 = 0.05;

/// A pencil drawing onto `painter`: body-local coordinates (x forward, y up, 1 = body
/// radius) are mapped onto the page.
pub struct Pencil<'a> {
    painter: &'a egui::Painter,
    rng: Rng,
    origin: Pos2,
    scale: f32,
    /// Darkness multiplier (fainter for older sketches).
    pub weight: f32,
    /// The colour the part being drawn is washed in (`limb` and `fill` use it).
    tint: Option<Color32>,
    /// The body its parts are on, if any (shell plates bend to it).
    on: Option<BodyShape>,
}

impl<'a> Pencil<'a> {
    pub fn new(painter: &'a egui::Painter, seed: u64) -> Self {
        Self {
            painter,
            rng: Rng::new(seed),
            origin: Pos2::ZERO,
            scale: 1.0,
            weight: 1.0,
            tint: None,
            on: None,
        }
    }

    /// How far back a shell plate's edges curve from its middle, in part lengths (as
    /// `push_parts` in render/mod.rs works it out).
    fn sag(&self, inst: &Instance) -> f32 {
        let across = 0.5 * inst.width;
        let back = match &self.on {
            Some(body) if inst.attached_to.is_none() => body.sag(inst.base, inst.dir, across),
            _ => 0.15 * across,
        };
        (back / inst.length.max(1e-6)).min(4.0)
    }

    fn to_screen(&self, p: Vec2) -> Pos2 {
        self.origin + vec2(p.x, -p.y) * self.scale
    }

    /// A pencil line through screen points: two slightly different passes, wobbling a
    /// little and overshooting the ends, as a hand would.
    pub fn line(&mut self, pts: &[Pos2], width: f32, darkness: f32) {
        self.line_colored(pts, width, darkness, GRAPHITE);
    }

    pub fn line_colored(&mut self, pts: &[Pos2], width: f32, darkness: f32, color: Color32) {
        if pts.len() < 2 {
            return;
        }
        // Resample every ~3 px so the wobble has points to move.
        let mut dense = Vec::with_capacity(pts.len() * 4);
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            let n = ((b - a).length() / 3.0).ceil().max(1.0) as usize;
            for i in 0..n {
                dense.push(a + (b - a) * (i as f32 / n as f32));
            }
        }
        dense.push(*pts.last().unwrap());
        if dense.len() < 2 {
            return;
        }
        for pass in 0..2 {
            let p1 = self.rng.f32() * TAU;
            let p2 = self.rng.f32() * TAU;
            let amp = 0.3 + 0.4 * self.rng.f32();
            let over = 0.8 + 1.2 * self.rng.f32();
            let mut out = Vec::with_capacity(dense.len() + 2);
            let mut s = 0.0;
            for i in 0..dense.len() {
                let p = dense[i];
                let tangent = if i + 1 < dense.len() {
                    dense[i + 1] - p
                } else {
                    p - dense[i - 1]
                };
                let normal = tangent.normalized().rot90();
                if i > 0 {
                    s += (p - dense[i - 1]).length();
                }
                let off = amp * ((s * 0.07 + p1).sin() * 0.6 + (s * 0.19 + p2).sin() * 0.4);
                out.push(if normal.is_finite() {
                    p + normal * off
                } else {
                    p
                });
            }
            // Overshoot both ends a touch.
            let start = (out[0] - out[1]).normalized();
            let end = (out[out.len() - 1] - out[out.len() - 2]).normalized();
            if start.is_finite() && end.is_finite() {
                out.insert(0, out[0] + start * over);
                let last = *out.last().unwrap();
                out.push(last + end * over * 0.6);
            }
            let alpha =
                (darkness * self.weight * if pass == 0 { 0.8 } else { 0.45 }).clamp(0.0, 1.0);
            let w = width * if pass == 0 { 1.0 } else { 0.7 };
            self.painter.add(Shape::line(
                out,
                Stroke::new(w, color.gamma_multiply(alpha)),
            ));
        }
    }

    /// A pencil line through body-local points.
    fn path(&mut self, pts: &[Vec2], width: f32, darkness: f32) {
        let screen: Vec<Pos2> = pts.iter().map(|&p| self.to_screen(p)).collect();
        self.line(&screen, width, darkness);
    }

    fn path_colored(&mut self, pts: &[Vec2], width: f32, darkness: f32, color: Color32) {
        let screen: Vec<Pos2> = pts.iter().map(|&p| self.to_screen(p)).collect();
        self.line_colored(&screen, width, darkness, color);
    }

    fn closed(&mut self, pts: &[Vec2], width: f32, darkness: f32) {
        let mut v = pts.to_vec();
        if let Some(&first) = pts.first() {
            v.push(first);
        }
        self.path(&v, width, darkness);
    }

    fn circle(&mut self, c: Vec2, r: f32, width: f32, darkness: f32) {
        let n = ((r * self.scale * 0.8) as usize).clamp(8, 28);
        let ring: Vec<Vec2> = (0..n)
            .map(|i| c + polar(i as f32 / n as f32 * TAU) * r)
            .collect();
        self.closed(&ring, width, darkness);
    }

    /// Paper-coloured fill (hides what's behind), in body-local points.
    fn blank(&self, pts: &[Vec2]) {
        let screen: Vec<Pos2> = pts.iter().map(|&p| self.to_screen(p)).collect();
        self.painter.add(Shape::convex_polygon(
            screen,
            super::notebook::PAPER,
            Stroke::NONE,
        ));
    }

    /// Paper-coloured fill between two edges with as many points each, facing each other: for
    /// shapes that aren't convex.
    fn blank_between(&self, a: &[Vec2], b: &[Vec2]) {
        let mut mesh = egui::Mesh::default();
        for (&p, &q) in a.iter().zip(b) {
            mesh.colored_vertex(self.to_screen(p), super::notebook::PAPER);
            mesh.colored_vertex(self.to_screen(q), super::notebook::PAPER);
        }
        for i in 1..a.len().min(b.len()) as u32 {
            mesh.add_triangle(2 * i - 2, 2 * i - 1, 2 * i);
            mesh.add_triangle(2 * i - 1, 2 * i, 2 * i + 1);
        }
        self.painter.add(Shape::mesh(mesh));
    }

    /// Paper fill, then a wash in the part's colour, over a body-local polygon.
    fn fill(&mut self, pts: &[Vec2]) {
        self.blank(pts);
        if let Some(color) = self.tint {
            self.wash_polygon(pts, color, 0.8);
        }
    }

    /// Solid dark paint over a body-local polygon (convex), with a wash on top for its texture.
    fn fill_dark(&mut self, pts: &[Vec2], color: Color32) {
        let screen: Vec<Pos2> = pts.iter().map(|&p| self.to_screen(p)).collect();
        let solid = color.gamma_multiply(0.75 * self.weight);
        self.painter.add(Shape::convex_polygon(screen, solid, Stroke::NONE));
        self.wash_polygon(pts, color, 0.8);
    }

    fn wash_polygon(&mut self, pts: &[Vec2], color: Color32, strength: f32) {
        let screen: Vec<Pos2> = pts.iter().map(|&p| self.to_screen(p)).collect();
        let bounds = Rect::from_points(&screen);
        self.wash(bounds, color, strength, &|p| {
            if in_polygon(pts, p) { 1.0 } else { 0.0 }
        });
    }

    /// A watercolour wash over `bounds` (screen), as much paint as `cover` says (body-local
    /// point → 0..1): translucent, blotchy, with a broad dark border where it pooled at the edges
    /// as it dried, and drifting a pixel or so off the pencil line.
    fn wash(&mut self, bounds: Rect, color: Color32, strength: f32, cover: &dyn Fn(Vec2) -> f32) {
        let bounds = bounds.expand(2.0);
        if !bounds.is_positive() {
            return;
        }
        let cell = (bounds.width().max(bounds.height()) / 110.0).max(1.4);
        let nx = (bounds.width() / cell).ceil() as usize + 2;
        let ny = (bounds.height() / cell).ceil() as usize + 2;
        let phase: [f32; 4] = std::array::from_fn(|_| self.rng.f32() * TAU);
        let drift = 0.6 + 0.8 * self.rng.f32();
        let grain_seed = self.rng.f32() * 100.0;
        // Positions relative to the sketch, so the paint doesn't shimmer as the page scrolls.
        let at = |i: usize, j: usize| bounds.min + vec2(i as f32, j as f32) * cell;
        let mut paint = vec![0.0f32; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let rel = at(i, j) - self.origin;
                let off = vec2((rel.y * 0.09 + phase[0]).sin(), (rel.x * 0.08 + phase[1]).sin());
                let local = (rel + off * drift) / self.scale;
                paint[j * nx + i] = cover(vec2(local.x, -local.y)).clamp(0.0, 1.0);
            }
        }
        // Pigment pools at the edge: compare each point with its neighbourhood (a summed-area
        // table gives the local average).
        let mut sum = vec![0.0f32; (nx + 1) * (ny + 1)];
        for j in 0..ny {
            for i in 0..nx {
                sum[(j + 1) * (nx + 1) + i + 1] = paint[j * nx + i] + sum[j * (nx + 1) + i + 1]
                    + sum[(j + 1) * (nx + 1) + i]
                    - sum[j * (nx + 1) + i];
            }
        }
        let r = ((3.5 / cell).round() as usize).max(1);
        let pooled = deeper(color, 0.78);
        let mut mesh = egui::Mesh::default();
        for j in 0..ny {
            for i in 0..nx {
                let k = j * nx + i;
                let (i0, i1) = (i.saturating_sub(r), (i + r + 1).min(nx));
                let (j0, j1) = (j.saturating_sub(r), (j + r + 1).min(ny));
                let total = sum[j1 * (nx + 1) + i1] - sum[j0 * (nx + 1) + i1]
                    - sum[j1 * (nx + 1) + i0]
                    + sum[j0 * (nx + 1) + i0];
                let average = total / ((i1 - i0) * (j1 - j0)) as f32;
                let edge = ((paint[k] - average) * 2.6).clamp(0.0, 1.0);
                let rel = at(i, j) - self.origin;
                let blotch = 0.85
                    + 0.12 * (rel.x * 0.045 + phase[3]).sin() * (rel.y * 0.05 + phase[2]).cos()
                    + 0.15 * (rel.x * 0.11 + phase[2]).sin() * (rel.y * 0.13 + phase[3]).sin()
                    + 0.1 * (hash(i as f32 + grain_seed, j as f32) - 0.5);
                let alpha = paint[k] * strength * self.weight * (0.74 * blotch + 0.5 * edge);
                let paint_color = color.lerp_to_gamma(pooled, edge);
                mesh.colored_vertex(at(i, j), paint_color.gamma_multiply(alpha.clamp(0.0, 1.0)));
            }
        }
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let k = j * nx + i;
                let quad = [k, k + 1, k + nx, k + nx + 1];
                if quad.iter().any(|&q| paint[q] > 0.0) {
                    let [a, b, c, d] = quad.map(|q| q as u32);
                    mesh.add_triangle(a, b, c);
                    mesh.add_triangle(b, d, c);
                }
            }
        }
        if !mesh.indices.is_empty() {
            self.painter.add(Shape::mesh(mesh));
        }
    }

    fn dot(&self, c: Vec2, r: f32, color: Color32) {
        self.painter
            .circle_filled(self.to_screen(c), (r * self.scale).max(0.7), color);
    }

    /// Parallel hatching (in screen space at `angle`) over `bounds`, kept to where `inside`
    /// says (body-local point → how dark, 0 = none). Lines are broken where it's light.
    fn hatch(
        &mut self,
        bounds: Rect,
        angle: f32,
        spacing: f32,
        color: Color32,
        darkness: f32,
        inside: &dyn Fn(Vec2) -> f32,
    ) {
        let dir = Vec2::angled(angle);
        let normal = dir.rot90();
        let center = bounds.center();
        let reach = bounds.size().length() * 0.5 + 2.0;
        let mut offset = -reach;
        while offset <= reach {
            let jitter = (self.rng.f32() - 0.5) * spacing * 0.35;
            let base = center + normal * (offset + jitter);
            let mut run: Vec<Pos2> = Vec::new();
            let mut t = -reach;
            while t <= reach {
                let p = base + dir * t;
                let local = (p - self.origin) / self.scale;
                let shade = inside(vec2(local.x, -local.y));
                if shade > 0.0 && self.rng.f32() < shade.min(1.0) * 4.0 {
                    run.push(p);
                } else if run.len() > 1 {
                    let r = std::mem::take(&mut run);
                    self.hatch_stroke(&r, color, darkness);
                } else {
                    run.clear();
                }
                t += 1.5;
            }
            if run.len() > 1 {
                self.hatch_stroke(&run, color, darkness);
            }
            offset += spacing;
        }
    }

    fn hatch_stroke(&mut self, run: &[Pos2], color: Color32, darkness: f32) {
        let (a, b) = (run[0], run[run.len() - 1]);
        let alpha = (darkness * self.weight * (0.7 + 0.3 * self.rng.f32())).clamp(0.0, 1.0);
        self.painter
            .line_segment([a, b], Stroke::new(0.8, color.gamma_multiply(alpha)));
    }

    /// A limb drawn along a midline with a half-width at each point: two edge lines when it's
    /// wide enough on the page to show, otherwise a single line.
    fn limb(&mut self, mid: &[(Vec2, f32)], line_w: f32, darkness: f32) {
        if mid.len() < 2 {
            return;
        }
        let widest = mid.iter().map(|m| m.1).fold(0.0, f32::max) * self.scale;
        if widest < 1.3 {
            let pts: Vec<Vec2> = mid.iter().map(|m| m.0).collect();
            let w = (widest * 2.0).clamp(line_w * 0.8, line_w * 1.6);
            if let Some(color) = self.tint {
                self.path_colored(&pts, w * 2.0, 0.6, color);
            }
            self.path(&pts, w, darkness);
            return;
        }
        let side = |sign: f32| -> Vec<Vec2> {
            (0..mid.len())
                .map(|i| {
                    let (p, hw) = mid[i];
                    let next = mid[(i + 1).min(mid.len() - 1)].0;
                    let prev = mid[i.saturating_sub(1)].0;
                    let n = (next - prev).normalized().rot90();
                    p + n * hw * sign
                })
                .collect()
        };
        let (a, b) = (side(1.0), side(-1.0));
        // Paper inside, so overlapping limbs read as in front.
        for i in 0..mid.len() - 1 {
            self.blank(&[a[i], a[i + 1], b[i + 1], b[i]]);
        }
        if let Some(color) = self.tint {
            let outline: Vec<Vec2> = a.iter().chain(b.iter().rev()).copied().collect();
            self.wash_polygon(&outline, color, 0.8);
        }
        // A painted border under the pencil lines, on limbs broad enough for one.
        if let Some(color) = self.tint {
            let border = (widest * 0.45).min(line_w * 1.9);
            for edge in [&a, &b] {
                self.path_colored(edge, border, 0.7, deeper(color, 0.6));
            }
        }
        self.path(&a, line_w, darkness);
        self.path(&b, line_w, darkness);
        // Close the end.
        self.path(
            &[a[a.len() - 1], b[b.len() - 1]],
            line_w * 0.8,
            darkness * 0.8,
        );
    }
}

/// The same paint laid on thicker: darker (by `k`, 1 = unchanged) and richer.
fn deeper(color: Color32, k: f32) -> Color32 {
    let c = [color.r(), color.g(), color.b()].map(|c| c as f32 / 255.0);
    let most = c.iter().copied().fold(1e-3, f32::max);
    // The weaker channels darken more, which keeps it from going grey.
    let [r, g, b] = c.map(|c| (c * k * (0.75 + 0.25 * c / most) * 255.0) as u8);
    Color32::from_rgb(r, g, b)
}

fn polar(angle: f32) -> Vec2 {
    vec2(angle.cos(), angle.sin())
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Even-odd test: is `p` inside the polygon?
fn in_polygon(pts: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    let mut j = pts.len().wrapping_sub(1);
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A linear colour (as the shader works in) back to sRGB.
fn srgb(c: Vec3) -> Color32 {
    let encode = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    };
    Color32::from_rgb(encode(c.x), encode(c.y), encode(c.z))
}

/// The body colour, linear.
fn base_linear(t: &Traits) -> Vec3 {
    Vec3::from(t.color.map(to_linear))
}

/// Chlorophyll's colour: purple for sulfur photosynthesis through golden-brown to green for
/// oxygen-releasing, as the game colours fronds.
fn leaf_pigment(oxygenic: f32) -> Vec3 {
    let purple = Vec3::new(0.5, 0.12, 0.48);
    let golden = Vec3::new(0.58, 0.44, 0.1);
    let green = Vec3::new(0.14, 0.58, 0.1);
    if oxygenic < 0.5 {
        purple.lerp(golden, oxygenic * 2.0)
    } else {
        golden.lerp(green, oxygenic * 2.0 - 1.0)
    }
}

/// An eye's iris (the game picks it per eye from amber to blue).
fn iris_color(eye_seed: f32) -> Vec3 {
    Vec3::new(1.0, 0.62, 0.08).lerp(Vec3::new(0.15, 0.55, 1.0), (eye_seed * 3.7).fract())
}

/// A part's colour as the game shades it (`organism.wgsl`, mid-length and unlit).
fn part_color(kind: PartKind, t: &Traits) -> Color32 {
    let base = base_linear(t);
    let v = Vec3::new;
    srgb(match kind {
        PartKind::Flagellum => base * 0.95 + Vec3::splat(0.09),
        PartKind::Cilia => base * 0.7,
        PartKind::Tentacle => base * 0.9,
        PartKind::Frond => {
            let pigment = leaf_pigment(t.oxygenic);
            let faded = pigment.lerp(v(0.8, 0.82, 0.72), 0.45);
            faded.lerp(pigment, smoothstep(0.0, 0.6, t.photo)).lerp(base, 0.08)
        }
        PartKind::Fin => base * 0.95 + Vec3::splat(0.03),
        PartKind::Fluke => base * 0.95,
        PartKind::Leg => base.lerp(v(0.35, 0.25, 0.15), 0.35) * 0.9,
        PartKind::Holdfast => base.lerp(v(0.32, 0.22, 0.1), 0.55),
        PartKind::Stalk => base * 0.8,
        // The eye itself is coloured where it's drawn.
        PartKind::Eye => base,
        PartKind::Antenna => base.lerp(v(0.85, 0.75, 0.55), 0.3),
        PartKind::Lure => base * 0.7,
        PartKind::Spine => (base * 0.4).lerp(v(0.9, 0.85, 0.72), 0.7),
        PartKind::Jaw => v(0.2, 0.11, 0.05).lerp(v(0.85, 0.7, 0.5), 0.25).lerp(base * 0.5, 0.2),
        PartKind::Shell => (base * 0.45).lerp(v(0.55, 0.5, 0.4), 0.45),
    })
}

fn hash(a: f32, b: f32) -> f32 {
    let q = vec2((a * 123.34).fract(), (b * 456.21).fract());
    let d = q.x * (q.x + 45.32) + q.y * (q.y + 45.32);
    let r = vec2(q.x + d, q.y + d);
    (r.x * r.y).fract().abs()
}

/// Everything about a specimen needed to draw it.
pub struct Subject<'g> {
    pub genome: &'g Genome,
    pub traits: &'g Traits,
    /// What lives inside it.
    pub inside: &'g [evo_core::notebook::Carried],
}

/// The body as the game shapes it, with the membrane's five-lobed wobble.
struct Body {
    shape: BodyShape,
    /// Phase of the wobble (each organism's is different).
    phase: f32,
}

impl Body {
    /// Normalized coordinates: the whole body is the unit circle (as in the shader).
    fn norm(&self, p: Vec2) -> Vec2 {
        vec2(
            p.x / self.shape.half_length,
            p.y / self.shape.width_at(p.x).max(1e-4),
        )
    }

    fn denorm(&self, q: Vec2) -> Vec2 {
        let x = q.x * self.shape.half_length;
        vec2(x, q.y * self.shape.width_at(x))
    }

    /// Distance to the smooth outline (1 = on it), and how wide the wobble is there against the
    /// flanks' (as `body_outline` in the shader): beads run together in a soft waist.
    fn field(&self, p: Vec2) -> (f32, f32) {
        let b = &self.shape;
        let ellipse = |p: Vec2, a: f32, w: f32| {
            let d = vec2(p.x / a, p.y / w).length();
            let slope = vec2(p.x / (a * a), p.y / (w * w)).length() / d.max(1e-3);
            (d, (slope * a.min(w)).min(1.0))
        };
        if b.segments <= 1 {
            return ellipse(p, b.half_length, b.width_at(p.x).max(1e-4));
        }
        let (mut near, mut second) = ((f32::MAX, 1.0), f32::MAX);
        for k in 0..b.segments {
            let (cx, half) = b.segment(k);
            let a = half * parts::SEGMENT_OVERLAP;
            let bead = ellipse(p - vec2(cx, 0.0), a, b.segment_width(k));
            if bead.0 < near.0 {
                second = near.0;
                near = bead;
            } else {
                second = second.min(bead.0);
            }
        }
        let blend = parts::WAIST_BLEND;
        let h = (blend - (second - near.0)).max(0.0) / blend;
        (near.0 - h * h * blend * 0.25, near.1)
    }

    /// Distance to the outline (1 = on it), with its wobble.
    fn distance(&self, p: Vec2) -> f32 {
        let (d, even) = self.field(p);
        let q = self.norm(p);
        d / (1.0 + WOBBLE * even * (q.y.atan2(q.x) * 5.0 + self.phase).sin())
    }

    fn inside(&self, p: Vec2) -> bool {
        self.distance(p) <= 1.0
    }

    /// How far the body reaches above (`side` 1) or below (−1) its midline at `x`.
    fn flank(&self, x: f32, side: f32) -> f32 {
        let (mut lo, mut hi) = (0.0, self.shape.half_width * 1.4);
        for _ in 0..18 {
            let mid = 0.5 * (lo + hi);
            if self.inside(vec2(x, mid * side)) { lo = mid } else { hi = mid }
        }
        lo
    }

    /// Its outline.
    fn outline(&self) -> Vec<Vec2> {
        // Where it ends, front and back.
        let end = |side: f32| {
            let (mut lo, mut hi) = (0.0, self.shape.nose().max(self.shape.half_length) * 1.2);
            for _ in 0..18 {
                let mid = 0.5 * (lo + hi);
                if self.inside(vec2(mid * side, 0.0)) { lo = mid } else { hi = mid }
            }
            lo * side
        };
        let (front, back) = (end(1.0), end(-1.0));
        // (Closer together at the ends, where it curves most.)
        let n = 24 + 14 * self.shape.segments as usize;
        let x = |i: usize| {
            let u = 0.5 - 0.5 * (i as f32 / n as f32 * std::f32::consts::PI).cos();
            front + (back - front) * u
        };
        let upper = (0..n).map(|i| vec2(x(i), if i == 0 { 0.0 } else { self.flank(x(i), 1.0) }));
        let lower = (1..=n)
            .rev()
            .map(|i| vec2(x(i), if i == n { 0.0 } else { -self.flank(x(i), -1.0) }));
        upper.chain(lower).collect()
    }

    /// The creases where its segments meet: each a short line across it.
    fn creases(&self) -> Vec<Vec<Vec2>> {
        let b = &self.shape;
        (1..b.segments)
            .map(|k| {
                let (cx, half) = b.segment(k);
                let x = cx + half;
                let (up, down) = (self.flank(x, 1.0), self.flank(x, -1.0));
                samples(8)
                    .map(|u| vec2(x + 0.05 * half * (u * TAU * 0.5).sin(), lerp(-down, up, u) * 0.96))
                    .collect()
            })
            .collect()
    }
}

/// Points at the edges of a part as drawn (body-local).
fn reach(i: &Instance) -> [Vec2; 6] {
    let (d, n) = (polar(i.dir), polar(i.dir).rot90());
    let base = vec2(i.base.x, i.base.y);
    // How far each kind reaches sideways (in part lengths) as drawn.
    let w = i.width / i.length.max(1e-4) * 0.5;
    let lat = match i.main_kind() {
        PartKind::Tentacle => 0.4,
        PartKind::Flagellum => 0.12,
        PartKind::Fin => (w * 1.6).atan().sin() * 0.9 + 0.25,
        PartKind::Fluke => w + 0.25,
        PartKind::Antenna | PartKind::Lure => 0.3 + w,
        PartKind::Leg => 0.45,
        PartKind::Eye => 0.5,
        PartKind::Jaw => 0.15 + w,
        _ => w,
    };
    [(0.0, 0.0), (1.0, 0.0), (0.7, lat), (0.7, -lat), (1.0, lat * 0.6), (1.0, -lat * 0.6)]
        .map(|(a, c)| base + d * i.length * a + n * i.length * c)
}

/// Body-local bounding box of the organism (body, mouth and parts).
fn extent(body: &BodyShape, instances: &[Instance], t: &Traits) -> Rect {
    let snout = if t.scavenge > 0.35 && t.hunt < 0.3 {
        body.nose() + body.head_width() * (0.6 * smoothstep(0.35, 1.0, t.scavenge) + 0.3)
    } else {
        0.0
    };
    let mut r = Rect::from_min_max(
        pos2(-body.half_length * 1.06, -body.half_width * 1.15),
        pos2(
            body.nose().max(body.half_length).max(snout) * 1.06,
            body.half_width * 1.15,
        ),
    );
    for p in instances.iter().flat_map(reach) {
        r.extend_with(pos2(p.x, p.y));
    }
    if t.toxin > 0.05 {
        r = r.union(Rect::from_center_size(
            Pos2::ZERO,
            vec2(body.half_length, body.half_width) * 2.5,
        ));
    }
    r
}

/// Sketch a specimen fitted inside `rect`. Returns, for leader-line labels, one point per
/// part kind (screen), the direction it points (screen), and the part's name.
pub fn draw_specimen(
    painter: &egui::Painter,
    rect: Rect,
    subject: &Subject,
    seed: u64,
    weight: f32,
) -> Vec<(Pos2, Vec2, &'static str)> {
    let t = subject.traits;
    let shape = BodyShape::from_genome(subject.genome);
    let decoded = parts::decode_parts(subject.genome);
    let mut instances = Vec::new();
    parts::layout(&decoded, &shape, &mut instances);
    let mut rng = Rng::new(seed ^ 0x5EED_5EED);
    let body = Body {
        shape,
        phase: rng.f32() * TAU,
    };
    let organism_seed = rng.f32();

    let bounds = extent(&shape, &instances, t);
    let scale = (rect.width() / bounds.width()).min(rect.height() / bounds.height()) * 0.95;
    let mut pen = Pencil::new(painter, seed);
    pen.weight = weight;
    pen.scale = scale;
    pen.on = Some(shape);
    let mid = bounds.center();
    pen.origin = rect.center() - vec2(mid.x, -mid.y) * scale;
    let line_w = (scale * 0.03).clamp(1.0, 1.8);

    // Parts behind the body first, as the game draws them.
    for inst in &instances {
        if !inst.main_kind().in_front() {
            draw_part(&mut pen, inst, line_w, organism_seed, t);
        }
    }
    pen.tint = None;

    // The body: paper fill (hides part roots), a wash, organelles, shading, outline.
    let outline = body.outline();
    let (upper, lower) = outline.split_at(outline.len() / 2);
    pen.blank_between(upper, &lower.iter().rev().copied().collect::<Vec<_>>());
    let hl = shape.half_length;
    let hw = shape.half_width;
    let screen_bounds = Rect::from_two_pos(
        pen.to_screen(vec2(-hl * 1.2, hw * 1.3)),
        pen.to_screen(vec2(shape.nose().max(hl) * 1.2, -hw * 1.3)),
    );
    let tint = super::color32(t.color);
    pen.wash(screen_bounds, tint, 1.0, &|p| if body.inside(p) { 1.0 } else { 0.0 });
    // A second, deeper glaze toward the rim (per bead) and underneath, leaving the middle lit.
    let glaze = |p: Vec2| -> f32 {
        let d = body.distance(p);
        if d > 1.0 {
            return 0.0;
        }
        smoothstep(0.45, 1.0, d) * (0.75 + 0.25 * (-p.y / hw).clamp(-1.0, 1.0))
    };
    pen.wash(screen_bounds, deeper(tint, 0.8), 0.45, &glaze);
    organelles(&mut pen, &body, t, organism_seed, screen_bounds);
    pattern(&mut pen, &body, t, organism_seed, line_w, screen_bounds);
    // A little pencil shading in the shadow of the rim.
    pen.hatch(
        screen_bounds,
        0.8,
        (scale * 0.08).clamp(2.4, 4.0),
        GRAPHITE,
        0.1,
        &|p| (glaze(p) - 0.45).max(0.0),
    );
    nucleus(&mut pen, &body, tint, organism_seed, line_w);
    for (k, c) in subject.inside.iter().enumerate() {
        inclusion(&mut pen, c, k, &body.shape, line_w);
    }
    // Membrane: the outline.
    // A broad painted border under the pencil line.
    let border = deeper(tint, 0.55);
    for c in body.creases() {
        pen.path_colored(&c, line_w * 2.0, 0.5, border);
        pen.path(&c, line_w * 0.7, 0.5);
    }
    let mut around = outline.clone();
    around.push(outline[0]);
    pen.path_colored(&around, line_w * 2.8, 0.85, border);
    pen.closed(&outline, line_w * 1.2, 0.95);
    // The mouth opens through the membrane.
    mouth(&mut pen, &body, t, line_w);

    // Toxin: the game's faint red haze, as a dotted red-pencil halo.
    if t.toxin > 0.05 {
        let red = Color32::from_rgb(180, 50, 40);
        for k in 0..40 {
            let th = k as f32 / 40.0 * TAU;
            let a = body.denorm(polar(th) * 1.14);
            let b = body.denorm(polar(th + 0.06) * 1.14);
            pen.path_colored(&[a, b], line_w * 0.9, 0.35 + 0.5 * t.toxin.min(1.0), red);
        }
    }

    for inst in &instances {
        if inst.main_kind().in_front() {
            draw_part(&mut pen, inst, line_w, organism_seed, t);
        }
    }
    pen.tint = None;

    // One label per part kind, at the part's middle, pointing outward.
    let mut labels: Vec<(Pos2, Vec2, &'static str)> = Vec::new();
    for inst in &instances {
        if labels.iter().any(|l| l.2 == inst.main_kind().name()) {
            continue;
        }
        let mid = vec2(inst.base.x, inst.base.y) + polar(inst.dir) * inst.length * 0.6;
        labels.push((
            pen.to_screen(mid),
            vec2(inst.dir.cos(), -inst.dir.sin()),
            inst.main_kind().name(),
        ));
    }
    labels
}

/// Sketch one part by itself, growing upward, fitted inside `rect`; a small one is drawn smaller.
pub fn draw_single_part(painter: &egui::Painter, rect: Rect, part: &parts::Part, t: &Traits) {
    let shape = BodyShape::new(0.0, 1);
    let lone = parts::Part {
        count: 1,
        presence: 1.0,
        anchor: parts::Anchor::Segment(0),
        angle: TAU / 4.0,
        ..*part
    };
    let mut instances = Vec::new();
    parts::layout(&[lone], &shape, &mut instances);
    let Some(inst) = instances.first_mut() else { return };
    inst.base = glam::Vec2::ZERO;
    let mut bounds = Rect::NOTHING;
    for p in reach(inst) {
        bounds.extend_with(pos2(p.x, p.y));
    }
    let fit = (rect.width() / bounds.width()).min(rect.height() / bounds.height());
    let mut pen = Pencil::new(painter, 7);
    pen.scale = fit * (0.6 + 0.4 * part.size);
    let mid = bounds.center();
    pen.origin = rect.center() - vec2(mid.x, -mid.y) * pen.scale;
    let line_w = (rect.width() * 0.028).clamp(0.6, 1.5);
    draw_part(&mut pen, inst, line_w, 0.37, t);
}

/// The jittered-grid dot pattern the shader uses for organelles: one dot per cell.
fn grid_dots(scale: f32, seed: f32, extent: Vec2) -> Vec<Vec2> {
    let mut out = Vec::new();
    let (nx, ny) = (
        (extent.x * scale).ceil() as i32 + 1,
        (extent.y * scale).ceil() as i32 + 1,
    );
    for j in -ny..=ny {
        for i in -nx..=nx {
            let (ci, cj) = (i as f32, j as f32);
            let jitter = vec2(
                hash(ci + seed, cj + seed),
                hash(ci + seed + 17.0, cj + seed + 17.0),
            );
            out.push((vec2(ci, cj) + jitter) / scale);
        }
    }
    out
}

/// Chloroplasts (green, or purple for sulfur photosynthesis), scavengers' granules, nitrogen
/// fixers' pale cysts, and a chemotroph's glow, in the game's colours.
fn organelles(pen: &mut Pencil, body: &Body, t: &Traits, seed: f32, bounds: Rect) {
    let ext = vec2(body.shape.half_length, body.shape.half_width) * 1.1;
    let keep = |p: Vec2, limit: f32| body.distance(p) <= limit;
    if t.photo > 0.05 {
        let pigment =
            srgb(Vec3::new(0.4, 0.06, 0.36).lerp(Vec3::new(0.08, 0.45, 0.06), t.oxygenic));
        let alpha = (0.25 + 0.6 * t.photo).min(0.85) * pen.weight;
        for p in grid_dots(5.0, seed * 10.0, ext) {
            if keep(p, 0.85) {
                pen.dot(p, 0.045, pigment.gamma_multiply(alpha));
            }
        }
    }
    if t.fixation > 0.05 {
        for p in grid_dots(2.2, seed * 3.0, ext) {
            if keep(p, 0.8) {
                pen.circle(p, 0.11, 0.6, 0.35 + 0.4 * t.fixation);
            }
        }
    }
    if t.scavenge > 0.05 {
        let brown = srgb(Vec3::new(0.25, 0.13, 0.04));
        let alpha = (0.3 + 0.6 * t.scavenge).min(0.85) * pen.weight;
        for p in grid_dots(7.0, seed * 5.0, ext) {
            if keep(p, 0.9) {
                pen.dot(p, 0.03, brown.gamma_multiply(alpha));
            }
        }
    }
    if t.chemo > 0.05 {
        // A glow from within: a soft cyan wash and a few rings around the centre.
        let cyan = Color32::from_rgb(40, 150, 170);
        pen.wash(bounds, srgb(Vec3::new(0.15, 0.9, 1.0)), 0.7 * t.chemo.min(1.0), &|p| {
            let d = body.norm(p).length();
            if d <= 1.0 { (-d * d * 5.0).exp() } else { 0.0 }
        });
        for k in 1..4 {
            let r = 0.12 * k as f32;
            let ring: Vec<Vec2> = (0..=20)
                .map(|i| body.denorm(polar(i as f32 / 20.0 * TAU) * r))
                .collect();
            pen.path_colored(
                &ring,
                0.8,
                (0.6 - 0.12 * k as f32) * t.chemo.min(1.0) + 0.15,
                cyan,
            );
        }
    }
}

/// Something living inside the body, where the game shows it resting: a small cell in its
/// own colour, its outline lighter (seen through the host's membrane). How it was treating its
/// host is drawn around it, as in the game: short ochre strokes radiating from one that
/// helped, dark red threads reaching out from one that harmed.
fn inclusion(
    pen: &mut Pencil,
    c: &evo_core::notebook::Carried,
    index: usize,
    host: &BodyShape,
    line_w: f32,
) {
    let shape = BodyShape::from_genome(&c.genome);
    let body = Body { shape, phase: 0.0 };
    let size = c.size.min(0.4);
    let seed = evo_core::symbiosis::seed(c.organism);
    let at = evo_core::symbiosis::rest_offset(index, 0.0, 1.0, host);
    let center = vec2(at.x, at.y);
    let turn = Vec2::angled(std::f32::consts::PI * (seed - 0.5));
    let place = |p: Vec2| center + vec2(p.x * turn.x - p.y * turn.y, p.x * turn.y + p.y * turn.x) * size;
    let local = |p: Vec2| {
        let d = (p - center) / size;
        vec2(d.x * turn.x + d.y * turn.y, -d.x * turn.y + d.y * turn.x)
    };
    let outline: Vec<Vec2> = body.outline().into_iter().map(place).collect();
    let reach = size * shape.half_length.max(shape.half_width) * 1.3;
    let bounds = Rect::from_two_pos(
        pen.to_screen(center - Vec2::splat(reach)),
        pen.to_screen(center + Vec2::splat(reach)),
    );
    let traits = Traits::decode(&c.genome, &evo_core::Config::default());
    let tint = super::color32(traits.color);
    pen.wash(bounds, tint, 0.6, &|p| if body.inside(local(p)) { 1.0 } else { 0.0 });
    pen.closed(&outline, line_w * 0.8, 0.55);
    // Its nucleus, a small dark dot.
    let n: Vec<Vec2> = (0..10)
        .map(|i| place(Vec2::angled(i as f32 / 10.0 * TAU) * 0.22 + vec2(-0.15, 0.0)))
        .collect();
    pen.closed(&n, line_w * 0.6, 0.45);

    let strength = c.effect.abs().sqrt() * smoothstep(0.02, 0.06, c.effect.abs());
    if strength <= 0.0 {
        return;
    }
    let edge = shape.half_length.max(shape.half_width);
    if c.effect > 0.0 {
        let ochre = Color32::from_rgb(185, 135, 35);
        for k in 0..9 {
            let a = Vec2::angled(seed * TAU + k as f32 / 9.0 * TAU);
            let stroke = [place(a * edge * 1.2), place(a * edge * (1.2 + 0.35 * strength))];
            pen.path_colored(&stroke, line_w * 0.7, 0.75 * strength, ochre);
        }
    } else {
        let red = Color32::from_rgb(165, 20, 35);
        for k in 0..5 {
            let base = seed * 17.0 + k as f32 / 5.0 * TAU;
            let reach = 1.0 + 0.8 * strength;
            let thread: Vec<Vec2> = (0..8)
                .map(|i| {
                    let r = 1.0 + (reach - 1.0) * i as f32 / 7.0;
                    let wave = 0.25 * (r * 7.0 + k as f32 * 2.0).sin() * (r - 1.0);
                    place(Vec2::angled(base + wave) * edge * r)
                })
                .collect();
            pen.path_colored(&thread, line_w * 0.8, strength, red);
        }
    }
}

fn nucleus(pen: &mut Pencil, body: &Body, tint: Color32, seed: f32, line_w: f32) {
    let b = &body.shape;
    let c = vec2(-0.15, 0.1 * (seed * 20.0).sin());
    let (cx, a, w) = if b.segments > 1 {
        // In the head segment.
        let (cx, half) = b.segment(0);
        (cx, half * parts::SEGMENT_OVERLAP, b.segment_width(0))
    } else {
        (0.0, b.half_length, b.width_at(c.x * b.half_length))
    };
    // Roundish, however long the body.
    let center = vec2(cx + c.x * a, c.y * w);
    let (rx, ry) = (0.27 * a.min(1.5 * w), 0.27 * w.min(1.5 * a));
    let ring: Vec<Vec2> = (0..18)
        .map(|i| {
            let a = i as f32 / 18.0 * TAU;
            center + vec2(a.cos() * rx, a.sin() * ry) * (1.0 + 0.05 * (a * 3.0).sin())
        })
        .collect();
    // Darker inside, as in the game.
    pen.wash_polygon(&ring, deeper(tint, 0.5), 0.75);
    pen.closed(&ring, line_w * 0.8, 0.6);
}

/// Hunters' oral groove (a pore when small) and scavengers' proboscis, at the front.
fn mouth(pen: &mut Pencil, body: &Body, t: &Traits, line_w: f32) {
    let (hunt, scav) = (t.hunt, t.scavenge);
    // The dark inside, and the fold of membrane round it.
    let skin = super::color32(t.color);
    let gullet = deeper(skin, 0.16).lerp_to_gamma(Color32::from_rgb(48, 14, 24), 0.6);
    let lip = deeper(skin, 0.5);
    // In the head's own units, as in the shader: its half-width, with the nose at x = 1.
    let (nose, hw) = (body.shape.nose(), body.shape.head_width());
    let long = if body.shape.segments > 1 {
        body.shape.segment(0).1 * parts::SEGMENT_OVERLAP / hw
    } else {
        nose / hw
    };
    let on_head = |q: Vec2| vec2(nose + (q.x - 1.0) * hw, q.y * hw);
    if hunt > 0.04 {
        if hunt < 0.35 {
            // Cytostome: a small dark oval near the front edge.
            let c = vec2(0.82, 0.0);
            let (rx, ry) = (0.1 + 0.15 * hunt, 0.07 + 0.2 * hunt);
            let ring: Vec<Vec2> = (0..12)
                .map(|i| {
                    let a = i as f32 / 12.0 * TAU;
                    on_head(c + vec2(a.cos() * rx, a.sin() * ry))
                })
                .collect();
            pen.fill_dark(&ring, gullet);
            pen.closed(&ring, line_w, 0.85);
        }
        if hunt > 0.25 {
            // Oral groove: a funnel from the front edge into the cell.
            let half = 0.08 + 0.26 * hunt;
            let depth = 0.3 + 0.3 * hunt;
            // It opens where the snout is as wide as it is.
            let snout = |y: f32| 1.0 - long * (1.0 - (1.0 - y * y).max(0.0).sqrt());
            let corner = snout(half);
            let wall = |sign: f32| -> Vec<Vec2> {
                (0..=14)
                    .map(|i| {
                        // (Closer together at the tip, where it curves most.)
                        let u = depth * (1.0 - (1.0 - i as f32 / 14.0).powi(2));
                        let w = half * (1.0 - u / depth).max(0.0).sqrt();
                        on_head(vec2(corner - u, w * sign))
                    })
                    .collect()
            };
            let (upper, lower) = (wall(1.0), wall(-1.0));
            let front = samples(10).map(|u| lerp(-half, half, u)).map(|y| on_head(vec2(snout(y) + 0.02, y)));
            let opening: Vec<Vec2> =
                upper.iter().chain(lower.iter().rev()).copied().chain(front).collect();
            pen.fill_dark(&opening, gullet);
            for edge in [&upper, &lower] {
                pen.path_colored(edge, line_w * 2.0, 0.8, lip);
                pen.path(edge, line_w, 0.9);
            }
        }
    }
    if scav > 0.12 && hunt < 0.3 {
        let len = 0.6 * smoothstep(0.35, 1.0, scav);
        let r = 0.06 + 0.07 * scav;
        if len > 0.02 {
            let x0 = on_head(vec2(0.75, 0.0)).x;
            let x1 = on_head(vec2(0.9 + len, 0.0)).x;
            let rr = r * hw;
            let tube = [vec2(x0, rr), vec2(x1, rr), vec2(x1, -rr), vec2(x0, -rr)];
            pen.blank(&tube);
            pen.wash_polygon(&tube, srgb(base_linear(t) * 1.35 + Vec3::splat(0.08)), 0.7);
            for y in [rr, -rr] {
                pen.path_colored(&[vec2(x0, y), vec2(x1, y)], line_w * 1.8, 0.75, lip);
            }
            pen.path(&[vec2(x0, rr), vec2(x1, rr)], line_w, 0.9);
            pen.path(&[vec2(x0, -rr), vec2(x1, -rr)], line_w, 0.9);
            // Rings along the tube, and the opening.
            let rings = ((x1 - x0) / (rr * 1.2)).clamp(2.0, 8.0) as usize;
            for k in 1..rings {
                let x = x0 + (x1 - x0) * k as f32 / rings as f32;
                pen.path(&[vec2(x, rr), vec2(x, -rr)], line_w * 0.5, 0.45);
            }
            pen.dot(
                vec2(x1, 0.0),
                rr * 0.6,
                gullet.gamma_multiply(pen.weight),
            );
            if scav > 0.35 {
                for k in 0..5 {
                    let a = (k as f32 - 2.0) * 0.45;
                    let d = polar(a);
                    let tip = vec2(x1, 0.0);
                    pen.path(
                        &[
                            tip + d * rr,
                            tip + d * (rr + (0.15 + 0.15 * scav) * hw),
                        ],
                        line_w * 0.5,
                        0.6,
                    );
                }
            }
        } else {
            pen.dot(
                on_head(vec2(0.9, 0.0)),
                0.08 * hw,
                gullet.gamma_multiply(pen.weight),
            );
        }
    }
}

/// How strongly stripes or rings mark a point of the body (0..1): the shader's `markings`.
fn marking(gene: u8, body: &Body, p: Vec2, seed: f32) -> f32 {
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let fine = (gene & 63) as f32 / 63.0;
    let q = body.norm(p);
    if gene >> 6 == 2 {
        let k = mix(6.0, 13.0, fine);
        let v = q.y;
        let wander = 0.55 * (v * 2.9 + p.x * 1.7 + seed * 20.0).sin()
            + 0.35 * (v * 6.1 - p.x * 2.3 + seed * 41.0).sin();
        let band = ((p.x + 0.2 * v * v) * k + wander + seed * 9.0).sin();
        let flank = (v + 0.12 * (p.x * 3.1 + seed * 17.0).sin()).abs();
        let taper = mix(0.72, -0.1, smoothstep(0.0, 0.75, flank));
        smoothstep(taper - 0.24, taper + 0.24, band)
    } else {
        let nucleus = vec2(-0.15, 0.1 * (seed * 20.0).sin());
        let r = if body.shape.segments > 1 {
            body.distance(p)
        } else {
            (q - nucleus * (1.0 - q.length().min(1.0))).length()
        };
        let a = q.y.atan2(q.x);
        let uneven = 0.045 * (a * 2.0 + r * 2.0 + seed * 23.0).sin()
            + 0.022 * (a * 5.0 - r * 3.0 + seed * 37.0).sin();
        let out = r + uneven * smoothstep(0.1, 0.5, r);
        let band = (out * (0.65 + 0.35 * out) * mix(2.0, 5.5, fine) * TAU - 1.2).sin();
        let strength = 0.78 + 0.22 * (a * 2.0 + r * 9.0 + seed * 29.0).sin();
        smoothstep(-0.15, 0.65, band) * strength
    }
}

/// Spots, stripes or rings, as the shader lays them out (see `markings` there), in washes of a
/// deeper shade of its colour.
fn pattern(pen: &mut Pencil, body: &Body, t: &Traits, seed: f32, line_w: f32, bounds: Rect) {
    let dark = deeper(super::color32(t.color), 0.68);
    // Fading out under the membrane.
    let under = |d: f32| 1.0 - 0.75 * smoothstep(0.78, 1.0, d);
    match t.pattern >> 6 {
        1 => {
            let scale = 1.7 + 3.3 * (t.pattern & 63) as f32 / 63.0;
            let ext = vec2(body.shape.half_length, body.shape.half_width) * 1.1;
            let (nx, ny) = ((ext.x * scale).ceil() as i32 + 1, (ext.y * scale).ceil() as i32 + 1);
            for j in -ny..=ny {
                for i in -nx..=nx {
                    let c = vec2(i as f32, j as f32);
                    let random = |k: f32| {
                        let s = seed * 13.0 + k;
                        hash(c.x + s, c.y + s)
                    };
                    let p = (c + Vec2::splat(0.2) + 0.6 * vec2(random(0.0), random(17.0))) / scale;
                    let r = (0.17 + 0.2 * random(31.0)) / scale;
                    let d = body.distance(p);
                    if d < 0.93 {
                        pen.dot(p, r, dark.gamma_multiply(0.6 * under(d) * pen.weight));
                        pen.circle(p, r, line_w * 0.5, 0.4 * under(d));
                    }
                }
            }
        }
        2 | 3 => pen.wash(bounds, dark, 0.8, &|p| {
            let d = body.distance(p);
            if d > 1.0 { 0.0 } else { marking(t.pattern, body, p, seed) * under(d) }
        }),
        _ => {}
    }
}

/// Roughly how far a kind's shape reaches either side of its midline at `a` along it (in part
/// lengths; w = the part's nominal half width, s = its size): its outline, which some of the
/// in-between drawings morph from and to. As `kind_width` in `organism.wgsl`.
fn kind_width(kind: PartKind, a: f32, w: f32, s: f32) -> f32 {
    let x = a.clamp(0.0, 1.0);
    match kind {
        PartKind::Flagellum => w * (1.0 - 0.7 * x),
        PartKind::Tentacle => w * (1.0 - 0.65 * x),
        PartKind::Frond => (w * (PI * ((x - 0.08) / 0.92).clamp(0.0, 1.0)).sin().powf(0.7))
            .max(if x <= 0.2 { w * 0.14 } else { 0.0 }),
        PartKind::Fin => (x * w * 1.6).min((1.0 - x * x).max(0.0).sqrt()),
        PartKind::Fluke => {
            let blade = w * (1.0 - ((x - 0.55) / 0.45).powi(2)).max(0.0).sqrt();
            blade.max(if x <= 0.5 { w * 0.22 * (1.0 - x * 0.5) } else { 0.0 })
        }
        PartKind::Holdfast => w * (0.28 + 0.67 * smoothstep(0.4, 1.0, x)),
        PartKind::Stalk => w * (1.0 - 0.3 * x),
        PartKind::Eye => w * (1.0 - (2.0 * x - 1.0).powi(2)).max(0.0).sqrt(),
        PartKind::Antenna => w * (1.0 - 0.6 * x),
        PartKind::Lure => {
            let br = w * (0.55 + 0.45 * s);
            let bulb = (br * br - (x - 0.8) * (x - 0.8)).max(0.0).sqrt();
            bulb.max(if x <= 0.78 { w * 0.22 } else { 0.0 })
        }
        PartKind::Spine => w * (1.0 - x),
        PartKind::Jaw => w * (1.0 - x.powf(1.4) * 0.85),
        PartKind::Cilia | PartKind::Leg | PartKind::Shell => w,
    }
}

/// One part, traced from its shape in the game (at rest). A part partway to another kind gets
/// the drawing for that pair of kinds (`draw_link`), as the game gives it.
fn draw_part(pen: &mut Pencil, inst: &Instance, w_line: f32, seed: f32, t: &Traits) {
    match inst.toward {
        Some((other, amount)) => {
            let (lo, hi, along) = if inst.kind.code() < other.code() {
                (inst.kind, other, amount)
            } else {
                (other, inst.kind, 1.0 - amount)
            };
            draw_link(pen, inst, lo, hi, along, w_line, seed, t);
        }
        None => draw_kind(pen, inst, inst.kind, w_line, seed, t),
    }
}

/// Blend two colours in linear light.
fn mix_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let lin = |c: Color32| {
        Vec3::new(
            to_linear(c.r() as f32 / 255.0),
            to_linear(c.g() as f32 / 255.0),
            to_linear(c.b() as f32 / 255.0),
        )
    };
    srgb(lin(a).lerp(lin(b), t))
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mixv(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    a + (b - a) * t
}

/// `k + 1` evenly spaced values from 0 to 1.
fn samples(k: usize) -> impl Iterator<Item = f32> {
    (0..=k).map(move |i| i as f32 / k as f32)
}

/// A part's drawing frame, the shader's: `a` along it (0 at the base, 1 at the tip) and `c`
/// across it, both in part lengths; `w` is its nominal half width in part lengths.
struct Frame {
    base: Vec2,
    d: Vec2,
    n: Vec2,
    len: f32,
    m: f32,
    w: f32,
    s: f32,
    phase: f32,
}

impl Frame {
    fn new(inst: &Instance, seed: f32) -> Frame {
        let d = polar(inst.dir);
        Frame {
            base: vec2(inst.base.x, inst.base.y),
            d,
            n: d.rot90(),
            len: inst.length,
            m: if inst.mirror < 0.0 { -1.0 } else { 1.0 },
            w: inst.width / inst.length.max(1e-4) * 0.5,
            s: inst.size,
            phase: ((seed * 255.0) as u32 + inst.slot as u32 * 37) as f32 % 256.0 / 255.0 * 40.0
                + inst.index.min(100) as f32 * 1.9,
        }
    }

    fn at(&self, a: f32, c: f32) -> Vec2 {
        self.base + self.d * (a * self.len) + self.n * (c * self.m * self.len)
    }

    fn at_v(&self, p: Vec2) -> Vec2 {
        self.at(p.x, p.y)
    }

    /// A limb along `y(a)`, `hw(a)` either side, from `a0` to `a1`.
    fn strand(
        &self,
        y: &dyn Fn(f32) -> f32,
        hw: &dyn Fn(f32) -> f32,
        a0: f32,
        a1: f32,
    ) -> Vec<(Vec2, f32)> {
        samples(28)
            .map(|u| lerp(a0, a1, u))
            .map(|a| (self.at(a, y(a)), hw(a).max(0.0) * self.len))
            .collect()
    }

    /// The outline of a blade along `y(a)`, `hw(a)` either side.
    fn blade(&self, y: &dyn Fn(f32) -> f32, hw: &dyn Fn(f32) -> f32) -> Vec<Vec2> {
        samples(36)
            .map(|a| self.at(a, y(a) + hw(a)))
            .chain(samples(36).map(|u| 1.0 - u).map(|a| self.at(a, y(a) - hw(a))))
            .collect()
    }
}

/// Where a kind's midline sits across the part at `a` along it, at rest (`kind_sway` in
/// `organism.wgsl` at time zero).
fn sway(kind: PartKind, a: f32, s: f32, phase: f32) -> f32 {
    match kind {
        PartKind::Flagellum => (0.08 + 0.08 * s) * 0.6 * (a * TAU * (1.0 + s) + phase).sin() * a,
        PartKind::Tentacle => {
            0.16 * (a * 3.0 + phase).sin() * a + (0.18 + 0.12 * phase.sin()) * a * a * a
        }
        PartKind::Frond => 0.07 * (phase + a * 2.0).sin() * a * a,
        PartKind::Fin | PartKind::Fluke => 0.25 * phase.sin() * a,
        PartKind::Stalk => 0.06 * phase.sin() * a * a,
        PartKind::Antenna => (0.12 * phase.sin() + 0.18) * a * a,
        PartKind::Lure => (0.15 * phase.sin() + 0.1) * a * a,
        PartKind::Spine => 0.08 * smoothstep(0.5, 1.0, s) * a * a,
        PartKind::Jaw => 0.12 * (PI * a).sin() - (0.18 + 0.12 * s) * a * a * a,
        _ => 0.0,
    }
}

/// An eye of radius `r` at `c` looking along `d`: eyespot, pit eye, lens eye or camera eye by
/// its size `s`. `lit` (0..1) is how far light has spread out from its pupil, as it becomes a
/// lure, washed in `glow`.
#[allow(clippy::too_many_arguments)]
fn draw_eye(
    pen: &mut Pencil,
    c: Vec2,
    r: f32,
    d: Vec2,
    s: f32,
    eye_seed: f32,
    w_line: f32,
    lit: f32,
    glow: Color32,
) {
    let ring = |rad: f32| -> Vec<Vec2> {
        (0..20)
            .map(|j| c + polar(j as f32 / 20.0 * TAU) * rad)
            .collect()
    };
    pen.blank(&ring(r));
    if s < 0.25 {
        pen.dot(
            c,
            r * 0.55,
            srgb(Vec3::new(0.55, 0.05, 0.03)).gamma_multiply(0.85 * pen.weight),
        );
        pen.closed(&ring(r * 0.55), w_line * 0.6, 0.7);
    } else {
        pen.closed(&ring(r), w_line, 0.95);
        if s < 0.5 {
            // Pit eye: a dark cup opening outward.
            let cup: Vec<Vec2> = samples(12)
                .map(|u| c + polar(PI * 0.5 + u * PI) * r * 0.7)
                .collect();
            pen.path(&cup, w_line * 1.4, 0.9);
        } else {
            // The iris, in the colour the game gives this eye.
            pen.wash_polygon(&ring(r * 0.62), srgb(iris_color(eye_seed)), 0.95);
            pen.closed(&ring(r * 0.62), w_line * 0.7, 0.7);
            if s > 0.77 {
                // Striated iris and a rim.
                for k in 0..12 {
                    let a = k as f32 / 12.0 * TAU;
                    pen.path(
                        &[c + polar(a) * r * 0.32, c + polar(a) * r * 0.6],
                        w_line * 0.35,
                        0.4,
                    );
                }
                pen.closed(&ring(r * 1.12), w_line * 0.5, 0.45);
            }
            if lit < 0.6 {
                let pupil = c + d * r * 0.12;
                pen.dot(pupil, r * 0.3, GRAPHITE.gamma_multiply(0.9 * pen.weight));
                pen.dot(pupil + vec2(-r * 0.1, r * 0.12), r * 0.09, super::notebook::PAPER);
            }
        }
    }
    if lit > 0.02 {
        // Light spreading out from the pupil until it fills the eye.
        let centre = c + d * r * 0.2 * (1.0 - lit);
        let disc: Vec<Vec2> = (0..20)
            .map(|j| centre + polar(j as f32 / 20.0 * TAU) * r * lit)
            .collect();
        pen.blank(&disc);
        pen.wash_polygon(&disc, glow, 0.9);
        pen.closed(&disc, w_line * 0.7, 0.8);
    }
}

/// A spine's half width at `a` along it, its barbs `barbs` (0..1) grown.
fn thorn_width(a: f32, w: f32, s: f32, barbs: f32) -> f32 {
    let barb = if a >= 0.25 {
        smoothstep(0.75, 0.9, s) * barbs * (1.0 - (a * 5.0).fract() * 3.0).max(0.0)
    } else {
        0.0
    };
    w * (1.0 - a) * (1.0 + 0.5 * barb)
}

/// A holdfast's roots (or, on a small one, its sucker disc), growing from `end` along the midline
/// `y`. `grown`: how far out they have grown, how far apart they stand and how thick they are (all
/// 1 for a whole holdfast). As `holdfast_end` in `organism.wgsl`.
fn draw_roots(
    pen: &mut Pencil,
    f: &Frame,
    y: &dyn Fn(f32) -> f32,
    end: Vec2,
    grown: [f32; 3],
    w_line: f32,
    seed: f32,
) {
    let (w, s) = (f.w, f.s);
    let [reach, spread, thick] = grown;
    let at = |p: Vec2| f.at(p.x, p.y + y(p.x));
    if s > 0.2 {
        let roots = 2 + (s * 5.0).floor() as usize;
        for k in 0..roots {
            let r = ((k as f32 + 0.5) / roots as f32 * 2.0 - 1.0) * spread;
            let wiggle = 0.05 * (k as f32 * 2.3 + seed * 9.0).sin() * spread;
            let mid = vec2(0.68, r * w * 0.45 + wiggle);
            let tip = vec2(0.97, r * w * 0.95);
            pen.limb(
                &[
                    (at(end), w * 0.2 * thick * f.len),
                    (at(mixv(end, mid, reach)), w * 0.14 * thick * f.len),
                    (at(mixv(end, tip, reach)), w * 0.06 * thick * f.len),
                ],
                w_line * 0.8,
                0.8,
            );
        }
    }
    if s < 0.5 {
        let size = reach.min(spread);
        // What holds the disc, until there are roots instead.
        let hold = w * 0.28 * thick * f.len;
        pen.limb(&[(at(end), hold), (at(vec2(0.85 - 0.13 * size, 0.0)), hold)], w_line, 0.85);
        let disc: Vec<Vec2> = samples(20)
            .map(|u| u * TAU)
            .map(|th| at(vec2(0.85 + 0.15 * size * th.cos(), w * 0.7 * size * th.sin())))
            .collect();
        pen.fill(&disc);
        pen.closed(&disc, w_line, 0.85);
    }
}

/// A part `t` of the way from kind `lo` to the related kind `hi` (lo's code is the lower). Each
/// pair has its own drawing, matching the game's: features grow, shrink, split, fuse and bend
/// from one kind's into the other's.
#[allow(clippy::too_many_arguments)]
fn draw_link(
    pen: &mut Pencil,
    inst: &Instance,
    lo: PartKind,
    hi: PartKind,
    t: f32,
    w_line: f32,
    seed: f32,
    traits: &Traits,
) {
    use PartKind::*;
    let f = Frame::new(inst, seed);
    let (w, s, phase) = (f.w, f.s, f.phase);
    let sw = |k: PartKind, a: f32| sway(k, a, s, phase);
    pen.tint = Some(mix_color(part_color(lo, traits), part_color(hi, traits), t));
    match (lo, hi) {
        (Flagellum, Tentacle) => {
            // The whip thickens into an arm: its hairs draw in, rings and suckers grow, a club
            // swells at the tip and the basal body shrinks.
            let y = |a: f32| lerp(sw(Flagellum, a), sw(Tentacle, a), t);
            let club = |a: f32| {
                w * 0.6
                    * smoothstep(0.78, 0.92, a)
                    * (1.0 - smoothstep(0.94, 1.0, a))
                    * smoothstep(0.75, 0.95, s)
                    * t
            };
            let hw = |a: f32| w * lerp(1.0 - 0.7 * a, 1.0 - 0.65 * a, t) + club(a);
            pen.limb(&f.strand(&y, &hw, 0.0, 1.0), w_line, 0.85);
            if s > 0.55 && t < 0.95 {
                for a in samples(14).skip(2) {
                    let p = f.at(a, y(a));
                    let reach = hw(a) * (1.0 + 2.5 * (1.0 - t)) * f.len;
                    pen.path(&[p - f.n * reach, p + f.n * reach], w_line * 0.4, 0.4);
                }
            }
            if s > 0.3 && t > 0.05 {
                for k in 1..14 {
                    let a = k as f32 / 14.0;
                    let h = hw(a) * t;
                    pen.path(&[f.at(a, y(a) - h), f.at(a, y(a) + h)], w_line * 0.4, 0.35);
                }
            }
            if s > 0.55 && t > 0.05 {
                for k in 1..12 {
                    let a = (k as f32 + 0.5) / 12.0;
                    let c = f.at(a, y(a) - hw(a) * 0.45);
                    pen.circle(c, hw(a) * 0.32 * t * f.len, w_line * 0.5, 0.55);
                }
            }
            if s > 0.25 && t < 0.95 {
                pen.circle(f.at(0.0, 0.0), w * 1.8 * (1.0 - t) * f.len, w_line * 0.7, 0.7);
            }
        }
        (Flagellum, Cilia) => {
            // The whip splits into a row of short hairs, spreading out from the middle as a band
            // grows across its base.
            let spacing = lerp(0.4, 0.13, s);
            let span = w * t;
            let thick = |a: f32| lerp(w.min(0.06) * (1.0 - 0.7 * a), 0.035 + 0.02 * s, t);
            let beat = |a: f32| sw(Flagellum, a) * (1.0 - t);
            if t > 0.05 {
                let band = [
                    f.at(-0.08, span),
                    f.at(0.16 * t, span),
                    f.at(0.16 * t, -span),
                    f.at(-0.08, -span),
                ];
                pen.fill(&band);
                pen.closed(&band, w_line * 0.6, 0.6);
            }
            let count = (span / spacing).floor() as i32;
            for i in -count..=count {
                let y0 = i as f32 * spacing;
                let tilt = 0.35 * (-(i as f32) * 0.7 + phase).sin() * t;
                let y = |a: f32| y0 + beat(a) + tilt * a * a;
                pen.limb(&f.strand(&y, &thick, 0.0, 1.0), w_line * 0.7, 0.8);
            }
            if s > 0.55 && t < 0.9 {
                for a in samples(14).skip(2) {
                    let p = f.at(a, beat(a));
                    let reach = thick(a) * (1.0 + 2.5 * (1.0 - t)) * f.len;
                    pen.path(&[p - f.n * reach, p + f.n * reach], w_line * 0.4, 0.4);
                }
            }
            if s > 0.25 && t < 0.95 {
                pen.circle(f.at(0.0, 0.0), thick(0.0) * 1.8 * (1.0 - t) * f.len, w_line * 0.7, 0.7);
            }
        }
        (Cilia, Fin) => {
            // The hairs fan out into rays, and a web grows between them from the base out to a
            // rounded rim.
            let spread = (w * 1.6).atan();
            let n = 3 + (s * 6.0).floor() as usize;
            let flap = |a: f32| 0.25 * phase.sin() * a * t;
            let rim = |phi: f32| 0.75 + 0.25 * (phi / spread * 1.3).cos();
            let reach = lerp(0.16, 1.0, (t * 1.3).min(1.0));
            let edge = lerp(w, reach * spread.tan(), t);
            let base_pt = |side: f32| vec2(lerp(-0.08, 0.0, t), side * w * (1.0 - t));
            let cap = |u: f32| {
                let phi = spread * u;
                let fan = polar(phi) * reach * rim(phi);
                mixv(vec2(reach, u * edge), fan, t)
            };
            let mut web = vec![f.at_v(base_pt(-1.0))];
            web.extend(samples(20).map(|u| {
                let p = cap(u * 2.0 - 1.0);
                f.at(p.x, p.y + flap(p.x))
            }));
            web.push(f.at_v(base_pt(1.0)));
            pen.fill(&web);
            pen.closed(&web, w_line * lerp(0.6, 1.0, t), 0.8);
            for k in 0..n {
                let across = k as f32 / (n - 1) as f32 * 2.0 - 1.0;
                let phi = spread * across;
                let end = lerp(1.0, rim(phi) * phi.cos() * 0.97, t);
                let tilt = 0.35 * (-(k as f32) * 0.7 + phase).sin() * (1.0 - t);
                let ray: Vec<Vec2> = samples(8)
                    .map(|u| u * end)
                    .map(|a| f.at(a, lerp(across * w, a * phi.tan(), t) + tilt * a * a + flap(a)))
                    .collect();
                pen.path(&ray, w_line * 0.6, 0.75);
            }
        }
        (Frond, Fin) => {
            // The leaf stiffens into a paddle: it widens toward the tip, its edge smooths, its
            // veins swing round into rays and the gas bladder shrinks away.
            let y = |a: f32| lerp(sw(Frond, a), sw(Fin, a), t);
            let leaf = |a: f32| {
                kind_width(Frond, a, w, s)
                    * (1.0 - 0.15 * smoothstep(0.65, 0.85, s) * (a * 45.0).sin().abs() * (1.0 - t))
            };
            let hw = |a: f32| lerp(leaf(a), kind_width(Fin, a, w, s), t);
            let outline = f.blade(&y, &hw);
            pen.fill(&outline);
            pen.closed(&outline, w_line, 0.85);
            let spread = (w * 1.6).atan();
            if s > 0.2 && t < 0.9 {
                let rib: Vec<Vec2> = samples(10)
                    .map(|u| u * 0.95 * (1.0 - t))
                    .map(|a| f.at(a, y(a)))
                    .collect();
                pen.path(&rib, w_line * 0.6, 0.6);
            }
            if s > 0.35 {
                for k in 1..8 {
                    let a = k as f32 / 9.0;
                    for sign in [1.0f32, -1.0] {
                        let phi = sign * spread * k as f32 / 8.0;
                        let ray_end = polar(phi) * 0.95;
                        let start = mixv(vec2(a, y(a)), vec2(0.0, 0.0), t);
                        let vein = vec2(a + 0.08, y(a + 0.08) + sign * hw(a + 0.08) * 0.85);
                        let tip = mixv(vein, ray_end, t);
                        pen.path(&[f.at_v(start), f.at_v(tip)], w_line * 0.45, 0.5);
                    }
                }
            }
            if s > 0.8 && t < 0.95 {
                let c = f.at(0.14, y(0.14));
                let r = w * 0.55 * (1.0 - t) * f.len;
                let ring: Vec<Vec2> = (0..16).map(|j| c + polar(j as f32 / 16.0 * TAU) * r).collect();
                pen.wash_polygon(&ring, srgb(Vec3::new(0.75, 0.65, 0.3)), 0.9);
                pen.circle(c, r, w_line * 0.7, 0.75);
            }
        }
        (Fin, Leg) | (Leg, Holdfast) => {
            // Fin → leg: the paddle's middle ray thickens into a limb that bends at new joints
            // while the web shrinks back along it. Leg → holdfast: the limb straightens and
            // shortens into a stem, and roots grow out from its end.
            let to_leg = lo == Fin;
            let bend = if to_leg { t } else { 1.0 - t };
            let nseg = 1 + (s * 2.99).floor() as usize;
            let seglen = if to_leg { 1.0 } else { lerp(1.0, 0.45, t) } / nseg as f32;
            let mut pts = vec![vec2(0.0, 0.0)];
            let mut ang: f32 = -0.25 * bend;
            for k in 0..nseg {
                if k == 1 {
                    ang += 0.7 * bend;
                }
                if k == 2 {
                    ang -= 1.1 * bend;
                }
                let p = pts[k] + polar(ang) * seglen;
                pts.push(p);
            }
            let end = pts[nseg];
            if to_leg && t < 0.95 {
                // The web, either side of the limb, as wide as the fin there.
                let point = |u: f32| {
                    let k = ((u * nseg as f32) as usize).min(nseg - 1);
                    let local = u * nseg as f32 - k as f32;
                    let (a, b) = (pts[k], pts[k + 1]);
                    (mixv(a, b, local), (b - a).normalized().rot90())
                };
                let web: Vec<Vec2> = samples(24)
                    .map(|u| (u, 1.0))
                    .chain(samples(24).map(|u| (1.0 - u, -1.0)))
                    .map(|(u, side)| {
                        let (p, normal) = point(u);
                        f.at_v(p + normal * side * kind_width(Fin, u, w, s) * (1.0 - t))
                    })
                    .collect();
                pen.tint = Some(part_color(Fin, traits));
                pen.fill(&web);
                pen.closed(&web, w_line * 0.8, 0.75);
                if s > 0.25 {
                    for j in [-0.66f32, -0.33, 0.33, 0.66] {
                        let ray: Vec<Vec2> = samples(12)
                            .map(|u| {
                                let (p, normal) = point(u * 0.95);
                                f.at_v(p + normal * j * kind_width(Fin, u * 0.95, w, s) * (1.0 - t))
                            })
                            .collect();
                        pen.path(&ray, w_line * 0.45, 0.5);
                    }
                }
            }
            let thick = |k: usize| {
                let leg = 1.0 - 0.35 * k as f32 / nseg as f32;
                w * if to_leg { lerp(0.12, leg, t) } else { lerp(leg, 0.28, t) }
            };
            let limb: Vec<(Vec2, f32)> =
                pts.iter().enumerate().map(|(k, &p)| (f.at_v(p), thick(k) * f.len)).collect();
            pen.tint = Some(mix_color(part_color(lo, traits), part_color(hi, traits), t));
            pen.limb(&limb, w_line, 0.9);
            if s > 0.35 && bend > 0.05 {
                for &j in &pts[1..nseg] {
                    pen.circle(f.at_v(j), w * 1.15 * bend * f.len, w_line * 0.6, 0.7);
                }
            }
            if s > 0.65 && bend > 0.05 {
                for side in [-1.0f32, 1.0] {
                    let tip = end + polar(ang + side * 0.6) * 0.14 * bend;
                    pen.path(&[f.at_v(end), f.at_v(tip)], w_line * 1.1, 0.9);
                }
            }
            if !to_leg && t > 0.05 {
                pen.tint = Some(part_color(Holdfast, traits));
                draw_roots(pen, &f, &|_| 0.0, end, [t, 1.0, (t * 3.0).min(1.0)], w_line, seed);
            }
        }
        (Tentacle, Holdfast) => {
            // The arm stops swaying and shortens into a stem: its rings, suckers and club fade as
            // its tip splits into roots.
            let y = |a: f32| sw(Tentacle, a) * (1.0 - t);
            let end = lerp(1.0, 0.45, t);
            let club = |u: f32| {
                w * 0.6
                    * smoothstep(0.78, 0.92, u)
                    * (1.0 - smoothstep(0.94, 1.0, u))
                    * smoothstep(0.75, 0.95, s)
                    * (1.0 - t)
            };
            let hw = |a: f32| {
                let u = a / end;
                w * lerp(1.0 - 0.65 * u, 0.28, t) + club(u)
            };
            pen.limb(&f.strand(&y, &hw, 0.0, end), w_line, 0.85);
            if s > 0.3 && t < 0.95 {
                for k in 1..14 {
                    let a = k as f32 / 14.0 * end;
                    let h = hw(a) * (1.0 - t);
                    pen.path(&[f.at(a, y(a) - h), f.at(a, y(a) + h)], w_line * 0.4, 0.35);
                }
            }
            if s > 0.55 && t < 0.95 {
                for k in 1..12 {
                    let a = (k as f32 + 0.5) / 12.0 * end;
                    let c = f.at(a, y(a) - hw(a) * 0.45);
                    pen.circle(c, hw(a) * 0.32 * (1.0 - t) * f.len, w_line * 0.5, 0.55);
                }
            }
            if t > 0.05 {
                pen.tint = Some(part_color(Holdfast, traits));
                let grown = [t, 1.0, (t * 3.0).min(1.0)];
                draw_roots(pen, &f, &y, vec2(end, 0.0), grown, w_line, seed);
            }
        }
        (Holdfast, Spine) => {
            // The roots draw together and fuse as the stem pushes out between them into a hard
            // point, which gains bands and barbs.
            let y = |a: f32| sw(Spine, a) * t;
            if t < 0.95 {
                pen.tint = Some(part_color(Holdfast, traits));
                let grown = [1.0, 1.0 - t, 1.0 - t];
                draw_roots(pen, &f, &y, vec2(0.4, 0.0), grown, w_line, seed);
            }
            let end = lerp(0.5, 1.0, t);
            let hw = |u: f32| lerp(w * 0.28, thorn_width(u, w, s, t), t);
            let outline: Vec<Vec2> = samples(36)
                .map(|u| (u, 1.0))
                .chain(samples(36).map(|u| (1.0 - u, -1.0)))
                .map(|(u, side)| f.at(u * end, y(u * end) + side * hw(u)))
                .collect();
            pen.tint = Some(mix_color(part_color(lo, traits), part_color(hi, traits), t));
            pen.fill(&outline);
            pen.closed(&outline, w_line, 0.9);
            if s > 0.4 && t > 0.05 {
                for k in 1..6 {
                    let u = (k as f32 + 0.5) / 6.0;
                    let (a, h) = (u * end, hw(u) * t);
                    pen.path(&[f.at(a, y(a) - h), f.at(a, y(a) + h)], w_line * 0.5, 0.5);
                }
            }
        }
        (Frond, Fluke) => {
            // The leaf's base draws in to a stalk and its blade broadens: its edge smooths, its
            // veins swing round into rays, the bladder shrinks and a notch forks its tip.
            let y = |a: f32| lerp(sw(Frond, a), sw(Fluke, a), t);
            let hw = |a: f32| {
                lerp(kind_width(Frond, a, w, s), kind_width(Fluke, a, w, s), t)
                    * (1.0 - 0.15 * smoothstep(0.65, 0.85, s) * (a * 45.0).sin().abs() * (1.0 - t))
            };
            let fork = smoothstep(0.3, 0.8, s);
            let notch_c = vec2(1.08 + 0.4 * (1.0 - t), 0.0);
            let notch_r = vec2(0.12 + 0.35 * fork, (0.2 + 0.45 * fork) * w);
            let outline: Vec<Vec2> = samples(36)
                .map(|a| (a, 1.0))
                .chain(samples(36).map(|u| (1.0 - u, -1.0)))
                .map(|(a, side)| {
                    let mut p = vec2(a, side * hw(a));
                    let rel = (p - notch_c) / notch_r;
                    if rel.length() < 1.0 {
                        p = notch_c + rel.normalized() * notch_r;
                    }
                    f.at(p.x, p.y + y(p.x))
                })
                .collect();
            pen.fill(&outline);
            pen.closed(&outline, w_line, 0.88);
            if s > 0.2 && t < 0.9 {
                let rib: Vec<Vec2> = samples(10)
                    .map(|u| u * 0.95 * (1.0 - t))
                    .map(|a| f.at(a, y(a)))
                    .collect();
                pen.path(&rib, w_line * 0.6, 0.6);
            }
            if s > 0.35 {
                for k in 1..8 {
                    let a = k as f32 / 9.0;
                    for sign in [1.0f32, -1.0] {
                        let across = sign * k as f32 / 8.0 * 0.8;
                        let vein = vec2(a + 0.08, sign * hw(a + 0.08) * 0.85);
                        let start = mixv(vec2(a, 0.0), vec2(0.55, across * 0.5 * w), t);
                        // Rays end short of the notch between the two lobes.
                        let tip = mixv(vein, vec2(0.62 + 0.18 * across.abs(), across * 0.9 * w), t);
                        pen.path(
                            &[f.at(start.x, start.y + y(start.x)), f.at(tip.x, tip.y + y(tip.x))],
                            w_line * 0.45,
                            0.5,
                        );
                    }
                }
            }
            if s > 0.8 && t < 0.95 {
                let c = f.at(0.14, y(0.14));
                let r = w * 0.55 * (1.0 - t) * f.len;
                let ring: Vec<Vec2> = (0..16).map(|j| c + polar(j as f32 / 16.0 * TAU) * r).collect();
                pen.wash_polygon(&ring, srgb(Vec3::new(0.75, 0.65, 0.3)), 0.9);
                pen.circle(c, r, w_line * 0.7, 0.75);
            }
        }
        (Stalk, Spine) => {
            // The stem stiffens and narrows to a point; its rings spread into bands and barbs
            // grow down its sides.
            let y = |a: f32| lerp(sw(Stalk, a), sw(Spine, a), t);
            let hw = |a: f32| lerp(kind_width(Stalk, a, w, s), thorn_width(a, w, s, t), t);
            let outline = f.blade(&y, &hw);
            pen.fill(&outline);
            pen.closed(&outline, w_line, 0.88);
            if s > 0.42 {
                let count = lerp(10.0, 6.0, t).round() as usize;
                for k in 1..count {
                    let a = k as f32 / count as f32;
                    let h = hw(a);
                    pen.path(&[f.at(a, y(a) - h), f.at(a, y(a) + h)], w_line * 0.45, 0.42);
                }
            }
        }
        (Fin, Fluke) => {
            // The paddle's base narrows into a stalk, its blade rounds out, and a notch opens at
            // its tip, forking it into a crescent.
            let y = |a: f32| lerp(sw(Fin, a), sw(Fluke, a), t);
            let hw = |a: f32| lerp(kind_width(Fin, a, w, s), kind_width(Fluke, a, w, s), t);
            let fork = smoothstep(0.3, 0.8, s);
            let notch_c = vec2(1.08 + 0.4 * (1.0 - t), 0.0);
            let notch_r = vec2(0.12 + 0.35 * fork, (0.2 + 0.45 * fork) * w);
            let outline: Vec<Vec2> = samples(36)
                .map(|a| (a, 1.0))
                .chain(samples(36).map(|u| (1.0 - u, -1.0)))
                .map(|(a, side)| {
                    let mut p = vec2(a, side * hw(a));
                    let rel = (p - notch_c) / notch_r;
                    if rel.length() < 1.0 {
                        p = notch_c + rel.normalized() * notch_r;
                    }
                    f.at(p.x, p.y + y(p.x))
                })
                .collect();
            pen.fill(&outline);
            pen.closed(&outline, w_line, 0.9);
            if s > 0.25 {
                let spread = (w * 1.6).atan();
                for k in -1..=1 {
                    let across = k as f32 / 3.0;
                    let fin_end = polar(spread * across * 3.0 / 2.0) * 0.9;
                    let start = mixv(vec2(0.0, 0.0), vec2(0.55, across * 0.5 * w), t);
                    let tip = mixv(fin_end, vec2(0.92, across * w), t);
                    pen.path(
                        &[f.at(start.x, start.y + y(start.x)), f.at(tip.x, tip.y + y(tip.x))],
                        w_line * 0.45,
                        0.5,
                    );
                }
            }
        }
        (Tentacle, Antenna) | (Stalk, Antenna) => {
            // Tentacle → antenna: the arm thins into a feeler, its rings tighten into joints,
            // its suckers and club shrink and a feathery plume grows. Stalk → antenna: the stem
            // thins, its rings become joints, and a plume grows.
            let from_arm = lo == Tentacle;
            let y = |a: f32| lerp(sw(lo, a), sw(Antenna, a), t);
            let club = |a: f32| {
                if from_arm {
                    w * 0.6
                        * smoothstep(0.78, 0.92, a)
                        * (1.0 - smoothstep(0.94, 1.0, a))
                        * smoothstep(0.75, 0.95, s)
                        * (1.0 - t)
                } else {
                    0.0
                }
            };
            let taper = if from_arm { 0.65 } else { 0.3 };
            let hw = |a: f32| w * lerp(1.0 - taper * a, 1.0 - 0.6 * a, t) + club(a);
            pen.limb(&f.strand(&y, &hw, 0.0, 1.0), w_line * lerp(1.0, 0.8, t), 0.85);
            if s > 0.3 {
                let count = lerp(if from_arm { 14.0 } else { 10.0 }, 10.0, t).round() as usize;
                for k in 1..count {
                    let a = k as f32 / count as f32;
                    let h = hw(a) * lerp(1.0, 1.6, t);
                    pen.path(&[f.at(a, y(a) - h), f.at(a, y(a) + h)], w_line * 0.4, 0.4);
                }
            }
            if from_arm && s > 0.55 && t < 0.95 {
                for k in 1..12 {
                    let a = (k as f32 + 0.5) / 12.0;
                    let c = f.at(a, y(a) - hw(a) * 0.45);
                    pen.circle(c, hw(a) * 0.32 * (1.0 - t) * f.len, w_line * 0.5, 0.55);
                }
            }
            if s > 0.65 && t > 0.05 {
                for k in 3..16 {
                    let a = k as f32 / 16.0;
                    for sign in [1.0f32, -1.0] {
                        pen.path(
                            &[f.at(a, y(a)), f.at(a + 0.05 * t, y(a) + sign * 0.12 * t)],
                            w_line * 0.35,
                            0.45,
                        );
                    }
                }
            }
        }
        (Eye, Antenna) => {
            // A feeler grows out from under the eye, carrying it out on its tip and shrinking it.
            let r = (w * (1.0 - t).sqrt()).min(0.5);
            let tip = 1.0 - r;
            let y = |a: f32| sw(Antenna, a) * t;
            if t > 0.03 {
                let hw = |a: f32| w * (1.0 - 0.6 * a) * lerp(0.25, 1.0, t);
                pen.tint = Some(part_color(Antenna, traits));
                pen.limb(&f.strand(&y, &hw, 0.0, tip), w_line * 0.8, 0.85);
                if s > 0.65 {
                    for k in 3..16 {
                        let a = k as f32 / 16.0 * tip;
                        for sign in [1.0f32, -1.0] {
                            pen.path(
                                &[f.at(a, y(a)), f.at(a + 0.05 * t, y(a) + sign * 0.12 * t)],
                                w_line * 0.35,
                                0.45,
                            );
                        }
                    }
                }
            }
            if r > 0.02 {
                let eye_seed = ((seed * 255.0) as u8) as f32 / 255.0 + inst.index as f32 * 0.37;
                let c = f.at(tip, y(tip));
                draw_eye(pen, c, r * f.len, f.d, s, eye_seed, w_line, 0.0, GRAPHITE);
            }
        }
        (Eye, Lure) => {
            // The eye rises on a stalk that grows beneath it, shrinking into a bulb, while light
            // spreads out from its pupil until it glows.
            let rise = 0.15 * phase.sin() + 0.1;
            let cx = lerp(0.5, 0.8, t);
            let r = (w * lerp(1.0, 0.55 + 0.45 * s, t)).min(0.5);
            if t > 0.03 {
                let y = |a: f32| rise * a * a * t;
                let hw = |_: f32| w * 0.22 * t;
                pen.tint = Some(part_color(Lure, traits));
                pen.limb(&f.strand(&y, &hw, 0.0, cx), w_line * 0.8, 0.85);
            }
            let c = f.at(cx, rise * 0.64 * t);
            let glow = srgb(Vec3::new(0.35, 1.0, 0.85).lerp(base_linear(traits), 0.25));
            let eye_seed = ((seed * 255.0) as u8) as f32 / 255.0 + inst.index as f32 * 0.37;
            draw_eye(pen, c, r * f.len, f.d, s, eye_seed, w_line, t, glow);
            if t > 0.3 {
                for j in 0..10 {
                    let a = j as f32 / 10.0 * TAU + 0.2;
                    let rr = r * f.len;
                    pen.path(
                        &[c + polar(a) * rr * 1.5, c + polar(a) * rr * (1.5 + (0.5 + s) * t)],
                        w_line * 0.45,
                        0.4,
                    );
                }
            }
        }
        (Spine, Jaw) => {
            // The thorn bows out and hooks in, its barbs shrink away and teeth grow along its
            // inner edge.
            let y = |a: f32| lerp(sw(Spine, a), sw(Jaw, a), t);
            let barbs = smoothstep(0.75, 0.9, s) * (1.0 - t);
            let spine_hw = |a: f32| {
                let barb = barbs * (1.0 - (a * 5.0).fract() * 3.0).max(0.0) * if a >= 0.25 { 1.0 } else { 0.0 };
                w * (1.0 - a) + w * 0.5 * barb * (1.0 - a)
            };
            let hw = |a: f32| lerp(spine_hw(a), w * (1.0 - a.powf(1.4) * 0.85), t);
            let outline = f.blade(&y, &hw);
            pen.fill(&outline);
            pen.closed(&outline, w_line * lerp(1.0, 1.1, t), 0.92);
            if s > 0.4 && t < 0.95 {
                for k in 1..6 {
                    let a = (k as f32 + 0.5) / 6.0;
                    let h = hw(a) * (1.0 - t);
                    pen.path(&[f.at(a, y(a) - h), f.at(a, y(a) + h)], w_line * 0.5, 0.5);
                }
            }
            if s > 0.3 && t > 0.05 {
                let count = 3 + (s * 5.0).floor() as usize;
                for k in 0..count {
                    let a = 0.15 + 0.8 * (k as f32 + 0.5) / count as f32;
                    let h = w * (0.3 + 0.3 * s) * t;
                    let inner = y(a) - hw(a);
                    let half = 0.4 / count as f32;
                    pen.path(
                        &[f.at(a - half, inner), f.at(a, inner - h), f.at(a + half, inner)],
                        w_line * 0.6,
                        0.75,
                    );
                }
            }
        }
        (Spine, Shell) => {
            // The thorn flattens out sideways and curves into a plate, its bands spreading into
            // growth lines.
            let sag = pen.sag(inst);
            let bend = |c: f32| sag * (c / w).powi(2) * t;
            let y = |u: f32| sw(Spine, u) * (1.0 - t);
            let half = |u: f32| w * lerp(1.0 - u, 1.0, t);
            let side = |u: f32, sign: f32| {
                let c = sign * half(u) + y(u);
                f.at(u - bend(c), c)
            };
            let across = |u: f32, k: usize| -> Vec<Vec2> {
                samples(k)
                    .map(|v| {
                        let c = lerp(-half(u), half(u), v) + y(u);
                        f.at(u - bend(c), c)
                    })
                    .collect()
            };
            let plate: Vec<Vec2> = samples(20)
                .map(|u| side(u, 1.0))
                .chain(across(1.0, 10).into_iter().rev())
                .chain(samples(20).map(|u| side(1.0 - u, -1.0)))
                .chain(across(0.0, 10))
                .collect();
            pen.blank_between(&across(1.0, 20), &across(0.0, 20));
            if let Some(color) = pen.tint {
                pen.wash_polygon(&plate, color, 0.8);
            }
            pen.closed(&plate, w_line, 0.9);
            if s > lerp(0.4, 0.35, t) {
                let lines = lerp(6.0, 2.0 + 4.0 * s, t).round().max(2.0) as usize;
                for k in 1..lines {
                    let u = k as f32 / lines as f32;
                    pen.path(&across(u, 10), w_line * 0.45, 0.45);
                }
            }
            if s > 0.7 && t > 0.05 {
                let mut c = -w + 0.33;
                while c < w {
                    pen.circle(f.at(0.75 - bend(c), c), 0.1 * t * f.len, w_line * 0.5, 0.6);
                    c += 0.67;
                }
            }
        }
        // Not a link (the paths in `parts.rs` and these must match): draw the nearer kind.
        _ => draw_kind(pen, inst, if t < 0.5 { lo } else { hi }, w_line, seed, traits),
    }
}

/// One kind's shape for a part, washed in its colour.
fn draw_kind(pen: &mut Pencil, inst: &Instance, kind: PartKind, w_line: f32, seed: f32, t: &Traits) {
    let base = vec2(inst.base.x, inst.base.y);
    let d = polar(inst.dir);
    let n = d.rot90();
    let len = inst.length;
    let m = if inst.mirror < 0.0 { -1.0 } else { 1.0 };
    // The shader's part frame: a along (0..1), c across, both in part lengths; w is the
    // nominal half width in part lengths.
    let w = inst.width / len.max(1e-4) * 0.5;
    let s = inst.size;
    let phase = ((seed * 255.0) as u32 + inst.slot as u32 * 37) as f32 % 256.0 / 255.0 * 40.0
        + inst.index.min(100) as f32 * 1.9;
    let at = |a: f32, c: f32| base + d * (a * len) + n * (c * m * len);
    pen.tint = Some(part_color(kind, t));
    match kind {
        PartKind::Flagellum => {
            let amp = (0.08 + 0.08 * s) * 0.6;
            let mid: Vec<(Vec2, f32)> = samples(28)
                .map(|a| {
                    let y = amp * (a * TAU * (1.0 + s) + phase).sin() * a;
                    (at(a, y), w * (1.0 - 0.7 * a) * len)
                })
                .collect();
            pen.limb(&mid, w_line, 0.85);
            if s > 0.25 {
                pen.circle(at(0.0, 0.0), w * 1.8 * len, w_line * 0.7, 0.7);
            }
            if s > 0.55 {
                // A fringe of fine hairs.
                for a in samples(14).skip(2) {
                    let y = amp * (a * TAU * (1.0 + s) + phase).sin() * a;
                    let p = at(a, y);
                    pen.path(
                        &[p - n * w * 3.0 * len, p + n * w * 3.0 * len],
                        w_line * 0.4,
                        0.4,
                    );
                }
            }
        }
        PartKind::Cilia => {
            // A band at the base with rows of short hairs.
            let spacing = 0.4 + (0.13 - 0.4) * s;
            pen.fill(&[at(-0.08, w), at(0.16, w), at(0.16, -w), at(-0.08, -w)]);
            pen.closed(
                &[at(-0.08, w), at(0.16, w), at(0.16, -w), at(-0.08, -w)],
                w_line * 0.6,
                0.6,
            );
            let count = (w / spacing).floor() as i32;
            for i in -count..=count {
                let y0 = i as f32 * spacing;
                let tilt = 0.35 * (-(i as f32) * 0.7 + phase).sin();
                let hair: Vec<Vec2> = samples(6).map(|a| at(a, y0 + tilt * a * a)).collect();
                pen.path(&hair, w_line * 0.6, 0.75);
            }
        }
        PartKind::Tentacle => {
            let sway = |a: f32| 0.16 * (a * 3.0 + phase).sin() * a;
            let curl = |a: f32| (0.18 + 0.12 * phase.sin()) * a * a * a;
            let club = |a: f32| {
                w * 0.6
                    * smoothstep(0.78, 0.92, a)
                    * (1.0 - smoothstep(0.94, 1.0, a))
                    * smoothstep(0.75, 0.95, s)
            };
            let mid: Vec<(Vec2, f32)> = samples(28)
                .map(|a| {
                    (
                        at(a, sway(a) + curl(a)),
                        (w * (1.0 - 0.65 * a) + club(a)) * len,
                    )
                })
                .collect();
            pen.limb(&mid, w_line, 0.85);
            if s > 0.3 {
                // Rings.
                for k in 1..14 {
                    let a = k as f32 / 14.0;
                    let y = sway(a) + curl(a);
                    let hw = w * (1.0 - 0.65 * a);
                    pen.path(&[at(a, y - hw), at(a, y + hw)], w_line * 0.4, 0.35);
                }
            }
            if s > 0.55 {
                // Suckers along one side.
                for k in 1..12 {
                    let a = (k as f32 + 0.5) / 12.0;
                    let y = sway(a) + curl(a);
                    let hw = w * (1.0 - 0.65 * a);
                    pen.circle(at(a, y - hw * 0.45), hw * 0.32 * len, w_line * 0.5, 0.55);
                }
            }
        }
        PartKind::Frond => {
            let y = |a: f32| 0.07 * (phase + a * 2.0).sin() * a * a;
            let half = |a: f32| {
                let mut h = w * (PI * ((a - 0.08) / 0.92).clamp(0.0, 1.0)).sin().powf(0.7);
                h *= 1.0 - 0.15 * smoothstep(0.65, 0.85, s) * (a * 45.0).sin().abs();
                h.max(w * 0.14 * if a <= 0.2 { 1.0 } else { 0.0 })
            };
            let leaf: Vec<Vec2> = samples(36)
                .map(|a| at(a, y(a) + half(a)))
                .chain(samples(36).map(|a| 1.0 - a).map(|a| at(a, y(a) - half(a))))
                .collect();
            pen.fill(&leaf);
            pen.closed(&leaf, w_line, 0.85);
            // The midrib and veins.
            if s > 0.2 {
                let rib: Vec<Vec2> = samples(10).map(|a| at(a * 0.95, y(a * 0.95))).collect();
                pen.path(&rib, w_line * 0.6, 0.6);
            }
            if s > 0.35 {
                for k in 1..8 {
                    let a = k as f32 / 9.0;
                    for sign in [1.0, -1.0] {
                        pen.path(
                            &[
                                at(a, y(a)),
                                at(a + 0.08, y(a + 0.08) + sign * half(a + 0.08) * 0.85),
                            ],
                            w_line * 0.45,
                            0.45,
                        );
                    }
                }
            }
            if s > 0.8 {
                // The gas bladder.
                let c = at(0.14, y(0.14));
                let r = w * 0.55 * len;
                let ring: Vec<Vec2> = (0..16).map(|j| c + polar(j as f32 / 16.0 * TAU) * r).collect();
                pen.wash_polygon(&ring, srgb(Vec3::new(0.75, 0.65, 0.3)), 0.9);
                pen.circle(c, r, w_line * 0.7, 0.75);
            }
        }
        PartKind::Fin => {
            // A fan: rays spread from the base to a rounded (later scalloped) edge.
            let flap = 0.25 * phase.sin();
            let spread = (w * 1.6).atan();
            let rays = 2.0 + (s * 6.0).floor();
            let reach = |phi: f32| {
                let across = (phi / spread * 0.5 + 0.5).clamp(0.0, 1.0);
                let r = (across * rays).fract();
                let between = r.min(1.0 - r);
                let scallop = 0.12 * smoothstep(0.6, 0.8, s) * (1.0 - between * 2.0);
                (0.75 + 0.25 * (phi / spread * 1.3).cos()) * (1.0 - scallop)
            };
            let point = |phi: f32, rho: f32| {
                let a = rho * phi.cos();
                let c = rho * phi.sin() + flap * a;
                at(a, c)
            };
            let mut fan = vec![at(0.0, 0.0)];
            fan.extend(samples(40).map(|u| {
                let phi = -spread + 2.0 * spread * u;
                point(phi, reach(phi))
            }));
            pen.fill(&fan);
            pen.closed(&fan, w_line, 0.85);
            if s > 0.25 {
                for k in 0..=(rays as usize) {
                    let phi = -spread + 2.0 * spread * k as f32 / rays;
                    pen.path(
                        &[at(0.0, 0.0), point(phi, reach(phi) * 0.97)],
                        w_line * 0.5,
                        0.55,
                    );
                }
            }
        }
        PartKind::Fluke => {
            // A paddle on a stalk that forks into a crescent as it grows.
            let beat = 0.25 * phase.sin();
            let fork = smoothstep(0.3, 0.8, s);
            let to_world = |a: f32, cc: f32| at(a, cc * w + beat * a);
            let notch_c = vec2(1.08, 0.0);
            let notch_r = vec2(0.12 + 0.35 * fork, 0.2 + 0.45 * fork);
            let blade: Vec<Vec2> = samples(48)
                .map(|u| {
                    let th = u * TAU;
                    let mut p = vec2(0.55 + 0.45 * th.cos(), th.sin());
                    // Carve the notch out of the back of the blade.
                    let rel = (p - notch_c) / notch_r;
                    if rel.length() < 1.0 {
                        p = notch_c + rel.normalized() * notch_r;
                    }
                    to_world(p.x, p.y)
                })
                .collect();
            pen.fill(&blade);
            pen.closed(&blade, w_line, 0.9);
            pen.path(&[to_world(0.0, 0.22), to_world(0.5, 0.17)], w_line, 0.85);
            pen.path(&[to_world(0.0, -0.22), to_world(0.5, -0.17)], w_line, 0.85);
            if fork > 0.2 {
                for k in -1..=1 {
                    let cc = k as f32 / 3.0;
                    pen.path(
                        &[to_world(0.55, cc * 0.5), to_world(0.92, cc)],
                        w_line * 0.45,
                        0.45,
                    );
                }
            }
        }
        PartKind::Leg => {
            // Jointed: more joints as it grows, knobs at the joints, then a claw.
            let nseg = 1 + (s * 2.99).floor() as usize;
            let seglen = 1.0 / nseg as f32;
            let mut p0 = vec2(0.0, 0.0);
            let mut ang: f32 = -0.25;
            let mut joints = Vec::new();
            let mut mid: Vec<(Vec2, f32)> = vec![(at(0.0, 0.0), w * len)];
            for k in 0..nseg {
                if k == 1 {
                    ang += 0.7;
                    joints.push(p0);
                }
                if k == 2 {
                    ang -= 1.1;
                    joints.push(p0);
                }
                let p1 = p0 + polar(ang) * seglen;
                let thick = w * (1.0 - 0.35 * (k as f32 + 1.0) / nseg as f32);
                mid.push((at(p1.x, p1.y), thick * len));
                p0 = p1;
            }
            pen.limb(&mid, w_line, 0.9);
            if s > 0.35 {
                for j in joints {
                    pen.circle(at(j.x, j.y), w * 1.15 * len, w_line * 0.6, 0.7);
                }
            }
            if s > 0.65 {
                for side in [-1.0f32, 1.0] {
                    let tip = p0 + polar(ang + side * 0.6) * 0.14;
                    pen.path(&[at(p0.x, p0.y), at(tip.x, tip.y)], w_line * 1.1, 0.9);
                }
            }
        }
        PartKind::Holdfast => {
            // A sucker disc on a stem, growing into a branching root system.
            let stem_end = lerp(0.72, 0.5, smoothstep(0.3, 0.5, s));
            pen.limb(
                &[
                    (at(0.0, 0.0), w * 0.28 * len),
                    (at(stem_end, 0.0), w * 0.28 * len),
                ],
                w_line,
                0.85,
            );
            if s < 0.5 {
                let disc: Vec<Vec2> = samples(20)
                    .map(|u| {
                        let th = u * TAU;
                        at(0.85 + 0.15 * th.cos(), w * 0.7 * th.sin())
                    })
                    .collect();
                pen.fill(&disc);
                pen.closed(&disc, w_line, 0.85);
            }
            if s > 0.2 {
                let roots = 2 + (s * 5.0).floor() as usize;
                for k in 0..roots {
                    let tt = (k as f32 + 0.5) / roots as f32 * 2.0 - 1.0;
                    let midp = (
                        0.68,
                        tt * w * 0.45 + 0.05 * (k as f32 * 2.3 + seed * 9.0).sin(),
                    );
                    let tip = (0.97, tt * w * 0.95);
                    pen.limb(
                        &[
                            (at(0.4, 0.0), w * 0.2 * len),
                            (at(midp.0, midp.1), w * 0.14 * len),
                            (at(tip.0, tip.1), w * 0.06 * len),
                        ],
                        w_line * 0.8,
                        0.8,
                    );
                }
            }
        }
        PartKind::Stalk => {
            let mid: Vec<(Vec2, f32)> = samples(16)
                .map(|a| (at(a, 0.06 * phase.sin() * a * a), w * (1.0 - 0.3 * a) * len))
                .collect();
            pen.limb(&mid, w_line, 0.85);
            if s > 0.45 {
                for k in 1..10 {
                    let a = k as f32 / 10.0;
                    let y = 0.06 * phase.sin() * a * a;
                    let hw = w * (1.0 - 0.3 * a);
                    pen.path(&[at(a, y - hw), at(a, y + hw)], w_line * 0.4, 0.35);
                }
            }
        }
        PartKind::Eye => {
            // Eyespot -> pit eye -> lens eye -> camera eye, as it grows.
            let eye_seed = ((seed * 255.0) as u8) as f32 / 255.0 + inst.index as f32 * 0.37;
            draw_eye(pen, at(0.5, 0.0), 0.5 * len, d, s, eye_seed, w_line, 0.0, GRAPHITE);
        }
        PartKind::Antenna => {
            // A feeler: segmented, then feathery.
            let y = |a: f32| (0.12 * phase.sin() + 0.18) * a * a;
            let mid: Vec<(Vec2, f32)> = samples(16)
                .map(|a| (at(a, y(a)), w * (1.0 - 0.6 * a) * len))
                .collect();
            pen.limb(&mid, w_line * 0.8, 0.85);
            if s > 0.35 {
                for k in 1..10 {
                    let a = k as f32 / 10.0;
                    let hw = w * (1.0 - 0.6 * a) * 1.6;
                    pen.path(&[at(a, y(a) - hw), at(a, y(a) + hw)], w_line * 0.4, 0.5);
                }
            }
            if s > 0.65 {
                for k in 3..16 {
                    let a = k as f32 / 16.0;
                    for sign in [1.0f32, -1.0] {
                        pen.path(
                            &[at(a, y(a)), at(a + 0.05, y(a) + sign * 0.12)],
                            w_line * 0.35,
                            0.45,
                        );
                    }
                }
            }
        }
        PartKind::Lure => {
            let sway = 0.15 * phase.sin();
            let y = |a: f32| (sway + 0.1) * a * a;
            let mid: Vec<(Vec2, f32)> = samples(12)
                .map(|u| u * 0.78)
                .map(|a| (at(a, y(a)), w * 0.22 * len))
                .collect();
            pen.limb(&mid, w_line * 0.8, 0.85);
            let bulb = at(0.8, (sway + 0.1) * 0.64);
            let r = w * (0.55 + 0.45 * s) * len;
            let disc: Vec<Vec2> = (0..16).map(|j| bulb + polar(j as f32 / 16.0 * TAU) * r).collect();
            pen.blank(&disc);
            // Its glowing bulb.
            let glow = Vec3::new(0.35, 1.0, 0.85).lerp(base_linear(t), 0.25);
            pen.wash_polygon(&disc, srgb(glow), 0.9);
            pen.circle(bulb, r, w_line, 0.9);
            // Its glow: short rays.
            for j in 0..10 {
                let a = j as f32 / 10.0 * TAU + 0.2;
                pen.path(
                    &[bulb + polar(a) * r * 1.5, bulb + polar(a) * r * (2.0 + s)],
                    w_line * 0.45,
                    0.4,
                );
            }
        }
        PartKind::Spine => {
            // A thorn; banded when bigger, then barbed.
            let y = |a: f32| 0.08 * smoothstep(0.5, 1.0, s) * a * a;
            let barbs = smoothstep(0.75, 0.9, s);
            let hw = |a: f32| {
                let barb = barbs
                    * (1.0 - (a * 5.0).fract() * 3.0).max(0.0)
                    * if a >= 0.25 { 1.0 } else { 0.0 };
                w * (1.0 - a) + w * 0.5 * barb * (1.0 - a)
            };
            let outline: Vec<Vec2> = samples(20)
                .map(|a| at(a, y(a) + hw(a)))
                .chain(samples(20).map(|a| 1.0 - a).map(|a| at(a, y(a) - hw(a))))
                .collect();
            pen.fill(&outline);
            pen.closed(&outline, w_line, 0.9);
            if s > 0.4 {
                for k in 1..6 {
                    let a = (k as f32 + 0.5) / 6.0;
                    pen.path(
                        &[at(a, y(a) - hw(a)), at(a, y(a) + hw(a))],
                        w_line * 0.5,
                        0.5,
                    );
                }
            }
        }
        PartKind::Jaw => {
            // A mandible that bows out and hooks in, toothed on the inside when bigger.
            let y = |a: f32| 0.12 * (PI * a).sin() - (0.18 + 0.12 * s) * a * a * a;
            let hw = |a: f32| w * (1.0 - a.powf(1.4) * 0.85);
            let outline: Vec<Vec2> = samples(20)
                .map(|a| at(a, y(a) + hw(a)))
                .chain(samples(20).map(|a| 1.0 - a).map(|a| at(a, y(a) - hw(a))))
                .collect();
            pen.fill(&outline);
            pen.closed(&outline, w_line * 1.1, 0.95);
            if s > 0.3 {
                let count = 3 + (s * 5.0).floor() as usize;
                for k in 0..count {
                    let a = 0.15 + 0.8 * (k as f32 + 0.5) / count as f32;
                    let h = w * (0.3 + 0.3 * s);
                    let inner = y(a) - hw(a);
                    let half = 0.4 / count as f32;
                    pen.path(
                        &[at(a - half, inner), at(a, inner - h), at(a + half, inner)],
                        w_line * 0.6,
                        0.75,
                    );
                }
            }
        }
        PartKind::Shell => {
            // A curved plate (thin scale, then growth lines, then a ridged plate).
            let sag = pen.sag(inst);
            let bend = |c: f32| sag * (c / w).powi(2);
            // (Thinner toward its edges.)
            let thick = |c: f32| (1.0 - (c / w).powi(4)).max(0.0).sqrt();
            let edge = |top: bool| -> Vec<Vec2> {
                samples(24)
                    .map(|u| -w + 2.0 * w * u)
                    .map(|c| at(if top { thick(c) } else { 0.0 } - bend(c), c))
                    .collect()
            };
            let (top, under) = (edge(true), edge(false));
            let plate: Vec<Vec2> = top.iter().chain(under.iter().rev()).copied().collect();
            pen.blank_between(&top, &under);
            pen.wash_polygon(&plate, part_color(PartKind::Shell, t), 0.8);
            pen.closed(&plate, w_line, 0.9);
            if s > 0.35 {
                let lines = (2.0 + 4.0 * s) as usize;
                for k in 1..lines {
                    let ac = k as f32 / lines as f32;
                    let arc: Vec<Vec2> = samples(10)
                        .map(|u| -w + 2.0 * w * u)
                        .filter(|&c| thick(c) > ac)
                        .map(|c| at(ac - bend(c), c))
                        .collect();
                    pen.path(&arc, w_line * 0.45, 0.45);
                }
            }
            if s > 0.7 {
                let mut c = -w + 0.33;
                while c < w {
                    pen.circle(at(0.75 - bend(c), c), 0.1 * len, w_line * 0.5, 0.6);
                    c += 0.67;
                }
            }
        }
    }
}
