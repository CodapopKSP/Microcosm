//! Decoded traits (phenotype) of a genome. Computed once at birth.
//!
//! Body parts (P chromosome) are laid out once here and summed into plain numbers
//! (thrust, grip, sense radius, …), so the per-tick simulation never looks at parts.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::genome::{Genome, drive, gene};
use crate::modifiers::{self, Modifier};
use crate::parts::{self, BodyShape, Instance, PartKind, PartSizes};

/// The mouth's radius, × the head's half-width.
pub const MOUTH_WIDTH: f32 = 0.85;
/// Most tentacle grasps the simulation tracks (the widest ones win).
pub const MAX_GRASPS: usize = 8;

/// Most lures of one body that others notice (the biggest ones win).
pub const MAX_LURES: usize = 6;

/// A body-local circle where a part works: a tentacle's grasp around its base. In body radii
/// (0,0 = body center, +x = forward).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    /// How strong the part is there, 0..1 (tentacle pull).
    pub strength: f32,
    /// Index of the part instance in the body layout (to draw the tentacle that's holding).
    pub part: u8,
}

/// The traits only some organisms use, or only now and then: at births, in fights, for tentacles
/// and legs, inside hosts, and for drawing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TraitDetails {
    /// Radius at full term (the most it grows to), and as an adult carrying no young.
    pub full_radius: f32,
    pub adult_radius: f32,
    /// Body shape: 0..1 elongation and 1..6 segments.
    pub elongation: f32,
    pub segments: u8,
    /// Number of part instances on the body (after symmetry and repetition).
    pub part_count: u8,
    /// Damage blocked by shell plates, 0..1, averaged over all sides.
    pub armor: f32,
    /// Damage reflected onto attackers by spines, 0..1, averaged over all sides.
    pub spikes: f32,
    /// Armor and spikes by side: front, left (+y), back, right (−y). Plates and spines guard
    /// the side they're on; see [`Traits::defense_toward`].
    pub armor_sides: [f32; 4],
    pub spikes_sides: [f32; 4],
    /// Photosynthesis after the generalist penalty (the simulation goes by `pigment`).
    pub photo: f32,
    /// Walking speed multiplier in eight body-relative directions (as [`Traits::swim_dirs`]).
    pub crawl_dirs: [f32; 8],
    /// Body-relative direction its holdfasts point (the side it latches on with).
    pub anchor_dir: f32,
    /// Newborn mass, and as a fraction of the full-term mass.
    pub child_mass: f32,
    pub birth_fraction: f32,
    pub brood: u32,
    /// How full a newborn's energy store is (0..1), paid by the parent.
    pub newborn_energy: f32,
    /// Eyes and antennae on the body (for descriptions; see the two sense ranges).
    pub eye_count: u8,
    pub antenna_count: u8,
    /// What each tentacle can grasp: a circle around its base. Each holds one thing at a time
    /// and pulls it toward the mouth with its own strength.
    pub grasps: [Zone; MAX_GRASPS],
    /// The bulb of each lure, as (x, y, radius) in body radii: others take it for a creature of
    /// that size. (Worked out again on loading.)
    #[serde(skip)]
    pub decoys: Vec<Vec3>,
    /// Symbiosis, 0..1 each: surviving being swallowed whole; living inside a host, the share
    /// of what it makes that it gives the host, and how hard it draws on the host's stores;
    /// as a host, how fast it digests what lives inside it.
    pub resist_digestion: f32,
    pub share: f32,
    pub take: f32,
    pub digest: f32,
    /// Display color, sRGB 0..1.
    pub color: [f32; 3],
    /// The colour of its parts (and how far round the wheel that is from its body's, 0-1).
    pub part_color: [f32; 3],
    pub parts_apart: f32,
    /// How often it mates rather than budding alone, 0-1.
    pub sex: f32,
    pub saturation: u8,
    pub pattern: u8,
    /// Its behaviour modifiers, by slot (see `modifiers.rs`).
    pub modifiers: [Option<Modifier>; modifiers::SLOTS],
    /// Whether any of them changes the size of a part it has.
    pub remodels: bool,
}

impl std::ops::Deref for Traits {
    type Target = TraitDetails;

    #[inline]
    fn deref(&self) -> &TraitDetails {
        &self.details
    }
}

impl std::ops::DerefMut for Traits {
    #[inline]
    fn deref_mut(&mut self) -> &mut TraitDetails {
        &mut self.details
    }
}

/// Those here are read for most organisms every tick; the rest are in [`TraitDetails`], so that
/// going through all the organisms stays quick.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Traits {
    /// What's rarely needed (see [`TraitDetails`]). Its fields read as if they were here:
    /// `t.color`, `t.grasps`.
    pub details: Box<TraitDetails>,

    /// Mass at full term: the most it grows to, just before it gives birth.
    pub full_mass: f32,
    /// Mass once grown up. What it gains beyond this becomes its young.
    pub adult_mass: f32,

    /// The mouth: its center's distance ahead of the body center, and its radius (body radii).
    /// Food is eaten only at the mouth, or wherever tentacles reach.
    pub mouth_offset: f32,
    pub mouth_radius: f32,
    /// Bite strength (jaws), 0..1.
    pub jaws: f32,
    /// −1 (sinks) .. +1 (floats), after the weight of parts.
    pub buoyancy: f32,
    /// Energy storage per unit of mass.
    pub reserve_factor: f32,
    /// Seconds.
    pub lifespan: f32,

    /// The other diet capabilities, after the generalist penalty.
    pub chemo: f32,
    pub scavenge: f32,
    pub hunt: f32,

    /// Fraction of max HP regenerated per second.
    pub regen: f32,
    /// Max HP per unit of mass.
    pub hp_factor: f32,

    /// Swimming strength 0..1 in the best direction (thrust against drag).
    pub swim: f32,
    /// Max swimming speed multiplier in the best direction; × √radius for units/s.
    pub speed_coeff: f32,
    /// Swimming speed multiplier in eight body-relative directions (0 = forward, then every
    /// 45° counterclockwise). Organs only enable movement along (flagella, flukes) or across
    /// (fins, cilia) the way they face.
    pub swim_dirs: [f32; 8],
    /// Best walking speed multiplier on rock and seafloor (legs); × √radius for units/s.
    pub crawl_coeff: f32,
    /// Body-relative direction it moves best in (0 = forward). It turns so that this points
    /// where it wants to go.
    pub move_axis: f32,
    /// Fraction of the current resisted while touching rock (legs, tentacles, holdfasts).
    pub grip: f32,
    /// Holdfast strength: > 0 means it anchors when it touches rock.
    pub anchor: f32,
    /// Drag of the body and its parts (multiplies the cost of swimming).
    pub drag: f32,
    /// Radians per second while swimming (0 = no organ to turn with).
    pub turn_rate: f32,
    /// Radians per second while walking on rock (legs).
    pub walk_turn: f32,
    pub restlessness: f32,

    /// Signed drive weights (see `genome::drive`).
    pub drives: [f32; drive::COUNT],
    /// Has behaviour modifiers that may change those (or the restlessness).
    pub modified: bool,

    /// Reserve fullness required to reproduce.
    pub repro_threshold: f32,

    /// How far it sees, in body radii, the same in every direction: light, other bodies and
    /// carcasses. Eyes widen it.
    pub sight_radii: f32,
    /// How far it smells and feels the water, in body radii, the same in every direction:
    /// minerals, oxygen, detritus and temperature. Antennae widen it.
    pub smell_radii: f32,

    pub grasp_count: u8,
    /// Extra marine-snow sweep from cilia and tentacles (multiplier − 1).
    pub filter: f32,
    /// Width that catches light, as a multiple of the body's (fronds).
    pub light_span: f32,
    /// Surface that takes up nutrients, as a multiple of the body's (fronds).
    pub uptake_area: f32,
    /// How brightly its lures glow, 0..1 (only for show: what others go by is `decoys`).
    pub lure: f32,
    /// Cost of building body mass relative to a body without parts (parts weigh something).
    pub build_factor: f32,

    /// Chemistry. Aerobic respiration capacity 0..1 (the rest must be fermented).
    pub aerobic: f32,
    /// Fermentation capacity 0..1.
    pub ferment: f32,
    /// Share of photosynthesis that is oxygen-producing (the rest is sulfur-based).
    pub oxygenic: f32,
    /// Nutrient uptake from the water, 0..1.
    pub uptake: f32,
    /// Nitrogen fixation, 0..1.
    pub fixation: f32,
    /// Toxin production, 0..1.
    pub toxin: f32,
    /// Resistance to toxins, 0..1 (fraction of damage avoided).
    pub resistance: f32,

    /// °C.
    pub temp_pref: f32,
    pub temp_tol: f32,

    /// Basal metabolism multiplier: 1 + Σ upkeep.
    pub upkeep: f32,
    /// Light absorptance of the body (0..1).
    pub absorptance: f32,
    /// Part of the absorptance due to photosynthetic pigment.
    pub pigment: f32,

    /// Color hue gene: also the signature of its toxin.
    pub hue: u8,
}

