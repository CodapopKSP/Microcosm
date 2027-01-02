// Ocean background: water lit by the simulated light field, rock from the terrain SDF,
// minerals, marine snow, vents, and the water chemistry (dead zones, red tides, oxygen bubbles).

#import bevy_sprite::mesh2d_vertex_output::VertexOutput

const MAX_VENTS: u32 = 64u; // (as in render/mod.rs)

struct Background {
    world: vec4<f32>, // width, height, time, world units per pixel
    sun: vec4<f32>,   // sun (0..1), surface temp, day phase, vent count
    vents: array<vec4<f32>, MAX_VENTS>, // x, y, strength, how far below it its chimney reaches
    effects: vec4<f32>, // impact-winter darkness, event count, map mode
    air: vec4<f32>, // air oxygen, air CO2 (1 = today), storm strength 0..1
    events: array<vec4<f32>, 8>, // x, width, kind (1 upwelling, 2 wall), param
    land: vec4<f32>,      // land texture: its bottom edge (world y), height, on
    sky: vec4<f32>,  // year phase (0 = start of spring), surface ice 0..1, moon phase (0 = full), snowfall 0..1
    orbit: vec4<f32>, // sun and moon path: center x, half width, height above the surface; sea level
    vent_ceilings: array<vec4<f32>, MAX_VENTS>, // rock over each vent: height (1e4 = none), reach left, right
};

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> bg: Background;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var terrain_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var terrain_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(3) var light_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(4) var light_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(5) var fields_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(6) var fields_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(7) var chem_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(8) var chem_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(9) var land_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(10) var land_sampler: sampler;

fn hash21(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

// Random 0..1 at an integer lattice point, from integer arithmetic: it's exactly the same
// wherever it's computed. (A float hash like `hash21` can come out different for the same
// point in two inlined copies, by one rounding, and then neighboring noise cells disagree at
// their shared edge: hard-edged blocks.)
fn lattice(c: vec2<f32>) -> f32 {
    let x = bitcast<u32>(i32(c.x));
    let y = bitcast<u32>(i32(c.y));
    return f32(pcg(x * 0x8da6b343u ^ y * 0xd8163841u) >> 8u) / 16777216.0;
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = lattice(i);
    let b = lattice(i + vec2<f32>(1.0, 0.0));
    let c = lattice(i + vec2<f32>(0.0, 1.0));
    let d = lattice(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// Random 0..1 for an integer cell, from integer arithmetic: unlike `hash21`, it stays random
// however far the cell is from the origin (float hashes of large coordinates repeat on a grid).
fn cell_hash(c: vec2<f32>, salt: u32) -> f32 {
    let x = bitcast<u32>(i32(c.x));
    let y = bitcast<u32>(i32(c.y));
    return f32(pcg(x ^ pcg(y ^ pcg(salt))) >> 8u) / 16777216.0;
}

// Specks on a jittered grid of `cell`-sized cells moving with `drift`: 1 inside a speck of
// radius `size` (never under ~1 px), present in a `density` fraction of cells (none at 0).
fn specks(wp: vec2<f32>, cell: f32, drift: vec2<f32>, density: f32, size: f32, px: f32, seed: f32) -> f32 {
    if density <= 0.0 {
        return 0.0;
    }
    let sp = (wp + drift) / cell;
    let c = floor(sp);
    let salt = u32(seed * 1000.0);
    let j = vec2<f32>(cell_hash(c, salt), cell_hash(c, salt + 1u)) * 0.8 + 0.1;
    let r = max(size, 0.8 * px) / cell;
    let d = length(sp - c - j);
    return (1.0 - smoothstep(r * 0.4, r, d)) * select(0.0, 1.0, cell_hash(c, salt + 2u) < density);
}

// For weather that looks about the same size on screen at any zoom, yet stays put in the world
// while the camera zooms (scaling its pattern by `px` directly would sweep it past the camera).
// Draw it twice, sized in world units by `x` and by `2x` (`x` is a power of two, at most `px`),
// and blend from the first to the second by `y`.
fn weather_scale(px: f32) -> vec2<f32> {
    let level = log2(px);
    return vec2<f32>(exp2(floor(level)), fract(level));
}

fn fbm(p: vec2<f32>) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < 4; i++) {
        sum += amp * value_noise(q);
        q *= 2.03;
        amp *= 0.5;
    }
    return sum;
}

const TAU: f32 = 6.2831853;

// Like `fbm`, with fewer octaves (cheaper, for patterns whose finest detail wouldn't show).
fn fbm3(p: vec2<f32>) -> f32 {
    return 0.5 * value_noise(p) + 0.25 * value_noise(p * 2.03) + 0.125 * value_noise(p * 4.12);
}

fn fbm2(p: vec2<f32>) -> f32 {
    return 0.65 * value_noise(p) + 0.35 * value_noise(p * 2.03);
}

// The rock's surface relief (for lighting it): broad lumps and smaller knobs.
fn rock_height(p: vec2<f32>) -> f32 {
    let q = p + (vec2<f32>(value_noise(p * 0.006), value_noise(p * 0.006 + 5.2)) - 0.5) * 70.0;
    return fbm3(q * 0.014) + 0.3 * fbm3(q * 0.05 + 3.3);
}

// The colour of the rock everything is made of (seafloor, cave walls, vent stacks, the
// mountain): mottled stone in broad patches of different tints (rusty, iron-rich; grey-green),
// laid down in wavy, gently tilted beds of different shades and thicknesses, with a lumpy
// surface lit from above, thin cracks, and lighter pebbles and grains set into it. The finer
// details fade out when zoomed too far out to see them (`px`: world units per pixel).
fn rock_albedo(wp: vec2<f32>, px: f32) -> vec3<f32> {
    let n = fbm(wp * 0.006) * 0.55 + fbm3(wp * 0.03) * 0.3 + value_noise(wp * 0.15) * 0.15;
    var col = mix(vec3<f32>(0.03, 0.028, 0.03), vec3<f32>(0.11, 0.095, 0.08), n);
    // Patches of differently tinted stone. (The noise is turned at an angle so its grid
    // doesn't show as boxy patches.)
    let tilted = vec2<f32>(0.8 * wp.x - 0.6 * wp.y, 0.6 * wp.x + 0.8 * wp.y);
    let rust = smoothstep(0.5, 0.78, fbm3(tilted * 0.0012 + vec2<f32>(7.3, 1.1)) * 1.15);
    let green = smoothstep(0.52, 0.8, fbm3(tilted.yx * 0.0017 + vec2<f32>(-3.9, 12.4)) * 1.15);
    col *= mix(vec3<f32>(1.0), vec3<f32>(1.3, 0.9, 0.7), rust * 0.8);
    col *= mix(vec3<f32>(1.0), vec3<f32>(0.82, 0.98, 0.94), green * 0.7);
    // Beds: thick and thin layers, each its own shade, wavy and gently tilted.
    let bed_y = wp.y + wp.x * 0.05 + (fbm2(wp * 0.0025) - 0.5) * 140.0;
    let beds = value_noise(vec2<f32>(bed_y * 0.018, 0.5)) * 0.65
        + value_noise(vec2<f32>(bed_y * 0.07, 9.5)) * 0.35;
    col *= 0.82 + 0.36 * beds;
    // Relief, lit from above: brighter where the surface faces up toward the light.
    let detail = 1.0 - smoothstep(2.0, 8.0, px);
    let e = max(1.5, px);
    let toward = vec2<f32>(-0.37, 0.93);
    let slope = (rock_height(wp + toward * e) - rock_height(wp)) / e;
    col *= 1.0 + clamp(-slope * 24.0, -0.22, 0.22) * (0.4 + 0.6 * detail);
    // Cracks: thin dark fissures wandering through some areas.
    // (Jagged at every scale, and broken into separate pieces rather than long loops.)
    let cracked = smoothstep(0.62, 0.76, fbm2(wp * 0.002 + vec2<f32>(4.2, -6.1)))
        * smoothstep(0.55, 0.68, value_noise(wp * 0.018 + vec2<f32>(-9.0, 3.0))) * detail;
    if cracked > 0.0 {
        let jag = (value_noise(wp * 0.13) - 0.5) * 0.035 + (value_noise(wp * 0.45 + 7.0) - 0.5) * 0.01;
        let fissure = abs(fbm(wp * 0.008 + vec2<f32>(2.1, 8.7)) + jag - 0.5);
        col *= 1.0 - 0.4 * (1.0 - smoothstep(0.0015, 0.007, fissure)) * cracked;
    }
    // Pebbles and grains of lighter stone, seen close up.
    let fine = 1.0 - smoothstep(0.8, 3.0, px);
    if fine > 0.0 {
        let pebbles = specks(wp, 15.0, vec2<f32>(0.0), 0.15, 2.4, px, 3.7);
        let pebble_shade = 0.75 + 0.6 * value_noise(wp * 0.5 + 31.0);
        col = mix(col, col * pebble_shade * 1.3, pebbles * fine * 0.5);
        col *= 1.0 + (value_noise(wp * 0.7) - 0.5) * 0.14 * fine;
    }
    return col;
}

// How much each season (spring, summer, autumn, winter) shows at this point of the year:
// each peaks mid-season and blends into its neighbours.
fn season_weights(phase: f32) -> vec4<f32> {
    var w = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let d = fract(phase - (f32(i) + 0.5) * 0.25 + 0.5) - 0.5;
        let c = max(cos(d * TAU), 0.0);
        w[i] = c * c;
    }
    return w / max(w.x + w.y + w.z + w.w, 1e-4);
}

