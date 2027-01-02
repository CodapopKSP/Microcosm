//! A small sketch of each kind of part, for lists of them: in the same pencil and watercolour as
//! the rest, and with everything the game draws on a full-sized one (`--gallery` shows them), but
//! stouter than they are there and posed to fill a square, with firmer lines the smaller it is.

use super::*;

/// A point in the icon's square, from (-1, -1) at its top left to (1, 1).
fn v(x: f32, y: f32) -> Vec2 {
    vec2(x, -y)
}

/// `n` + 1 points along the curve from `a` to `c` that `b` pulls at.
fn bow(a: Vec2, b: Vec2, c: Vec2, n: usize) -> Vec<Vec2> {
    samples(n).map(|t| mixv(mixv(a, b, t), mixv(b, c, t), t)).collect()
}

struct Icon<'a> {
    pen: Pencil<'a>,
    /// How thick its outlines are (pixels).
    line: f32,
    /// Room for small details.
    big: bool,
}

impl Icon<'_> {
    /// A limb along `mid`, its half width going from `thick.0` to `thick.1`.
    fn limb(&mut self, mid: &[Vec2], thick: (f32, f32)) {
        let n = (mid.len() - 1) as f32;
        let mid: Vec<(Vec2, f32)> =
            mid.iter().enumerate().map(|(i, &p)| (p, lerp(thick.0, thick.1, i as f32 / n))).collect();
        self.pen.limb(&mid, self.line, 1.0);
    }

    fn shape(&mut self, edge: &[Vec2]) {
        if let Some(color) = self.pen.tint {
            self.pen.wash_polygon(edge, color, 1.0);
        }
        self.pen.closed(edge, self.line, 1.0);
    }

    /// A finer line, for what's inside an outline.
    fn detail(&mut self, pts: &[Vec2]) {
        self.pen.path(pts, self.line * 0.7, 0.75);
    }

    /// Something in a colour of its own.
    fn painted(&mut self, edge: &[Vec2], color: Color32) {
        let own = self.pen.tint.replace(color);
        self.shape(edge);
        self.pen.tint = own;
    }

    /// A bit of the body it grows on, rising to `top` in the middle.
    fn body(&mut self, top: f32, color: Color32) {
        let mut edge = bow(v(-1.0, top + 0.26), v(0.0, top - 0.26), v(1.0, top + 0.26), 14);
        edge.extend(bow(v(1.0, top + 0.26), v(0.0, 1.16), v(-1.0, top + 0.26), 14));
        self.pen.blank(&edge);
        self.painted(&edge, color);
    }
}

/// Which way `mid` runs at its point `k`.
fn along(mid: &[Vec2], k: usize) -> Vec2 {
    (mid[(k + 1).min(mid.len() - 1)] - mid[k.saturating_sub(1)]).normalized()
}

/// The two sides of a blade along `mid`, `half(u)` either side.
fn sides(mid: &[Vec2], half: &dyn Fn(f32) -> f32) -> [Vec<Vec2>; 2] {
    let n = (mid.len() - 1) as f32;
    [1.0, -1.0].map(|side| {
        let at = |k: usize| mid[k] + along(mid, k).rot90() * (side * half(k as f32 / n));
        (0..mid.len()).map(at).collect()
    })
}

fn outline([a, b]: &[Vec<Vec2>; 2]) -> Vec<Vec2> {
    a.iter().chain(b.iter().rev()).copied().collect()
}