/// Diet capabilities with the generalist penalty (docs/DESIGN.md §2): each diet is
/// weakened in proportion to the investment in the others, `c_i = x_i (1 − k Σ_{j≠i} x_j)`.
/// Entry into a new diet is linear (gentle), while true generalists lose overall.
pub fn diet_capabilities(genes: [f32; 4], penalty: f32) -> [f32; 4] {
    let total: f32 = genes.iter().sum();
    genes.map(|x| (x * (1.0 - penalty * (total - x))).max(0.0))
}

/// Effective feeding capabilities `[photo, chemo, scavenge, hunt]` from the diet genes (the
/// same as `Traits::decode`, without decoding everything else).
pub fn diet(genome: &Genome, config: &Config) -> [f32; 4] {
    let gc = &config.genes;
    let genes = [gene::PHOTO, gene::CHEMO, gene::SCAVENGE, gene::HUNT].map(|i| genome.frac(i));
    let mut caps = diet_capabilities(genes, gc.generalist_penalty);
    // Some pairs of diets also get in each other's way.
    for (cap, penalties) in caps.iter_mut().zip(gc.diet_pair_penalties()) {
        for (k, other) in penalties.into_iter().zip(genes) {
            *cap *= (1.0 - k * other).max(0.0);
        }
    }
    let [photo, chemo, scavenge, hunt_raw] = caps;
    // Trace hunting genes from drift don't bite.
    let hunt = if hunt_raw < config.feeding.min_hunt {
        0.0
    } else {
        hunt_raw
    };
    [photo, chemo, scavenge, hunt]
}

/// The strongest of `[photo, chemo, scavenge, hunt]`, as an index (the first on a tie).
pub fn main_diet(caps: [f32; 4]) -> usize {
    let mut best = 0;
    for i in 1..4 {
        if caps[i] > caps[best] {
            best = i;
        }
    }
    best
}

/// HSV → sRGB with fixed value; hue in 0..1.
pub fn hue_color(hue: u8, saturation: u8) -> [f32; 3] {
    hsv_to_rgb(hue as f32 / 256.0, lerp(0.2, 1.0, saturation as f32 / 255.0), 0.92)
}

pub fn body_color(genome: &Genome) -> [f32; 3] {
    hue_color(genome.get(gene::HUE), genome.get(gene::SATURATION))
}

/// How much of their own hue its parts take on, over the body's.
const PART_FILTER: f32 = 0.4;