// Ice on the surface above x: (cover 0..1, thickness in world units). Floes with open
// leads between them; more of the surface freezes over as `amount` grows.
fn ice_at(x: f32, amount: f32, time: f32, px: f32) -> vec2<f32> {
    if amount <= 0.0 {
        return vec2<f32>(0.0);
    }
    let drift = time * 0.6;
    let n = value_noise(vec2<f32>((x + drift) / 260.0, 3.7)) * 0.65
        + value_noise(vec2<f32>((x + drift) / 60.0, 9.1)) * 0.35;
    let level = amount * 0.95 + 0.05;
    let soft = max(0.012, px / 260.0);
    let cover = 1.0 - smoothstep(level - soft, level + soft, n);
    // Thicker floes ride higher and sink deeper; chunky enough to read when zoomed out. Each
    // floe thins toward its edges, so they're rounded slabs rather than cut blocks.
    let inner = sqrt(clamp((level - n) / 0.06, 0.0, 1.0));
    let thick = (8.0 + 26.0 * amount) * (0.7 + 0.6 * value_noise(vec2<f32>((x + drift) / 45.0, 1.3)));
    return vec2<f32>(cover, max(thick * (0.25 + 0.75 * inner), 4.0 * px));
}

// The colour of ice at height `y` within a floe of thickness `thick` whose waterline is at
// `y = 0` (most of a floe sits below it).
fn ice_color(p: vec2<f32>, y: f32, thick: f32, sun: f32) -> vec3<f32> {
    let lit = 0.12 + 0.88 * clamp(sun * 1.4, 0.0, 1.0);
    let t = clamp((y + 0.85 * thick) / thick, 0.0, 1.0); // 0 = underside, 1 = top
    var c = mix(vec3<f32>(0.22, 0.38, 0.5), vec3<f32>(0.62, 0.78, 0.88), t);
    c *= 0.88 + 0.12 * value_noise(p * vec2<f32>(0.08, 0.3));
    // Snow on top.
    c = mix(c, vec3<f32>(0.9, 0.94, 0.97), smoothstep(0.82, 0.95, t));
    // Moonlight keeps it faintly blue at night.
    return c * lit + vec3<f32>(0.02, 0.035, 0.06) * (1.0 - lit);
}

// One train of waves: `length` units from crest to crest, up to `2 * height` tall and never
// below 0, with crests narrower than the troughs. `rate` is how many crests pass in an hour,
// a whole number: the clock starts over each hour, and the waves mustn't jump.
fn wave_train(x: f32, time: f32, length: f32, height: f32, rate: f32) -> f32 {
    let s = 0.5 + 0.5 * sin(TAU * (x / length - rate * time / 3600.0));
    return 2.0 * height * s * sqrt(s);
}

// How far the waves lift the water above its level at x. Only for looks, and never below 0:
// what lives at the surface must stay under water. Bigger in storms, stilled by ice. Long
// swells join in as the view zooms out, so the surface still moves when ripples are too small
// to see.
fn wave_rise(x: f32, time: f32, px: f32) -> f32 {
    var rise = wave_train(x, time, 37.0, 0.18, 1290.0)
        + wave_train(x, time, 97.0, 0.55, -790.0)
        + wave_train(x, time, 263.0, 1.3, 470.0);
    rise += wave_train(x, time, 910.0, 4.0, 250.0) * smoothstep(1.0, 5.0, px);
    rise += wave_train(x, time, 2650.0, 10.0, -140.0) * smoothstep(5.0, 14.0, px);
    // (The extra pixel is where its edge is smoothed.)
    return rise * (1.0 + 1.2 * bg.air.z) * (1.0 - 0.8 * bg.sky.y) + px;
}

// Smooth minimum (blends two distance fields with rounded joins).
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

// A vent's outlets for each layout: (x, y of the mouth relative to the vent point, size);
// size 0 = unused.
fn vent_outlets(variant: u32) -> array<vec3<f32>, 3> {
    if variant == 1u {
        // Twin chimneys.
        return array<vec3<f32>, 3>(vec3<f32>(-9.0, 34.0, 0.95), vec3<f32>(17.0, 16.0, 0.65), vec3<f32>(0.0));
    } else if variant == 2u {
        // A chimney with three spires (middle tallest, right lowest).
        return array<vec3<f32>, 3>(vec3<f32>(-19.5, 50.0, 0.7), vec3<f32>(0.0, 58.0, 0.85), vec3<f32>(19.5, 33.0, 0.6));
    } else if variant == 3u {
        // A squat cone with one wide mouth.
        return array<vec3<f32>, 3>(vec3<f32>(0.0, 12.0, 1.45), vec3<f32>(0.0), vec3<f32>(0.0));
    }
    // A tall chimney.
    return array<vec3<f32>, 3>(vec3<f32>(0.0, 44.0, 1.0), vec3<f32>(0.0), vec3<f32>(0.0));
}

struct Plume {
    density: f32, // smoke here (0 = none; not capped)
    height: f32,  // fraction of the way to where it stops rising (0 at the mouth)
    across: f32,  // across the plume: -1..1 edge to edge (0 = its middle)
    lit: f32,     // -1..1: the underside of a billow (in its own shadow) .. its top (lit)
};

// A steady smoke plume from a mouth at the origin, as black smokers vent: a jet that widens
// as it takes in water, slows near the height where it's no heavier than the water around it
// (`top`), then spreads out sideways and drifts with the current (`current`, -1..1) until it
// dissolves. Rock overhead (`roof` above the mouth) stops it: it spreads out sideways in a
// layer underneath instead. Its eddies ride up with it: each patch of smoke keeps its shape as it rises,
// stretched sideways as the plume widens and squashed as it slows, and churns as it goes.
fn smoke_plume(p: vec2<f32>, size: f32, strength: f32, current: f32, roof: vec3<f32>, time: f32, seed: f32) -> Plume {
    var out: Plume;
    out.density = 0.0;
    out.height = 0.0;
    out.across = 1.0;
    out.lit = 0.0;
    if p.y < -2.0 || strength <= 0.01 || p.y > roof.x + 16.0 {
        return out;
    }
    let h = max(p.y, 0.0);
    let top = 240.0 * (0.6 + 0.4 * size) * (0.6 + 0.4 * strength);
    let s = h / top;
    let rise = 55.0 * (0.7 + 0.3 * strength);
    let amount = 0.5 + 0.5 * strength;
    // Bent by the current more the higher it gets, with a slow sway.
    let sway = value_noise(vec2<f32>(h * 0.005 - time * 0.07, seed * 50.0)) - 0.5;
    let center = current * 80.0 * s * s + sway * (6.0 + 50.0 * s);
    let dx = p.x - center;
    // Half-width: widening steadily, much faster where it spreads out on top (or flares out
    // as it meets rock overhead).
    let rising = 7.0 * size + 0.17 * h + 0.25 * max(h - top, 0.0);
    let layer = 20.0 + 0.12 * roof.x;
    let pool = smoothstep(roof.x - 2.0 * layer, roof.x, h);
    let w = rising * (1.0 + 0.8 * pool * pool);
    let u = dx / w;
    if abs(u) < 1.8 {
        // When the smoke here left the mouth: it rises at `rise` there, slowing with height.
        let slow = 900.0;
        let launched = time - (h + h * h / (2.0 * slow)) / rise;
        // The pattern rides with the smoke (fixed in launch time), churning more the longer
        // it has been out. Eddies grow as the plume widens, but less than it does (more of
        // them across a wide plume).
        let v = launched * 1.5;
        let x = dx / (10.0 + 0.4 * w);
        let churn = fbm(vec2<f32>(x * 0.7 + seed * 7.0, v * 0.5 + time * 0.12 + 11.0)) - 0.5;
        let uw = u + churn * (0.25 + 0.45 * min(s, 1.5));
        let lp = vec2<f32>(x + churn * 1.2 + seed * 13.0, v * 0.8 + churn * 1.5);
        let lumps = fbm(lp);
        // A little higher up (toward the light): less smoke there means this is a billow's top.
        let above = fbm(lp + vec2<f32>(0.08 * sign(uw), -0.22));
        // Lumpy edges: the outline bulges into billows and breaks into wisps.
        let edge = abs(uw) + (lumps - 0.5) * (1.5 + 0.5 * min(s, 1.0));
        let soft = 0.06 + 0.22 * min(s, 1.5);
        let profile = 1.0 - smoothstep(0.55 - soft, 0.55 + soft, edge);
        // Thickest in the jet, thinning as it mixes, gone a while after it stops rising.
        let dilute = 1.0 / (1.0 + h / 70.0);
        let fade = (1.0 - smoothstep(1.0, 2.6, s)) * smoothstep(-2.0, 3.0, p.y)
            * (1.0 - smoothstep(roof.x, roof.x + 16.0, h));
        out.density = profile * (0.55 + 0.9 * lumps) * (0.35 + 2.4 * dilute) * fade * amount;
        out.height = s;
        out.across = uw;
        out.lit = clamp((lumps - above) * 9.0, -1.0, 1.0);
    }

    // Under rock: the smoke that reaches it spreads out sideways in a layer beneath it, thick
    // over the plume and thinning out toward the rock's edge on each side (`roof`: its height,
    // reach left, reach right), flowing outward and slowing as it goes.
    let below = roof.x - h;
    if below < 3.0 * layer {
        let sr = roof.x / top;
        if sr < 2.4 {
            let sway_r = value_noise(vec2<f32>(roof.x * 0.005 - time * 0.07, seed * 50.0)) - 0.5;
            let at = p.x - (current * 80.0 * sr * sr + sway_r * (6.0 + 50.0 * sr));
            let along = abs(at);
            let reach = min(320.0 * (0.6 + 0.4 * size), 0.85 * select(roof.y, roof.z, at > 0.0));
            if along < reach && reach > 1.0 {
                let f = along / reach;
                // Each side its own pattern, blended where they meet over the plume.
                let side = smoothstep(-20.0, 20.0, at) * 5.3;
                let flow = (time * rise * 0.5 - along - along * along / (2.0 * max(reach, 60.0))) / (0.9 * layer);
                let lp = vec2<f32>(below / (0.8 * layer) + side + seed * 3.0, flow);
                let lumps = fbm(lp);
                let thick = layer * (1.25 - 0.75 * f);
                let edge = below / thick + (lumps - 0.5) * 1.2;
                let profile = 1.0 - smoothstep(0.55, 1.05, edge);
                let dilute = 1.0 / (1.0 + roof.x / 70.0);
                // Fed by the plume: none where the plume doesn't reach the rock.
                let fed = 1.0 - smoothstep(1.0, 2.4, sr);
                let d = profile * (0.55 + 0.9 * lumps) * (0.35 + 2.4 * dilute) * amount * fed
                    * (1.0 - smoothstep(0.55, 1.0, f)) * (1.0 - smoothstep(-4.0, 16.0, -below));
                if d > 0.0 {
                    let total = out.density + d;
                    out.height = (out.height * out.density + sr * d) / total;
                    out.across = (out.across * out.density + 0.5 * d) / total;
                    // The underside of the layer is in its own shadow.
                    out.lit = (out.lit * out.density - 0.3 * d) / total;
                    out.density = total;
                }
            }
        }
    }
    return out;
}