/// Sketch a part of this `kind` in `rect`, in the colours of the organism with these traits.
pub fn draw_part_icon(painter: &egui::Painter, rect: Rect, kind: PartKind, t: &Traits) {
    let scale = rect.width().min(rect.height()) * 0.5;
    let mut pen = Pencil::new(painter, 7);
    pen.origin = rect.center();
    pen.scale = scale;
    pen.steady = (scale / 26.0).clamp(0.3, 1.0);
    // (Small ones get more paint, or they'd look grey among their lines.)
    pen.weight = lerp(1.35, 1.0, smoothstep(10.0, 24.0, scale));
    pen.tint = Some(part_color(kind, t));
    let mut i = Icon { pen, line: (scale * 0.055).clamp(1.05, 1.7), big: scale > 13.0 };
    let line = i.line;
    let body = srgb(base_linear(t));
    match kind {
        // A whip in waves, bare by the body and then combed with fine hairs.
        PartKind::Flagellum => {
            let wave: Vec<Vec2> = samples(48)
                .map(|t| {
                    let sway = (t * 1.75 * TAU).sin() * (0.05 + 0.17 * t);
                    v(-0.84, 0.72) + v(1.62, -1.35) * t + v(0.64, 0.77) * sway
                })
                .collect();
            let every = if i.big { 3 } else { 6 };
            for k in (10..47).step_by(every) {
                let out = v(0.64, 0.77) * 0.23;
                i.pen.path(&[wave[k] - out, wave[k] + out], line * 0.7, 0.85);
            }
            i.limb(&wave, (0.1, 0.045));
        }
        // A brush of pale hairs standing on the body.
        PartKind::Cilia => {
            let pale = parts_linear(t) * 0.9 + Vec3::new(0.3, 0.3, 0.25);
            i.pen.tint = Some(srgb(pale.min(Vec3::ONE)));
            let n = if i.big { 9 } else { 6 };
            for k in 0..n {
                let u = k as f32 / (n - 1) as f32 * 2.0 - 1.0;
                let foot = v(u * 0.52, 0.66);
                let lean = 0.16 * (k as f32 * 2.1).sin();
                let tip = v(u * 0.78 + lean, -0.72 + 0.1 * (k as f32 * 1.7).cos());
                i.limb(&bow(foot, v(u * 0.5, -0.1), tip, 8), (0.065, 0.045));
            }
            i.body(0.56, body);
        }
        // A long arm in a curl, with pale suckers all along it and a club at the end.
        PartKind::Tentacle => {
            let mut arm = bow(v(-0.86, 0.95), v(-1.0, -0.72), v(-0.1, -0.72), 18);
            arm.extend(bow(v(-0.1, -0.72), v(0.84, -0.72), v(0.66, 0.06), 14).into_iter().skip(1));
            arm.extend(bow(v(0.66, 0.06), v(0.48, 0.72), v(-0.14, 0.42), 14).into_iter().skip(1));
            let half = |u: f32| {
                let club = smoothstep(0.76, 0.88, u) * (1.0 - smoothstep(0.9, 1.0, u));
                lerp(0.17, 0.05, u) + 0.12 * club
            };
            let n = (arm.len() - 1) as f32;
            let mid: Vec<(Vec2, f32)> =
                arm.iter().enumerate().map(|(k, &p)| (p, half(k as f32 / n))).collect();
            i.pen.limb(&mid, line, 1.0);
            let (every, r) = if i.big { (3, 0.3) } else { (6, 0.42) };
            for k in (2..arm.len() - 8).step_by(every) {
                let wide = half(k as f32 / n);
                let c = arm[k] - along(&arm, k).rot90() * (0.3 * wide);
                i.pen.dot(c, wide * r, Color32::from_rgb(250, 252, 240));
                if i.big {
                    let across = along(&arm, k + 1).rot90() * half((k + 1) as f32 / n);
                    i.pen.path(&[arm[k + 1] - across, arm[k + 1] + across], line * 0.4, 0.5);
                }
            }
        }
        // A long saw-edged leaf, with the round bladder that floats it at its foot.
        PartKind::Frond => {
            let rib = bow(v(-0.44, 0.62), v(0.06, 0.1), v(0.5, -0.98), 44);
            let teeth = if i.big { 9.0 } else { 6.0 };
            let blade = sides(&rib, &|u| {
                let leaf = 0.4 * (PI * (0.04 + 0.96 * u)).sin().max(0.0).powf(0.7);
                leaf * (1.0 - 0.2 * (1.0 - (u * teeth).fract()))
            });
            i.pen.path(&[v(-0.72, 0.98), rib[2]], line * 2.0, 1.0);
            i.shape(&outline(&blade));
            i.pen.path(&rib[..42], line, 1.0);
            if i.big {
                for k in (6..36).step_by(5) {
                    for side in &blade {
                        i.detail(&[rib[k], mixv(rib[k + 4], side[k + 4], 0.75)]);
                    }
                }
            }
            let ball: Vec<Vec2> =
                samples(18).map(|u| v(-0.5, 0.68) + polar(u * TAU) * 0.22).collect();
            i.pen.blank(&ball);
            i.painted(&ball, srgb(Vec3::new(0.75, 0.6, 0.27)));
        }
        // A narrow fan of pale rays, its web torn to points between them.
        PartKind::Fin => {
            let foot = v(-0.66, 0.92);
            let rays = if i.big { 8 } else { 5 };
            let ray = |u: f32| {
                let turn = lerp(-0.5, -0.07, u) * PI;
                foot + v(turn.cos(), turn.sin()) * (1.68 + 0.16 * (PI * u).sin())
            };
            let mut edge = vec![foot];
            edge.extend(samples(rays * 2).enumerate().map(|(k, u)| {
                mixv(ray(u), foot, if k % 2 == 1 { 0.11 } else { 0.0 })
            }));
            i.shape(&edge);
            let pale = srgb((parts_linear(t) * 1.3 + Vec3::splat(0.25)).min(Vec3::ONE));
            for k in 1..rays {
                let tip = ray(k as f32 / rays as f32);
                let ends = [mixv(foot, tip, 0.2), mixv(foot, tip, 0.93)];
                if i.big {
                    i.pen.path_colored(&ends, line * 1.5, 1.0, pale);
                }
                i.pen.path(&ends, line * 0.6, 0.7);
            }
        }
        // A crescent on a narrow stalk.
        PartKind::Fluke => {
            let mut edge = vec![v(0.12, 0.98), v(0.12, 0.66)];
            let (c, r) = (v(0.0, -0.06), 0.84);
            edge.extend(samples(22).map(|u| {
                let turn = lerp(0.42, -0.34, u) * PI;
                c + v(turn.cos() * r, turn.sin() * r * 0.95)
            }));
            let back: Vec<Vec2> = bow(v(0.4, -0.76), v(0.56, 0.1), v(0.0, 0.1), 8);
            edge.extend(back);
            let edge: Vec<Vec2> = edge
                .iter()
                .copied()
                .chain(edge.iter().rev().map(|p| vec2(-p.x, p.y)))
                .collect();
            i.shape(&edge);
            for side in [-1.0, 1.0] {
                i.detail(&bow(v(0.05 * side, 0.62), v(0.62 * side, 0.4), v(0.62 * side, -0.24), 8));
                if i.big {
                    i.detail(&bow(v(0.03 * side, 0.4), v(0.44 * side, 0.3), v(0.52 * side, -0.05), 8));
                }
            }
        }
        // Three lengths zigzagging between knobbly joints, and a forked claw.
        PartKind::Leg => {
            let joints = [v(-0.62, 0.98), v(-0.3, 0.3), v(0.34, -0.06), v(0.14, -0.62)];
            for toe in [v(-0.16, -0.98), v(0.56, -0.9)] {
                i.limb(&[joints[3], toe], (0.085, 0.035));
            }
            for (k, thick) in [(2, 0.1), (1, 0.125), (0, 0.15)] {
                i.limb(&[joints[k], joints[k + 1]], (thick, thick));
            }
            for (k, r) in [(1, 0.2), (2, 0.17)] {
                let knob: Vec<Vec2> = samples(12).map(|u| joints[k] + polar(u * TAU) * r).collect();
                i.pen.blank(&knob);
                i.shape(&knob);
            }
        }
        // A stout stem, spread at the end into straight roots.
        PartKind::Holdfast => {
            let n = if i.big { 7 } else { 5 };
            let crown = v(0.0, -0.08);
            for k in 0..n {
                let u = k as f32 / (n - 1) as f32 * 2.0 - 1.0;
                i.limb(&bow(crown, v(u * 0.3, 0.3), v(u * 0.86, 0.96), 6), (0.12, 0.06));
            }
            i.limb(&[v(0.0, -0.98), v(0.0, -0.4), crown + v(0.0, 0.08)], (0.2, 0.22));
        }
        // A plain rod, ringed all along.
        PartKind::Stalk => {
            let rod = bow(v(-0.5, 0.86), v(0.0, 0.16), v(0.52, -0.94), 20);
            i.limb(&rod, (0.15, 0.1));
            let every = if i.big { 2 } else { 4 };
            for k in (2..20).step_by(every) {
                let across = along(&rod, k).rot90() * lerp(0.15, 0.1, k as f32 / 20.0);
                i.pen.path(&[rod[k] - across, rod[k] + across], line * 0.8, 0.9);
            }
            i.body(0.66, body);
        }
        PartKind::Eye => {
            let ball: Vec<Vec2> = samples(28).map(|u| polar(u * TAU) * 0.88).collect();
            i.painted(&ball, Color32::from_rgb(252, 252, 250));
            i.pen.closed(&ball, line * 1.5, 1.0);
            let iris: Vec<Vec2> = samples(24).map(|u| polar(u * TAU) * 0.52).collect();
            i.painted(&iris, srgb(iris_color(0.27)));
            if i.big {
                for k in 0..14 {
                    let out = polar(k as f32 / 14.0 * TAU);
                    i.detail(&[out * 0.27, out * 0.5]);
                }
            }
            i.pen.dot(Vec2::ZERO, 0.27, GRAPHITE);
            i.pen.dot(v(-0.1, -0.12), 0.1, Color32::WHITE);
        }
        // A feeler, bare by the body and then combed on both sides with pale barbs.
        PartKind::Antenna => {
            let stem = bow(v(-0.9, 0.86), v(0.16, 0.5), v(0.84, -0.84), 30);
            let every = if i.big { 2 } else { 4 };
            let pale = srgb(Vec3::new(0.62, 0.5, 0.3));
            for k in (7..30).step_by(every) {
                let out = along(&stem, k).rot90();
                let long = lerp(0.46, 0.24, (k as f32 - 7.0) / 23.0);
                for side in [-1.0, 1.0] {
                    let barb = [stem[k], stem[k] + out * (side * long) + along(&stem, k) * 0.12];
                    i.pen.path_colored(&barb, line * 1.3, 1.0, pale);
                    i.pen.path(&barb, line * 0.55, 0.65);
                }
            }
            i.limb(&stem, (0.085, 0.045));
        }
        // A rod with a shining bulb at its tip.
        PartKind::Lure => {
            let bulb = v(0.36, -0.36);
            i.limb(&bow(v(-0.86, 0.95), v(-0.3, 0.5), bulb, 14), (0.1, 0.07));
            let disc = |r: f32| -> Vec<Vec2> {
                samples(24).map(|u| bulb + polar(u * TAU) * r).collect()
            };
            let glow = srgb(Vec3::new(0.12, 0.8, 0.6));
            for (r, strength) in [(0.62, 0.35), (0.46, 0.5)] {
                i.pen.wash_polygon(&disc(r), glow, strength);
            }
            for k in 0..if i.big { 8 } else { 0 } {
                let out = polar((k as f32 + 0.5) / 8.0 * TAU);
                i.pen.path_colored(&[bulb + out * 0.42, bulb + out * 0.62], line, 1.0, deeper(glow, 0.7));
            }
            i.pen.blank(&disc(0.31));
            i.pen.wash_polygon(&disc(0.31), srgb(Vec3::new(0.5, 1.0, 0.86)), 0.8);
            i.pen.circle(bulb, 0.31, line, 1.0);
            i.pen.dot(bulb, 0.15, Color32::WHITE);
        }
        // One long banded thorn, with barbs down its sides.
        PartKind::Spine => {
            let mid = bow(v(-0.42, 0.8), v(0.02, 0.2), v(0.58, -0.98), 30);
            let thorn = sides(&mid, &|u| {
                let barb = if u > 0.2 { (1.0 - (u * 5.0).fract() * 2.6).max(0.0) } else { 0.0 };
                0.29 * (1.0 - u) * (1.0 + 0.4 * barb)
            });
            i.shape(&outline(&thorn));
            let bands: &[usize] = if i.big { &[5, 9, 13, 17, 21, 25] } else { &[6, 12, 18] };
            for &k in bands {
                i.pen.path(&[thorn[0][k], thorn[1][k]], line * 1.3, 0.9);
            }
            i.body(0.62, body);
        }
        // A pair of claws, with dark teeth down their insides.
        PartKind::Jaw => {
            let dark = srgb(Vec3::new(0.16, 0.05, 0.03));
            for side in [-1.0, 1.0] {
                let at = |x: f32, y: f32| v(side * x, y);
                let mid = bow(at(0.18, 0.94), at(1.16, 0.2), at(0.3, -0.9), 24);
                let claw = sides(&mid, &|u| 0.26 * (0.72 + 0.5 * (PI * u).sin()) * (1.0 - u.powf(2.2)));
                // (Whichever side faces the other claw.)
                let inner = if side > 0.0 { &claw[1] } else { &claw[0] };
                let count = if i.big { 6 } else { 4 };
                for k in 0..count {
                    let at = 7 + k * 15 / count;
                    let (a, b) = (inner[at], inner[at + 2]);
                    let tip = mixv(a, b, 0.5) - vec2(side * 0.17, 0.0);
                    i.pen.fill_dark(&[a, tip, b], dark);
                    i.pen.path(&[a, tip, b], line * 0.8, 1.0);
                }
                i.pen.blank_between(&claw[0], &claw[1]);
                i.shape(&outline(&claw));
            }
        }
        // A plate bent round the body, with growth lines and a row of pale knobs by its rim.
        PartKind::Shell => {
            let arc = |h: f32, u: f32| {
                let c = u * 2.0 - 1.0;
                v(0.98 * c, 0.56 + 0.34 * c * c - h * 1.3 * (1.0 - c.powi(4)).max(0.0).sqrt())
            };
            let mut edge: Vec<Vec2> = samples(28).map(|u| arc(1.0, u)).collect();
            edge.extend(samples(28).map(|u| arc(0.0, 1.0 - u)));
            i.shape(&edge);
            let lines: &[f32] = if i.big { &[0.22, 0.42, 0.6] } else { &[0.4] };
            for &h in lines {
                i.detail(&samples(20).map(|u| arc(h, lerp(0.06, 0.94, u))).collect::<Vec<_>>());
            }
            let knobs = if i.big { 7 } else { 4 };
            for k in 0..knobs {
                let c = arc(0.79, lerp(0.12, 0.88, k as f32 / (knobs - 1) as f32));
                i.pen.dot(c, 0.085, Color32::from_rgb(248, 248, 232));
                if i.big {
                    i.pen.circle(c, 0.085, line * 0.5, 0.8);
                }
            }
            i.body(0.64, body);
        }
    }
}