/// The colour of its parts: its body's, as if seen through a filter of the hue as far round the
/// wheel from it as its gene says. And how far that is: 0 (the same) to 1 (opposite).
pub fn part_color(genome: &Genome) -> ([f32; 3], f32) {
    let round = genome.get(gene::PART_HUE);
    let hue = genome.get(gene::HUE).wrapping_add(round);
    let apart = round.min(round.wrapping_neg()) as f32 / 128.0;
    let filter = hue_color(hue, genome.get(gene::SATURATION));
    let body = body_color(genome);
    let mixed: [f32; 3] = std::array::from_fn(|i| lerp(body[i], filter[i], PART_FILTER));
    // (As bright as the body: mixing two colours dulls them.)
    let brightest = |c: [f32; 3]| c[0].max(c[1]).max(c[2]);
    let lift = brightest(body) / brightest(mixed);
    (mixed.map(|c| c * lift), apart)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h6 = (h.rem_euclid(1.0)) * 6.0;
    let i = h6.floor() as i32;
    let f = h6 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i.rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Swimming efficiency of flagella and cilia: excellent for microbes, useless for giants.
fn small_swimmer(radius: f32, half: f32) -> f32 {
    1.0 / (1.0 + (radius / half).powf(1.5))
}

/// Swimming efficiency of fins and flukes: poor for microbes, best for big bodies.
fn large_swimmer(radius: f32, half: f32) -> f32 {
    0.3 + 0.7 * radius / (radius + half)
}

/// `1 − e^(−x)`: turns a sum of contributions into a 0..1 level with diminishing returns.
fn saturating(x: f32) -> f32 {
    1.0 - (-x).exp()
}

/// How much a plate or spine facing `dir` guards side `k` (0 front, 1 left, 2 back, 3 right):
/// mostly the side it faces, a little all round.
fn side_weight(dir: f32, k: usize) -> f32 {
    let side = k as f32 * std::f32::consts::FRAC_PI_2;
    (dir - side).cos().max(0.0) + 0.15
}

/// The eight body-relative movement directions (0 = forward, counterclockwise).
pub const MOVE_DIRS: usize = 8;

fn move_dir(k: usize) -> f32 {
    k as f32 * std::f32::consts::TAU / MOVE_DIRS as f32
}

/// Add `amount` of thrust in every direction, weighted by how well an organ facing `dir`
/// moves the body that way (`weight` of the angle between them).
fn add_thrust(into: &mut [f32; 8], dir: f32, amount: f32, weight: fn(f32) -> f32) {
    for (k, v) in into.iter_mut().enumerate() {
        *v += amount * weight(move_dir(k) - dir);
    }
}

/// Along the organ's axis, either way (a whip pushes or pulls).
fn along(delta: f32) -> f32 {
    delta.cos().abs()
}

/// Only away from where the organ points (a tail stroke pushes the body forward).
fn pushing(delta: f32) -> f32 {
    (-delta.cos()).max(0.0)
}

/// Across the organ's axis (fins row, cilia beat and legs step sideways to where they point).
fn across(delta: f32) -> f32 {
    delta.sin().abs()
}

/// Angle wrapped to (−π, π].
fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// Linear interpolation between the eight directions.
fn toward(v: &[f32; 8], angle: f32) -> f32 {
    let s = angle.rem_euclid(std::f32::consts::TAU) / (std::f32::consts::TAU / MOVE_DIRS as f32);
    let i = (s.floor() as usize) % MOVE_DIRS;
    let j = (i + 1) % MOVE_DIRS;
    lerp(v[i], v[j], s - s.floor())
}

/// Sums of what the parts do.
#[derive(Default)]
struct PartSums {
    /// Extra temperature tolerance from shell plates, °C.
    insulation: f32,
    /// Swimming and walking thrust in the eight body-relative directions.
    thrust: [f32; 8],
    crawl: [f32; 8],
    turning: f32,
    walk_turning: f32,
    drag: f32,
    grip: f32,
    holdfast: f32,
    /// Σ (direction × strength) of the holdfasts.
    holdfast_dir: Vec2,
    spines: [f32; 4],
    jaws: f32,
    shell: [f32; 4],
    sight: f32,
    smell: f32,
    eye_count: u8,
    antenna_count: u8,
    lure: f32,
    decoys: Vec<Vec3>,
    grasps: Vec<Zone>,
    filter: f32,
    fronds: f32,
    mass: f32,
    upkeep: f32,
}

fn sum_parts(instances: &[Instance], radius: f32, config: &Config) -> PartSums {
    let pc = &config.parts;
    let small = small_swimmer(radius, pc.small_swimmer_radius);
    let large = large_swimmer(radius, pc.large_swimmer_radius);
    let mut p = PartSums::default();
    for (index, inst) in instances.iter().enumerate() {
        // (Shed: see `remodel.rs`.)
        if inst.presence <= 0.0 {
            continue;
        }
        let size = inst.size;
        // Even a tiny part weighs and costs something.
        let bulk = (0.2 + 0.8 * size) * inst.presence;
        let cos = inst.dir.cos();
        let raised = match inst.attached_to {
            Some(at) => 1.0 + (pc.stalk_bonus - 1.0) * instances[at].share(PartKind::Stalk) * instances[at].presence,
            None => 1.0,
        };
        // A part between two kinds does some of each one's job (by its share of each), and
        // a little worse than that, most of all halfway.
        let between = inst.toward.map_or(0.0, |(_, t)| 4.0 * t * (1.0 - t));
        let knack = 1.0 - pc.form_penalty * between;
        match inst.main_kind() {
            PartKind::Eye => p.eye_count = p.eye_count.saturating_add(1),
            PartKind::Antenna => p.antenna_count = p.antenna_count.saturating_add(1),
            _ => {}
        }
        for (kind, share) in inst.shares() {
            if share <= 0.0 {
                continue;
            }
            let spec = kind.spec();
            p.mass += share * spec.mass * bulk;
            p.upkeep += share * spec.upkeep * bulk;
            p.drag += share * spec.drag * bulk;
            let s = size * share * knack * inst.presence;
            match kind {
                PartKind::Flagellum => {
                    // A whip pushes the body away from the side it's on.
                    add_thrust(&mut p.thrust, inst.dir, 1.0 * s * small, pushing);
                    p.turning += 0.3 * s;
                }
                PartKind::Cilia => {
                    add_thrust(&mut p.thrust, inst.dir, 0.35 * s * small, across);
                    p.turning += 0.4 * s;
                    p.filter += 0.6 * s;
                }
                PartKind::Tentacle => {
                    add_thrust(&mut p.thrust, inst.dir, 0.1 * s, along);
                    p.turning += 0.1 * s;
                    p.grip += 0.1 * s;
                    p.filter += 0.15 * s;
                    // It bends, so it can grasp anything within its length of its base.
                    p.grasps.push(Zone {
                        x: inst.base.x,
                        y: inst.base.y,
                        radius: inst.length * pc.tentacle_reach,
                        strength: saturating(1.5 * s),
                        part: index.min(255) as u8,
                    });
                }
                PartKind::Frond => p.fronds += inst.length * share * knack * raised,
                PartKind::Fin => {
                    add_thrust(&mut p.thrust, inst.dir, 0.5 * s * large, across);
                    p.turning += 0.6 * s;
                }
                PartKind::Fluke => {
                    add_thrust(&mut p.thrust, inst.dir, 1.4 * s * large, pushing);
                    p.turning += 0.2 * s;
                }
                PartKind::Leg => {
                    // Jointed legs walk on rock and row through open water (like a copepod's).
                    add_thrust(&mut p.crawl, inst.dir, 0.8 * s, across);
                    add_thrust(&mut p.thrust, inst.dir, 0.3 * s, across);
                    p.turning += 0.15 * s;
                    p.walk_turning += 0.5 * s;
                    p.grip += 0.35 * s;
                }
                PartKind::Holdfast => {
                    p.holdfast += s;
                    p.holdfast_dir += Vec2::from_angle(inst.dir) * s;
                }
                PartKind::Stalk => {}
                // Each widens its own sense all round.
                PartKind::Eye => p.sight += s * raised,
                PartKind::Antenna => p.smell += s * raised,
                PartKind::Lure => {
                    p.lure += s;
                    // The bulb as it's drawn (`organism.wgsl`), growing in as an eye turns into
                    // one. A small one fools less: nothing over 8 times its size notices it.
                    let at = inst.base + Vec2::from_angle(inst.dir) * 0.8 * inst.length;
                    let bulb = 0.5 * inst.width * (0.55 + 0.45 * size);
                    p.decoys.push(at.extend(bulb * share * knack));
                }
                PartKind::Spine => {
                    for (k, v) in p.spines.iter_mut().enumerate() {
                        *v += side_weight(inst.dir, k) * s;
                    }
                }
                PartKind::Jaw => p.jaws += s * cos.max(0.15),
                PartKind::Shell => {
                    let w = share * knack * inst.presence;
                    for (k, v) in p.shell.iter_mut().enumerate() {
                        *v += side_weight(inst.dir, k) * (0.4 + 0.6 * size) * w;
                    }
                    // Each plate also insulates, widening the temperatures the body can stand.
                    p.insulation += pc.shell_insulation * (0.5 + 0.5 * size) * w;
                }
            }
        }
    }
    p
}

impl Traits {
    /// The traits of a body just as its genome says.
    pub fn decode(genome: &Genome, config: &Config) -> Traits {
        Traits::decode_body(genome, None, config)
    }

    /// The traits of a body whose parts have these sizes just now (see `remodel.rs`), or as the
    /// genome says.
    pub fn decode_body(genome: &Genome, sizes: Option<&PartSizes>, config: &Config) -> Traits {
        let gc = &config.genes;
        let pc = &config.parts;
        let up = &config.upkeep;
        let light = &config.light;
        let f = |i: usize| genome.frac(i);

        let full_radius =
            gc.min_radius * 2f32.powf(genome.get(gene::SIZE) as f32 / gc.size_doubling);
        let full_mass = full_radius * full_radius;

        let body = BodyShape::from_genome(genome);
        let mut instances = Vec::with_capacity(parts::MAX_INSTANCES);
        parts::layout(&parts::decode_body_parts(genome, sizes), &body, &mut instances);
        let mut p = sum_parts(&instances, full_radius, config);

        // Tentacles: keep the widest grasps.
        p.grasps.sort_by(|a, b| {
            b.radius
                .partial_cmp(&a.radius)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        p.decoys.sort_by(|a, b| b.z.total_cmp(&a.z));
        p.decoys.truncate(MAX_LURES);
        let mut grasps = [Zone::default(); MAX_GRASPS];
        let grasp_count = p.grasps.len().min(MAX_GRASPS);
        grasps[..grasp_count].copy_from_slice(&p.grasps[..grasp_count]);
        let armor_sides = p.shell.map(|v| saturating(0.9 * v));
        let spikes_sides = p.spines.map(|v| saturating(1.2 * v));
        let armor = armor_sides.iter().sum::<f32>() / 4.0;
        let spikes = spikes_sides.iter().sum::<f32>() / 4.0;
        // The mouth sits at the front of the head. A round cell eats across most of its front
        // half; a long body only at its nose.
        let mouth_radius = (MOUTH_WIDTH * body.head_width()).max(0.4);
        let mouth_offset = body.nose() - 0.6 * mouth_radius;
        let extra_segments = (body.segments - 1) as f32;
        let jaws = saturating(1.2 * p.jaws);
        let buoyancy_gene = genome.signed(gene::BUOYANCY);
        let buoyancy = (buoyancy_gene - p.mass * config.physics.part_density).clamp(-1.0, 1.0);
        let reserves = f(gene::RESERVES);
        let longevity = f(gene::LONGEVITY);

        let [photo, chemo, scavenge, hunt] = diet(genome, config);

        let regen = f(gene::REGEN);
        let toughness = f(gene::TOUGHNESS);
        let restlessness = f(gene::RESTLESSNESS);

        let mut drives = [0.0; drive::COUNT];
        for (k, d) in drives.iter_mut().enumerate() {
            *d = modifiers::drive_value(genome.get(gene::DRIVES + k));
        }
        let modifiers = modifiers::decode_all(genome);

        let birth_fraction =
            0.5 * 2f32.powf(-((255 - genome.get(gene::OFFSPRING_SIZE)) as f32) / 32.0);
        let brood = 1 + (genome.get(gene::BROOD) >> 5) as u32;
        // A brood is made of at most half the full-term body; the rest is the adult.
        let child_mass = (full_mass * birth_fraction)
            .max(config.reproduction.min_newborn_radius.powi(2))
            .min(0.5 * full_mass);
        let birth_fraction = child_mass / full_mass;
        let carried = brood.min((0.5 / birth_fraction + 1e-3) as u32).max(1);
        let adult_mass = full_mass - child_mass * carried as f32;
        let repro_threshold = 0.3 + 0.7 * f(gene::PATIENCE);

        // Swimming: thrust against drag in each direction. Long bodies slip through the water
        // lengthwise but not sideways, and turn slowly.
        let forward_drag = 1.0 - 0.45 * body.elongation;
        let side_drag = 1.0 + 0.6 * body.elongation + 0.1 * extra_segments;
        let drag = forward_drag + p.drag;
        let armor_penalty = 1.0 - config.physics.armor_speed_penalty * armor;
        let mut swim_dirs = [0.0; MOVE_DIRS];
        let mut crawl_dirs = [0.0; MOVE_DIRS];
        for k in 0..MOVE_DIRS {
            let sideways = move_dir(k).sin().abs();
            let d = lerp(forward_drag, side_drag, sideways) + p.drag;
            swim_dirs[k] = saturating(p.thrust[k] / d) * gc.speed_scale * armor_penalty;
            crawl_dirs[k] = pc.crawl_speed * saturating(p.crawl[k]);
        }
        let speed_coeff = swim_dirs.iter().cloned().fold(0.0, f32::max);
        let swim = speed_coeff / (gc.speed_scale * armor_penalty).max(1e-6);
        let crawl_coeff = crawl_dirs.iter().cloned().fold(0.0, f32::max);
        // The best direction, preferring forward when others are about as good.
        let axis_of = |v: &[f32; MOVE_DIRS]| {
            (0..MOVE_DIRS)
                .max_by(|&a, &b| {
                    let score = |k: usize| v[k] * (1.0 + 0.05 * move_dir(k).cos());
                    score(a)
                        .partial_cmp(&score(b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|k| wrap(move_dir(k)))
                .unwrap_or(0.0)
        };
        let move_axis = if speed_coeff > 0.0 {
            axis_of(&swim_dirs)
        } else {
            axis_of(&crawl_dirs)
        };
        // Turning needs an organ to turn with.
        let shape_turn = (1.0 - 0.35 * body.elongation) / (1.0 + 0.1 * extra_segments);
        let turn_with = |turning: f32| {
            if turning > 0.0 {
                lerp(gc.turn_min, gc.turn_max, saturating(turning)) * shape_turn
            } else {
                0.0
            }
        };
        let turn_rate = turn_with(p.turning);
        let walk_turn = turn_with(p.walk_turning);
        let anchor = saturating(2.0 * p.holdfast);
        let grip = saturating(p.grip + 2.0 * p.holdfast);

        // Everyone senses what's around them. Eyes see further and antennae smell further, by
        // the same amounts and in every direction.
        let sense = |organs: f32| pc.base_sense + pc.sense_range * saturating(1.2 * organs);
        let sight_radii = sense(p.sight);
        let smell_radii = sense(p.smell);

        let tolerance = f(gene::TEMP_TOL);
        let aerobic = f(gene::RESPIRATION);
        let uptake = f(gene::UPTAKE);
        let fixation = f(gene::FIXATION);
        // Trace values from drift make no toxin (and cost nothing).
        let toxin = if genome.get(gene::TOXIN) < 6 {
            0.0
        } else {
            f(gene::TOXIN)
        };
        let resistance = f(gene::RESISTANCE);

        let upkeep = 1.0
            + up.buoyancy * f(gene::BUOYANCY)
            + up.reserves * reserves
            + up.longevity * longevity
            + up.photo * photo
            + up.chemo * chemo
            + up.scavenge * scavenge
            + up.hunt * hunt
            + up.regen * regen
            + up.toughness * toughness
            + up.tolerance * tolerance
            + up.uptake * uptake
            + up.fixation * fixation
            + up.toxin * toxin
            + up.resistance * resistance
            + up.resist_digestion * f(gene::RESIST_DIGESTION)
            + up.digest * f(gene::DIGEST)
            + up.segments * extra_segments
            + up.parts * p.upkeep;

        let pigment = light.pigment_absorptance * photo;
        let absorptance = (light.body_absorptance + pigment).min(0.98);

        let hue = genome.get(gene::HUE);
        let saturation = genome.get(gene::SATURATION);
        let color = body_color(genome);
        let (part_color, parts_apart) = part_color(genome);

        Traits {
            details: Box::new(TraitDetails {
                full_radius,
                adult_radius: adult_mass.sqrt(),
                elongation: body.elongation,
                segments: body.segments,
                part_count: instances.iter().filter(|i| i.presence > 0.0).count() as u8,
                armor,
                spikes,
                armor_sides,
                spikes_sides,
                photo,
                crawl_dirs,
                anchor_dir: if p.holdfast_dir.length_squared() > 1e-6 {
                    p.holdfast_dir.to_angle()
                } else {
                    0.0
                },
                child_mass,
                birth_fraction,
                brood,
                newborn_energy: f(gene::NEWBORN_ENERGY),
                eye_count: p.eye_count,
                antenna_count: p.antenna_count,
                grasps,
                decoys: p.decoys,
                resist_digestion: f(gene::RESIST_DIGESTION),
                share: f(gene::SHARE),
                take: f(gene::TAKE),
                digest: f(gene::DIGEST),
                color,
                part_color,
                parts_apart,
                sex: f(gene::SEX),
                saturation,
                pattern: genome.get(gene::PATTERN),
                modifiers,
                remodels: (0..parts::SLOTS).any(|k| modifiers::changes_part(genome, k)),
            }),
            full_mass,
            adult_mass,
            mouth_offset,
            mouth_radius,
            jaws,
            buoyancy,
            reserve_factor: lerp(gc.reserves_min, gc.reserves_max, reserves),
            lifespan: gc.lifespan_base
                * full_radius.sqrt()
                * lerp(1.0, gc.longevity_max, longevity),
            chemo,
            scavenge,
            hunt,
            regen: lerp(gc.regen_min, gc.regen_max, regen),
            hp_factor: lerp(gc.toughness_min, gc.toughness_max, toughness),
            swim,
            speed_coeff,
            swim_dirs,
            crawl_coeff,
            move_axis,
            grip,
            anchor,
            drag,
            turn_rate,
            walk_turn,
            restlessness,
            drives,
            modified: modifiers.iter().any(Option::is_some),
            repro_threshold,
            sight_radii,
            smell_radii,
            grasp_count: grasp_count as u8,
            filter: p.filter,
            light_span: 1.0 + pc.frond_span * p.fronds,
            uptake_area: 1.0 + pc.frond_uptake * p.fronds,
            lure: saturating(1.5 * p.lure),
            build_factor: 1.0 + p.mass + gc.segment_cost * extra_segments,
            aerobic,
            ferment: (1.0 - aerobic + config.chemistry.ferment_floor).min(1.0),
            oxygenic: f(gene::OXYGENIC),
            uptake,
            fixation,
            toxin,
            resistance: 0.9 * resistance,
            temp_pref: f(gene::TEMP_PREF) * gc.temp_max,
            temp_tol: lerp(gc.tolerance_min, gc.tolerance_max, tolerance) + p.insulation,
            upkeep,
            absorptance,
            pigment,
            hue,
        }
    }

    #[inline]
    pub fn max_speed(&self, radius: f32) -> f32 {
        self.speed_coeff * radius.sqrt()
    }

    /// Swimming speed multiplier toward a body-relative angle (0 = forward).
    #[inline]
    pub fn swim_toward(&self, angle: f32) -> f32 {
        toward(&self.swim_dirs, angle)
    }

    /// Walking speed multiplier toward a body-relative angle (0 = forward).
    #[inline]
    pub fn crawl_toward(&self, angle: f32) -> f32 {
        toward(&self.crawl_dirs, angle)
    }

    /// Armor and spikes facing an attack coming from `angle` (radians, body-local: 0 = from the
    /// front, π = from behind), blended between the neighboring sides.
    pub fn defense_toward(&self, angle: f32) -> (f32, f32) {
        let s = angle.rem_euclid(std::f32::consts::TAU) / std::f32::consts::FRAC_PI_2;
        let i = (s.floor() as usize) % 4;
        let j = (i + 1) % 4;
        let t = s - s.floor();
        (
            lerp(self.armor_sides[i], self.armor_sides[j], t),
            lerp(self.spikes_sides[i], self.spikes_sides[j], t),
        )
    }

    /// How fast a body of radius `r` floats up or sinks by itself.
    #[inline]
    pub fn drift(&self, physics: &crate::config::PhysicsConfig, r: f32) -> Vec2 {
        Vec2::new(0.0, self.buoyancy * physics.buoyancy_speed * r.sqrt())
    }

    /// Can move under its own power (swimming, or walking on rock).
    #[inline]
    pub fn is_motile(&self) -> bool {
        self.speed_coeff > 0.0 || self.crawl_coeff > 0.0
    }

    /// Needs to know whether it touches rock (to walk, grip, or anchor).
    #[inline]
    pub fn uses_contact(&self) -> bool {
        self.crawl_coeff > 0.0 || self.grip > 0.0
    }

    /// Dominant diet as an index 0..4 (photo, chemo, scavenge, hunt).
    pub fn main_diet(&self) -> usize {
        main_diet([self.photo, self.chemo, self.scavenge, self.hunt])
    }

}

/// Plain-English meaning of one gene value, for the inspector.
pub fn describe_gene(index: usize, genome: &Genome, traits: &Traits, config: &Config) -> String {
    let v = genome.get(index);
    let pct = |x: f32| format!("{:.0}%", x * 100.0);
    let signed = |x: f32| {
        if x.abs() < 0.02 {
            "indifferent".to_string()
        } else if x > 0.0 {
            format!("toward {:+.0}%", x * 100.0)
        } else {
            format!("away {:+.0}%", x * 100.0)
        }
    };
    if (gene::PARTS..gene::PARTS + parts::SLOT_BYTES * parts::SLOTS).contains(&index) {
        return describe_part_gene(index, genome);
    }
    if index >= gene::MODIFIERS {
        return describe_modifier_gene(index, genome);
    }
    match index {
        gene::SIZE => format!(
            "adult radius {:.1}, {:.1} at full term",
            traits.adult_radius, traits.full_radius
        ),
        gene::BUOYANCY => {
            let b = genome.signed(gene::BUOYANCY);
            if b.abs() < 0.05 {
                "neutral".into()
            } else if b > 0.0 {
                format!("floats {}", pct(b))
            } else {
                format!("sinks {}", pct(-b))
            }
        }
        gene::RESERVES => format!("stores {:.1}× body mass", traits.reserve_factor),
        gene::LONGEVITY => format!(
            "lives ~{}",
            format_game_duration(traits.lifespan, &config.time)
        ),
        gene::ELONGATION => {
            let aspect = 1.0 + 3.0 * traits.elongation;
            if aspect < 1.15 {
                "round".into()
            } else {
                format!("{aspect:.1}× as long as wide")
            }
        }
        gene::SEGMENTS => match traits.segments {
            1 => "1 segment".into(),
            n => format!("{n} segments"),
        },
        gene::HUE => format!("{:.0}°", v as f32 / 256.0 * 360.0),
        gene::SATURATION => pct(lerp(0.2, 1.0, v as f32 / 255.0)),
        gene::PATTERN => ["plain", "spots", "stripes", "rings"][(v >> 6) as usize].into(),
        gene::PART_HUE => match v as i8 as f32 / 256.0 * 360.0 {
            d if d.abs() < 1.0 => "parts the body's hue".into(),
            d => format!("parts {d:+.0}° from the body's hue"),
        },
        gene::PHOTO => format!("{} effective", pct(traits.photo)),
        gene::CHEMO => format!("{} effective", pct(traits.chemo)),
        gene::SCAVENGE => format!("{} effective", pct(traits.scavenge)),
        gene::HUNT => format!("{} effective", pct(traits.hunt)),
        gene::RESPIRATION => {
            let a = traits.aerobic;
            if a > 0.85 {
                "breathes oxygen (needs it)".into()
            } else if a < 0.15 {
                "ferments (oxygen is poison)".into()
            } else {
                format!("{} oxygen, the rest fermented", pct(a))
            }
        }
        gene::OXYGENIC => format!(
            "{} releases O₂, {} uses minerals",
            pct(traits.oxygenic),
            pct(1.0 - traits.oxygenic)
        ),
        gene::UPTAKE => pct(traits.uptake),
        gene::FIXATION => {
            if traits.fixation < 0.02 {
                "none".into()
            } else {
                format!("makes its own nutrients ({})", pct(traits.fixation))
            }
        }
        gene::TOXIN => {
            if traits.toxin < 0.02 {
                "none".into()
            } else {
                format!("leaks poison ({})", pct(traits.toxin))
            }
        }
        gene::RESISTANCE => format!("ignores {} of poison", pct(traits.resistance)),
        gene::REGEN => format!("{:.1}% HP/s", traits.regen * 100.0),
        gene::TOUGHNESS => format!("{:.2} HP per mass", traits.hp_factor),
        gene::RESTLESSNESS => pct(traits.restlessness),
        i if (gene::DRIVES..gene::DRIVES + drive::COUNT).contains(&i) => {
            signed(traits.drives[i - gene::DRIVES])
        }
        gene::OFFSPRING_SIZE => format!(
            "newborn {} of adult mass",
            pct_precise(traits.child_mass / traits.adult_mass)
        ),
        gene::BROOD => format!("{} per brood", traits.brood),
        gene::PATIENCE => format!("breeds at {} reserves", pct(traits.repro_threshold)),
        gene::NEWBORN_ENERGY => format!("newborn's store {} full", pct(traits.newborn_energy)),
        gene::SEX if v == 0 => "breeds alone".into(),
        gene::SEX => format!("mates {} of the time", pct_precise(traits.sex)),
        gene::TEMP_PREF => format!("{:.1} °C", traits.temp_pref),
        gene::TEMP_TOL => format!("±{:.1} °C", traits.temp_tol),
        gene::RESIST_DIGESTION => {
            let survive = config.symbiosis.survival * traits.resist_digestion;
            if survive < 0.005 {
                "digested when swallowed".into()
            } else {
                format!("{} chance to survive being swallowed", pct(survive))
            }
        }
        gene::SHARE => format!(
            "inside a host, gives it {} of what it makes",
            pct(traits.share)
        ),
        gene::TAKE => {
            if traits.take < 0.02 {
                "inside a host, takes nothing".into()
            } else {
                format!(
                    "inside a host, takes {:.1}× its upkeep from it",
                    traits.take * config.symbiosis.take_rate
                )
            }
        }
        gene::DIGEST => {
            if traits.digest < 0.02 {
                "doesn't digest what lives inside it".into()
            } else {
                format!("digests what lives inside it ({})", pct(traits.digest))
            }
        }
        _ => {
            let _ = config;
            String::new()
        }
    }
}

/// Meaning of one byte of a modifier slot.
fn describe_modifier_gene(index: usize, genome: &Genome) -> String {
    let slot = (index - gene::MODIFIERS) / modifiers::SLOT_BYTES;
    let first = modifiers::slot_offset(slot);
    let Some(m) = Modifier::decode(genome, slot) else {
        return if index == first { "none".into() } else { "unused".into() };
    };
    match index - first {
        0 => format!("when {}", m.trigger.describe(m.level)),
        1 => modifiers::target_gene(m.target)
            .map(|i| format!("changes {} ({})", crate::genome::gene_info(i).name, crate::genome::gene_code(i)))
            .unwrap_or_default(),
        _ => modifiers::describe(genome, slot).unwrap_or_default(),
    }
}

/// Meaning of one byte of a part slot.
fn describe_part_gene(index: usize, genome: &Genome) -> String {
    let slot = (index - gene::PARTS) / parts::SLOT_BYTES;
    let o = parts::slot_offset(slot);
    let kind_byte = genome.get(o);
    let Some(kind) = PartKind::from_code(kind_byte) else {
        return if index == o {
            "empty slot".into()
        } else {
            "unused".into()
        };
    };
    match index - o {
        0 => match parts::symmetry_count(kind_byte) {
            1 => kind.name().to_string(),
            2 => format!("pair of {}", kind.plural()),
            n => format!("ring of {n} {}", kind.plural()),
        },
        1 => format!("size {:.0}%", genome.frac(index) * 100.0),
        3 => match parts::decode_form(kind, genome.get(index)) {
            Some((other, t)) => format!("{:.0}% of the way to {}", t * 100.0, other.name()),
            None => match kind.path(genome.get(index) >> 6) {
                Some(other) => format!("could turn into {}", other.name()),
                None => format!("wholly {}", kind.name()),
            },
        },
        _ => {
            let (anchor, angle) = parts::decode_anchor(genome.get(index));
            let place = match anchor {
                parts::Anchor::Segment(k) => format!("segment {}", k + 1),
                parts::Anchor::EverySegment => "every segment".into(),
                parts::Anchor::OnPrevious if parts::has_previous(genome, slot) => {
                    "on previous part".into()
                }
                parts::Anchor::OnPrevious => "segment 1 (no previous part)".into(),
            };
            let deg = angle.to_degrees().round() as i32;
            let deg = if deg > 180 { deg - 360 } else { deg };
            format!("{place}, {deg:+}°")
        }
    }
}

/// Part slot `slot` in a few words, as "Pair of fins on segment 2", or `None` when it's empty.
pub fn describe_slot(genome: &Genome, slot: usize) -> Option<String> {
    let o = parts::slot_offset(slot);
    let kind_byte = genome.get(o);
    let kind = PartKind::from_code(kind_byte)?;
    let what = match parts::symmetry_count(kind_byte) {
        1 => {
            let name = kind.name();
            let mut c = name.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
        2 => format!("Pair of {}", kind.plural()),
        n => format!("Ring of {n} {}", kind.plural()),
    };
    let place = match parts::decode_anchor(genome.get(o + 2)).0 {
        parts::Anchor::Segment(k) => format!("segment {}", k + 1),
        parts::Anchor::EverySegment => "every segment".into(),
        parts::Anchor::OnPrevious if parts::has_previous(genome, slot) => {
            "the previous part".into()
        }
        parts::Anchor::OnPrevious => "segment 1".into(),
    };
    let mut s = format!("{what} on {place}");
    if let Some((other, t)) = parts::decode_form(kind, genome.get(o + 3)) {
        s += &format!(", {:.0}% of the way to {}", t * 100.0, other.name());
    }
    Some(s)
}

fn pct_precise(x: f32) -> String {
    if x >= 0.1 {
        format!("{:.0}%", x * 100.0)
    } else {
        format!("{:.1}%", x * 100.0)
    }
}

/// `90 s`, `12 min`, `3.5 h`.
/// A span of sim time in game time: years and days, days, hours or minutes. A game day is
/// `time.day_length` sim seconds and a year `time.year_length` days.
pub fn format_game_duration(seconds: f32, time: &crate::config::TimeConfig) -> String {
    let day = time.day_length.max(1e-3);
    let days = seconds.max(0.0) / day;
    let year_days = time.year_length.max(1e-3);
    let plural = |n: f32, unit: &str| {
        if (n - 1.0).abs() < 0.05 {
            format!("1 {unit}")
        } else {
            format!("{n} {unit}s")
        }
    };
    if days >= year_days {
        let years = (days / year_days).floor();
        let rest = (days - years * year_days).floor();
        if years >= 10.0 || rest < 1.0 {
            plural(years, "year")
        } else {
            format!("{}, {}", plural(years, "year"), plural(rest, "day"))
        }
    } else if days >= 1.0 {
        plural((days * 10.0).round() / 10.0, "day")
    } else if days * 24.0 >= 1.0 {
        plural((days * 24.0).round(), "hour")
    } else {
        plural((days * 1440.0).round().max(1.0), "minute")
    }
}

/// A moment, as the clock shows it: "Year 3 · Day 14" (days count from the start).
pub fn format_game_date(seconds: f64, time: &crate::config::TimeConfig) -> String {
    let (year, season, day) = game_date(seconds, time);
    format!("{} · Year {year} · Day {day}", crate::environment::SEASONS[season])
}

/// The calendar date `seconds` into a world: (year from 1, season 0..4 from spring, day of that
/// season from 1). Days turn over at midnight, as the clock does; a season can begin partway
/// through a day, and that day is its first.
pub fn game_date(seconds: f64, time: &crate::config::TimeConfig) -> (u64, usize, u64) {
    let day_len = time.day_length.max(1e-3) as f64;
    let year_len = time.year_length.max(1e-3) as f64;
    let days = seconds / day_len + crate::environment::DAY_START;
    let year = (days / year_len).floor();
    let in_year = days - year * year_len;
    let season = ((in_year / year_len * 4.0) as usize).min(3);
    let season_start = season as f64 * year_len / 4.0;
    let day = in_year.floor() - season_start.floor() + 1.0;
    (year as u64 + 1, season, day.max(1.0) as u64)
}

pub fn format_duration(seconds: f32) -> String {
    if seconds < 120.0 {
        format!("{seconds:.0} s")
    } else if seconds < 7200.0 {
        format!("{:.0} min", seconds / 60.0)
    } else {
        format!("{:.1} h", seconds / 3600.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ancestor() -> (Genome, Config) {
        let config = Config::default();
        (Genome::parse(&config.population.ancestor).unwrap(), config)
    }

    #[test]
    fn game_time_reads_in_years_days_and_hours() {
        let t = crate::config::TimeConfig::default(); // 600 s days, 6-day years
        assert_eq!(format_game_duration(25.0, &t), "1 hour");
        assert_eq!(format_game_duration(300.0, &t), "12 hours");
        assert_eq!(format_game_duration(900.0, &t), "1.5 days");
        assert_eq!(format_game_duration(3600.0, &t), "1 year");
        assert_eq!(format_game_duration(4800.0, &t), "1 year, 2 days");
        assert_eq!(format_game_duration(36_000.0, &t), "10 years");
        assert_eq!(format_game_date(0.0, &t), "Spring · Year 1 · Day 1");
        // A year later (6 days of 600 s), same time of day: spring again, in year 2.
        assert_eq!(format_game_date(3600.0, &t), "Spring · Year 2 · Day 1");
    }

    #[test]
    fn dates_count_days_within_the_season() {
        let t = crate::config::TimeConfig::default(); // 600 s days, 6-day years: 1.5-day seasons
        let at = |day_of_year: f64| {
            // From midnight on day 0 (the world starts at 07:00).
            let s = (day_of_year - crate::environment::DAY_START) * 600.0;
            let (y, season, d) = game_date(s + 3.0 * 3600.0, &t); // in year 4
            (y, crate::environment::SEASONS[season], d)
        };
        assert_eq!(at(0.5), (4, "Spring", 1));
        assert_eq!(at(1.2), (4, "Spring", 2));
        // Summer begins at noon on the second day: that day is summer's first.
        assert_eq!(at(1.6), (4, "Summer", 1));
        assert_eq!(at(2.4), (4, "Summer", 2));
        assert_eq!(at(3.5), (4, "Autumn", 1));
        assert_eq!(at(4.2), (4, "Autumn", 2));
        assert_eq!(at(4.7), (4, "Winter", 1));
        assert_eq!(at(5.9), (4, "Winter", 2));
        // Never a day number bigger than a season has.
        for k in 0..6000 {
            let (_, _, d) = game_date(k as f64 * 7.3, &t);
            assert!((1..=2).contains(&d), "day {d}");
        }
    }

    #[test]
    fn ancestor_decodes_as_designed() {
        let (g, config) = ancestor();
        let t = Traits::decode(&g, &config);
        assert!((t.full_radius - 2.0).abs() < 1e-4);
        assert!((t.photo - 1.0).abs() < 1e-6);
        assert_eq!(t.hunt, 0.0);
        assert!(!t.is_motile());
        assert_eq!(t.brood, 1);
        assert!((t.birth_fraction - 0.5).abs() < 1e-6);
        assert!(t.buoyancy > 0.0);
        assert_eq!(t.eye_count, 0);
        assert_eq!(t.sight_radii, config.parts.base_sense, "it sees what's close");
        assert_eq!(t.smell_radii, config.parts.base_sense, "and smells it");
        assert_eq!(t.part_count, 0);
        assert!(t.aerobic > 0.5 && t.oxygenic > 0.9);
        assert!(
            t.color[1] > t.color[0] && t.color[1] > t.color[2],
            "ancestor should be green"
        );
    }

    #[test]
    fn size_gene_doubles_every_0x20() {
        let (mut g, config) = ancestor();
        g.0[gene::SIZE] = 0x40;
        let r4 = Traits::decode(&g, &config).full_radius;
        g.0[gene::SIZE] = 0x60;
        let r8 = Traits::decode(&g, &config).full_radius;
        assert!((r4 - 4.0).abs() < 1e-3 && (r8 - 8.0).abs() < 1e-3);
        g.0[gene::SIZE] = 0xFF;
        assert!(Traits::decode(&g, &config).full_radius > 240.0);
    }

    #[test]
    fn generalists_are_penalized() {
        let spec = diet_capabilities([1.0, 0.0, 0.0, 0.0], 0.6);
        let generalist = diet_capabilities([1.0, 0.0, 0.0, 1.0], 0.6);
        assert_eq!(spec[0], 1.0);
        assert!((generalist[0] - 0.4).abs() < 1e-6 && (generalist[3] - 0.4).abs() < 1e-6);
        assert!(
            generalist.iter().sum::<f32>() < 1.0,
            "generalists must lose overall"
        );
        // A small second diet costs the main diet little and works linearly.
        let trace = diet_capabilities([1.0, 0.0, 0.0, 0.05], 0.6);
        assert!(trace[0] > 0.96 && trace[3] > 0.015);
    }

    #[test]
    fn shell_plates_widen_tolerated_temperatures() {
        let (g, config) = ancestor();
        let bare = Traits::decode(&g, &config).temp_tol;
        let (shelled, config) = with_part(PartKind::Shell, 5, 0xFF, 0);
        let t = Traits::decode(&shelled, &config);
        // A ring of six full-size plates: about ±6 °C more.
        assert!(
            (t.temp_tol - bare - 6.0).abs() < 0.01,
            "{bare} -> {}",
            t.temp_tol
        );
    }

    #[test]
    fn photosynthesis_and_scavenging_get_in_each_others_way() {
        let (mut g, mut config) = ancestor();
        g.0[gene::PHOTO] = 0x80;
        g.0[gene::SCAVENGE] = 0x80;
        let with = Traits::decode(&g, &config);
        config.genes.photo_scavenge_penalty = 0.0;
        let without = Traits::decode(&g, &config);
        assert!(with.photo < without.photo * 0.95 && with.scavenge < without.scavenge * 0.95);
        // Photosynthesis with hunting isn't affected.
        g.0[gene::SCAVENGE] = 0;
        g.0[gene::HUNT] = 0x80;
        let a = Traits::decode(&g, &config);
        config.genes.photo_scavenge_penalty = 0.2;
        let b = Traits::decode(&g, &config);
        assert_eq!(a.photo, b.photo);
    }

    #[test]
    fn every_pair_of_diets_has_its_own_penalty() {
        type Knob = fn(&mut crate::config::GenesConfig) -> &mut f32;
        let genes = [gene::PHOTO, gene::CHEMO, gene::SCAVENGE, gene::HUNT];
        let knobs: [(usize, usize, Knob); 6] = [
            (0, 1, |g| &mut g.photo_chemo_penalty),
            (0, 2, |g| &mut g.photo_scavenge_penalty),
            (0, 3, |g| &mut g.photo_hunt_penalty),
            (1, 2, |g| &mut g.chemo_scavenge_penalty),
            (1, 3, |g| &mut g.chemo_hunt_penalty),
            (2, 3, |g| &mut g.scavenge_hunt_penalty),
        ];
        let (mut g, mut config) = ancestor();
        for i in genes {
            g.0[i] = 0x40;
        }
        for (_, _, knob) in knobs {
            *knob(&mut config.genes) = 0.0;
        }
        let without = diet(&g, &config);
        for (a, b, knob) in knobs {
            let mut config = config.clone();
            *knob(&mut config.genes) = 0.5;
            let with = diet(&g, &config);
            for i in 0..4 {
                // Those two lose 0.5 × the other's gene; the rest nothing.
                let left = if i == a || i == b { 1.0 - 0.5 * 64.0 / 255.0 } else { 1.0 };
                assert!((with[i] - without[i] * left).abs() < 1e-6, "pair {a}-{b}, diet {i}");
            }
        }
    }

    #[test]
    fn capabilities_cost_upkeep() {
        let (mut g, config) = ancestor();
        let base = Traits::decode(&g, &config).upkeep;
        g.0[gene::TOXIN] = 0xFF;
        let toxic = Traits::decode(&g, &config).upkeep;
        assert!(toxic > base);
        // Parts cost upkeep too.
        let o = parts::slot_offset(0);
        g.0[o] = PartKind::Shell.code();
        g.0[o + 1] = 0x80;
        assert!(Traits::decode(&g, &config).upkeep > toxic);
    }

    fn with_part(kind: PartKind, sym: u8, size: u8, place: u8) -> (Genome, Config) {
        let (mut g, config) = ancestor();
        let o = parts::slot_offset(0);
        g.0[o] = sym << 4 | kind.code();
        g.0[o + 1] = size;
        g.0[o + 2] = place;
        (g, config)
    }

    #[test]
    fn parts_give_abilities() {
        // No organs: can't swim or turn.
        let (g, config) = ancestor();
        let t = Traits::decode(&g, &config);
        assert!(!t.is_motile() && t.turn_rate == 0.0 && t.walk_turn == 0.0);
        // A flagellum at the back pushes a microbe forward (not back, not sideways).
        let (g, config) = with_part(PartKind::Flagellum, 0, 0x80, 16);
        let t = Traits::decode(&g, &config);
        assert!(t.is_motile() && t.max_speed(t.full_radius) > 5.0);
        assert!(t.turn_rate > 0.0);
        let half_pi = std::f32::consts::FRAC_PI_2;
        assert!(t.swim_toward(0.0) > 5.0 * t.swim_toward(half_pi));
        assert_eq!(t.swim_toward(std::f32::consts::PI), 0.0);
        // One at the front pushes it backward, so it swims tail-first.
        let (g, config) = with_part(PartKind::Flagellum, 0, 0x80, 0);
        let t = Traits::decode(&g, &config);
        assert!(t.swim_toward(std::f32::consts::PI) > 0.0 && t.swim_toward(0.0) == 0.0);
        assert!((t.move_axis.abs() - std::f32::consts::PI).abs() < 1e-4);
        // A pair of flagella pointing up and down lets it swim vertically.
        let (g, config) = with_part(PartKind::Flagellum, 1, 0x80, 8);
        let t = Traits::decode(&g, &config);
        assert!(t.swim_toward(half_pi) > 5.0 * t.swim_toward(0.0));
        assert!(
            (t.move_axis.abs() - half_pi).abs() < 1e-4,
            "it swims sideways best"
        );
        // Fins on the sides row it forward; a fluke only pushes away from where it points.
        let (g, config) = with_part(PartKind::Fin, 1, 0x80, 8);
        let t = Traits::decode(&g, &config);
        assert!(t.swim_toward(0.0) > 5.0 * t.swim_toward(half_pi));
        let (g, config) = with_part(PartKind::Fluke, 0, 0x80, 16);
        let t = Traits::decode(&g, &config);
        assert!(t.swim_toward(0.0) > 0.0 && t.swim_toward(std::f32::consts::PI) == 0.0);
        // The same flagellum on a giant barely moves it; a fluke does better.
        let (mut big, _) = with_part(PartKind::Flagellum, 0, 0x80, 16);
        big.0[gene::SIZE] = 0xC0;
        let flagellum = Traits::decode(&big, &config).swim;
        big.0[parts::slot_offset(0)] = PartKind::Fluke.code();
        let fluke = Traits::decode(&big, &config).swim;
        assert!(
            fluke > 2.0 * flagellum,
            "fluke {fluke} flagellum {flagellum}"
        );

        // Eyes widen sight and antennae smell, by the same amount, and not each other's.
        let (g, config) = with_part(PartKind::Eye, 1, 0xC0, 3);
        let eyes = Traits::decode(&g, &config);
        assert_eq!(eyes.eye_count, 2);
        let base = config.parts.base_sense;
        assert!(eyes.sight_radii > base + 0.5 * config.parts.sense_range);
        assert!(eyes.sight_radii < base + config.parts.sense_range + 1e-3);
        assert_eq!(eyes.smell_radii, base);
        let (g, config) = with_part(PartKind::Antenna, 1, 0xC0, 3);
        let antennae = Traits::decode(&g, &config);
        assert_eq!(antennae.antenna_count, 2);
        assert_eq!(antennae.smell_radii, eyes.sight_radii);
        assert_eq!(antennae.sight_radii, base);

        // Legs walk, holdfasts anchor, fronds widen the light catch.
        let (g, config) = with_part(PartKind::Leg, 1, 0xC0, 6 << 5 | 8);
        let t = Traits::decode(&g, &config);
        assert!(t.crawl_coeff > 0.0 && t.grip > 0.0 && t.is_motile());
        assert!(
            t.walk_turn > t.turn_rate && t.speed_coeff > 0.0,
            "legs row in open water and turn best while walking"
        );
        let (g, config) = with_part(PartKind::Holdfast, 0, 0x80, 16);
        assert!(Traits::decode(&g, &config).anchor > 0.5);
        let (g, config) = with_part(PartKind::Frond, 1, 0xFF, 8);
        assert!(Traits::decode(&g, &config).light_span > 2.0);

        // A plate on the back guards against attacks from behind, not from the front.
        let (g, config) = with_part(PartKind::Shell, 0, 0xFF, 16);
        let t = Traits::decode(&g, &config);
        let (behind, _) = t.defense_toward(std::f32::consts::PI);
        let (ahead, _) = t.defense_toward(0.0);
        assert!(behind > 0.5 && ahead < 0.2, "behind {behind} ahead {ahead}");
        // The mouth is at the front, farther out on a long body.
        let (mut long, config) = with_part(PartKind::Fin, 1, 0x80, 8);
        long.0[gene::ELONGATION] = 0xFF;
        long.0[gene::SEGMENTS] = 0xFF;
        let (round, _) = with_part(PartKind::Fin, 1, 0x80, 8);
        let (l, r) = (
            Traits::decode(&long, &config),
            Traits::decode(&round, &config),
        );
        assert!(l.mouth_offset > 3.0 * r.mouth_offset);
        assert!(l.turn_rate < r.turn_rate, "long bodies turn slowly");

        // A ring of shell plates is heavy armor that sinks.
        let (g, config) = with_part(PartKind::Shell, 5, 0xFF, 0);
        let t = Traits::decode(&g, &config);
        assert!(t.armor > 0.8 && t.buoyancy < 0.0);
    }

    #[test]
    fn a_part_between_two_kinds_does_some_of_each_job() {
        let (flagellum, config) = with_part(PartKind::Flagellum, 0, 0xC0, 16);
        let (tentacle, _) = with_part(PartKind::Tentacle, 0, 0xC0, 16);
        let mut half = flagellum;
        half.0[parts::slot_offset(0) + 3] = 32; // path 0, halfway to a tentacle
        let [f, h, t] = [flagellum, half, tentacle].map(|g| Traits::decode(&g, &config));
        assert_eq!((f.grasp_count, h.grasp_count, t.grasp_count), (0, 1, 1));
        let strength = |t: &Traits| t.grasps[0].strength;
        assert!(strength(&h) > 0.0 && strength(&h) < strength(&t), "a weaker grip");
        assert!(h.swim < f.swim && h.swim > t.swim, "some of the whip's thrust");
        let tentacle_swim = Traits::decode(&tentacle, &config).swim;
        assert!(h.swim < (f.swim + tentacle_swim) / 2.0, "a little worse than a mix");
    }

    #[test]
    fn every_gene_has_a_description() {
        let (g, config) = ancestor();
        let t = Traits::decode(&g, &config);
        for i in 0..crate::genome::GENOME_LEN {
            assert!(!describe_gene(i, &g, &t, &config).is_empty(), "gene {i}");
        }
    }
}