// A vent stack's growth ledges at `below` (distance down from its top), `across` its face:
// (lip, undercut), each 0..1. Unevenly spaced (thick and thin layers), each its own strength,
// some barely there, with lips of different widths. `wobble` tilts and roughens them.
fn chimney_ledges(below: f32, across: f32, wobble: f32, seed: f32) -> vec2<f32> {
    let t = below * 0.075
        + (value_noise(vec2<f32>(across * 1.5, below * 0.05) + seed * 17.0) - 0.5) * 0.9 * wobble
        + (value_noise(vec2<f32>(below * 0.018, seed * 31.0)) - 0.5) * 3.0;
    let band = floor(t);
    let ledge = fract(t);
    let salt = u32(fract(seed) * 1000.0);
    let size = cell_hash(vec2<f32>(band, 0.0), salt);
    let strength = smoothstep(0.25, 0.6, size) * (0.5 + 0.5 * cell_hash(vec2<f32>(band, 1.0), salt));
    let w = 0.12 + 0.2 * cell_hash(vec2<f32>(band, 2.0), salt);
    let lip = smoothstep(0.0, 0.05, ledge) * (1.0 - smoothstep(0.05, w, ledge));
    let undercut = smoothstep(w, w + 0.08, ledge) * (1.0 - smoothstep(w + 0.08, w + 0.3, ledge));
    return vec2<f32>(lip, undercut) * strength;
}

// A vent stack's surface: sulfide-black stone built up in crusty growth ledges (a lit lip over
// a shadowed undercut), stained rusty in patches and crusted pale near the hot mouth, pitted
// close up, with glowing cracks where it's hot; shaded as a rounded column lit from the upper
// left. `across`: -1..1 from its left edge to its right; `below`: distance down from its top;
// `heat`: 0..1 how hot it is here; `stone`: the ground's rock here.
fn chimney_color(wp: vec2<f32>, across: f32, below: f32, stone: vec3<f32>, heat: f32, seed: f32,
                 flicker: f32, time: f32, lin: f32, px: f32) -> vec3<f32> {
    // Sulfides: much darker than the ground's rock, a little warmer.
    var col = mix(stone * 0.6, vec3<f32>(0.03, 0.024, 0.02), 0.3);
    // Growth ledges: irregular bands, each with a lip catching the light and the undercut below
    // it in shadow.
    let rough = value_noise(vec2<f32>(across * 4.0, below * 0.3) + seed * 3.0) - 0.5;
    let ledges = chimney_ledges(below + rough * 1.6, across, 1.0, seed);
    col *= 1.0 + 0.35 * ledges.x - 0.35 * ledges.y + rough * 0.25;
    // Rusty iron stains running down from the ledges, and pale crust (anhydrite) near the top.
    let rust = smoothstep(0.5, 0.75, fbm3(vec2<f32>(across * 1.2 + seed * 9.0, below * 0.035)));
    col = mix(col, vec3<f32>(0.16, 0.07, 0.025) * (0.6 + 0.6 * value_noise(wp * 0.2)), rust * 0.65);
    let crust = smoothstep(0.7, 0.9, value_noise(vec2<f32>(across * 5.0, below * 0.2) + seed * 23.0))
        * exp(-below / 35.0);
    col = mix(col, vec3<f32>(0.13, 0.12, 0.095), crust * 0.4);
    // Close up: fine vertical streaks and dark pores.
    let fine = 1.0 - smoothstep(0.6, 2.5, px);
    if fine > 0.0 {
        col *= 1.0 + (value_noise(vec2<f32>(across * 9.0, below * 0.04) + seed * 5.0) - 0.5) * 0.35 * fine;
        let pores = specks(wp, 5.0, vec2<f32>(0.0), 0.18, 0.6, px, seed * 11.0 + 2.0);
        col *= 1.0 - 0.3 * pores * fine;
    }
    // Rounded, lit from the upper left: bright on the left of its face, dark on the right.
    let s = clamp(across, -1.0, 1.0);
    let facing = sqrt(max(1.0 - s * s, 0.0));
    let diffuse = max(-0.55 * s + 0.8 * facing, 0.0);
    col *= 0.5 + 0.7 * diffuse;
    // A rim of light from above on the lit edge (as the terrain's edges get).
    col += vec3<f32>(0.22, 0.28, 0.27) * smoothstep(0.75, 1.0, -s) * (0.04 + lin * 0.6);
    // Heat: a dull glow, and bright cracks wandering through the hot crust.
    let fissure = abs(fbm3(vec2<f32>(across * 2.5, below * 0.09) + seed * 7.0) - 0.5);
    let cracks = (1.0 - smoothstep(0.01, 0.045, fissure)) * smoothstep(0.3, 0.6, heat);
    let shimmer = 0.75 + 0.25 * value_noise(vec2<f32>(across * 4.0, below * 0.2 - time * 0.8));
    col += vec3<f32>(1.1, 0.32, 0.05) * cracks * heat * flicker * shimmer + vec3<f32>(0.12, 0.035, 0.01) * heat;
    return col;
}

fn sdf_at(uv: vec2<f32>) -> f32 {
    return (textureSample(terrain_tex, terrain_sampler, uv).r - 0.5) * 128.0;
}

// The same for the land above the water (`uv` in its own texture).
fn land_sdf_at(uv: vec2<f32>) -> f32 {
    return (textureSampleLevel(land_tex, land_sampler, uv, 0.0).r - 0.5) * 128.0;
}

// How much of a cave is at `uv` in a terrain texture, `sdf` from the rock. The rock's edge is
// roughened, so it can stand back from the cave's edge into the rock cell: right against rock,
// the cave reaches a cell further, so nothing behind the cave shows through between them.
fn cave_at(tex: texture_2d<f32>, samp: sampler, uv: vec2<f32>, sdf: f32) -> f32 {
    let cell = 1.0 / vec2<f32>(textureDimensions(tex));
    let reach = max(
        max(textureSampleLevel(tex, samp, uv + vec2<f32>(cell.x, 0.0), 0.0).g,
            textureSampleLevel(tex, samp, uv - vec2<f32>(cell.x, 0.0), 0.0).g),
        max(textureSampleLevel(tex, samp, uv + vec2<f32>(0.0, cell.y), 0.0).g,
            textureSampleLevel(tex, samp, uv - vec2<f32>(0.0, cell.y), 0.0).g));
    let here = textureSampleLevel(tex, samp, uv, 0.0).g;
    return max(here, reach * (1.0 - smoothstep(2.0, 8.0, sdf)));
}

// The back wall of a cave: the same stone as the terrain but far darker. `to_rock`: distance
// from the rock around it, `above`: the same 70 units further up.
fn cave_wall(wp: vec2<f32>, px: f32, to_rock: f32, above: f32) -> vec3<f32> {
    var wall = rock_albedo(wp, px);
    // Deep shadow near the rock (an overhang's shade), a little lighter toward the middle.
    let open = smoothstep(0.0, 90.0, to_rock);
    // Under a ceiling the rock overhead casts the deepest shade.
    let ceiling = 1.0 - smoothstep(-20.0, 60.0, above);
    wall *= (0.3 + 0.25 * open) * (1.0 - 0.45 * ceiling);
    // Faint, wavering streaks of sediment trickling down it.
    let wave = fbm(vec2<f32>(wp.y * 0.01, wp.x * 0.002)) * 40.0;
    let streak = smoothstep(0.65, 0.9, value_noise(vec2<f32>((wp.x + wave) * 0.03, wp.y * 0.003)));
    return mix(wall, vec3<f32>(0.05, 0.038, 0.024), streak * 0.2);
}

// Roughens the rock's edge (added to its distance) so the terrain grid doesn't show.
fn edge_roughness(wp: vec2<f32>) -> f32 {
    return (fbm(wp * 0.04) - 0.5) * 10.0 + (value_noise(wp * 0.2) - 0.5) * 2.5;
}

// Impact winter's dust pall, churning brown-grey.
fn dust_pall(wp: vec2<f32>, time: f32) -> vec3<f32> {
    let dust = fbm(vec2<f32>(wp.x * 0.0008 + time * 0.02, wp.y * 0.002));
    return mix(vec3<f32>(0.09, 0.075, 0.06), vec3<f32>(0.2, 0.16, 0.12), dust);
}

// Falling snow in two layers, near and far. `scale`: world units its spacing goes by (see
// `weather_scale`); the flakes themselves keep their size on screen.
fn snow_at(wp: vec2<f32>, scale: f32, px: f32, time: f32, snowfall: f32) -> f32 {
    let near = vec2<f32>(sin(time * 0.5 + wp.y / (60.0 * scale)) * 6.0, time * 45.0) * scale;
    let far = vec2<f32>(sin(time * 0.3 + 2.0) * 4.0, time * 22.0) * scale;
    return specks(wp, 34.0 * scale, near, snowfall * 0.3, 1.6 * px, px, 5.5)
        + 0.6 * specks(wp, 21.0 * scale, far, snowfall * 0.25, 1.0 * px, px, 6.5);
}

// One layer of rain: thin streaks slanting with the wind. `cell`: spacing of the streaks' lanes
// and `len` their length, in the units of `p`; `pixel`: a screen pixel in those units.
fn rain_layer(p: vec2<f32>, pixel: f32, time: f32, cell: f32, len: f32, speed: f32, density: f32, salt: u32) -> f32 {
    // Falling, a drop drifts right (with the wind): it keeps to a slanted lane.
    let x = p.x + 0.3 * p.y;
    let lane = floor(x / cell);
    let r = cell_hash(vec2<f32>(lane, 0.0), salt);
    let along = p.y + time * speed * (0.85 + 0.3 * r) + r * 977.0;
    let period = len * 4.0;
    let drop = floor(along / period);
    let v = fract(along / period) * period;
    let on = select(0.0, 1.0, cell_hash(vec2<f32>(lane, drop), salt + 1u) < density);
    let centre = (0.3 + 0.4 * cell_hash(vec2<f32>(lane, drop), salt + 2u)) * cell;
    let across = 1.0 - smoothstep(0.35 * pixel, 0.9 * pixel, abs(x - lane * cell - centre));
    let streak = smoothstep(0.0, len * 0.3, v) * (1.0 - smoothstep(len * 0.7, len, v));
    return on * across * streak;
}

// Rain in two layers, near and far, spaced by `scale` (see `weather_scale`).
fn rain_at(wp: vec2<f32>, scale: f32, px: f32, time: f32, s: f32) -> f32 {
    let p = wp / scale;
    let pixel = px / scale;
    return rain_layer(p, pixel, time, 9.0, 26.0, 1300.0, 0.55 * s, 31u)
        + 0.6 * rain_layer(p, pixel, time, 5.0, 12.0, 800.0, 0.5 * s, 47u);
}

// A storm over the sky (`s`: its strength, 0..1): the sky turns grey, a dark cloud deck rolls
// in with the wind, rain falls from under it to the sea and splashes on the surface, and now
// and then lightning flickers in the clouds.
fn storm_sky(sky_in: vec3<f32>, wp: vec2<f32>, sea: f32, surface: f32, px: f32, time: f32, s: f32) -> vec3<f32> {
    var sky = sky_in;
    let top = bg.world.y;
    let day = clamp(bg.sun.x * 1.3, 0.0, 1.0);
    let overcast = mix(vec3<f32>(0.025, 0.03, 0.04), vec3<f32>(0.36, 0.38, 0.41), day);
    sky = mix(sky, overcast, s * 0.8);

    // Lightning: now and then a flicker lights up the clouds around a spot.
    let slot = floor(time / 1.7);
    let t = time - slot * 1.7;
    let strike = select(0.0, 1.0, hash21(vec2<f32>(slot, 3.7)) < 0.3 * s);
    let flicker = exp(-t * 6.0) * (0.5 + 0.5 * step(0.5, fract(t * 11.0)));
    let at = hash21(vec2<f32>(slot, 9.1)) * bg.world.x;
    let flash = strike * flicker * exp(-abs(wp.x - at) / 2500.0);
    sky += vec3<f32>(0.12, 0.13, 0.17) * flash * s;

    // The cloud deck: a lumpy base that comes down as the storm builds, billows over it.
    // (Worked out only near and above its lowest reach: it's costly.)
    let centre = top + 1300.0 - 600.0 * s;
    var under = 1.0;
    if wp.y > centre - 480.0 {
        let cp = vec2<f32>((wp.x - time * 50.0) * 0.0011, wp.y * 0.0016);
        let warp = fbm(cp * 0.6 + vec2<f32>(0.0, time * 0.008));
        let n = fbm(cp + vec2<f32>(warp * 1.6, 0.0));
        let above = wp.y - (centre + (n - 0.5) * 450.0);
        under = 1.0 - smoothstep(-250.0, 50.0, above);
        let billow = fbm(cp * 3.5 + vec2<f32>(time * 0.01, 0.0));
        // A ragged edge: lumps hanging below the base, and wisps torn off it.
        let edge = above + (billow - 0.5) * 320.0;
        let cover = smoothstep(-30.0, 40.0 + 6.0 * px, edge) * smoothstep(0.0, 0.35, s);
        if cover > 0.0 {
            // Dark, heavy undersides; the billows above catch what light gets through.
            let dark = mix(vec3<f32>(0.01, 0.011, 0.015), vec3<f32>(0.075, 0.08, 0.09), day);
            let light = mix(vec3<f32>(0.035, 0.038, 0.048), vec3<f32>(0.46, 0.47, 0.49), day);
            let lift = smoothstep(0.0, 500.0, edge);
            var cloud = mix(dark, light, clamp(lift * 0.55 + (billow - 0.35) * 0.9, 0.0, 1.0));
            // Shadowed folds between the billows.
            cloud *= 0.75 + 0.5 * fbm(cp * 8.0 - vec2<f32>(time * 0.02, 0.0));
            cloud += vec3<f32>(0.55, 0.6, 0.75) * flash * (0.4 + 0.6 * billow);
            sky = mix(sky, cloud, cover);
        }
    }

    // Rain, from under the clouds down to the sea.
    if wp.y > sea {
        let w = weather_scale(px);
        let rain = mix(rain_at(wp, w.x, px, time, s), rain_at(wp, 2.0 * w.x, px, time, s), w.y);
        let rain_col = mix(vec3<f32>(0.15, 0.16, 0.2), vec3<f32>(0.62, 0.66, 0.72), day);
        sky = mix(sky, rain_col, clamp(rain * under, 0.0, 1.0) * 0.45);

        // Splashes: little flicks up off the surface where drops land.
        let h = (wp.y - surface) / px;
        if h < 7.0 {
            let across = wp.x / (6.0 * w.x);
            let lane = floor(across);
            let phase = time * 2.3 + cell_hash(vec2<f32>(lane, 0.0), 61u);
            let life = fract(phase);
            let on = select(0.0, 1.0, cell_hash(vec2<f32>(lane, floor(phase)), 67u) < 0.45 * s);
            let tall = 6.0 * (1.0 - life / 0.2);
            let thin = 1.0 - smoothstep(0.3, 0.9, abs(fract(across) - 0.5) * 6.0 * w.x / px);
            let splash = on * step(life, 0.2) * thin * (1.0 - smoothstep(tall - 1.0, tall, h));
            sky = mix(sky, rain_col * 1.2, splash * 0.6);
        }
    }
    return sky;
}

// The sky at `wp`, above a sea whose level is `sea` and whose waves reach `surface` here: by season and time of day, with the
// sun, moon and stars, winter snow, impact dust and the tops of ice floes.
fn sky_color(wp: vec2<f32>, sea: f32, surface: f32, px: f32, time: f32) -> vec3<f32> {
    let year = bg.sky.x;
    let ice = bg.sky.y;
    let h = clamp((wp.y - sea) / 1200.0, 0.0, 1.0);
    // Each season has its own sky: fresh spring blue, deep summer blue, warm hazy autumn,
    // pale grey winter.
    let sw = season_weights(year);
    let horizon = vec3<f32>(0.44, 0.7, 0.78) * sw.x + vec3<f32>(0.38, 0.62, 0.86) * sw.y
        + vec3<f32>(0.66, 0.56, 0.44) * sw.z + vec3<f32>(0.66, 0.72, 0.78) * sw.w;
    let zenith = vec3<f32>(0.1, 0.38, 0.66) * sw.x + vec3<f32>(0.06, 0.22, 0.62) * sw.y
        + vec3<f32>(0.2, 0.26, 0.44) * sw.z + vec3<f32>(0.3, 0.38, 0.52) * sw.w;
    let sky_day = mix(horizon, zenith, h);
    let night_low = mix(vec3<f32>(0.02, 0.03, 0.07), vec3<f32>(0.025, 0.035, 0.08), sw.w);
    let sky_night = mix(night_low, vec3<f32>(0.005, 0.008, 0.02), h);
    // Without oxygen (and its ozone) the day sky is a hazy orange; lots of CO2 adds haze.
    let o2 = clamp(bg.air.x, 0.0, 1.5);
    let haze_day = mix(vec3<f32>(0.62, 0.42, 0.25), vec3<f32>(0.35, 0.34, 0.33), h);
    var day = mix(haze_day, sky_day, smoothstep(0.05, 0.6, o2));
    day = mix(day, vec3<f32>(0.5, 0.48, 0.42), clamp((bg.air.y - 1.5) * 0.25, 0.0, 0.5));
    var sky = mix(sky_night, day * 0.7, clamp(bg.sun.x * 1.3, 0.0, 1.0));

    // The sun and moon rise out of the sea at one point, arc across part of the sky and
    // set into the sea further along: the sun from 6:00 to 18:00 (higher in summer), the
    // moon through the night. They're in the world like everything else.
    let day_phase = bg.sun.z;
    let elevation = -cos(day_phase * TAU);
    let arc_height = bg.orbit.z * (0.85 + 0.15 * sin(year * TAU));
    let sun_u = fract(day_phase - 0.25 + 0.1) * 2.0 - 0.2;
    let sun_pos = vec2<f32>(
        bg.orbit.x + bg.orbit.y * (2.0 * sun_u - 1.0),
        sea + sin(sun_u * 3.14159265) * arc_height,
    );
    // Dawn and dusk: the low sky glows orange-pink, most around the sun.
    let twilight = 1.0 - smoothstep(0.0, 0.3, abs(elevation + 0.03));
    let near_sun = exp(-abs(wp.x - sun_pos.x) / 3000.0);
    let dusk = twilight * (1.0 - h) * (1.0 - h) * (0.35 + 0.65 * near_sun);
    sky = mix(sky, vec3<f32>(0.95, 0.45, 0.28) * 0.75, clamp(dusk, 0.0, 1.0) * 0.8);

    // Stars at night (hidden by impact dust).
    let winter = bg.effects.x;
    // Fixed in the world (they don't reshuffle on zoom), about a pixel across at any zoom.
    let star_cell = floor(wp / 60.0);
    let twinkle = 0.4 + 0.6 * cell_hash(star_cell, 91u);
    var star = specks(wp, 60.0, vec2<f32>(0.0), 0.12, 0.9 * px, px, 0.9) * twinkle
        * (1.0 - clamp(bg.sun.x * 3.0, 0.0, 1.0));

    if sun_u > -0.2 && sun_u < 1.2 {
        let r = 80.0;
        let d = length(wp - sun_pos);
        let low = 1.0 - smoothstep(0.0, 0.45, elevation);
        let disc_col = mix(vec3<f32>(2.2, 2.0, 1.6), vec3<f32>(2.2, 0.9, 0.4), low);
        let disc = 1.0 - smoothstep(r - px, r + px, d);
        sky += disc_col * 0.18 * exp(-d / (r * 2.2)) + vec3<f32>(1.0, 0.8, 0.5) * 0.06 * exp(-d / (r * 9.0));
        sky = mix(sky, disc_col, disc);
    }
    let moon_u = fract(day_phase - 0.75 + 0.1) * 2.0 - 0.2;
    if moon_u > -0.2 && moon_u < 1.2 {
        let r = 60.0;
        let moon_pos = vec2<f32>(
            bg.orbit.x + bg.orbit.y * (2.0 * moon_u - 1.0),
            sea + sin(moon_u * 3.14159265) * arc_height,
        );
        let q = wp - moon_pos;
        let d = length(q);
        let disc = 1.0 - smoothstep(r - px, r + px, d);
        // Phase: a shadow disc slides across (new moon at 0.5, full at 0 and 1).
        let shadow_pos = vec2<f32>((bg.sky.z - 0.5) * 4.0 * r, 0.0);
        let shadow = 1.0 - smoothstep(r - px, r + px, length(q - shadow_pos));
        let craters = 0.82 + 0.18 * value_noise(q / r * 3.0 + vec2<f32>(5.0, 1.0));
        let face = vec3<f32>(1.15, 1.2, 1.3) * craters;
        let lit = disc * (1.0 - shadow);
        let fullness = abs(bg.sky.z - 0.5) * 2.0;
        sky += vec3<f32>(0.25, 0.3, 0.4) * 0.12 * fullness * exp(-d / (r * 2.5));
        sky = mix(sky, sky * 0.6 + vec3<f32>(0.02, 0.025, 0.035), disc * shadow);
        sky = mix(sky, face, lit);
        star *= 1.0 - disc;
    }
    sky += vec3<f32>(star) * (1.0 - winter);

    // Winter: snow drifting down (only in winter, however much ice there is).
    let snowfall = bg.sky.w;
    if snowfall > 0.0 {
        let w = weather_scale(px);
        let snow = mix(snow_at(wp, w.x, px, time, snowfall), snow_at(wp, 2.0 * w.x, px, time, snowfall), w.y);
        sky += vec3<f32>(0.8, 0.83, 0.88) * snow * (0.3 + 0.7 * clamp(bg.sun.x * 2.0, 0.0, 1.0));
    }

    let storm = bg.air.z;
    if storm > 0.0 {
        sky = storm_sky(sky, wp, sea, surface, px, time, storm);
    }

    // Impact winter: a churning brown-grey dust pall.
    let pall = dust_pall(wp, time);
    sky = mix(sky, pall, clamp(winter * 1.4, 0.0, 0.95));

    // The tops of the ice floes, standing a little out of the water.
    let floe = ice_at(wp.x, ice, time, px);
    if floe.x > 0.0 {
        let y = wp.y - surface;
        let top = 0.15 * floe.y;
        let inside = (1.0 - smoothstep(top - px, top + px, y)) * floe.x;
        sky = mix(sky, ice_color(wp, y, floe.y, bg.sun.x), inside);
    }
    return sky;
}

// Land standing above the water, over what's behind it (the sky, or a wave). Only above the
// world's top: below it (when the sea has fallen) the terrain itself shows.
fn land_over(behind: vec3<f32>, wp: vec2<f32>, px: f32, time: f32) -> vec3<f32> {
    let size = bg.world.xy;
    let uv = vec2<f32>(wp.x / size.x, 1.0 - wp.y / size.y);
    var sky = behind;
    let winter = bg.effects.x;
    let pall = dust_pall(wp, time);
    let land_y = 1.0 - (wp.y - bg.land.x) / max(bg.land.y, 1.0);
    let has_land = bg.land.z > 0.5 && land_y > 0.0;
    // Past the sides of the world it's solid rock: the land at the edge carried on, or a low bank.
    let beyond = max(-wp.x, wp.x - size.x);
    if has_land || beyond > 0.0 {
        let land_uv = vec2<f32>(uv.x, land_y);
        let shore_uv = vec2<f32>(uv.x, 0.0);
        let to_rock = select(64.0, land_sdf_at(land_uv), has_land);
        // Right at the water it starts from the terrain's own edge, so the two meet exactly.
        let shore = (textureSampleLevel(terrain_tex, terrain_sampler, shore_uv, 0.0).r - 0.5) * 128.0;
        let up = smoothstep(0.0, 12.0, wp.y - size.y);
        let rough = edge_roughness(wp);
        var sdf = mix(shore, to_rock, up) + rough;
        // A little brighter by day than below the waterline; darker in storms and dust.
        var daylight = (0.55 + 0.55 * clamp(bg.sun.x, 0.0, 1.0)) * (1.0 - 0.5 * bg.air.z);
        let dust = clamp(winter * 1.2, 0.0, 0.9);
        let cave = mix(cave_at(terrain_tex, terrain_sampler, shore_uv, shore),
            textureSampleLevel(land_tex, land_sampler, land_uv, 0.0).g, up);
        // Its edge against the open air, roughened like the rock's.
        let soft = clamp(0.03 * px, 0.03, 0.4);
        var hollow = smoothstep(0.5 - soft, 0.5 + soft, cave + 0.02 * rough);
        if beyond > 0.0 {
            let high = wp.y - size.y;
            sdf = min(mix(sdf, -30.0, hollow), high - 40.0 * smoothstep(0.0, 150.0, beyond) + rough);
            hollow = 0.0;
            // (No seam where the rock below the waterline goes on up.)
            daylight = mix(daylight, mix(1.0, daylight, smoothstep(0.0, 200.0, high)), smoothstep(0.0, 200.0, beyond));
        }
        if hollow > 0.0 {
            let above = land_sdf_at(land_uv - vec2<f32>(0.0, 70.0 / bg.land.y));
            let wall = cave_wall(wp, px, to_rock, above) * daylight;
            sky = mix(sky, mix(wall, pall * 0.3, dust), hollow);
        }
        let inside = 1.0 - smoothstep(-px, px, sdf);
        if inside > 0.0 {
            let crest = smoothstep(-30.0, 0.0, sdf);
            let land = rock_albedo(wp, px) * daylight * (1.0 + 0.4 * crest);
            sky = mix(sky, mix(land, pall * 0.8, dust), inside);
        }
    }
    return sky;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let size = bg.world.xy;
    let time = bg.world.z;
    let px = bg.world.w;
    let wp = in.world_position.xy;
    let uv = vec2<f32>(wp.x / size.x, 1.0 - wp.y / size.y);
    // The water's surface: the top of the world, unless the sea has fallen.
    let sea = bg.orbit.w;
    // Waves lift it a little, never below its level.
    let surface = sea + wave_rise(wp.x, time, px);
    let depth = surface - wp.y;
    let beside = wp.x < 0.0 || wp.x > size.x;
    let outside = wp.x < 0.0 || wp.x > size.x || wp.y < 0.0 || wp.y > max(size.y, surface);
    // Where to look up what's in the water: in a wave, it's what's at the surface under it.
    let in_wave = wp.y > sea && wp.y <= surface;
    let water_uv = vec2<f32>(uv.x, select(uv.y, 1.0 - sea / size.y, in_wave));

    // Above the world: the sky, and the land standing above the sea.
    let ice = bg.sky.y;
    // (No waves beside the world, where it's rock.)
    if wp.y > select(max(size.y, surface), size.y, beside) {
        var sky = sky_color(wp, sea, surface, px, time);
        sky = land_over(sky, wp, px, time);
        return vec4<f32>(sky, 1.0);
    }

    // Above a fallen sea but inside the world: the world as usual (rock, caves, vents), with
    // air behind it instead of water, and none of the water's own looks.
    let in_air = wp.y > surface;
    let wet = select(1.0, 0.0, in_air);

    // Soften the simulated shadows horizontally with depth (light scatters in water).
    // (In the air a fallen sea has left, just enough to round off the shadows' edges.)
    let spread = select(clamp(depth * 0.12, 0.0, 260.0), 14.0, in_air) / size.x;
    var light = textureSample(light_tex, light_sampler, water_uv).r * 0.28;
    light += textureSample(light_tex, light_sampler, water_uv + vec2<f32>(spread, 0.0)).r * 0.2;
    light += textureSample(light_tex, light_sampler, water_uv - vec2<f32>(spread, 0.0)).r * 0.2;
    light += textureSample(light_tex, light_sampler, water_uv + vec2<f32>(spread * 2.2, 0.0)).r * 0.16;
    light += textureSample(light_tex, light_sampler, water_uv - vec2<f32>(spread * 2.2, 0.0)).r * 0.16;
    light = select(light, 0.0, outside);
    let lin = light * light;
    let fields = textureSample(fields_tex, fields_sampler, water_uv);
    let minerals = fields.r;
    let detritus = fields.g;
    let chem = textureSample(chem_tex, chem_sampler, water_uv);
    let oxygen = chem.r * 1.5;
    let nutrients = chem.g;
    let toxin = chem.b;

    // Water: deep navy to sunlit teal, following the simulated light (shadows included).
    // `lin` is irradiance relative to the brightest noon; perceived brightness is roughly log.
    let brightness = clamp(1.0 + log2(max(lin, 1e-4)) / 9.0, 0.0, 1.0);
    let deep = vec3<f32>(0.002, 0.005, 0.016);
    let mid = vec3<f32>(0.006, 0.04, 0.085);
    let shallow = vec3<f32>(0.04, 0.22, 0.30);
    var water = mix(deep, mid, smoothstep(0.0, 0.55, brightness));
    water = mix(water, shallow, smoothstep(0.55, 1.0, brightness));
    // Gentle darkening with depth even where light is similar, for a sense of scale.
    water *= mix(1.0, 0.6, clamp(depth / size.y, 0.0, 1.0));
    if in_air {
        // Rock above shades the air under it, as it does the water.
        let lit = clamp(lin / max(bg.sun.x, 1e-3), 0.0, 1.0);
        water = sky_color(wp, sea, surface, px, time) * mix(0.35, 1.0, lit);
    }

    // Caves (painted maps): the back wall of a hollow in the rock.
    let to_rock = sdf_at(uv);
    let ceiling_sdf = sdf_at(uv + vec2<f32>(0.0, -70.0 / size.y));
    let cave = cave_at(terrain_tex, terrain_sampler, uv, to_rock);
    if cave > 0.01 && !outside {
        var wall = cave_wall(wp, px, to_rock, ceiling_sdf);
        wall *= mix(1.0, 0.7, clamp(depth / size.y, 0.0, 1.0));
        // (A cave the sea has left: dry, so barely any of the open air's light gets in; its
        // wall runs right up to the rock, so the bright air doesn't show as a rim.)
        let hollow = smoothstep(0.0, select(1.0, 0.3, in_air), cave);
        water = mix(water, wall + water * select(0.15, 0.02, in_air), hollow);
    }

    // Soft god rays in the upper water.
    let ray_x = wp.x * 0.0016 + sin(wp.x * 0.0005 + time * 0.05) * 2.0 + depth * 0.0003;
    let rays = pow(0.5 + 0.5 * sin(ray_x + time * 0.12), 6.0) * 0.6
        + pow(0.5 + 0.5 * sin(ray_x * 1.7 - time * 0.09 + 1.3), 8.0) * 0.4;
    // (Hidden by storm clouds.)
    water += vec3<f32>(0.035, 0.07, 0.065) * rays * lin * exp(-max(depth, 0.0) / 350.0) * wet
        * (1.0 - 0.85 * bg.air.z);

    // Surface shimmer.
    let surf = exp(-max(depth, 0.0) / (6.0 * px + 4.0)) * wet;
    water += vec3<f32>(0.4, 0.6, 0.6) * surf * (0.3 + 0.7 * bg.sun.x);

    // Minerals glow faintly cyan; detritus as drifting marine snow.
    water += vec3<f32>(0.0, 0.16, 0.2) * minerals * wet;
    water += vec3<f32>(0.03, 0.025, 0.015) * detritus * wet;
    // Flakes: one jittered speck per 12-unit cell, sinking slowly; faded out when too small to see.
    let snow_cell = 12.0;
    let sp = vec2<f32>(wp.x, wp.y + time * 5.0) / snow_cell;
    let sc = floor(sp);
    let jitter = vec2<f32>(hash21(sc), hash21(sc + 31.7));
    let flake_r = max(0.9, 0.8 * px) / snow_cell;
    let fd = length(sp - sc - jitter);
    let flake = (1.0 - smoothstep(flake_r * 0.5, flake_r, fd)) * step(hash21(sc + 7.3), detritus * 0.8)
        * (1.0 - smoothstep(1.5, 4.0, px));
    water += vec3<f32>(0.22, 0.2, 0.16) * flake * wet;

    // Dead zones (almost no oxygen) turn the water murky purple-brown; blooms of toxin
    // redden it (red tides).
    let anoxic = (1.0 - smoothstep(0.05, 0.3, oxygen)) * select(1.0, 0.0, outside) * wet;
    let murk = 0.8 + 0.2 * fbm(wp * 0.01 + vec2<f32>(time * 0.01, 0.0));
    water = mix(water, vec3<f32>(0.035, 0.015, 0.03) * murk + water * 0.3, anoxic * 0.7);
    water += vec3<f32>(0.25, 0.02, 0.02) * toxin * wet * (0.7 + 0.3 * fbm(wp * 0.02 - vec2<f32>(0.0, time * 0.05)));
    // What's dissolved in the water, visible when zoomed in: each chemical has its own look.
    let near = 1.0 - smoothstep(1.5, 5.0, px);
    let o2_rich = smoothstep(0.95, 1.3, oxygen);
    // Oxygen-rich water is a little clearer, and fizzes with rising bubbles when supersaturated.
    water += vec3<f32>(0.0, 0.015, 0.025) * o2_rich * select(1.0, 0.0, outside) * wet;
    if near > 0.0 && !outside && !in_air {
        let wobble = vec2<f32>(sin(wp.y * 0.05 + time) * 3.0, 0.0);
        let bubbles = specks(wp + wobble, 9.0, vec2<f32>(0.0, -time * 18.0), o2_rich * 0.4, 1.1, px, 3.1);
        let rim = specks(wp + wobble, 9.0, vec2<f32>(0.0, -time * 18.0), o2_rich * 0.4, 0.6, px, 3.1);
        water += vec3<f32>(0.45, 0.6, 0.65) * (bubbles - rim * 0.6) * near;
        // Minerals: cyan sparks that twinkle.
        let spark = specks(wp, 14.0, vec2<f32>(sin(time * 0.3) * 4.0, -time * 2.0), minerals * 0.7, 0.9, px, 7.7);
        let twinkle = 0.5 + 0.5 * sin(time * 5.0 + hash21(floor(wp / 14.0)) * 30.0);
        water += vec3<f32>(0.3, 1.3, 1.6) * spark * twinkle * near;
        // Nutrients: pale green motes drifting in the light.
        let motes = specks(wp, 17.0, vec2<f32>(time * 1.5, -time * 0.8), nutrients * 0.35, 0.8, px, 12.9);
        water += vec3<f32>(0.25, 0.7, 0.2) * motes * (0.25 + 0.75 * brightness) * near;
        // Toxin: red specks swirling.
        let swirl = vec2<f32>(sin(wp.y * 0.02 + time * 0.7), cos(wp.x * 0.02 + time * 0.6)) * 6.0;
        let poison = specks(wp + swirl, 11.0, vec2<f32>(0.0, 0.0), toxin * 0.9, 1.0, px, 21.3);
        water += vec3<f32>(1.3, 0.15, 0.08) * poison * near;
        // Dead zones: dark silt hanging in the water.
        let silt = specks(wp, 13.0, vec2<f32>(time * 0.5, -time * 0.3), anoxic * 0.45, 1.2, px, 33.3);
        water = mix(water, vec3<f32>(0.02, 0.01, 0.015), silt * 0.8 * near);
    }
    // Nutrient-rich sunlit water is faintly greener.
    water += vec3<f32>(0.0, 0.02, 0.004) * nutrients * brightness * select(1.0, 0.0, outside) * wet;

    // Vents: hydrothermal chimneys ("black smokers") of the same rock as the seafloor, with
    // a steady plume of smoke rising out and a hot glow at each mouth. Each vent picks one
    // of four layouts from its position: a tall chimney, a twin, a chimney with
    // three spires, or a squat cone. The outlets are only looks; the vent works the same either way. Stacks
    // reach down to the first rock below the vent and a little into it (`root`), no further.
    let vent_count = u32(bg.sun.w);
    var vent_glow = vec3<f32>(0.0);
    for (var i = 0u; i < min(vent_count, MAX_VENTS); i++) {
        let v = bg.vents[i];
        let strength = v.z;
        let root = v.w;
        let q0 = wp - v.xy;
        // A warm halo in the water. It reaches well below the stack, onto floor that drops
        // away under it, so it's worked out before the stack's bounds cut things short.
        let halo_d = length(q0 - vec2<f32>(0.0, 26.0));
        if halo_d < 900.0 {
            let halo = vec3<f32>(0.06, 0.02, 0.007) * exp(-halo_d / 90.0) * strength;
            water += halo;
            vent_glow += halo;
        }
        if abs(q0.x) > 700.0 || q0.y < -root - 20.0 || q0.y > 900.0 {
            continue;
        }
        let seed = hash21(floor(v.xy));
        let variant = u32(cell_hash(floor(v.xy / 7.0), 4242u) * 4.0);
        let aa = max(px, 0.4);
        let flicker = 0.8 + 0.2 * value_noise(vec2<f32>(time * 3.0, seed * 40.0));
        let outlets = vent_outlets(variant);

        // Smoke from every outlet, merged into one plume.
        let current = (fract(seed * 9.13) - 0.5) * 2.0;
        let roof = bg.vent_ceilings[i];
        let ceiling = roof.x;
        var density = 0.0;
        var height = 0.0;
        var across = 0.0;
        var lit = 0.0;
        for (var k = 0u; k < 3u; k++) {
            let o = outlets[k];
            if o.z <= 0.0 {
                continue;
            }
            let mouth = vec2<f32>(o.x, o.y);
            let plume = smoke_plume(q0 - mouth, o.z, strength, current,
                vec3<f32>(roof.x - o.y, roof.y + o.x, roof.z - o.x), time, seed + f32(k) * 0.37);
            density += plume.density;
            height += plume.height * plume.density;
            across += abs(plume.across) * plume.density;
            lit += plume.lit * plume.density;
        }
        if density > 1e-3 {
            height /= density;
            across /= density;
            lit /= density;
            let cover = 1.0 - exp(-2.2 * density);
            // Sulfide-black where it's thick and fresh; thin edges and older smoke pale to a
            // brownish grey, lit a little from above and tinted by the water it's mixing into.
            let thin = smoothstep(0.2, 1.0, across) * 0.6 + smoothstep(0.3, 1.6, height) * 0.4;
            var smoke = mix(vec3<f32>(0.012, 0.010, 0.009), vec3<f32>(0.075, 0.068, 0.062), thin);
            smoke += vec3<f32>(0.10, 0.11, 0.11) * (0.15 + lin) * thin * 0.35;
            // Billows: tops catch the light, undersides sit in their own shadow.
            smoke *= 1.0 + 0.45 * lit;
            smoke = mix(smoke, water * 0.8 + vec3<f32>(0.012, 0.012, 0.01), smoothstep(0.6, 2.0, height) * 0.5);
            // Glowing faintly from the hot mouth below.
            let low = exp(-max(q0.y - 30.0, 0.0) / 22.0);
            smoke += vec3<f32>(0.35, 0.12, 0.03) * low * strength * flicker * 0.5;
            water = mix(water, smoke, cover * (0.97 - 0.4 * smoothstep(0.8, 2.2, height)));
        }

        // Bubbles streaming up from each mouth, faster than the smoke (not in air).
        if px < 4.0 && !in_air {
            for (var k = 0u; k < 3u; k++) {
                let o = outlets[k];
                if o.z <= 0.0 {
                    continue;
                }
                let mouth = vec2<f32>(o.x, o.y);
                for (var b = 0; b < 6; b++) {
                    let fb = f32(b);
                    let sk = seed * 7.0 + f32(k) * 3.1 + fb * 1.37;
                    let age = fract(time / 4.0 + fb / 6.0 + fract(sk));
                    let cyc = floor(time / 4.0 + fb / 6.0 + fract(sk));
                    let jb = hash21(vec2<f32>(fb + cyc * 7.0, sk));
                    let c = mouth + vec2<f32>(
                        (jb - 0.5) * 10.0 * o.z + sin(age * 18.0 + jb * 6.28) * 3.0,
                        age * (150.0 + 80.0 * jb),
                    );
                    let br = (1.2 + 1.6 * jb) * (0.6 + 0.4 * o.z);
                    let d = length(wp - v.xy - c);
                    // Popping out of sight as they reach rock overhead.
                    let fade = (1.0 - smoothstep(0.7, 1.0, age)) * smoothstep(0.0, 0.05, age) * strength
                        * (1.0 - smoothstep(ceiling - 12.0, ceiling - 4.0, c.y));
                    let body = 1.0 - smoothstep(br - aa, br + aa, d);
                    let rim = smoothstep(br * 0.55 - aa, br * 0.55 + aa, d) * body;
                    let glint = 1.0 - smoothstep(br * 0.25, br * 0.25 + aa, length(wp - v.xy - c - vec2<f32>(-br * 0.35, br * 0.35)));
                    water = mix(water, vec3<f32>(0.35, 0.5, 0.55), rim * fade * 0.7);
                    water += vec3<f32>(0.4, 0.5, 0.5) * glint * body * fade * 0.6;
                }
            }
        }

        // The ground's own rock (same as the terrain below), for the stacks to be made of.
        let rn = fbm(wp * 0.006) * 0.55 + fbm(wp * 0.03) * 0.3 + value_noise(wp * 0.15) * 0.15;
        // (Worked out only where a stack is drawn: it's costly.)
        let stone_fog = mix(1.0, 0.5, clamp(depth / size.y, 0.0, 1.0));

        // Clustered outlets: one chimney with three spires side by side. The middle spire is
        // the tallest, the right the lowest; a shallow notch splits the left and middle, a deeper
        // one the middle and right. The left side slopes gently down to a wide base, the right
        // drops almost straight.
        if variant == 2u {
            let y = q0.y;
            let wob = (value_noise(vec2<f32>(y * 0.09, seed * 60.0)) - 0.5) * 3.0;
            // Sides: straight lines from the spires' outer edges down to the base (and on into
            // the rock).
            let left = mix(-27.0, -41.0, clamp((46.0 - y) / 91.0, 0.0, 1.6)) + wob;
            let right = mix(26.0, 35.0, clamp((30.0 - y) / 80.0, 0.0, 1.6)) - wob;
            // The top: each spire a column with a rounded cap, joined by the notches' floors
            // (only between the outer spires: outside them the sloping sides rise straight to
            // the outer spires' caps).
            let lo = outlets[0];
            let hi = outlets[2];
            var top = -1e3;
            if q0.x > lo.x && q0.x < hi.x {
                let past = smoothstep(-3.0, 3.0, q0.x - 11.0);
                top = mix(22.0, -2.0, past);
            }
            for (var k = 0u; k < 3u; k++) {
                let o = outlets[k];
                let hw = 7.5 * select(1.0, 1.1, k == 1u);
                let u = (q0.x - o.x) / hw;
                // Steep walls on the sides that face another spire; the outer sides round off
                // into the sloping flanks.
                let outer = (k == 0u && u < 0.0) || (k == 2u && u > 0.0);
                let wall = select(120.0 * max(abs(u) - 1.0, 0.0), 0.0, outer);
                top = max(top, o.y - 4.0 * u * u * u * u - wall);
            }
            top += (value_noise(vec2<f32>(q0.x * 0.15, seed * 70.0)) - 0.5) * 2.0;
            // The base ends a little below the vent (buried in its floor), so it never shows
            // through open water or caves underneath.
            let d = max(max(max(left - q0.x, q0.x - right), y - top), -root - y);
            let fill = 1.0 - smoothstep(-aa, aa, d);
            var heat = 0.0;
            for (var k = 0u; k < 3u; k++) {
                let o = outlets[k];
                heat += exp(-length(q0 - vec2<f32>(o.x, o.y)) / (9.0 * o.z));
            }
            if fill > 0.0 {
                // Rounded across the whole body; each spire rounds off on its own up top.
                var across = (q0.x - 0.5 * (left + right)) / (0.5 * (right - left));
                for (var k = 0u; k < 3u; k++) {
                    let o = outlets[k];
                    let hw = 7.5 * select(1.0, 1.1, k == 1u);
                    let spire = smoothstep(top - 30.0, top - 8.0, y) * (1.0 - smoothstep(hw, hw * 1.6, abs(q0.x - o.x)));
                    across = mix(across, (q0.x - o.x) / hw, spire);
                }
                let stone = rock_albedo(wp, px) * stone_fog;
                // (Ledges run level across the whole body: measured down from its tallest spire.)
                var col = chimney_color(wp, across, outlets[1].y - y, stone, min(heat, 1.0) * strength,
                    seed, flicker, time, lin, px);
                // Darkening right at the outline, so the spires read apart.
                col *= 0.7 + 0.3 * clamp(-d / 3.0, 0.0, 1.0);
                water = mix(water, col, fill);
            }
        }

        // The stacks: tapering up to their mouths, lumpy, leaning a little.
        for (var k = 0u; k < 3u; k++) {
            let o = outlets[k];
            if o.z <= 0.0 {
                continue;
            }
            let mouth = vec2<f32>(o.x, o.y);
            let q = q0 - mouth;
            let below = max(-q.y, 0.0);
            let sk = seed + f32(k) * 0.37;
            let lean = sin(below * 0.02 + sk * 6.28) * 2.5 + below * (fract(sk * 7.3) - 0.5) * 0.06;
            // Lumpy, with the lips of its growth ledges sticking out a little.
            let lip = chimney_ledges(below, 0.0, 1.0, sk).x;
            let lumps = 1.0 + 0.3 * (value_noise(vec2<f32>(below * 0.09, sk * 50.0)) - 0.5)
                + 0.15 * (value_noise(vec2<f32>(below * 0.3, sk * 90.0)) - 0.5) + 0.07 * lip;
            // Squat cones flare quickly; chimneys taper over a long stack.
            let flare = select(160.0, 45.0, variant == 3u);
            let half_w = (5.0 + 14.0 * pow(min(below / flare, 1.0), 0.8)) * o.z * lumps;
            let side = abs(q.x - lean);
            // (The cluster's stacks are drawn above, as one branching chimney.)
            let stack = (1.0 - smoothstep(half_w - aa, half_w + aa, side)) * (1.0 - smoothstep(-aa, aa, q.y))
                * smoothstep(-root - aa, -root + aa, q0.y)
                * select(1.0, 0.0, variant == 2u);
            if stack > 0.0 {
                let heat = exp(-below / (14.0 * o.z)) * strength;
                let stone = rock_albedo(wp, px) * stone_fog;
                let col = chimney_color(wp, (q.x - lean) / max(half_w, 1e-3), below, stone, heat,
                    sk, flicker, time, lin, px);
                water = mix(water, col, stack);
            }
            // The mouth: a small, bright, flickering glow.
            let core_r = (3.0 + 2.0 * strength) * o.z;
            let glow = vec3<f32>(2.4, 0.85, 0.2) * exp(-dot(q, q) / (2.0 * core_r * core_r)) * flicker * strength;
            water += glow;
            vent_glow += glow;
        }
    }

    // Impact winter: dusty haze near the surface.
    let winter = bg.effects.x;
    water = mix(water, vec3<f32>(0.08, 0.07, 0.055), winter * 0.6 * exp(-max(depth, 0.0) / 900.0) * wet);

    // Visible events: upwellings and moving rock walls.
    var wall_glow = vec3<f32>(0.0);
    let event_count = u32(bg.effects.y);
    for (var i = 0u; i < min(event_count, 8u); i++) {
        let e = bg.events[i];
        let kind = u32(e.z + 0.5);
        let dx = wp.x - e.x;
        let half_w = e.y * 0.5;
        if kind == 1u {
            // Upwelling: a column of cold, mineral-rich water with streaks rising to the surface
            // (in open water: hidden behind cave walls).
            let across = 1.0 - smoothstep(half_w * 0.6, half_w, abs(dx));
            let strength = e.w * across * smoothstep(1800.0, 300.0, depth) * (1.0 - smoothstep(0.0, 1.0, cave)) * wet;
            let streak = pow(0.5 + 0.5 * sin(dx * 0.03 + fbm(vec2<f32>(dx * 0.004, wp.y * 0.003 - time * 0.4)) * 6.0), 6.0);
            // Round bubbles rising and wobbling, in two sizes (bigger ones rise faster), fixed in
            // the water so they don't reshuffle on zoom; only drawn close enough to see.
            var bubble = 0.0;
            let near_up = 1.0 - smoothstep(1.5, 5.0, px);
            if near_up > 0.0 {
                let wob = vec2<f32>(sin(wp.y * 0.04 + time * 1.3 + dx * 0.01) * 4.0, 0.0);
                let big = specks(wp + wob, 26.0, vec2<f32>(0.0, -time * 34.0), 0.18, 2.4, px, 41.7);
                let big_rim = specks(wp + wob, 26.0, vec2<f32>(0.0, -time * 34.0), 0.18, 1.5, px, 41.7);
                let small = specks(wp + wob * 0.6, 13.0, vec2<f32>(0.0, -time * 22.0), 0.15, 1.2, px, 57.3);
                bubble = ((big - big_rim * 0.6) + small * 0.8) * near_up;
            }
            water += (vec3<f32>(0.02, 0.12, 0.16) + vec3<f32>(0.05, 0.2, 0.22) * streak + vec3<f32>(0.45, 0.65, 0.68) * bubble) * strength;
        } else if kind == 2u && e.w < 0.0 {
            // A wall on the move: glowing cracks along it and a dust cloud at its top.
            let top = -e.w;
            let near = 1.0 - smoothstep(half_w, half_w + 120.0, abs(dx));
            let dust_cloud = exp(-pow((wp.y - top) / 120.0, 2.0)) * (1.0 - smoothstep(half_w, half_w + 300.0, abs(dx)));
            let churn = fbm(vec2<f32>(wp.x * 0.01, wp.y * 0.01 - time * 0.5));
            water = mix(water, vec3<f32>(0.18, 0.15, 0.11), dust_cloud * churn * 0.8);
            wall_glow += vec3<f32>(1.6, 0.5, 0.12) * near * step(wp.y, top) * pow(fbm(vec2<f32>(wp.x * 0.05, wp.y * 0.02)), 4.0) * 1.0;
        }
    }

    // Rock.
    // (The world is walled in by it: everything past its sides is rock.)
    let open = sdf_at(uv);
    let to_side = min(wp.x, size.x - wp.x);
    let sdf = min(open, to_side) + edge_roughness(wp);
    let texel = 1.0 / vec2<f32>(textureDimensions(terrain_tex));
    let gx = sdf_at(uv + vec2<f32>(texel.x, 0.0)) - sdf_at(uv - vec2<f32>(texel.x, 0.0));
    let gy = sdf_at(uv - vec2<f32>(0.0, texel.y)) - sdf_at(uv + vec2<f32>(0.0, texel.y));
    var normal = normalize(vec2<f32>(gx, gy) + vec2<f32>(0.0, 1e-4));
    if to_side < open {
        normal = vec2<f32>(select(-1.0, 1.0, wp.x < 0.5 * size.x), 0.0);
    }
    // (Only worked out where there's rock to show: it's costly.)
    var rock = vec3<f32>(0.0);
    if sdf < px || outside {
        rock = rock_albedo(wp, px);
    }
    // Rim lit from above by the local light, plus sediment on upward faces.
    let rim = smoothstep(-18.0, 0.0, sdf);
    let up = max(normal.y, 0.0);
    rock += vec3<f32>(0.22, 0.28, 0.27) * rim * up * (0.06 + lin * 1.1);
    rock = mix(rock, vec3<f32>(0.15, 0.115, 0.07), rim * up * clamp(detritus * 2.0 + 0.2, 0.0, 0.85));
    rock += vent_glow * 0.5 * rim;
    rock += wall_glow * smoothstep(-80.0, 0.0, sdf);
    // Depth fog on rock.
    rock *= mix(1.0, 0.5, clamp(depth / size.y, 0.0, 1.0));

    // Sediment: marine snow piles up on the floor as a soft brown carpet.
    let carpet = (1.0 - smoothstep(0.0, 10.0 + 25.0 * detritus, sdf)) * up * clamp(detritus * 3.0, 0.0, 1.0);
    let fluff = 0.7 + 0.3 * value_noise(wp * 0.3);
    water = mix(water, vec3<f32>(0.16, 0.12, 0.08) * fluff * (0.4 + lin), carpet * 0.8);

    // Chemistry map (key M): oxygen, nutrients or toxin laid over the water.
    let map_mode = u32(bg.effects.z + 0.5);
    if map_mode != 0u && !outside && !in_air {
        var map_col = vec3<f32>(0.0);
        if map_mode == 1u {
            let o = clamp(oxygen, 0.0, 1.5) / 1.5;
            map_col = mix(vec3<f32>(0.45, 0.05, 0.4), vec3<f32>(0.1, 0.35, 0.95), smoothstep(0.0, 0.6, o));
            map_col = mix(map_col, vec3<f32>(0.6, 0.95, 1.0), smoothstep(0.66, 1.0, o));
        } else if map_mode == 2u {
            let c = chem.a; // CO2, 0..2 scaled to 0..1
            map_col = mix(vec3<f32>(0.05, 0.1, 0.3), vec3<f32>(0.95, 0.75, 0.2), c);
        } else if map_mode == 3u {
            map_col = mix(vec3<f32>(0.03, 0.03, 0.05), vec3<f32>(0.3, 1.0, 0.25), nutrients);
        } else if map_mode == 4u {
            map_col = mix(vec3<f32>(0.03, 0.03, 0.05), vec3<f32>(0.2, 0.95, 1.1), minerals);
        } else {
            map_col = mix(vec3<f32>(0.03, 0.03, 0.05), vec3<f32>(1.0, 0.15, 0.1), toxin);
        }
        water = mix(water, map_col * 0.6, 0.75);
    }

    // Ice floes on the surface (winter): most of each floe sits below the waterline.
    let floe = ice_at(wp.x, ice, time, px);
    if floe.x > 0.0 && !outside && !in_air {
        let below = 0.85 * floe.y;
        let inside = (1.0 - smoothstep(below - px, below + px, depth)) * floe.x;
        water = mix(water, ice_color(wp, -depth, floe.y, bg.sun.x), inside);
    }

    // Smooth the edge of the waves against the air (in caves it's too dark to need it).
    if depth < px && !in_air && !outside && cave < 0.01 {
        let air = sky_color(wp, sea, surface, px, time);
        water = mix(air, water, clamp(depth / px, 0.0, 1.0));
    }

    let edge = smoothstep(-px, px, sdf);
    var col = mix(rock, water, edge);
    if wp.y > size.y && bg.land.z > 0.5 {
        // A wave above the world's top: the land there stands in front of it.
        col = land_over(water, wp, px, time);
    }
    if wp.y < 0.0 {
        col = mix(rock * 0.35, vec3<f32>(0.01, 0.012, 0.02), 0.6);
    }
    // Never negative: bloom smears negative values into blocky artifacts.
    return vec4<f32>(max(col, vec3<f32>(0.0)), 1.0);
}
