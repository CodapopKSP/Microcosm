//! The world and its tick pipeline.
//!
//! Each tick:
//! 1. Environment clock (and fields every few ticks).
//! 2. Rebuild spatial grids; deposit bodies into the light field; propagate light.
//! 3. **Think** (parallel, read-only): contacts, collision push, steering → one `Intent` per organism.
//! 4. **Act** (parallel, each organism mutates only itself): movement, metabolism, photosynthesis,
//!    temperature, healing, growth, aging.
//! 5. **Feed** (sequential, touches shared state): minerals, detritus, carcasses, hunting.
//! 6. Carcasses sink and decay; reproduction; deaths; statistics.
//!
//! Everything is deterministic for a given seed and config: parallel phases only write
//! per-organism outputs, and every organism has its own RNG.

use glam::Vec2;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::config::{Config, FeedingConfig, PhysicsConfig};
use crate::environment::{EnvEvent, Environment};
use crate::events::{Events, WorldEvent, barrier_height};
use crate::genome::{Genome, drive};
use crate::grid::{Entry, SpatialGrid};
use crate::modifiers;
use crate::organism::{Chase, Activity, Carcass, Chem, DeathCause, Grasp, Latch, Organism};
use crate::parts::BodyShape;
use crate::remodel;
use crate::rng::{Rng, mix64};
use crate::species::{SpeciesEvent, SpeciesRegistry};
use crate::stats::{Event, EventKind, EventLog, StatSample, Stats};
use crate::terrain::Terrain;
use crate::traits::{MAX_GRASPS, Traits};

/// The ticks per second that what's said here to happen "per tick" or "each look" is for. Worlds
/// with longer ticks have it scaled, to come to the same per second (see [`Pace`]).
const BASE_RATE: f32 = 30.0;
/// Seconds between updates of the fields (minerals, detritus, vents).
const FIELD_SECS: f32 = 0.2;
/// Max organisms considered per perception query (bounds cost in dense crowds).
const PERCEPTION_LIMIT: u32 = 96;
const NONE: u32 = u32::MAX;
/// Marks a tentacle's target as a carcass (else an organism).
const CARCASS: u32 = 1 << 31;
/// Ticks between steering decisions of motile organisms.
const STEER_INTERVAL: u64 = 2;
/// Seconds between refreshing the water current each organism feels (staggered by id).
const CURRENT_SECS: f32 = 4.0 / 30.0;
/// Ticks between light updates (bodies move a fraction of a unit per tick, so their shade
/// can lag a little). Halfway between, to stay clear of the fields' ticks.
const LIGHT_INTERVAL: u64 = 4;
/// How long after giving birth a hunter spares its own kind however hungry it is (sim seconds).
const SPARES_YOUNG: f32 = 20.0;
/// How long after a tentacle lets go of an organism its holdfast can't latch onto a body again
/// (sim seconds).
const PLUCKED_SECS: f32 = 3.0;
/// Ticks between full updates of drifters (see [`Organism::drifts`]), staggered by id. Each
/// covers that many ticks at once; in between, they only move.
const DRIFTER_INTERVAL: u64 = 2;
/// Bodies with a gap this small between them (in its body radii) count as right by an organism.
const CROWD_GAP: f32 = 1.5;
/// Partners this close (in the radii of either) can mate: those in a crowd barely touch.
const MATING_GAP: f32 = 0.25;
/// Bodies this close, relative to just touching, press on each other (fully once they touch).
const PRESSURE_REACH: f32 = 1.1;
/// How fast a squeezed body's pressure builds up, each look: per overlap beyond [`PRESSURE_SLACK`]
/// (both in radii of the smaller body). Much faster and crowds shake.
const PRESSURE_RATE: f32 = 0.3;
const PRESSURE_SLACK: f32 = 0.1;
const MAX_PRESSURE: f32 = 300.0;
/// How far one body's pressure can rise above that of those around it.
const PRESSURE_LEAD: f32 = 30.0;
/// The furthest others can push a body out of the way in a tick (in its radii). Two bodies stuck
/// on top of each other in a packed crowd would otherwise thrash about.
const MAX_PUSH: f32 = 0.1;
/// The most that push can change from one look to the next (in its radii), and the most that what
/// holds a body back can (units/s): sudden changes show as shaking, and set off its neighbours.
const PUSH_SLEW: f32 = 0.02;
const HOLD_SLEW: f32 = 1.0;
/// How much of a change in what holds a body back it takes on each look (all at once, bodies
/// meeting would bounce to and fro).
const HOLD_RESPONSE: f32 = 0.08;
/// Ticks between re-sorting organisms into spatial order (neighbours close in memory).
const SORT_INTERVAL: u64 = 100;
/// How much of the way out a hunter's front pushes prey that overlaps it, per tick.
const FRONT_PUSH: f32 = 0.6;
/// Drives weaker than this are ignored (skips sensing work for genes that drifted near neutral).
const MIN_DRIVE: f32 = 0.02;
/// Save format marker. Bumped when saves stop being loadable (v2: genome with parts and chemistry).
const SAVE_MAGIC: &[u8] = b"EVOSAVE2";
const OLD_SAVE_MAGIC: &[u8] = b"EVOSAVE1";

#[derive(Clone, Copy, Debug, Default)]
struct Intent {
    /// How much time its life moves on by this tick (s): one tick, or for drifters several at
    /// once and none in between.
    span: f32,
    heading: f32,
    throttle: f32,
    push: Vec2,
    /// What the bodies in its way take off its velocity.
    held: Vec2,
    /// How hard it's squeezed by those around it.
    pressure: f32,
    /// Several others are right by it.
    in_crowd: bool,
    attack: u32,
    carcass: u32,
    /// What each tentacle grabs (organism index, or carcass index | CARCASS; NONE = nothing).
    grabs: [u32; MAX_GRASPS],
    /// A bigger organism its holdfast can latch onto (NONE = none).
    latch: u32,
    /// Someone beside it to mate with.
    mate: Option<u32>,
    activity: Activity,
    /// How its chase goes from here, if that has changed.
    chase: Option<Chase>,
}

/// Short-lived visual effects for the viewer (not saved).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxKind {
    /// Prey swallowed whole: the viewer shows it slide into the hunter's mouth and be
    /// digested inside (purely visual; the prey is already dead).
    Engulf,
    /// A scavenger took a bite of a carcass.
    Scavenge,
    /// Meteor strike shockwave.
    Impact,
    /// Offspring bursting out of the host its parent lives in (see `Fx::burst`): the viewer
    /// shows it push through the host's wall. `pos` and `radius` are the host's.
    Burst,
}

#[derive(Clone, Copy, Debug)]
pub struct Fx {
    pub kind: FxKind,
    pub pos: Vec2,
    pub radius: f32,
    pub color: [f32; 3],
    pub tick: u64,
    /// The body it shows, for effects that draw an organism (a swallowed prey's corpse).
    pub body: Option<FxBody>,
    /// Who burst out of whom, for `FxKind::Burst`.
    pub burst: Option<FxBurst>,
}

/// Something bursting out of a host: offspring, or one that has outgrown it.
#[derive(Clone, Copy, Debug)]
pub struct FxBurst {
    pub host: u64,
    pub child: u64,
    /// The host's heading when it happened, and where on its body the offspring comes out
    /// (an angle from its heading).
    pub heading: f32,
    pub exit: f32,
    /// The first of its brood: the host's wall tears here, and its siblings follow it out.
    pub first: bool,
}

/// An organism's look, for an effect that draws it.
#[derive(Clone, Copy, Debug)]
pub struct FxBody {
    pub genome: Genome,
    pub part_sizes: Option<crate::parts::PartSizes>,
    pub heading: f32,
    pub seed: f32,
    /// The organism that swallowed it (so the viewer can follow it), if any.
    pub hunter: Option<u64>,
    /// The swallower's radius (0 if none): bigger mouths make louder swallows.
    pub hunter_radius: f32,
    /// It survived being swallowed and lives on inside (the viewer draws it there).
    pub alive: bool,
}

impl FxKind {
    /// How long the effect lasts, in sim seconds.
    pub fn duration(self) -> f32 {
        match self {
            FxKind::Engulf => 3.0,
            FxKind::Scavenge => 0.7,
            FxKind::Impact => 6.0,
            FxKind::Burst => 2.2,
        }
    }
}

/// Don't emit more than one bite/scavenge effect per organism within this many seconds.
const FX_THROTTLE_SECS: f32 = 0.4;
/// Seconds a tear from a bite takes to open, stays open after the last bite, and takes to heal.
const TEAR_OPEN: f32 = 0.3;
const TEAR_HOLD: f32 = 0.4;
const TEAR_HEAL: f32 = 1.2;
pub(crate) const MAX_FX: usize = 20_000;

/// Accumulated wall-clock time per phase (seconds), for profiling and the debug overlay.
#[derive(Clone, Debug, Default)]
pub struct Timings {
    pub ticks: u64,
    pub environment: f64,
    pub staging: f64,
    pub grids: f64,
    pub light: f64,
    pub think: f64,
    pub act: f64,
    pub feed: f64,
    pub life: f64,
}

impl Timings {
    pub fn phases(&self) -> [(&'static str, f64); 8] {
        [
            ("environment", self.environment),
            ("staging", self.staging),
            ("grids", self.grids),
            ("light", self.light),
            ("think", self.think),
            ("act", self.act),
            ("feed", self.feed),
            ("life", self.life),
        ]
    }

    /// Mean milliseconds per tick for each phase.
    pub fn per_tick_ms(&self) -> [(&'static str, f64); 8] {
        let n = self.ticks.max(1) as f64;
        self.phases().map(|(name, t)| (name, t * 1000.0 / n))
    }
}

/// One organism's trade with the water during feed.
#[derive(Clone, Copy, Default)]
struct Uptake {
    /// Its chemistry cell and detritus cell.
    idx: u32,
    d_idx: u32,
    /// What it released during act, and its toxin signature.
    chem: Chem,
    hue: Vec2,
    alive: bool,
    /// Touches a carcass or prey, or holds something: fed one at a time afterwards.
    active: bool,
    /// What it takes per unit concentration (capped so it can't take more than the cell holds).
    k_minerals: f32,
    k_nutrients: f32,
    k_detritus: f32,
    /// Room left in its nutrient store.
    room: f32,
    /// Wanted, then taken.
    minerals: f32,
    nutrients: f32,
    detritus: f32,
    /// What it couldn't store and gave back.
    excess_energy: f32,
    excess_nutrients: f32,
    /// Its strike at prey this tick (decided up front, applied prey by prey).
    strike: Strike,
    /// Index of its strike's outcome in `Scratch::taken`.
    strike_slot: u32,
    /// Energy it couldn't digest, released as detritus.
    undigested: f32,
}

/// A hunter's strike at the prey it touches.
#[derive(Clone, Copy)]
struct Strike {
    prey: u32,
    hunter: u32,
    /// Swallowed whole (the roll succeeded), else a bite of `bite` mass.
    engulf: bool,
    /// Swallowed, and it survived to live inside the hunter.
    alive: bool,
    bite: f32,
    /// Spines facing the attack.
    spikes: f32,
    hunter_pos: Vec2,
}

impl Default for Strike {
    fn default() -> Self {
        Self {
            prey: NONE,
            hunter: NONE,
            engulf: false,
            alive: false,
            bite: 0.0,
            spikes: 0.0,
            hunter_pos: Vec2::ZERO,
        }
    }
}

/// What a strike took from its prey.
#[derive(Clone, Copy, Default)]
struct Taken {
    mass: f32,
    energy: f32,
    nutrients: f32,
    /// The prey's toxin (poisons the hunter by the mass taken).
    toxin: f32,
    killed: bool,
}

struct Scratch {
    grid: SpatialGrid,
    carcass_grid: SpatialGrid,
    /// The bulbs of lures (`index` is whose).
    lure_grid: SpatialGrid,
    /// Those looking for a mate.
    mate_grid: SpatialGrid,
    mate_entries: Vec<Entry>,
    intents: Vec<Intent>,
    entries: Vec<Entry>,
    carcass_entries: Vec<Entry>,
    lure_entries: Vec<Entry>,
    uptakes: Vec<Uptake>,
    /// Light has been computed since the world was made or loaded.
    lit: bool,
    /// Whether any organism may be latched onto another (else there's no need to look).
    latched: bool,
    /// Strikes as (prey, hunter), grouped by prey; and what each took.
    strikes: Vec<(u32, u32)>,
    taken: Vec<Taken>,
    /// Per cell: minerals and nutrients wanted (chemistry grid), detritus wanted (detritus grid).
    demand: [Vec<f32>; 3],
}

impl Scratch {
    fn new(config: &Config) -> Self {
        let (w, h) = (config.world.width, config.world.height);
        Self {
            grid: SpatialGrid::with_levels(
                w,
                h,
                // Nearly all bodies are microbes (radius ≤ 2.5): a fine level just for them.
                &[(12.0, 2.5), (32.0, 16.0), (128.0, 64.0), (512.0, 256.0)],
            ),
            carcass_grid: SpatialGrid::new(w, h, 64.0, 4.0, 3),
            lure_grid: SpatialGrid::new(w, h, 64.0, 4.0, 3),
            mate_grid: SpatialGrid::new(w, h, 64.0, 4.0, 3),
            mate_entries: Vec::new(),
            intents: Vec::new(),
            entries: Vec::new(),
            carcass_entries: Vec::new(),
            lure_entries: Vec::new(),
            uptakes: Vec::new(),
            lit: false,
            latched: true,
            strikes: Vec::new(),
            taken: Vec::new(),
            demand: Default::default(),
        }
    }
}

/// The whole simulation state.
///
/// Save compatibility: saves use named fields, so a field added later must carry
/// `#[serde(default)]` (or `default = "..."`) for older saves to keep loading.
#[derive(Serialize, Deserialize)]
pub struct World {
    pub config: Config,
    pub tick: u64,
    pub organisms: Vec<Organism>,
    pub carcasses: Vec<Carcass>,
    pub env: Environment,
    pub terrain: Terrain,
    pub species: SpeciesRegistry,
    #[serde(default)]
    pub stats: Stats,
    #[serde(default)]
    pub events: EventLog,
    /// Active random events (plagues, upwellings, impact winters, barriers).
    pub happenings: Events,
    pub ancestor: Genome,
    /// The second founding lineage at the vents, and its root species.
    #[serde(default)]
    pub vent_ancestor: Option<Genome>,
    #[serde(default)]
    pub vent_species: Option<u32>,
    pub next_id: u64,
    /// Everything has died (logged once; the world goes on empty).
    #[serde(default)]
    pub life_ceased: bool,
    /// Species the viewer recorded in the field notebook (doesn't affect the simulation).
    #[serde(default)]
    pub notebook: crate::notebook::Notebook,
    pub(crate) rng: Rng,
    #[serde(skip)]
    scratch: Option<Scratch>,
    #[serde(skip)]
    pub timings: Timings,
    /// Visual effects from recent ticks (for the viewer).
    #[serde(skip)]
    pub fx: Vec<Fx>,
}

#[inline]
fn wrap_angle(a: f32) -> f32 {
    let mut a = a % std::f32::consts::TAU;
    if a > std::f32::consts::PI {
        a -= std::f32::consts::TAU;
    } else if a < -std::f32::consts::PI {
        a += std::f32::consts::TAU;
    }
    a
}

/// Unit vector scaled so its length saturates at 1.
#[inline]
fn saturate(v: Vec2) -> Vec2 {
    let l = v.length();
    if l > 1.0 { v / l } else { v }
}

/// Direction of a gradient, with a magnitude that saturates for strong gradients.
#[inline]
fn gradient_drive(g: Vec2, gain: f32) -> Vec2 {
    let l = g.length();
    if l < 1e-9 {
        Vec2::ZERO
    } else {
        g / l * (l * gain).min(1.0)
    }
}

/// Mutable references to two distinct elements.
fn pair_mut<T>(v: &mut [T], i: usize, j: usize) -> (&mut T, &mut T) {
    assert_ne!(i, j);
    if i < j {
        let (a, b) = v.split_at_mut(j);
        (&mut a[i], &mut b[0])
    } else {
        let (a, b) = v.split_at_mut(i);
        (&mut b[0], &mut a[j])
    }
}

/// Where an organism can eat: fully at its mouth (an arc in front of its head), and through the
/// rest of its body surface as well as `feeding.body_contact` says (normally not at all). Tentacles don't eat; each grasps one thing within reach of its
/// base and pulls it to the mouth.
#[derive(Clone, Copy)]
struct Reach {
    center: Vec2,
    radius: f32,
    mouth: Vec2,
    mouth_radius: f32,
    /// The arc it eats through: the middle of the head's rounded front, which way it faces, how
    /// far it reaches and the cosine of half its angle.
    head: Vec2,
    facing: Vec2,
    bite_reach: f32,
    half_arc_cos: f32,
    /// Tentacle grasps: world center (the tentacle's base), radius and pull strength.
    grasps: [(Vec2, f32, f32); MAX_GRASPS],
    grasp_count: usize,
    /// How well it eats through its body surface, away from the mouth (0..1).
    body: f32,
    extent: f32,
}

impl Reach {
    fn new(pos: Vec2, heading: f32, radius: f32, t: &Traits, fc: &FeedingConfig) -> Reach {
        let rot = Vec2::from_angle(heading);
        let place = |x: f32, y: f32| pos + rot.rotate(Vec2::new(x, y)) * radius;
        let mouth = place(t.mouth_offset, 0.0);
        let mouth_radius = t.mouth_radius * radius;
        // The head's front is round, about as wide as the head: a round cell's is the whole
        // cell, a long body's just the end of it. (`Traits::decode` sizes the mouth from it.)
        let front = t.mouth_offset + t.mouth_radius;
        let nose = t.mouth_offset + 0.6 * t.mouth_radius;
        let head = nose - t.mouth_radius / crate::traits::MOUTH_WIDTH;
        let half_arc = (0.5 * fc.mouth_arc).clamp(0.0, 180.0).to_radians();
        let mut extent = radius.max(mouth.distance(pos) + mouth_radius);
        let mut grasps = [(Vec2::ZERO, 0.0, 0.0); MAX_GRASPS];
        let grasp_count = t.grasp_count as usize;
        for (g, z) in grasps.iter_mut().zip(&t.grasps[..grasp_count]) {
            *g = (place(z.x, z.y), z.radius * radius, z.strength);
            extent = extent.max(g.0.distance(pos) + g.1);
        }
        Reach {
            center: pos,
            radius,
            mouth,
            mouth_radius,
            head: place(head, 0.0),
            facing: rot,
            bite_reach: (front - head) * radius,
            half_arc_cos: half_arc.cos(),
            grasps,
            grasp_count,
            body: fc.body_contact,
            extent,
        }
    }

    /// Distance from the center that covers everything reachable.
    fn extent(&self) -> f32 {
        self.extent
    }

    /// How well a body at `pos` with `radius` can be eaten: 1 if it's close in front of the mouth
    /// (its center within the mouth's arc), `body` if it only touches the body elsewhere, 0 out
    /// of reach.
    fn touches(&self, pos: Vec2, radius: f32) -> f32 {
        let b = self.radius + radius;
        if self.at_mouth(pos, radius) {
            1.0
        } else if pos.distance_squared(self.center) < b * b {
            self.body
        } else {
            0.0
        }
    }

    /// Whether a body at `pos` with `radius` is close in front of the mouth.
    fn at_mouth(&self, pos: Vec2, radius: f32) -> bool {
        let to = pos - self.head;
        let dist = to.length();
        dist < self.bite_reach + radius && to.dot(self.facing) >= dist * self.half_arc_cos
    }

    /// Half the width of its head.
    fn half_width(&self) -> f32 {
        self.mouth_radius / crate::traits::MOUTH_WIDTH
    }

    /// Whether a body at `pos` is tucked in behind the mouth, against a long body's front:
    /// swimming on only takes it along.
    fn tucked_in(&self, pos: Vec2, radius: f32) -> bool {
        let to = pos - self.center;
        let along = to.dot(self.facing);
        let beside = to.dot(self.facing.perp()).abs();
        along > 0.0
            && along < (self.head - self.center).dot(self.facing)
            && beside < 1.15 * self.half_width() + radius
            && !self.at_mouth(pos, radius)
    }

    /// Which tentacles (bit k = grasp k) can reach a body at `pos` with `radius`.
    fn grasping(&self, pos: Vec2, radius: f32) -> u8 {
        let mut mask = 0;
        for (k, &(c, r, _)) in self.grasps[..self.grasp_count].iter().enumerate() {
            if pos.distance_squared(c) < (r + radius) * (r + radius) {
                mask |= 1 << k;
            }
        }
        mask
    }

    /// Give a body in reach to the first free tentacle that reaches it; returns that tentacle.
    fn grab(&self, free: &mut u8, pos: Vec2, radius: f32) -> Option<usize> {
        if *free == 0 {
            return None;
        }
        let m = self.grasping(pos, radius) & *free;
        (m != 0).then(|| {
            let k = m.trailing_zeros() as usize;
            *free &= !(1 << k);
            k
        })
    }
}

/// A hunter's strike at the prey touching it, decided from the state at the start of feeding:
/// swallowed whole if small enough (and the roll succeeds), otherwise a bite. `None` (a strike
/// with no prey) if it doesn't touch living prey or the swallow fails.
fn strike(
    hunter: &Organism,
    i: usize,
    prey: &Organism,
    j: usize,
    config: &Config,
    tick: u64,
) -> Strike {
    let fc = &config.feeding;
    let dt = config.time.dt;
    let t = &hunter.traits;
    let r = hunter.radius;
    let reach = Reach::new(hunter.pos, hunter.heading, r, t, fc);
    let contact = reach.touches(prey.pos, prey.radius);
    if prey.dead.is_some() || contact <= 0.0 {
        return Strike::default();
    }
    // Plates and spines only guard the side the attack comes from.
    let from = hunter.pos - prey.pos;
    let (armor, spikes) = prey
        .traits
        .defense_toward(from.y.atan2(from.x) - prey.heading);
    let protection = 1.0 - fc.armor_protection * armor;
    let mut st = Strike {
        prey: j as u32,
        hunter: i as u32,
        spikes,
        hunter_pos: hunter.pos,
        ..Default::default()
    };
    if prey.radius <= fc.engulf_ratio * r {
        // Holding on with a holdfast makes it hard to swallow, by what it's holding.
        let hold = if prey.latch.is_some() {
            fc.latch_engulf_resist.max(1e-3)
        } else if prey.anchored {
            fc.anchor_engulf_resist.max(1e-3)
        } else {
            1.0
        };
        // The smaller it is, the faster it goes down: small prey pours in.
        let smaller = fc.engulf_ratio * r / prey.radius.max(1e-3);
        let rate = fc.engulf_rate * smaller.powf(fc.engulf_size_power);
        let p = rate * t.hunt * protection * contact * dt / hold;
        let mut rng = Rng::new(hunter.rng_seed_for(tick) ^ (i as u64) << 1 ^ 0x5717_1CE5);
        if !rng.chance(p) {
            return Strike::default();
        }
        st.engulf = true;
        st.alive = rng.chance(crate::symbiosis::survival(prey, hunter, config));
    } else {
        st.bite = fc.bite_rate * t.hunt * (0.2 + 1.8 * t.jaws) * r * r * dt * protection * contact;
        if st.bite <= 0.0 {
            return Strike::default();
        }
    }
    st
}

/// Apply a strike to its prey: swallow it whole or bite off a piece. Returns what was taken.
fn take_from_prey(
    prey: &mut Organism,
    st: &Strike,
    config: &Config,
    tick: u64,
    min_condition: f32,
) -> Taken {
    let mut got = Taken {
        toxin: prey.traits.toxin,
        ..Default::default()
    };
    if st.engulf {
        prey.swallowed = Some((st.hunter, st.alive));
        prey.dead = Some(DeathCause::Eaten);
        if st.alive {
            // It lives on inside the hunter (moved there with the dead, `remove_dead`).
            got.toxin = 0.0;
            return got;
        }
        got.mass = prey.mass;
        got.energy = prey.body_value(config);
        got.nutrients = prey.body_nutrients(config);
        prey.nutrients = 0.0;
        got.killed = true;
        return got;
    }
    let dm = st.bite.min(prey.mass);
    if dm <= 0.0 {
        return got;
    }
    let frac = dm / prey.mass;
    let reserves = prey.energy.max(0.0) * frac;
    prey.energy -= reserves;
    let stored = prey.nutrients.max(0.0) * frac;
    prey.nutrients -= stored;
    got.nutrients = dm * config.chemistry.nutrient_per_mass + stored;
    got.mass = dm;
    got.energy = dm * config.metabolism.body_energy + reserves;
    prey.hp -= dm * prey.traits.hp_factor;
    prey.set_mass(prey.mass - dm);
    // A fresh tear opens where it's bitten; one already open shifts there only slowly, so it
    // doesn't jump about as they turn, or between several hunters.
    let side = wrap_angle((st.hunter_pos - prey.pos).to_angle() - prey.heading);
    if prey.tear <= 0.0 {
        prey.hurt_dir = side;
        prey.torn_tick = tick;
    } else {
        let turn = wrap_angle(side - prey.hurt_dir);
        prey.hurt_dir = wrap_angle(prey.hurt_dir + 0.01 * turn);
    }
    prey.hurt_tick = tick;
    if prey.hp <= 0.0 || prey.condition() < min_condition {
        prey.dead = Some(DeathCause::Predation);
        got.killed = true;
    }
    got
}

/// Tentacles drag a held body toward the mouth, around the side of the body if it's behind; the
/// pull is shared by mass (an anchored organism doesn't budge). Returns how far each moves.
fn tentacle_pull(
    reach: &Reach,
    target: Vec2,
    target_radius: f32,
    speed: f32,
    share: f32,
) -> (Vec2, Vec2) {
    let axis = (reach.mouth - reach.center).normalize_or_zero();
    let rel = target - reach.center;
    let (along, head) = (rel.dot(axis), (reach.head - reach.center).dot(axis));
    let side = if axis.perp_dot(rel) >= 0.0 { 1.0 } else { -1.0 };
    let aim = if along < 0.0 {
        // (A little forward of the side, so it carries on round to the mouth, not stop there.)
        reach.center + (axis.perp() * side + axis * 0.3) * (reach.radius + target_radius)
    } else if reach.at_mouth(target, target_radius) {
        // (Well in front of its head, or as it swims on it would keep overtaking it.)
        reach.head + reach.facing * (0.5 * (reach.bite_reach + target_radius))
    } else if along < head {
        // Forward along the side of a long body, not through it.
        let next = (along + 0.5 * reach.radius).min(head + 0.25 * reach.bite_reach);
        let round = (reach.radius * reach.radius - next * next).max(0.0).sqrt();
        let out = round.max(reach.half_width()) + target_radius;
        reach.center + axis * next + axis.perp() * (side * out)
    } else {
        // On round to right in front of the mouth, where it can be eaten.
        reach.head + reach.facing * (reach.bite_reach + target_radius)
    };
    let to = aim - target;
    let dist = to.length();
    if dist < 1e-4 || speed <= 0.0 {
        return (Vec2::ZERO, Vec2::ZERO);
    }
    let step = to / dist * speed.min(dist);
    (-step * (1.0 - share), step * share)
}

/// Share of a tentacle pull that moves the held body rather than the holder: the bigger body
/// stays put and the smaller one moves (a big hunter reels prey in; a small one hauls itself
/// to something bigger). An anchored holder never moves.
fn pull_share(holder_mass: f32, target_mass: f32, anchored: bool) -> f32 {
    if anchored || holder_mass >= target_mass {
        1.0
    } else {
        0.0
    }
}

/// How long a tick is, for what happens a bit each tick.
#[derive(Clone, Copy)]
struct Pace {
    dt: f32,
    /// How many ticks at [`BASE_RATE`] one tick is worth.
    scale: f32,
}

impl Pace {
    fn new(dt: f32) -> Pace {
        Pace {
            dt,
            scale: dt * BASE_RATE,
        }
    }

    /// The share to take each tick, where it would be `share` at the base rate.
    #[inline]
    fn share(self, share: f32) -> f32 {
        if self.scale == 1.0 {
            share
        } else {
            1.0 - self.keep(1.0 - share)
        }
    }

    /// The share to keep each tick, where it would be `share` at the base rate.
    #[inline]
    fn keep(self, share: f32) -> f32 {
        if self.scale == 1.0 {
            share
        } else {
            share.powf(self.scale)
        }
    }

    /// The whole number of ticks nearest to this many seconds.
    #[inline]
    fn ticks(self, secs: f32) -> u64 {
        ((secs / self.dt).round() as u64).max(1)
    }
}

struct ThinkCtx<'a> {
    pace: Pace,
    config: &'a Config,
    organisms: &'a [Organism],
    grid: &'a SpatialGrid,
    carcass_grid: &'a SpatialGrid,
    lure_grid: &'a SpatialGrid,
    mate_grid: &'a SpatialGrid,
    env: &'a Environment,
    tick: u64,
}

/// What sets off an organism's behaviour modifiers, as things are for it now.
fn modifier_state(
    o: &Organism,
    crowded: bool,
    config: &Config,
    env: &Environment,
    tick: u64,
) -> modifiers::State {
    let fullness = (o.energy / o.max_energy().max(1e-6)).clamp(0.0, 1.0);
    let noon = config.light.surface_intensity.max(1e-6);
    modifiers::State {
        fullness,
        gestation: o.gestation(),
        grown: o.grown,
        condition: o.condition(),
        since_bitten: if o.hurt_tick > 0 {
            tick.saturating_sub(o.hurt_tick) as f32 * config.time.dt
        } else {
            f32::INFINITY
        },
        crowded,
        light: env.light.level_at(o.pos) / noon,
    }
}

/// How an organism gets its mouth to food: it swims on as it turns, so the mouth of one that turns
/// slowly, or of a long one, goes round in a circle and never reaches what's inside it.
struct Pursuit {
    pos: Vec2,
    mouth: Vec2,
    /// How far from the middle of the mouth it can bite.
    bite: f32,
    /// The way it swims.
    ahead: Vec2,
    /// The radius of the circle it turns in, and of its mouth's.
    turning: f32,
    mouth_circle: f32,
    /// The side it's in the middle of turning to (1 left, -1 right, 0 neither).
    turning_to: f32,
    speed: f32,
    turn_rate: f32,
}

impl Pursuit {
    fn new(o: &Organism, reach: &Reach, onward: f32) -> Pursuit {
        let t = &o.traits;
        let (mut speed, mut turn_rate) = (t.speed_coeff, t.turn_rate);
        if o.touching {
            speed = speed.max(t.crawl_coeff);
            turn_rate = turn_rate.max(t.walk_turn);
        }
        let speed = speed * o.radius.sqrt();
        let ahead = Vec2::from_angle(onward);
        // (One that can also swim sideways gets there without turning.)
        let side = |a: f32| t.swim_toward(t.move_axis + a);
        let quarter = std::f32::consts::FRAC_PI_2;
        let sideways = side(quarter).min(side(-quarter)) / t.speed_coeff.max(1e-6);
        let must_turn = if turn_rate > 0.0 { (1.0 - sideways).clamp(0.0, 1.0) } else { 0.0 };
        let turning = must_turn * speed / turn_rate.max(1e-3);
        let front = must_turn * (reach.mouth - o.pos).dot(ahead).max(0.0);
        let turn_left = wrap_angle(o.steer_heading - onward);
        Pursuit {
            pos: o.pos,
            mouth: reach.mouth,
            bite: reach.mouth_radius,
            ahead,
            turning,
            mouth_circle: turning.hypot(front),
            turning_to: if turn_left.abs() > 0.5 { turn_left.signum() } else { 0.0 },
            speed,
            turn_rate,
        }
    }

    /// Whether its mouth can get to food there by just turning toward it.
    fn can_reach(&self, at: Vec2, radius: f32) -> bool {
        let to = at - self.pos;
        let left = self.ahead.perp();
        let center = left * self.turning * to.dot(left).signum();
        to.distance(center) > self.mouth_circle - self.bite - radius
    }

    /// Roughly how far it has to swim to get its mouth to food there.
    fn way_to(&self, at: Vec2, radius: f32) -> f32 {
        let gap = (at.distance(self.mouth) - self.bite - radius).max(0.0);
        let to = (at - self.pos).normalize_or_zero();
        let facing = to.dot(self.ahead);
        let turn = (1.0 - facing) * std::f32::consts::FRAC_PI_2 * self.turning;
        // (Out of its reach: it would have to swim off and come back.)
        let detour = if self.can_reach(at, radius) { 0.0 } else { 6.0 * self.mouth_circle };
        // (With food behind it on both sides, it goes on round the way it's turning, or it would
        // keep changing its mind and face neither.)
        let back = facing < 0.7 && self.ahead.perp_dot(to) * self.turning_to < 0.0;
        let back = if back { 6.0 * self.mouth_circle } else { 0.0 };
        gap + turn + detour + back
    }

    /// Whether food there is on its way as it leaves.
    fn on_the_way(&self, at: Vec2, radius: f32) -> bool {
        (at - self.pos).normalize_or_zero().dot(self.ahead) > 0.7 && self.can_reach(at, radius)
    }

    /// Whether food there is so close that it should have it within a turn or so.
    fn is_by(&self, at: Vec2, radius: f32) -> bool {
        at.distance(self.pos) < 1.3 * (self.mouth_circle + self.bite) + radius
    }

    /// How long it tries for food right by it (s): about the time it takes to turn right round.
    fn patience(&self) -> f32 {
        (std::f32::consts::TAU / self.turn_rate.max(1e-3) + 1.0).clamp(3.0, 20.0)
    }

    /// How long it then swims off for (s): far enough to come round on what was beside it.
    fn leaving_time(&self) -> f32 {
        (5.0 * self.mouth_circle / self.speed.max(1e-3)).clamp(2.0, 12.0)
    }
}

fn think(i: usize, o: &Organism, ctx: &ThinkCtx) -> Intent {
    let cfg = ctx.config;
    let t = &o.traits;
    let r = o.radius;
    let pos = o.pos;
    // (Where it wants to move, not where it faces: with nowhere to go, the way it best moves as it
    // is now, so it doesn't turn.)
    let onward = o.heading + t.move_axis;
    let mut intent = Intent {
        span: o.update_secs(cfg),
        heading: onward,
        throttle: 0.0,
        push: o.push,
        held: o.held,
        pressure: o.pressure,
        in_crowd: o.in_crowd,
        attack: NONE,
        carcass: NONE,
        grabs: [NONE; MAX_GRASPS],
        latch: NONE,
        mate: None,
        activity: Activity::Drifting,
        chase: None,
    };
    if o.drifts() && !(o.id + ctx.tick).is_multiple_of(DRIFTER_INTERVAL) {
        // Between its updates it goes on moving, and being pushed, the same way.
        intent.span = 0.0;
        intent.activity = o.activity;
        return intent;
    }
    // Kin are the same species. Hunters spare kin unless they're starving, and even then for a
    // while after giving birth, which leaves them hungry right beside their young.
    let hunger = 1.0 - (o.energy / o.max_energy().max(1e-6)).clamp(0.0, 1.0);
    let spares_kin = hunger < cfg.feeding.kin_hunger
        || o.budded_tick > 0
            && ctx.tick.saturating_sub(o.budded_tick) as f32 * cfg.time.dt < SPARES_YOUNG;
    let spares = |e: &Entry| e.species == o.species && spares_kin;

    // Contacts: soft collision push, a prey candidate at the mouth or body, and one target for
    // each tentacle that reaches something.
    let mass = r * r;
    let hunts = t.hunt > 0.0;
    let reach = Reach::new(pos, o.heading, r, t, &cfg.feeding);
    let mut prey: Option<(u32, f32)> = None;
    // A tentacle keeps hold of what it held last tick while that's still in its reach, so prey
    // is reeled in one at a time rather than swapped for whatever else is near; only free
    // tentacles pick up something new. (One whose catch is gone is free again next tick.)
    let mut holding: u8 = 0;
    for (k, g) in o.grasps.iter().enumerate().take(reach.grasp_count) {
        if g.holding(ctx.tick) {
            holding |= 1 << k;
        }
    }
    let mut free: u8 = ((1u16 << reach.grasp_count) - 1) as u8 & !holding;
    let kept = |holding: &mut u8, mask: u8, held: &dyn Fn(&Grasp) -> bool| {
        let k = (0..reach.grasp_count)
            .find(|&k| *holding & mask & (1 << k) != 0 && held(&o.grasps[k]))?;
        *holding &= !(1 << k);
        Some(k)
    };
    let mut push = Vec2::ZERO;
    // Its velocity once bodies in its way hold it back: it doesn't run into one faster than that
    // one moves itself. So a crowd drifts with the water like a raft, and doesn't squeeze
    // together where everything in it presses the same way (toward the light, a vent, the
    // surface it floats up to) or where currents meet.
    let wants = o.wants(&cfg.physics);
    let mut going = wants;
    // In a big crowd that isn't enough: a little gives at every layer. So pressure builds up in
    // bodies while they overlap, and pushes them from where it's high to where it's low until
    // they barely do.
    let (mut squeeze, mut deepest) = (Vec2::ZERO, -1.0f32);
    let (mut around, mut pressing) = (0.0, 0.0);
    // Others this close are right by it: with several, it's in a crowd and doesn't jitter.
    let close = CROWD_GAP * r;
    let mut neighbours = 0;
    let latched = o.latch.map_or(NONE, |l| l.index);
    let latch_size = cfg.symbiosis.latch_max_radius;
    let mut latch_radius = 0.0;
    // What's latched onto its own body away from the mouth is no prey without tentacles to pull
    // it off: however it turns, that turns along with it.
    let out_of_reach = |e: &Entry| {
        reach.grasp_count == 0
            && e.radius <= latch_size * r
            && ctx.organisms[e.index as usize]
                .latch
                .is_some_and(|l| l.index as usize == i)
            && !reach.at_mouth(e.pos, e.radius)
    };
    let mut touch = |e: &Entry| {
        if e.index as usize == i {
            return true;
        }
        let d = e.pos - pos;
        let dist2 = d.length_squared();
        let min = r + e.radius;
        neighbours += (dist2 < (min + close).powi(2)) as u32;
        // Bodies held together by a holdfast don't push each other apart. (Checked only for
        // those that overlap: it reads the other organism, which is likely not in the cache.)
        let held = || {
            latched == e.index
                || e.radius <= latch_size * r
                    && ctx.organisms[e.index as usize]
                        .latch
                        .is_some_and(|l| l.index as usize == i)
        };
        let nearly = min * PRESSURE_REACH;
        if dist2 < nearly * nearly && (!hunts || spares(e)) && !held() {
            let dist = dist2.sqrt().max(1e-4);
            let share = e.radius * e.radius / (mass + e.radius * e.radius);
            let touching = ((nearly - dist) / (nearly - min)).min(1.0);
            let theirs = ctx.organisms[e.index as usize].pressure;
            let both = 0.5 * (o.pressure + theirs);
            around += theirs * touching;
            pressing += touching;
            squeeze -= d / dist * both * touching * (2.0 * share).min(1.0);
            deepest = deepest.max((min - dist) / r.min(e.radius));
        }
        if dist2 < min * min && !held() {
            if t.anchor > 0.0 && r <= latch_size * e.radius && e.radius > latch_radius {
                latch_radius = e.radius;
                intent.latch = e.index;
            }
            let dist = dist2.sqrt();
            let dir = if dist > 1e-4 {
                d / dist
            } else {
                let h = mix64((i as u64) << 32 | e.index as u64);
                Vec2::from_angle((h >> 40) as f32 / (1u64 << 24) as f32 * std::f32::consts::TAU)
            };
            let other_mass = e.radius * e.radius;
            let share = other_mass / (mass + other_mass);
            push -= dir * (min - dist) * share;
            // (Something much smaller is no obstacle, nor is prey.)
            if !hunts || spares(e) {
                let deep = (min - dist) / r.min(e.radius) * cfg.physics.crowd_blocking;
                let closing = (going - ctx.organisms[e.index as usize].moved).dot(dir);
                going -= dir * closing.max(0.0) * deep.min(1.0) * (2.0 * share).min(1.0);
            }
        }
        // Tentacles also pull off what's latched onto its own body, whether it hunts or not (and
        // then hold it away until it's out of reach).
        if !hunts && reach.grasp_count > 0 && e.radius <= latch_size * r && e.species != o.species {
            let other = &ctx.organisms[e.index as usize];
            let mask = reach.grasping(e.pos, e.radius);
            if let Some(k) = kept(&mut holding, mask, &|g| g.organism == Some(other.id)).or_else(|| {
                let on_it = other.latch.is_some_and(|l| l.index as usize == i);
                if on_it { reach.grab(&mut free, e.pos, e.radius) } else { None }
            }) {
                intent.grabs[k] = e.index;
            }
        }
        // (No use pulling at the body it's latched onto itself.)
        if hunts && !spares(e) {
            if prey.is_none_or(|(_, pr)| e.radius < pr)
                && reach.touches(e.pos, e.radius) > 0.0
                && !out_of_reach(e)
            {
                prey = Some((e.index, e.radius));
            }
            let id = ctx.organisms[e.index as usize].id;
            let mask = if latched == e.index { 0 } else { reach.grasping(e.pos, e.radius) };
            if let Some(k) = kept(&mut holding, mask, &|g| g.organism == Some(id))
                .or_else(|| reach.grab(&mut free, e.pos, e.radius))
            {
                intent.grabs[k] = e.index;
            }
        }
        true
    };
    // (Far enough to find those right by it.)
    let near = r + close;
    ctx.grid.query(pos, reach.extent().max(near), 0.0, &mut touch);
    intent.in_crowd = neighbours > cfg.physics.brownian_neighbours;
    let pace = ctx.pace;
    // (How far it's pushed in a tick, so its changes scale twice.)
    let max_push = MAX_PUSH * pace.scale;
    let stiffness = pace.share(cfg.physics.push_stiffness);
    let pushed = saturate(push * stiffness / (max_push * r).max(1e-3)) * max_push * r;
    let slew = PUSH_SLEW * pace.scale * pace.scale * r;
    intent.push = o.push + (pushed - o.push).clamp_length_max(slew);
    let held = going - wants + squeeze;
    intent.pressure = if deepest < 0.0 || cfg.physics.crowd_blocking <= 0.0 {
        pace.keep(0.8) * o.pressure
    } else {
        (o.pressure + PRESSURE_RATE * pace.scale * (deepest.min(1.0) - PRESSURE_SLACK))
            .min(around / pressing.max(1e-3) + PRESSURE_LEAD)
            .clamp(0.0, MAX_PRESSURE)
    };
    intent.held = o.held + ((held - o.held) * pace.share(HOLD_RESPONSE))
        .clamp_length_max(HOLD_SLEW * pace.scale);
    if held == Vec2::ZERO && intent.held.length_squared() < 0.01 {
        intent.held = held;
    }
    if let Some((j, _)) = prey {
        intent.attack = j;
    }

    // Carcass contact (at the mouth or body), and free tentacles grab carcasses too.
    let eats_carcasses = t.scavenge > 0.0 || t.hunt > 0.0;
    if eats_carcasses && !ctx.carcass_grid.is_empty() {
        ctx.carcass_grid.query(pos, reach.extent(), 0.0, |e| {
            if intent.carcass == NONE && reach.touches(e.pos, e.radius) > 0.0 {
                intent.carcass = e.index;
            }
            let mask = reach.grasping(e.pos, e.radius);
            let near = |g: &Grasp| g.organism.is_none() && g.pos.distance(e.pos) < e.radius.max(1.0);
            if let Some(k) =
                kept(&mut holding, mask, &near).or_else(|| reach.grab(&mut free, e.pos, e.radius))
            {
                intent.grabs[k] = e.index | CARCASS;
            }
            intent.carcass == NONE || free != 0 || holding != 0
        });
    }

    // The nearest it could mate with, if it's looking for one: beside it, or in sight.
    let courts = courting(o, ctx.tick) && !ctx.mate_grid.is_empty();
    let partner = |range: f32| {
        let mut nearest: Option<(f32, u32, Vec2)> = None;
        ctx.mate_grid.query(pos, range, 0.0, |e| {
            let to = e.pos - pos;
            let gap = to.length() - e.radius;
            if e.index as usize != i && gap < range && nearest.is_none_or(|n| gap < n.0) {
                let other = &ctx.organisms[e.index as usize];
                if SpeciesRegistry::can_mate((o.species, &o.genome), (e.species, &other.genome), cfg) {
                    nearest = Some((gap, e.index, to));
                }
            }
            true
        });
        nearest
    };
    if courts {
        intent.mate = partner(r * (1.0 + MATING_GAP)).map(|n| n.1);
    }

    if !t.is_motile() {
        return intent;
    }
    // Steering decisions are made every STEER_INTERVAL ticks (staggered by id); in between,
    // keep swimming on the last decision.
    if !(o.id + ctx.tick).is_multiple_of(STEER_INTERVAL) {
        intent.heading = o.steer_heading;
        intent.throttle = o.steer_throttle;
        intent.activity = o.activity;
        return intent;
    }

    // Steering by drives, as its modifiers have them just now.
    let (mut drives, mut restlessness) = (t.drives, t.restlessness);
    if t.modified {
        let state = modifier_state(o, intent.in_crowd, cfg, ctx.env, ctx.tick);
        modifiers::apply(&t.modifiers, &state, &mut drives, &mut restlessness);
    }
    let d = &drives;
    let fc = &cfg.feeding;
    let food = fc.hunger_min + (fc.hunger_max - fc.hunger_min) * hunger;
    let env = ctx.env;
    let cap = cfg.genes.sense_cap;

    // Two senses, each reaching the same distance all round. Sight (widened by eyes): light,
    // other bodies, carcasses. Smell (widened by antennae): what's in the water (minerals,
    // detritus, oxygen) and its temperature.
    let sight = (t.sight_radii * r).min(cap);
    let smell_d = (t.smell_radii * r).min(cap);
    let smell = |field: &crate::field::Field| field.gradient(pos, smell_d.max(field.cell));
    let mut foraging = Vec2::ZERO;
    if d[drive::MINERALS].abs() > MIN_DRIVE {
        let here = env.minerals.sample(pos);
        let g = smell(&env.minerals) / (here + 1e-3);
        foraging += d[drive::MINERALS] * food * gradient_drive(g, 30.0);
    }
    let mut carrion = Vec2::ZERO;
    if d[drive::CARRION].abs() > MIN_DRIVE {
        let here = env.detritus.sample(pos);
        let g = smell(&env.detritus) / (here + 1e-3);
        carrion += gradient_drive(g, 30.0);
    }
    let mut steer = Vec2::ZERO;
    if d[drive::WARMTH].abs() > MIN_DRIVE {
        let g = smell(&env.temperature);
        steer += d[drive::WARMTH] * gradient_drive(g, 20.0);
    }
    if d[drive::OXYGEN].abs() > MIN_DRIVE {
        let here = env.oxygen.sample(pos);
        let g = smell(&env.oxygen) / (here + 0.05);
        steer += d[drive::OXYGEN] * gradient_drive(g, 30.0);
    }
    // Crowding (touch): which way the bodies packed right around it are.
    let mut crowding = Vec2::ZERO;
    if d[drive::CROWDING].abs() > MIN_DRIVE {
        let near = 3.0 * r;
        ctx.grid.query(pos, near, 0.0, |e| {
            if e.index as usize != i {
                let delta = e.pos - pos;
                let (dist, edge) = (delta.length(), near + e.radius);
                if dist > 1e-4 && dist < edge {
                    crowding += delta / dist * (1.0 - dist / edge);
                }
            }
            true
        });
        crowding = d[drive::CROWDING] * saturate(crowding);
        steer += crowding;
    }

    if d[drive::LIGHT].abs() > MIN_DRIVE {
        // Brighter on one side than the other: that way.
        let level = |p: Vec2| env.light.level_at(p);
        let here = level(pos).max(1e-4);
        let dist = sight.clamp(env.light.cell, 400.0);
        let (dx, dy) = (Vec2::X * dist, Vec2::Y * dist);
        let g = Vec2::new(
            level(pos + dx) - level(pos - dx),
            level(pos + dy) - level(pos - dy),
        ) * (0.25 / here);
        foraging += d[drive::LIGHT] * food * gradient_drive(g, 8.0);
    }
    steer += foraging;

    let mut hunting = Vec2::ZERO;
    let mut fleeing = Vec2::ZERO;
    let mut schooling = Vec2::ZERO;
    let range = sight;
    // What it's after, it goes for where its mouth gets to soonest, not for the nearest to its
    // middle; leaving, only for what's on its way.
    let after_prey = d[drive::SMALLER] > MIN_DRIVE;
    let after_carrion = d[drive::CARRION] > MIN_DRIVE && eats_carcasses;
    let pursuit = (after_prey || after_carrion).then(|| Pursuit::new(o, &reach, onward));
    let leaving = pursuit.is_some() && ctx.tick < o.chase.leave_until;
    let way_to = |wanted: bool, at: Vec2, radius: f32, dist: f32| match &pursuit {
        Some(p) if wanted && leaving && !p.on_the_way(at, radius) => f32::MAX,
        // (Aiming for that, it would swim straight on for ever, taking it along.)
        Some(_) if wanted && reach.tucked_in(at, radius) => f32::MAX,
        Some(p) if wanted => p.way_to(at, radius),
        _ => dist,
    };
    let (mut prey_by, mut carrion_by) = (false, false);
    // (What a tentacle has hold of comes to the mouth by itself.)
    let grabs = intent.grabs;
    let in_hand = |index: u32| reach.grasp_count > 0 && grabs.contains(&index);
    // Food tucked in behind its mouth, and no other: it veers off, away from that side, to shake
    // it off.
    let mut shake_off = None;
    let veer = |at: Vec2| {
        let side = if (at - pos).dot(Vec2::from_angle(o.heading).perp()) > 0.0 { -1.0 } else { 1.0 };
        Vec2::from_angle(onward + side * std::f32::consts::FRAC_PI_3)
    };
    if range > r {
        let mut nearest_smaller = f32::MAX;
        let mut seen = 0u32;
        ctx.grid.query(pos, range, r / 8.0, |e| {
            if e.index as usize == i {
                return true;
            }
            let delta = e.pos - pos;
            let edge = range + e.radius;
            let dist2 = delta.length_squared();
            if dist2 >= edge * edge || dist2 < 1e-8 {
                return true;
            }
            let dist = dist2.sqrt();
            let dir = delta / dist;
            seen += 1;
            let closeness = 1.0 - dist / edge;
            if spares(e) {
                schooling += dir * closeness;
            } else if e.radius < 0.8 * r {
                if after_prey && in_hand(e.index) {
                    return seen < PERCEPTION_LIMIT;
                }
                let way = way_to(after_prey, e.pos, e.radius, dist);
                if after_prey && reach.tucked_in(e.pos, e.radius) && !out_of_reach(e) {
                    shake_off = Some(veer(e.pos));
                }
                if way < nearest_smaller && !out_of_reach(e) {
                    nearest_smaller = way;
                    hunting = dir;
                    prey_by = pursuit.as_ref().is_some_and(|p| p.is_by(e.pos, e.radius));
                }
            } else if e.radius > 1.25 * r {
                fleeing += dir * closeness;
            }
            seen < PERCEPTION_LIMIT
        });
        // The anglerfish trick: a lure passes for a creature the size of its bulb, except to the
        // lure's own kind (and to itself). As with real ones, the small ones escape its notice.
        let minds = d[drive::SMALLER].abs().max(d[drive::LARGER].abs()) > MIN_DRIVE;
        if minds && !ctx.lure_grid.is_empty() {
            let least = r / 8.0;
            ctx.lure_grid.query(pos, range, least, |e| {
                let delta = e.pos - pos;
                let (dist, reach) = (delta.length(), range + e.radius);
                if e.species == o.species || e.radius < least || dist >= reach || dist < 1e-4 {
                    return true;
                }
                let dir = delta / dist;
                if e.radius < 0.8 * r {
                    let way = way_to(after_prey, e.pos, e.radius, dist);
                    if way < nearest_smaller {
                        nearest_smaller = way;
                        hunting = dir;
                        prey_by = pursuit.as_ref().is_some_and(|p| p.is_by(e.pos, e.radius));
                    }
                } else if e.radius > 1.25 * r {
                    fleeing += dir * (1.0 - dist / reach);
                }
                true
            });
        }
    }
    if range > r && d[drive::CARRION].abs() > MIN_DRIVE && !ctx.carcass_grid.is_empty() {
        let mut best = f32::MAX;
        if leaving && after_carrion {
            carrion = Vec2::ZERO;
        }
        ctx.carcass_grid.query(pos, range, 0.0, |e| {
            let delta = e.pos - pos;
            let dist = delta.length();
            if dist > 1e-4 && dist < range + e.radius && !(after_carrion && in_hand(e.index | CARCASS)) {
                let way = way_to(after_carrion, e.pos, e.radius, dist);
                if after_carrion && reach.tucked_in(e.pos, e.radius) {
                    shake_off = Some(veer(e.pos));
                }
                if way < best {
                    best = way;
                    carrion = delta / dist;
                    carrion_by = pursuit.as_ref().is_some_and(|p| p.is_by(e.pos, e.radius));
                }
            }
            true
        });
    }
    if let Some(p) = &pursuit {
        let was = o.chase;
        let mut chase = was;
        let secs = STEER_INTERVAL as f32 * cfg.time.dt;
        let eating = intent.attack != NONE
            || intent.carcass != NONE
            || intent.grabs.iter().any(|&g| g != NONE);
        if eating {
            chase = Chase::default();
        } else if leaving || shake_off.is_some() {
            // Straight on, unless there's something on the way.
            let on = shake_off.unwrap_or(p.ahead);
            if after_prey && hunting == Vec2::ZERO {
                hunting = on;
            } else if !after_prey && carrion == Vec2::ZERO {
                carrion = on;
            }
        } else if (after_prey && prey_by) || (after_carrion && carrion_by) {
            chase.spent += secs;
            if chase.spent > p.patience() {
                let ticks = (p.leaving_time() / cfg.time.dt) as u64;
                chase = Chase { spent: 0.0, leave_until: ctx.tick + ticks };
            }
        } else {
            chase.spent = (chase.spent - 0.5 * secs).max(0.0);
        }
        intent.chase = (chase != was).then_some(chase);
    }
    let hunting = d[drive::SMALLER] * food * hunting;
    let fleeing = d[drive::LARGER] * saturate(fleeing);
    let schooling = d[drive::KIN] * saturate(schooling);
    let carrion = d[drive::CARRION] * food * saturate(carrion);
    steer += hunting + fleeing + schooling + carrion;
    // A partner in sight comes before all else but getting away.
    let to_partner = if courts && range > r { partner(range) } else { None };
    if let Some((_, _, to)) = to_partner {
        let scared = if d[drive::LARGER] < 0.0 { fleeing } else { Vec2::ZERO };
        steer = to.normalize_or_zero() + scared + 0.5 * saturate(steer - scared);
    }

    let magnitude = steer.length();
    let mut rng = Rng::new(o.rng_seed_for(ctx.tick));
    if magnitude > 0.05 {
        intent.heading = steer.to_angle();
        intent.throttle = magnitude.min(1.0).max(restlessness * 0.5);
        // Label by the strongest component.
        let parts = [
            (foraging.length() + carrion.length(), Activity::Foraging),
            (hunting.length(), Activity::Hunting),
            (
                if d[drive::LARGER] < 0.0 {
                    fleeing.length()
                } else {
                    0.0
                },
                Activity::Fleeing,
            ),
            (schooling.length(), Activity::Schooling),
            (
                if d[drive::CROWDING] > 0.0 {
                    crowding.length()
                } else {
                    0.0
                },
                Activity::Schooling,
            ),
        ];
        intent.activity = parts
            .iter()
            .filter(|p| p.0 > 0.05)
            .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
            .map(|p| p.1)
            .unwrap_or(Activity::Wandering);
        if to_partner.is_some() && intent.activity != Activity::Fleeing {
            intent.activity = Activity::Courting;
        }
    } else if restlessness > 0.0 {
        intent.throttle = restlessness * 0.6;
        // Occasional random turns.
        if rng.chance(restlessness * 1.5 * cfg.time.dt) {
            intent.heading = onward + rng.signed() * std::f32::consts::FRAC_PI_2;
        }
        intent.activity = Activity::Wandering;
    }
    // With something in a tentacle it keeps its head under water: nothing can be brought to a
    // mouth that sticks out of it.
    if hunts && grabs.iter().any(|&g| g != NONE) {
        let facing = Vec2::from_angle(intent.heading - t.move_axis);
        if facing.y > 0.0 && pos.y + reach.extent() * facing.y > env.sea_level {
            let level = if facing.x >= 0.0 { 0.0 } else { std::f32::consts::PI };
            intent.heading = level + t.move_axis;
        }
    }
    intent
}

struct ActCtx<'a> {
    pace: Pace,
    config: &'a Config,
    env: &'a Environment,
    terrain: &'a Terrain,
    time: f32,
    tick: u64,
}

/// Find where in the list the hosts of latched organisms are now, and let go of those that
/// are gone (dead, or swallowed).
fn find_latched_hosts(organisms: &mut [Organism]) {
    let latched: Vec<(u32, u64, u32)> = organisms
        .par_iter()
        .enumerate()
        .filter_map(|(i, o)| o.latch.map(|l| (i as u32, l.host, l.index)))
        .collect();
    let moved: Vec<(u32, u64)> = latched
        .into_iter()
        .filter(|&(_, host, index)| organisms.get(index as usize).is_none_or(|h| h.id != host))
        .map(|(i, host, _)| (i, host))
        .collect();
    if moved.is_empty() {
        return;
    }
    let wanted: std::collections::HashSet<u64> = moved.iter().map(|m| m.1).collect();
    let found: std::collections::HashMap<u64, u32> = organisms
        .par_iter()
        .enumerate()
        .filter(|(_, o)| wanted.contains(&o.id))
        .map(|(i, o)| (o.id, i as u32))
        .collect();
    for (i, host) in moved {
        let o = &mut organisms[i as usize];
        match (found.get(&host), &mut o.latch) {
            (Some(&index), Some(l)) => l.index = index,
            _ => o.latch = None,
        }
    }
}

/// Whether it goes after prey and its head sticks out of its circle (see `clear_fronts`;
/// `Reach::new` has the same sizes).
fn has_neck(t: &Traits) -> bool {
    let head = t.mouth_offset + (0.6 - 1.0 / crate::traits::MOUTH_WIDTH) * t.mouth_radius;
    head > 0.25 && t.hunt > 0.0 && t.is_motile()
}

/// A body is solid only as a circle round its middle (`think`), which a long one's front sticks
/// out of. So that no prey slips through the mouth into a hunter's neck and gets stuck there, its
/// front is solid to smaller bodies too: they slide off its sides, or stay in front of its mouth.
fn clear_fronts(
    organisms: &mut [Organism],
    necks: &[u32],
    grid: &SpatialGrid,
    terrain: &Terrain,
    fc: &FeedingConfig,
) {
    let all = &*organisms;
    let moves: Vec<(u32, Vec2)> = necks
        .par_iter()
        .map(|&i| (i as usize, &all[i as usize]))
        .filter(|(_, o)| o.dead.is_none())
        .flat_map_iter(|(i, o)| {
            let reach = Reach::new(o.pos, o.heading, o.radius, &o.traits, fc);
            let neck = (reach.head - o.pos).dot(reach.facing);
            let wide = reach.half_width();
            let mut out = Vec::new();
            let middle = o.pos + reach.facing * (0.5 * neck);
            // (The grid has them where they were when the tick began.)
            let near = 0.5 * neck + wide + 0.5 * o.radius;
            grid.query(middle, near, 0.0, |e| {
                if e.index as usize == i || e.species == o.species || e.radius >= 0.8 * o.radius {
                    return true;
                }
                let min = wide + e.radius;
                if e.pos.distance_squared(middle) > (near + e.radius).powi(2) {
                    return true;
                }
                let prey = &all[e.index as usize];
                let to = prey.pos - o.pos;
                let along = to.dot(reach.facing);
                if along <= 0.0 || prey.latch.is_some() || prey.anchored || prey.dead.is_some() {
                    return true;
                }
                // Out from the line from its middle to its head.
                let off = to - reach.facing * along.min(neck);
                let dist = off.length();
                if dist < min {
                    let away = if dist > 1e-3 {
                        off / dist
                    } else {
                        reach.facing.perp() * if prey.id.is_multiple_of(2) { 1.0 } else { -1.0 }
                    };
                    out.push((e.index, away * (min - dist) * FRONT_PUSH));
                }
                true
            });
            out
        })
        .collect();
    for (j, by) in moves {
        let prey = &mut organisms[j as usize];
        prey.pos += by;
        terrain.collide(&mut prey.pos, &mut prey.vel, prey.radius);
    }
}

/// Organisms with a holdfast latch onto bigger ones they touch, and those latched are carried
/// along on the outside of their hosts (which have just moved): pressed against the outline,
/// holdfast inward, jostled along it by their neighbours. One that has outgrown its host lets
/// go, and so does the smaller of two that overlap too much (`symbiosis.latch_overlap`).
/// Returns whether any are latched now.
fn carry_latched(
    organisms: &mut [Organism],
    intents: &[Intent],
    terrain: &Terrain,
    sea: f32,
    config: &Config,
    tick: u64,
) -> bool {
    let plucked = (PLUCKED_SECS / config.time.dt) as u64;
    let (dt, largest) = (config.time.dt, config.symbiosis.latch_max_radius);
    let mut carried: Vec<(u32, Option<(Latch, Vec2, f32)>)> = organisms
        .par_iter()
        .zip(intents.par_iter())
        .enumerate()
        .filter_map(|(i, (o, intent))| {
            let fresh = o.latch.is_none();
            if fresh
                && (intent.latch == NONE
                    || o.anchored
                    || o.dead.is_some()
                    || o.pos.y > sea
                    || intent.throttle >= 0.3
                    || o.plucked_tick > 0 && tick < o.plucked_tick + plucked)
            {
                return None;
            }
            let index = o.latch.map_or(intent.latch, |l| l.index);
            let host = &organisms[index as usize];
            if host.dead.is_some() || o.radius > largest * host.radius {
                return (!fresh).then_some((i as u32, None));
            }
            let shape = BodyShape::new(host.traits.elongation, host.traits.segments);
            let (hl, hw) = (shape.half_length, shape.half_width);
            let rot = Vec2::from_angle(host.heading);
            let into_host = Vec2::from_angle(-host.heading);
            let mut l = o.latch.unwrap_or_else(|| {
                let offset = into_host.rotate(o.pos - host.pos) / host.radius;
                Latch {
                    host: host.id,
                    index,
                    at: (offset.y / hw).atan2(offset.x / hl),
                    offset,
                    turn: wrap_angle(o.heading - host.heading),
                }
            });
            // Its place on the outline, and the way out from there.
            let place = |at: f32| {
                let (sin, cos) = at.sin_cos();
                let on = Vec2::new(hl * cos, shape.width_at(hl * cos) * sin);
                (on, Vec2::new(cos / hl, sin / hw).normalize_or(Vec2::X))
            };
            let (_, out) = place(l.at);
            let along = into_host.rotate(intent.push).dot(out.perp()) / host.radius;
            let most = 0.05 * Pace::new(dt).scale;
            l.at = wrap_angle(l.at + (0.3 * along).clamp(-most, most));
            let (on, out) = place(l.at);
            let ease = 1.0 - (-6.0 * dt).exp();
            let rest = on + out * (0.9 * o.radius / host.radius);
            l.offset += (rest - l.offset) * ease;
            let inward = (-out).to_angle() - o.traits.anchor_dir;
            l.turn = wrap_angle(l.turn + wrap_angle(inward - l.turn) * ease);
            let pos = host.pos + rot.rotate(l.offset) * host.radius;
            Some((i as u32, Some((l, pos, wrap_angle(host.heading + l.turn)))))
        })
        .collect();
    make_room(&mut carried, organisms, config.symbiosis.latch_overlap);
    let mut any = false;
    for (i, to) in carried {
        let o = &mut organisms[i as usize];
        let Some((latch, pos, heading)) = to else {
            o.latch = None;
            o.anchored = o.touching;
            continue;
        };
        any = true;
        o.latch = Some(latch);
        o.anchored = true;
        o.heading = heading;
        o.pos = pos;
        o.pos.y = o.pos.y.min(sea - o.radius);
        terrain.collide(&mut o.pos, &mut o.vel, o.radius);
        o.vel = Vec2::ZERO;
    }
    any
}

/// Of those latched onto the same body that overlap by more than `most` (× the smaller one's
/// diameter), only the largest keeps its place. One that's just latching on needs a clearer
/// place, and only takes it from something clearly smaller, so they don't keep swapping.
fn make_room(carried: &mut [(u32, Option<(Latch, Vec2, f32)>)], organisms: &[Organism], most: f32) {
    // Host, how strong its claim is, id, where it is, its radius, whether it's new, and its
    // place in `carried`.
    let mut claims: Vec<(u64, f32, u64, Vec2, f32, bool, usize)> = carried
        .iter()
        .enumerate()
        .filter_map(|(k, (i, to))| {
            let (latch, pos, _) = to.as_ref()?;
            let o = &organisms[*i as usize];
            let fresh = o.latch.is_none();
            let claim = if fresh { o.radius } else { 1.25 * o.radius };
            Some((latch.host, claim, o.id, *pos, o.radius, fresh, k))
        })
        .collect();
    claims.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)).then(a.2.cmp(&b.2)));
    let mut kept: Vec<(Vec2, f32)> = Vec::new();
    for (n, &(host, _, _, pos, r, fresh, k)) in claims.iter().enumerate() {
        if n == 0 || claims[n - 1].0 != host {
            kept.clear();
        }
        let most = if fresh { 0.5 * most } else { most };
        let crowded = kept.iter().any(|&(p, other)| {
            let apart = (r + other - most * 2.0 * r.min(other)).max(0.0);
            p.distance_squared(pos) < apart * apart
        });
        if crowded {
            carried[k].1 = None;
        } else {
            kept.push((pos, r));
        }
    }
}

fn act(o: &mut Organism, intent: &Intent, ctx: &ActCtx) {
    let cfg = ctx.config;
    let dt = cfg.time.dt;
    let met = &cfg.metabolism;
    let phys = &cfg.physics;
    let cc = &cfg.chemistry;
    let env = ctx.env;
    if let Some(chase) = intent.chase {
        o.chase = chase;
    }
    o.mate = intent.mate;
    let t = &o.traits;

    if intent.activity != Activity::Feeding {
        o.activity = intent.activity;
    }
    o.steer_heading = intent.heading;
    o.steer_throttle = intent.throttle;
    o.held = intent.held;
    o.pressure = intent.pressure;
    o.push = intent.push;
    o.in_crowd = intent.in_crowd;

    // Movement. Bodies with legs or holdfasts check whether they touch rock: legs walk on it,
    // grip resists the current, and a holdfast anchors unless the organism is swimming off.
    let r = o.radius;
    let start = o.pos;
    let clearance = if t.uses_contact() {
        ctx.terrain.distance(start)
    } else {
        0.0
    };
    o.touching = t.uses_contact() && clearance < 1.5 * r + cfg.parts.contact_margin;
    let holds_on = t.anchor > 0.0 && intent.throttle < 0.3;
    if !holds_on {
        o.latch = None;
    }
    // (Latched onto a bigger organism, it's carried along: `carry_latched`.)
    let anchored = holds_on && (o.touching || o.latch.is_some());
    o.anchored = anchored;
    // Turning needs an organ to turn with (legs only while walking).
    let turn_rate = if o.touching {
        t.turn_rate.max(t.walk_turn)
    } else {
        t.turn_rate
    };
    if turn_rate > 0.0 && !anchored {
        // Face so that its best way of moving points where it wants to go.
        let diff = wrap_angle(intent.heading - t.move_axis - o.heading);
        let max_turn = turn_rate * dt;
        o.heading = wrap_angle(o.heading + diff.clamp(-max_turn, max_turn));
    }
    // Organs only allow movement in some directions relative to the body; head whichever
    // allowed way gets closest to where it wants to go.
    let (direction, speed, walking) = if intent.throttle > 0.0 && t.is_motile() {
        best_move(t, o.heading, intent.heading, o.touching)
    } else {
        (o.heading, 0.0, false)
    };
    let target = Vec2::from_angle(direction) * intent.throttle * speed * r.sqrt();
    let response = (phys.response / r.sqrt() * dt).min(1.0);
    o.vel += (target - o.vel) * response;
    // Left out of the water by a falling sea: no swimming and no currents. It drops until it's
    // back in the water or lands on rock (a holdfast keeps it where it is), and can't breathe.
    let sea = env.sea_level;
    let out_of_water = o.pos.y > sea;
    if out_of_water {
        o.vel = if anchored {
            Vec2::ZERO
        } else {
            Vec2::new(0.0, -phys.fall_speed)
        };
        o.moved = o.vel;
        o.pos += o.vel * dt;
    } else if anchored {
        o.vel = Vec2::ZERO;
        o.moved = Vec2::ZERO;
        if o.latch.is_none() {
            o.pos += intent.push * 0.3;
        }
    } else {
        let grip = if o.touching { t.grip } else { 0.0 };
        // (Never in a crowd: it only drifts with the water and moves by itself.)
        let brownian = if phys.brownian > 0.0 && !intent.in_crowd {
            // (A random walk: fewer, longer steps would take it further.)
            let speed = phys.brownian / r.max(phys.brownian_min_radius) / ctx.pace.scale.sqrt();
            Vec2::from_angle(o.rng.angle()) * (speed * o.rng.f32())
        } else {
            Vec2::ZERO
        };
        if (o.id + ctx.tick).is_multiple_of(ctx.pace.ticks(CURRENT_SECS)) || o.age <= 0.0 {
            o.water = crate::currents::flow(
                o.pos,
                ctx.time,
                sea,
                &cfg.currents,
                cfg.world.seed,
            ) + crate::currents::storm_flow(
                o.pos,
                ctx.time,
                sea,
                ctx.env.storm,
                &cfg.events,
                cfg.world.seed,
            );
        }
        o.moved = o.wants(phys) + intent.held;
        o.pos += (o.moved + brownian * (1.0 - grip)) * dt + intent.push;
    }
    let aimed = o.pos;
    // (Those that stayed put clear of the rock, like most held by a holdfast, still are.)
    if o.pos != start || clearance < r || !ctx.terrain.in_bounds(o.pos, r) {
        ctx.terrain.collide(&mut o.pos, &mut o.vel, r);
    }
    // In the water it stays under the surface, carried down as the sea falls, unless rock
    // leaves no room (then it's left out of the water).
    if !out_of_water && o.pos.y > sea - r {
        o.pos.y = sea - r;
        o.vel.y = o.vel.y.min(0.0);
        ctx.terrain.collide(&mut o.pos, &mut o.vel, r);
    }
    // Stopped by rock or the surface, it isn't moving that way: what's behind it stops too.
    let stopped = (o.pos - aimed).normalize_or_zero();
    o.moved -= stopped * o.moved.dot(stopped).min(0.0);

    // The rest of its life goes on by this much (for drifters, several ticks at once).
    let dt = intent.span;
    if dt <= 0.0 {
        return;
    }
    o.age += dt;
    o.repro_cooldown -= dt;
    // Bites tear it open; the tear closes once it's left alone.
    let bitten = o.hurt_tick > 0 && (ctx.tick.saturating_sub(o.hurt_tick) as f32) * cfg.time.dt < TEAR_HOLD;
    o.tear = if bitten {
        (o.tear + dt / TEAR_OPEN).min(1.0)
    } else {
        (o.tear - dt / TEAR_HEAL).max(0.0)
    };
    let t = &o.traits;

    // Energy needs.
    let scaled_mass = o.mass.powf(met.size_scaling);
    let temp = env.temperature.sample(o.pos);
    o.temperature = temp;
    let stress = ((temp - t.temp_pref) / t.temp_tol).powi(2);
    let basal = met.basal * scaled_mass * t.upkeep * (1.0 + met.temp_stress_cost * stress.min(4.0));
    let effort = if walking {
        0.5 * t.crawl_coeff / cfg.parts.crawl_speed.max(1e-6)
    } else {
        t.swim * t.drag
    };
    let movement = met.basal * scaled_mass * met.move_cost * effort * intent.throttle * intent.throttle;

    // The water here (all chemistry fields share one grid).
    let idx = env.oxygen.water_index_at(o.pos);
    let oxygen = env.oxygen.data[idx];
    let mut chem = Chem::default();

    // Photosynthesis: oxygen-producing (needs CO₂) and sulfur-based (needs minerals).
    let mut photo = 0.0;
    if t.pigment > 0.0 {
        let light = &env.light;
        let mut absorbed = 0.0;
        light.for_each_covered(o.prev_pos, r * t.light_span, |i, w| {
            absorbed += light.share[i] * w
        });
        let raw = absorbed * t.pigment * cfg.light.photo_yield;
        let co2 = env.co2.data[idx];
        let k = cc.co2_half;
        let oxygenic = raw * t.oxygenic * (co2 * (1.0 + k) / (co2 + k)).max(0.0);
        let minerals = env.minerals.data[idx].max(0.0);
        let sulfur = raw * (1.0 - t.oxygenic) * minerals / (minerals + cc.sulfur_half);
        photo = oxygenic + sulfur;
        chem.oxygen += oxygenic * cc.oxygen_per_energy * dt;
        chem.co2 -= oxygenic * cc.co2_per_energy * dt;
        chem.minerals -= sulfur * cc.sulfur_minerals * dt;
    }

    // Respiration: breathe oxygen as far as capacity and the water allow, ferment the rest
    // (costlier, and it leaks organic waste). Whatever can't be met suffocates.
    let demand = basal + movement;
    let available = (oxygen / cc.oxygen_half).clamp(0.0, 1.0);
    let (aerobic, ferment) = if out_of_water {
        (0.0, 0.0)
    } else {
        let aerobic = t.aerobic.min(available);
        (aerobic, (1.0 - aerobic).min(t.ferment))
    };
    let shortfall = (1.0 - aerobic - ferment).max(0.0);
    let mut cost = demand * (aerobic + ferment * (1.0 + cc.ferment_penalty));
    chem.oxygen -= demand * aerobic * cc.oxygen_per_energy * dt;
    chem.co2 += demand * (aerobic + 0.5 * ferment) * cc.co2_per_energy * dt;
    chem.waste += demand * ferment * cc.ferment_penalty * cc.ferment_waste * dt;
    chem.aerobic_share = aerobic;
    chem.shortfall = shortfall;

    // Nitrogen fixation (hampered by oxygen).
    let nutrient_cap = o.max_nutrients(cfg);
    if t.fixation > 0.0 && o.nutrients < nutrient_cap {
        let inhibition = 1.0 - 0.6 * oxygen.min(1.0);
        let fixed = (cc.fixation_rate * t.fixation * o.mass * inhibition * dt)
            .min(nutrient_cap - o.nutrients);
        o.nutrients += fixed;
        cost += fixed * cc.fixation_cost / dt;
    }

    // Toxins: leak our own; suffer from others' unless they carry our hue's signature.
    if t.toxin > 0.0 {
        chem.toxin = cc.toxin_rate * t.toxin * r * dt;
    }
    let max_hp = o.max_hp();
    let mut poison = 0.0;
    let toxin = env.toxin.data[idx];
    if toxin > 1e-6 {
        let signature = Vec2::new(env.toxin_hue_x.data[idx], env.toxin_hue_y.data[idx]) / toxin;
        let hue = Vec2::from_angle(t.hue as f32 / 256.0 * std::f32::consts::TAU);
        let immunity = ((signature.dot(hue) - 0.85) / 0.1).clamp(0.0, 1.0);
        poison += cc.toxin_damage * toxin / (1.0 + r / 8.0)
            * (1.0 - immunity)
            * (1.0 - t.resistance)
            * max_hp
            * dt;
    }
    // Oxygen poisons strict fermenters.
    let strict = (1.0 - 2.0 * t.aerobic).max(0.0);
    if strict > 0.0 && oxygen > 0.5 {
        poison += cc.oxygen_toxicity * strict * strict * (oxygen - 0.5) * max_hp * dt;
    }
    chem.poisoned = poison;

    o.energy += (photo - cost) * dt;
    o.gain_rate = photo;
    o.cost_rate = cost;

    let suffocation = cc.suffocation_damage * shortfall * max_hp * dt;
    let mut temperature_damage = 0.0;
    if stress > 1.0 {
        temperature_damage = met.temp_damage * (stress - 1.0).min(10.0) * max_hp * dt;
    }
    let starvation = starve(o, cfg);
    o.hp -= temperature_damage + suffocation + poison + starvation;

    regenerate(o, cfg, dt);
    grow(o, cfg, dt, f32::INFINITY);
    remodel_in_turn(o, o.in_crowd, cfg, env, ctx.tick);
    o.energy = o.energy.min(o.max_energy());
    o.hp = o.hp.min(o.max_hp());
    // Nutrients beyond the store are excreted.
    let excess = o.nutrients - o.max_nutrients(cfg);
    if excess > 0.0 {
        o.nutrients -= excess;
        chem.nutrients += excess;
    }
    o.chem = chem;

    if o.age > o.traits.lifespan && o.rng.chance(met.old_age_death_rate * dt) {
        o.dead = Some(DeathCause::OldAge);
    } else if o.hp <= 0.0 {
        let causes = [
            (starvation, DeathCause::Starvation),
            (temperature_damage, DeathCause::Temperature),
            (suffocation, DeathCause::Suffocation),
            (poison, DeathCause::Poison),
        ];
        o.dead = Some(
            causes
                .iter()
                .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
                .filter(|c| c.0 > 0.0)
                .map(|c| c.1)
                .unwrap_or(DeathCause::Starvation),
        );
    }

    // What lives inside it.
    if !o.inclusions.is_empty() && o.dead.is_none() {
        crate::symbiosis::carry(o, cfg, env, ctx.tick);
    }
}

/// Who has something happening in their life this tick, by index in ascending order. Few do, so
/// they're all found in one pass over the organisms.
#[derive(Default)]
pub(crate) struct LifeEvents {
    /// Ready to bud.
    ready: Vec<u32>,
    /// Living hosts with something inside that's ready to divide, or has outgrown its room.
    pub breeding: Vec<u32>,
    dead: Vec<u32>,
    /// Hosts with something dead inside.
    absorbing: Vec<u32>,
}

impl LifeEvents {
    pub fn find(organisms: &[Organism]) -> LifeEvents {
        let found: Vec<(u32, [bool; 4])> = organisms
            .par_iter()
            .enumerate()
            .filter_map(|(i, o)| {
                let due = [
                    ready_to_bud(o),
                    Self::breeds_inside(o) || Self::outgrown_inside(o),
                    o.dead.is_some(),
                    o.inclusions.iter().any(|i| i.dead.is_some()),
                ];
                due.contains(&true).then_some((i as u32, due))
            })
            .collect();
        let mut events = LifeEvents::default();
        for (i, [ready, breeding, dead, absorbing]) in found {
            for (due, list) in [
                (ready, &mut events.ready),
                (breeding, &mut events.breeding),
                (dead, &mut events.dead),
                (absorbing, &mut events.absorbing),
            ] {
                if due {
                    list.push(i);
                }
            }
        }
        events
    }

    fn outgrown_inside(o: &Organism) -> bool {
        o.dead.is_none() && o.inclusions.iter().any(crate::symbiosis::outgrown)
    }

    fn breeds_inside(o: &Organism) -> bool {
        o.dead.is_none() && o.inclusions.iter().any(ready_to_bud)
    }
}

/// Whether an organism is ready to bud: at full term, rested, with reserves enough.
pub(crate) fn ready_to_bud(o: &Organism) -> bool {
    o.dead.is_none()
        && o.is_full_term()
        && o.repro_cooldown <= 0.0
        && o.energy >= o.traits.repro_threshold * o.max_energy()
}

/// Whether it's looking for a mate now.
pub(crate) fn courting(o: &Organism, tick: u64) -> bool {
    o.mate_until > tick && ready_to_bud(o)
}

/// How an organism that's ready breeds.
enum Breeds {
    Alone,
    /// With the one at this place in the list.
    With(usize),
    /// Not yet: it's looking for a partner.
    NotYet,
}

/// What budding needs from the world besides the parent.
pub(crate) struct Budding<'a> {
    pub config: &'a Config,
    pub species: &'a mut SpeciesRegistry,
    pub stats: &'a mut Stats,
    pub env: &'a mut Environment,
    pub terrain: &'a Terrain,
    pub next_id: &'a mut u64,
    pub tick: u64,
}

/// Bud up to `max` offspring off `o` (fewer if it lacks the body, reserves or nutrients for
/// more), each beside it where there's room, and return them.
///
/// The child's body comes out of the parent's, which then regrows. The parent keeps at least
/// half its adult mass (fission-sized offspring: one child, two halves). Building the body is
/// paid later, as the parent regrows.
///
/// With a `mate` (who it is, and its genome), each child's genes are a mix of both parents'.
pub(crate) fn bud(
    o: &mut Organism,
    max: u32,
    mate: Option<(u64, &Genome)>,
    w: &mut Budding,
) -> Vec<Organism> {
    let config = w.config;
    let rc = &config.reproduction;
    let cc = &config.chemistry;
    let t = o.traits.clone();
    let child_mass = t.child_mass;
    let child_reserves = child_mass * t.reserve_factor * t.newborn_energy;
    let child_store = 0.25 * child_mass * cc.nutrient_store;
    let spare_mass = o.mass - 0.5 * t.full_mass;
    let count = max
        .min((spare_mass / child_mass + 0.01) as u32)
        .min((o.energy / child_reserves.max(1e-6) + 1e-3) as u32)
        .min((o.nutrients.max(0.0) / child_store.max(1e-6)) as u32);
    if count == 0 {
        return Vec::new();
    }
    let old_mass = o.mass;
    let old_radius = o.radius;
    let new_mass = old_mass - child_mass * count as f32;
    o.hp *= new_mass / old_mass;
    o.set_mass(new_mass);
    o.energy = (o.energy - child_reserves * count as f32).max(0.0);
    o.nutrients -= child_store * count as f32;
    // Reserves and nutrients the smaller parent can't hold go to the children.
    let child_energy_room = child_mass * t.reserve_factor - child_reserves;
    let spare_energy = (o.energy - o.max_energy()).max(0.0);
    o.energy -= spare_energy;
    let extra_energy = (spare_energy / count as f32).min(child_energy_room);
    let child_store_room = child_mass * cc.nutrient_store - child_store;
    let spare_nutrients = (o.nutrients - o.max_nutrients(config)).max(0.0);
    o.nutrients -= spare_nutrients;
    let extra_nutrients = (spare_nutrients / count as f32).min(child_store_room);
    // Anything left over (rare) is released into the water.
    let leftover_energy = spare_energy - extra_energy * count as f32;
    let leftover_nutrients = spare_nutrients - extra_nutrients * count as f32;
    if leftover_energy > 1e-6 {
        w.env
            .detritus
            .add(o.pos, leftover_energy / w.env.detritus.cell_area());
    }
    if leftover_nutrients > 1e-6 {
        w.env
            .nutrients
            .add(o.pos, leftover_nutrients / w.env.nutrients.cell_area());
    }
    o.budded_tick = w.tick;
    o.bud_scale = old_radius / o.radius;
    let mut children = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let mut rng = o.rng.fork();
        let mut genome = match mate {
            Some((_, other)) => o.genome.mix(other, rc.crossover, &mut rng),
            None => o.genome,
        };
        let mutations = genome.mutate(&mut rng, &config.mutation);
        let species = if genome == o.genome {
            o.species
        } else {
            w.species.classify(o.species, &genome, w.tick, config)
        };
        let child_r = child_mass.sqrt();
        let mut pos = o.pos;
        for _ in 0..6 {
            let p = o.pos + Vec2::from_angle(rng.angle()) * (o.radius + child_r + 0.5);
            if w.terrain.is_free(p, child_r) {
                pos = p;
                break;
            }
        }
        let id = *w.next_id;
        *w.next_id += 1;
        let mut child = Organism::new(
            id,
            o.id,
            species,
            o.generation + 1,
            genome,
            mutations,
            config,
            pos,
            child_mass,
            child_reserves + extra_energy,
            rng,
            w.tick,
        );
        child.vel = o.vel;
        child.other_parent = mate.map_or(0, |m| m.0);
        child.nutrients = child_store + extra_nutrients;
        child.bud_offset = pos - o.pos;
        w.species.on_birth(species, config, w.tick);
        w.stats.record_birth();
        children.push(child);
    }
    o.offspring += count;
    o.repro_cooldown = rc.cooldown;
    o.mate_until = 0;
    children
}

/// Now and then, grow or shed the parts its modifiers change.
pub(crate) fn remodel_in_turn(
    o: &mut Organism,
    crowded: bool,
    cfg: &Config,
    env: &Environment,
    tick: u64,
) {
    if o.traits.remodels && (o.id + tick).is_multiple_of(remodel::INTERVAL) {
        let state = modifier_state(o, crowded, cfg, env, tick);
        remodel::remodel(o, &state, cfg, remodel::INTERVAL as f32 * cfg.time.dt);
    }
}

/// Heal toward full health for `dt` seconds, paying for it from reserves.
pub(crate) fn regenerate(o: &mut Organism, cfg: &Config, dt: f32) {
    let met = &cfg.metabolism;
    let max_hp = o.max_hp();
    if o.hp < max_hp && o.energy > 0.0 {
        let heal = (o.traits.regen * max_hp * dt)
            .min(max_hp - o.hp)
            .min(o.energy / met.regen_cost);
        o.hp += heal;
        o.energy -= heal * met.regen_cost;
        o.cost_rate += heal * met.regen_cost / dt;
    }
}

/// Out of energy: burn body mass for what's missing (the nutrients in it go back into store), down
/// to `wasting_floor` of what a body its size should weigh. Returns the HP lost for the rest.
pub(crate) fn starve(o: &mut Organism, cfg: &Config) -> f32 {
    if o.energy >= 0.0 {
        return 0.0;
    }
    let met = &cfg.metabolism;
    let worth = met.body_energy.max(1e-6);
    // (What it had grown for its young goes first, taking the frame down with it.)
    let floor = met.wasting_floor * o.frame.min(o.traits.adult_mass);
    let burnt = (-o.energy / worth).min(o.mass - floor).max(0.0);
    let missing = -o.energy - burnt * worth;
    o.energy = 0.0;
    if burnt > 0.0 {
        o.hp *= 1.0 - burnt / o.mass;
        o.set_mass(o.mass - burnt);
        o.nutrients += burnt * cfg.chemistry.nutrient_per_mass;
    }
    missing.max(0.0) * met.starvation_damage
}

/// Put on mass for `dt` seconds (at most `room`), limited by stored nutrients: first back to a healthy weight, then
/// up to full term.
pub(crate) fn grow(o: &mut Organism, cfg: &Config, dt: f32, room: f32) {
    let met = &cfg.metabolism;
    let cc = &cfg.chemistry;
    o.grown |= o.is_adult_size();
    let t = &o.traits;
    if o.mass < t.full_mass && room > 0.0 {
        let buffer = met.growth_buffer * o.max_energy();
        if o.energy > buffer {
            let build = met.build_cost * t.build_factor;
            let invest = (o.energy - buffer)
                .min(met.growth_rate * o.mass * dt * build)
                .min((t.full_mass - o.mass).min(room) * build)
                .min(o.nutrients.max(0.0) / cc.nutrient_per_mass * build);
            if invest > 0.0 {
                o.energy -= invest;
                let grown = invest / build;
                o.nutrients -= grown * cc.nutrient_per_mass;
                let old_max_hp = o.max_hp();
                o.set_mass(o.mass + grown);
                // Growing adds HP proportionally so a healthy juvenile stays healthy.
                o.hp += o.max_hp() - old_max_hp;
            }
        }
    }
}

/// The sixteen body-relative directions `best_move` tries (every 22.5°): cosines and sines.
const DIR16_COS: [f32; 16] = [
    1.0,
    0.923_879_5,
    0.707_106_77,
    0.382_683_43,
    0.0,
    -0.382_683_43,
    -0.707_106_77,
    -0.923_879_5,
    -1.0,
    -0.923_879_5,
    -0.707_106_77,
    -0.382_683_43,
    0.0,
    0.382_683_43,
    0.707_106_77,
    0.923_879_5,
];
const DIR16_SIN: [f32; 16] = [
    0.0,
    0.382_683_43,
    0.707_106_77,
    0.923_879_5,
    1.0,
    0.923_879_5,
    0.707_106_77,
    0.382_683_43,
    0.0,
    -0.382_683_43,
    -0.707_106_77,
    -0.923_879_5,
    -1.0,
    -0.923_879_5,
    -0.707_106_77,
    -0.382_683_43,
];

/// The best way to move toward world angle `want` for a body facing `heading`: the world
/// direction, its speed multiplier (× √radius), and whether that's walking. Tries sixteen
/// directions around the body (and `want` itself) and keeps the one that makes the most
/// progress toward `want`.
fn best_move(
    t: &crate::traits::Traits,
    heading: f32,
    want: f32,
    touching: bool,
) -> (f32, f32, bool) {
    let want_local = wrap_angle(want - heading);
    let (want_sin, want_cos) = want_local.sin_cos();
    // Speeds at the sixteen directions: the eight organ directions and halfway between them.
    let at = |v: &[f32; 8], k: usize| {
        let i = k / 2;
        if k % 2 == 0 {
            v[i]
        } else {
            v[i] + (v[(i + 1) % 8] - v[i]) * 0.5
        }
    };
    let mut best = (heading, 0.0, false, 0.0);
    for k in 0..16 {
        let swim = at(&t.swim_dirs, k);
        let walk = if touching { at(&t.crawl_dirs, k) } else { 0.0 };
        let (speed, walking) = if walk > swim {
            (walk, true)
        } else {
            (swim, false)
        };
        // Progress is at most the speed; skip the cosine when it can't win.
        if speed <= best.3 {
            continue;
        }
        let progress = speed * (DIR16_COS[k] * want_cos + DIR16_SIN[k] * want_sin);
        if progress > best.3 {
            let local = k as f32 * std::f32::consts::TAU / 16.0;
            best = (heading + local, speed, walking, progress);
        }
    }
    let swim = t.swim_toward(want_local);
    let walk = if touching {
        t.crawl_toward(want_local)
    } else {
        0.0
    };
    let (speed, walking) = if walk > swim {
        (walk, true)
    } else {
        (swim, false)
    };
    if speed > best.3 {
        best = (heading + want_local, speed, walking, speed);
    }
    (best.0, best.1, best.2)
}

/// Light for this tick: shade from bodies, then sunlight down every column. Each thread owns
/// a slab of columns and adds the bodies over it in organism order, so the sums don't depend
/// on scheduling.
fn shade(
    light: &mut crate::environment::LightField,
    entries: &[Entry],
    sun: f32,
    half_depth: f32,
    sea_level: f32,
) {
    let geometry = light.geometry();
    let ny = geometry.ny;
    let slab = geometry
        .nx
        .div_ceil(rayon::current_num_threads().max(1) * 2)
        .max(1);
    light
        .weight
        .par_chunks_mut(slab * ny)
        .enumerate()
        .for_each(|(k, weight)| {
            weight.fill(0.0);
            let first = k * slab * ny;
            let cols = (k * slab) as f32 * geometry.cell..((k + 1) * slab) as f32 * geometry.cell;
            for e in entries {
                let reach = e.light_radius;
                if e.pos.x + reach < cols.start || e.pos.x - reach >= cols.end {
                    continue;
                }
                let a = e.absorptance;
                geometry.for_each_covered(e.pos, reach, |idx, w| {
                    if let Some(v) = idx.checked_sub(first).and_then(|i| weight.get_mut(i)) {
                        *v += w * a;
                    }
                });
            }
        });
    light.propagate(sun, half_depth, sea_level);
}

/// Reorder organisms along a Z-order curve over 32-unit cells, so that bodies near each other
/// sit near each other in memory: grid building, neighbour queries and field reads and
/// writes then mostly hit the cache. Ties keep their current order.
fn sort_spatially(organisms: &mut Vec<Organism>) {
    fn spread(v: u32) -> u32 {
        let mut v = v & 0xFFFF;
        v = (v | (v << 8)) & 0x00FF_00FF;
        v = (v | (v << 4)) & 0x0F0F_0F0F;
        v = (v | (v << 2)) & 0x3333_3333;
        (v | (v << 1)) & 0x5555_5555
    }
    let mut order: Vec<(u32, u32)> = organisms
        .par_iter()
        .enumerate()
        .map(|(i, o)| {
            let x = (o.pos.x.max(0.0) / 32.0) as u32;
            let y = (o.pos.y.max(0.0) / 32.0) as u32;
            (spread(x) | spread(y) << 1, i as u32)
        })
        .collect();
    order.par_sort_unstable();
    // Move them in place, a cycle of the permutation at a time: a new array would be tens of
    // megabytes to allocate, and again when the next births outgrow it.
    for start in 0..order.len() {
        let mut to = start;
        loop {
            let from = std::mem::replace(&mut order[to].1, to as u32) as usize;
            if from == start || from == to {
                break;
            }
            organisms.swap(to, from);
            to = from;
        }
    }
}

impl Organism {
    /// Whether it only drifts: it can neither move nor hunt nor grab, and nothing lives in it.
    /// Most plants do. Nothing about them changes fast, so they get their full update less often
    /// ([`DRIFTER_INTERVAL`]).
    #[inline]
    fn drifts(&self) -> bool {
        let t = &self.traits;
        t.hunt <= 0.0 && !t.is_motile() && t.grasp_count == 0 && self.inclusions.is_empty()
    }

    /// How much time each of its full updates covers (s): what `chem` says it traded is for this
    /// long.
    #[inline]
    pub fn update_secs(&self, config: &Config) -> f32 {
        if self.drifts() {
            config.time.dt * DRIFTER_INTERVAL as f32
        } else {
            config.time.dt
        }
    }

    /// How it would move through open water (units/s): under its own power, floating or sinking,
    /// and carried by the current, less what its legs' grip on rock resists.
    #[inline]
    fn wants(&self, physics: &PhysicsConfig) -> Vec2 {
        let grip = if self.touching { self.traits.grip } else { 0.0 };
        self.vel + (self.traits.drift(physics, self.radius) + self.water) * (1.0 - grip)
    }

    /// Deterministic per-tick seed for read-only phases (think) that can't advance `rng`.
    #[inline]
    fn rng_seed_for(&self, tick: u64) -> u64 {
        self.id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ tick.wrapping_mul(0xD1B5_4A32_D192_ED03)
    }
}

impl World {
    pub fn new(config: Config) -> World {
        let terrain = Terrain::generate(&config);
        let env = Environment::new(&config, &terrain);
        let ancestor = Genome::parse(&config.population.ancestor).expect("config validated");
        let mut species = SpeciesRegistry::new(&ancestor, &config);
        let vent_ancestor = Some(config.population.vent_ancestor.trim())
            .filter(|s| !s.is_empty())
            .map(|s| Genome::parse(s).expect("config validated"));
        let vent_species = vent_ancestor.map(|g| species.add_root(&g, &config, 0));
        let rng = Rng::new(config.world.seed);
        let happenings = Events::new(config.world.seed);
        let mut world = World {
            config,
            tick: 0,
            organisms: Vec::new(),
            carcasses: Vec::new(),
            env,
            terrain,
            species,
            stats: Stats::default(),
            events: EventLog::default(),
            happenings,
            ancestor,
            vent_ancestor,
            vent_species,
            next_id: 1,
            life_ceased: false,
            notebook: Default::default(),
            rng,
            scratch: None,
            timings: Timings::default(),
            fx: Vec::new(),
        };
        let initial = world.config.population.initial;
        world.spawn_ancestors(initial);
        let vents: Vec<Vec2> = world.env.vents.iter().map(|v| v.pos).collect();
        for p in vents {
            world.seed_vent(p, world.config.population.vent_initial);
        }
        let first = world.species.name(0).to_string();
        world.log(
            EventKind::Species,
            format!("Life begins: the first species, {first}, emerges."),
            None,
            Some(0),
        );
        world.sample_stats();
        world
    }

    /// Serialize the whole world (for autosave / resume).
    ///
    /// Format: magic, then lz4-compressed MessagePack with field names. Named fields mean
    /// saves survive code changes: new fields take their defaults, removed ones are ignored.
    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let packed = rmp_serde::to_vec_named(self).map_err(|e| e.to_string())?;
        let mut bytes = SAVE_MAGIC.to_vec();
        bytes.extend(lz4_flex::compress_prepend_size(&packed));
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn load(path: &std::path::Path) -> Result<World, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        if bytes.starts_with(OLD_SAVE_MAGIC) {
            return Err(format!(
                "{}: this save is from an older version (before body parts and chemistry) \
                 and can't be loaded; start a new world with --new",
                path.display()
            ));
        }
        let body = bytes
            .strip_prefix(SAVE_MAGIC)
            .ok_or_else(|| format!("{}: not an evolution save file", path.display()))?;
        let packed = lz4_flex::decompress_size_prepended(body).map_err(|e| e.to_string())?;
        let mut world: World =
            rmp_serde::from_slice(&packed).map_err(|e| format!("{}: {e}", path.display()))?;
        world.after_load();
        for c in &mut world.carcasses {
            c.prev_pos = c.pos;
        }
        Ok(world)
    }

    /// Swap in a new config for a running world (e.g. after tuning). The world size must match.
    /// The world keeps the length of its ticks: its clock counts them, so its date would jump.
    pub fn replace_config(&mut self, mut config: Config) -> Result<(), String> {
        if config.world.width != self.config.world.width
            || config.world.height != self.config.world.height
        {
            return Err("the new config has a different world size".into());
        }
        config.time.dt = self.config.time.dt;
        self.config = config;
        self.scratch = None;
        self.after_load();
        Ok(())
    }

    /// Change the rules of a running world (the in-game rules editor), noting what changed in
    /// the event log. Returns the changes, as "section key old to new".
    pub fn change_rules(&mut self, mut config: Config) -> Result<Vec<String>, String> {
        config.time.dt = self.config.time.dt;
        let changes = crate::rules::differences(&self.config, &config);
        if changes.is_empty() {
            return Ok(changes);
        }
        self.replace_config(config)?;
        let mut text = format!("The rules changed: {}", changes[..changes.len().min(3)].join(", "));
        if changes.len() > 3 {
            text += &format!(" and {} more", changes.len() - 3);
        }
        self.log(EventKind::Environment, text, None, None);
        Ok(changes)
    }

    /// Rebuild derived state that isn't saved (decoded traits).
    fn after_load(&mut self) {
        self.env.light.after_load(&self.terrain);
        for o in &mut self.organisms {
            o.decode_traits(&self.config);
            // (Saves from before organisms kept track of these.)
            let settle = |o: &mut Organism| {
                o.grown |= o.is_adult_size() || o.offspring > 0;
                if o.frame <= 0.0 {
                    o.frame = o.mass;
                }
            };
            settle(o);
            for i in &mut o.inclusions {
                i.decode_traits(&self.config);
                settle(i);
            }
        }
        // The fields' masks were saved with the sea where it was; only the level itself isn't.
        self.env.sea_level = self.sea_level();
    }

    /// The water's surface now (world y): the top of the world unless the sea has fallen.
    pub fn sea_level(&self) -> f32 {
        self.config.world.height - self.happenings.sea_drop(self.time())
    }

    pub fn time(&self) -> f64 {
        self.tick as f64 * self.config.time.dt as f64
    }

    pub(crate) fn log(&mut self, kind: EventKind, text: String, organism: Option<u64>, species: Option<u32>) {
        self.log_at(kind, text, organism, species, None);
    }

    pub(crate) fn log_at(
        &mut self,
        kind: EventKind,
        text: String,
        organism: Option<u64>,
        species: Option<u32>,
        pos: Option<Vec2>,
    ) {
        let event = Event {
            tick: self.tick,
            time: self.time(),
            kind,
            text,
            organism,
            species,
            pos,
        };
        self.events.push(event, self.config.stats.max_events);
    }

    /// Spawn `count` adult ancestors in the sunlit zone.
    fn spawn_ancestors(&mut self, count: u32) {
        let cfg = &self.config;
        let h = cfg.world.height;
        for _ in 0..count {
            let mut rng = self.rng.fork();
            let traits = crate::traits::Traits::decode(&self.ancestor, cfg);
            let r = traits.full_radius;
            let mut pos = None;
            for _ in 0..50 {
                // In the ocean only: the basin beyond the mountain starts empty.
                let pc = &cfg.population;
                let (x0, x1) = (pc.spawn_x[0].min(pc.spawn_x[1]), pc.spawn_x[0].max(pc.spawn_x[1]));
                let depth0 = pc.spawn_min_depth.max(r);
                let p = Vec2::new(
                    rng.range(x0.clamp(0.0, 1.0), x1.clamp(0.0, 1.0)) * cfg.ocean_width(),
                    h - rng.range(depth0, pc.spawn_depth.max(depth0 + 1.0)),
                );
                if self.terrain.is_free(p, r) {
                    pos = Some(p);
                    break;
                }
            }
            let Some(pos) = pos else { continue };
            let mass = traits.full_mass;
            let energy = 0.5 * traits.adult_mass * traits.reserve_factor;
            let id = self.next_id;
            self.next_id += 1;
            let o = Organism::new(
                id,
                0,
                0,
                0,
                self.ancestor,
                0,
                cfg,
                pos,
                mass,
                energy,
                rng,
                self.tick,
            );
            self.species.on_birth(0, cfg, self.tick);
            self.organisms.push(o);
        }
        self.species.events.clear();
    }

    /// Settle `count` vent ancestors around a vent at `pos`.
    fn seed_vent(&mut self, pos: Vec2, count: u32) {
        let (Some(genome), Some(species)) = (self.vent_ancestor, self.vent_species) else {
            return;
        };
        let cfg = &self.config;
        let traits = crate::traits::Traits::decode(&genome, cfg);
        let r = traits.full_radius;
        for _ in 0..count {
            let mut rng = self.rng.fork();
            let mut spot = None;
            for _ in 0..30 {
                let p = pos + Vec2::new(rng.range(-90.0, 90.0), rng.range(0.0, 60.0));
                if self.terrain.is_free(p, r) {
                    spot = Some(p);
                    break;
                }
            }
            let Some(p) = spot else { continue };
            let mass = traits.full_mass;
            let energy = 0.5 * traits.adult_mass * traits.reserve_factor;
            let id = self.next_id;
            self.next_id += 1;
            let o = Organism::new(
                id, 0, species, 0, genome, 0, cfg, p, mass, energy, rng, self.tick,
            );
            self.species.on_birth(species, cfg, self.tick);
            self.organisms.push(o);
        }
        self.species.events.clear();
    }

    /// Advance one tick.
    pub fn step(&mut self) {
        let scratch = self
            .scratch
            .get_or_insert_with(|| Scratch::new(&self.config));
        self.tick += 1;
        let tick = self.tick;
        let config = &self.config;
        let dt = config.time.dt;

        let pace = Pace::new(dt);

        let mut clock = std::time::Instant::now();
        let mut lap = |slot: &mut f64| {
            let now = std::time::Instant::now();
            *slot += (now - clock).as_secs_f64();
            clock = now;
        };
        let mut timings = std::mem::take(&mut self.timings);
        timings.ticks += 1;

        // 1. Environment and events.
        self.env.update_clock(tick, config);
        let time = tick as f64 * dt as f64;
        let effects = self.happenings.update(time, dt, config);
        // What the environment needs from the events going on.
        self.env.temperature_shift = self.happenings.temperature_shift(time);
        self.env.storm = self.happenings.storm(time);
        let sea_level = config.world.height - self.happenings.sea_drop(time);
        if sea_level != self.env.sea_level {
            self.env.set_sea_level(sea_level, &self.terrain, config);
        }
        self.env.clock.sun *= self.happenings.sun_factor(time);
        let mut env_events = Vec::new();
        let field_interval = pace.ticks(FIELD_SECS);
        if tick.is_multiple_of(field_interval) {
            let field_dt = dt * field_interval as f32;
            self.env
                .update_fields(field_dt, config, &self.terrain, &mut env_events);
            for e in &self.happenings.active {
                if let WorldEvent::Upwelling { x, width, rate, .. } = e {
                    let h = self.env.sea_level;
                    let (min, max) = (
                        Vec2::new(x - width * 0.5, h - 600.0),
                        Vec2::new(x + width * 0.5, h),
                    );
                    self.env.inject_minerals(min, max, rate * field_dt);
                    let nutrients = rate * field_dt * config.chemistry.upwelling_nutrients;
                    self.env.inject_nutrients(min, max, nutrients);
                }
            }
        }

        lap(&mut timings.environment);

        if tick.is_multiple_of(SORT_INTERVAL) {
            sort_spatially(&mut self.organisms);
        }

        if scratch.latched {
            find_latched_hosts(&mut self.organisms);
        }

        // 2. Grids and light. One parallel pass over the (large) organism structs builds a
        // compact entry array; everything else in this phase reads only that.
        for c in &mut self.carcasses {
            c.prev_pos = c.pos;
        }
        self.organisms
            .par_iter_mut()
            .enumerate()
            .map(|(i, o)| {
                o.prev_pos = o.pos;
                Entry {
                    index: i as u32,
                    pos: o.pos,
                    radius: o.radius,
                    species: o.species,
                    absorptance: o.traits.absorptance,
                    light_radius: o.radius * o.traits.light_span,
                    lures: o.traits.lure > 0.0,
                    courts: courting(o, tick),
                }
            })
            .collect_into_vec(&mut scratch.entries);
        // Light is worked out anew every few ticks.
        let lit_now = tick % LIGHT_INTERVAL == LIGHT_INTERVAL / 2 || !scratch.lit;
        lap(&mut timings.staging);
        // The spatial grids (serial) build alongside the light (parallel): neither needs the
        // other.
        scratch.lit = true;
        let Scratch {
            grid,
            carcass_grid,
            lure_grid,
            mate_grid,
            mate_entries,
            entries,
            carcass_entries,
            lure_entries,
            ..
        } = &mut *scratch;
        let entries = &*entries;
        let (organisms, carcasses) = (&self.organisms, &self.carcasses);
        let sea_level = self.env.sea_level;
        let light = &mut self.env.light;
        let (sun, half_depth) = (self.env.clock.sun, config.light.half_depth);
        let (grid_time, light_time) = rayon::join(
            || {
                let start = std::time::Instant::now();
                grid.rebuild(entries);
                carcass_entries.clear();
                carcass_entries.extend(carcasses.iter().enumerate().map(|(i, c)| Entry {
                    index: i as u32,
                    pos: c.pos,
                    radius: c.radius,
                    ..Default::default()
                }));
                carcass_grid.rebuild(carcass_entries);
                lure_entries.clear();
                for e in entries.iter().filter(|e| e.lures) {
                    let o = &organisms[e.index as usize];
                    let rot = Vec2::from_angle(o.heading);
                    lure_entries.extend(o.traits.decoys.iter().map(|d| Entry {
                        index: e.index,
                        pos: o.pos + rot.rotate(d.truncate()) * o.radius,
                        radius: d.z * o.radius,
                        species: o.species,
                        ..Default::default()
                    }));
                }
                if !(lure_entries.is_empty() && lure_grid.is_empty()) {
                    lure_grid.rebuild(lure_entries);
                }
                mate_entries.clear();
                mate_entries.extend(entries.iter().filter(|e| e.courts));
                if !(mate_entries.is_empty() && mate_grid.is_empty()) {
                    mate_grid.rebuild(mate_entries);
                }
                start.elapsed().as_secs_f64()
            },
            || {
                let start = std::time::Instant::now();
                if lit_now {
                    shade(light, entries, sun, half_depth, sea_level);
                }
                start.elapsed().as_secs_f64()
            },
        );
        // Each phase's own time (they overlap); the lap keeps the clock in step.
        let mut overlap = 0.0;
        lap(&mut overlap);
        timings.grids += grid_time;
        timings.light += light_time;

        // 3. Think.
        let think_ctx = ThinkCtx {
            pace,
            config,
            organisms: &self.organisms,
            grid: &scratch.grid,
            carcass_grid: &scratch.carcass_grid,
            lure_grid: &scratch.lure_grid,
            mate_grid: &scratch.mate_grid,
            env: &self.env,
            tick,
        };
        self.organisms
            .par_iter()
            .enumerate()
            .map(|(i, o)| think(i, o, &think_ctx))
            .collect_into_vec(&mut scratch.intents);

        lap(&mut timings.think);

        // 4. Act.
        let act_ctx = ActCtx {
            pace,
            config,
            env: &self.env,
            terrain: &self.terrain,
            time: (tick as f64 * dt as f64) as f32,
            tick,
        };
        // (Necks are found here, where the organisms are being read anyway.)
        let necks: Vec<u32> = self
            .organisms
            .par_iter_mut()
            .zip(scratch.intents.par_iter())
            .enumerate()
            .filter_map(|(i, (o, intent))| {
                act(o, intent, &act_ctx);
                has_neck(&o.traits).then_some(i as u32)
            })
            .collect();
        scratch.latched = carry_latched(
            &mut self.organisms,
            &scratch.intents,
            &self.terrain,
            self.env.sea_level,
            config,
            tick,
        );
        clear_fronts(&mut self.organisms, &necks, &scratch.grid, &self.terrain, &config.feeding);

        lap(&mut timings.act);

        self.apply_events(effects, time);

        // 5. Feed.
        let keep_after = self.tick.saturating_sub((6.0 / dt) as u64);
        self.fx.retain(|f| {
            f.tick >= keep_after && (self.tick - f.tick) as f32 * dt <= f.kind.duration()
        });
        self.feed();
        lap(&mut timings.feed);

        // 6. Carcasses, reproduction, deaths. If everything dies, the world goes on empty.
        self.update_carcasses();
        let mut due = LifeEvents::find(&self.organisms);
        self.reproduce(&mut due);
        self.remove(due.dead, due.absorbing);

        // 7. Events and statistics.
        for e in env_events {
            match e {
                EnvEvent::VentOpened(p) => {
                    self.log_at(
                        EventKind::Environment,
                        format!("A hydrothermal vent opens on the seafloor at x={:.0}.", p.x),
                        None,
                        None,
                        Some(p),
                    );
                }
                EnvEvent::VentDied(p) => self.log_at(
                    EventKind::Environment,
                    format!("The vent at x={:.0} falls silent.", p.x),
                    None,
                    None,
                    Some(p),
                ),
            }
        }
        let species_events = std::mem::take(&mut self.species.events);
        for e in species_events {
            match e {
                SpeciesEvent::Established(id) => {
                    let s = &self.species.species[&id];
                    let parent = s.parent.map(|p| self.species.called(p));
                    let text = match parent {
                        Some(p) => format!("New species: {} (descended from {p}).", s.name),
                        None => format!("New species: {}.", s.name),
                    };
                    self.log(EventKind::Species, text, None, Some(id));
                }
                SpeciesEvent::Extinct(id) => {
                    let s = &self.species.species[&id];
                    let text = format!(
                        "Extinction: {} is gone (peak population {}).",
                        self.species.full_name(id),
                        s.peak
                    );
                    self.log(EventKind::Extinction, text, None, Some(id));
                }
            }
        }
        if self.organisms.is_empty() && !self.life_ceased {
            self.life_ceased = true;
            self.log(
                EventKind::Extinction,
                "The last species has gone extinct. Life has ceased in this world.".into(),
                None,
                None,
            );
        }
        self.stats.since_sample += dt;
        if self.stats.since_sample >= self.config.stats.sample_interval {
            self.sample_stats();
        }
        lap(&mut timings.life);
        self.timings = timings;
    }

    /// Start events rolled this tick, apply ongoing ones (plague deaths, barriers), log endings.
    pub(crate) fn apply_events(&mut self, fx: crate::events::EventEffects, time: f64) {
        let dt = self.config.time.dt;
        // Too crowded: the most numerous species that isn't sick yet falls sick. The more
        // crowded, the more plagues at once.
        let crowd = self.config.events.plague_above as usize;
        if self.config.events.enabled && crowd > 0 && self.organisms.len() > crowd {
            let over = self.organisms.len() - crowd;
            let wanted = 1 + over.checked_div(self.config.events.plague_step as usize).unwrap_or(0);
            let is_plague = |e: &&WorldEvent| matches!(e, WorldEvent::Plague { .. });
            let mut plagues = self.happenings.active.iter().filter(is_plague).count();
            if plagues < wanted {
                let mut species: Vec<_> =
                    self.species.living().map(|s| (s.population, s.id)).collect();
                species.sort_unstable_by_key(|&(population, id)| (std::cmp::Reverse(population), id));
                for (_, id) in species {
                    if plagues >= wanted {
                        break;
                    }
                    plagues += self.act_plague(id) as usize;
                }
            }
        }
        if fx.start_plague {
            let total = self.organisms.len().max(1) as f32;
            let dominant = self
                .species
                .living()
                .max_by_key(|s| s.population)
                .map(|s| (s.id, s.population));
            if let Some((id, pop)) = dominant
                && pop as f32 / total >= self.config.events.plague_min_share
            {
                self.happenings.add_plague(id, time, &self.config);
                let name = self.species.full_name(id);
                self.log(
                    EventKind::Disaster,
                    format!("Plague! A disease sweeps through {name}, {pop} strong."),
                    None,
                    Some(id),
                );
            }
        }
        if let Some((x, _)) = fx.start_upwelling {
            let pos = Vec2::new(x, self.config.world.height - 400.0);
            self.log_at(
                EventKind::Environment,
                format!("Cold, mineral-rich water wells up to the surface near x={x:.0}."),
                None,
                None,
                Some(pos),
            );
        }
        if let Some(p) = fx.impact {
            let r = self.config.events.impact_radius;
            let mut killed = 0;
            for o in &mut self.organisms {
                if o.dead.is_none() && o.pos.distance(p) < r + o.radius {
                    o.dead = Some(DeathCause::Catastrophe);
                    killed += 1;
                }
            }
            self.env.inject_minerals(
                p - Vec2::splat(r),
                p + Vec2::splat(r),
                self.config.events.impact_minerals,
            );
            self.fx.push(Fx {
                kind: FxKind::Impact,
                pos: p,
                radius: r,
                color: [1.0, 0.7, 0.3],
                tick: self.tick,
                body: None,
                burst: None,
            });
            self.log_at(
                EventKind::Disaster,
                format!("A meteor strikes the ocean at x={:.0}, killing {killed}! Dust darkens the sky.", p.x),
                None,
                None,
                Some(p),
            );
        }
        if let Some((x, _)) = fx.start_barrier {
            let pos = Vec2::new(x, self.terrain.floor_at(x) + 400.0);
            self.log_at(
                EventKind::Environment,
                format!("The seafloor heaves: a wall of rock begins to rise at x={x:.0}, splitting the ocean."),
                None,
                None,
                Some(pos),
            );
        }

        // Plague deaths (the stricken species and its unnamed offshoots).
        if self
            .happenings
            .is_active(|e| matches!(e, WorldEvent::Plague { .. }))
        {
            let mut rates: std::collections::HashMap<u32, f32> = std::collections::HashMap::new();
            for o in &mut self.organisms {
                if o.dead.is_some() {
                    continue;
                }
                let rate = *rates.entry(o.species).or_insert_with(|| {
                    let root = self
                        .species
                        .established_ancestor(o.species)
                        .unwrap_or(o.species);
                    self.happenings.plague_rate(root)
                });
                if rate > 0.0 && o.rng.chance(rate * dt) {
                    o.dead = Some(DeathCause::Disease);
                }
            }
        }

        // Barriers: rebuild terrain where a wall's height changed, or where one ended.
        let mut dirty: Vec<(f32, f32)> = Vec::new();
        let height = self.config.world.height;
        for e in &mut self.happenings.active {
            let WorldEvent::Barrier { x, width, .. } = *e else {
                continue;
            };
            let floor = self.terrain.floor_at(x);
            let top = barrier_height(e, time, floor, height).unwrap_or(floor);
            if let WorldEvent::Barrier { built, .. } = e
                && (top - *built).abs() > 24.0
            {
                *built = top;
                dirty.push((x - width * 1.5, x + width * 1.5));
            }
        }
        for e in &fx.ended {
            match e {
                WorldEvent::Barrier { x, width, .. } => {
                    dirty.push((x - width * 1.5, x + width * 1.5));
                    let pos = Vec2::new(*x, self.terrain.floor_at(*x) + 400.0);
                    self.log_at(
                        EventKind::Environment,
                        format!("The wall at x={x:.0} has sunk back into the seafloor. The waters mix again."),
                        None,
                        None,
                        Some(pos),
                    );
                }
                WorldEvent::ImpactWinter { .. } => self.log(
                    EventKind::Environment,
                    "The dust settles and the sun returns.".into(),
                    None,
                    None,
                ),
                WorldEvent::Plague { species, .. } => {
                    let name = self.species.full_name(*species);
                    self.log(
                        EventKind::Environment,
                        format!("The plague among {name} has run its course."),
                        None,
                        Some(*species),
                    )
                }
                WorldEvent::Upwelling { .. } => {}
                WorldEvent::TemperatureShift { delta, .. } => {
                    let what = if *delta > 0.0 { "heat wave" } else { "cold snap" };
                    self.log(EventKind::Environment, format!("The {what} is over."), None, None);
                }
                WorldEvent::SeaLevel { .. } => self.log(
                    EventKind::Environment,
                    "The sea is back at its usual level.".into(),
                    None,
                    None,
                ),
                WorldEvent::Storm { .. } => self.log(
                    EventKind::Environment,
                    "The storm blows itself out.".into(),
                    None,
                    None,
                ),
            }
        }
        if !dirty.is_empty() {
            let walls: Vec<crate::terrain::Wall> = self
                .happenings
                .active
                .iter()
                .filter_map(|e| match e {
                    WorldEvent::Barrier {
                        id,
                        x,
                        width,
                        built,
                        ..
                    } => Some(crate::terrain::Wall {
                        x: *x,
                        width: *width,
                        top: *built,
                        seed: *id as u64 ^ 0xBA11,
                    }),
                    _ => None,
                })
                .collect();
            for (a, b) in dirty {
                let (a, b) = self.terrain.apply_walls(&walls, a, b);
                self.env.refresh_masks(&self.terrain, a, b);
            }
        }
    }

    fn feed(&mut self) {
        let config = &self.config;
        let fc = &config.feeding;
        let cc = &config.chemistry;
        let dt = config.time.dt;
        let min_condition = config.metabolism.min_condition;
        let mut scratch = self.scratch.take().expect("feed runs inside step");
        let intents = &scratch.intents;
        let env = &mut self.env;
        let minerals = &mut env.minerals;
        let detritus = &mut env.detritus;
        let oxygen = &mut env.oxygen;
        let co2 = &mut env.co2;
        let nutrients = &mut env.nutrients;
        let toxin = &mut env.toxin;
        let toxin_x = &mut env.toxin_hue_x;
        let toxin_y = &mut env.toxin_hue_y;
        let toxin_present = &mut env.toxin_present;
        let m_area = minerals.cell_area();
        let d_area = detritus.cell_area();
        let tick = self.tick;
        let fx = &mut self.fx;
        let terrain = &self.terrain;

        // Trading with the water, in parallel: each organism releases what it gave off during
        // act, then takes minerals, nutrients and detritus from its cell. Where the bodies in a
        // cell want more than it holds, each gets the same share of what's there.
        let n = self.organisms.len();
        let organisms = &self.organisms;
        self.organisms
            .par_iter()
            .zip(intents.par_iter())
            .enumerate()
            .map(|(i, (o, intent))| {
                // (Drifters trade for several ticks at once, and not in between.)
                let dt = intent.span;
                if dt <= 0.0 {
                    return Uptake {
                        strike_slot: NONE,
                        ..Default::default()
                    };
                }
                let alive = o.dead.is_none();
                let t = &o.traits;
                let r = o.radius;
                let mut u = Uptake {
                    idx: minerals.water_index_at(o.pos) as u32,
                    d_idx: detritus.water_index_at(o.pos) as u32,
                    chem: o.chem,
                    hue: if o.chem.toxin > 0.0 {
                        Vec2::from_angle(t.hue as f32 / 256.0 * std::f32::consts::TAU)
                    } else {
                        Vec2::ZERO
                    },
                    alive,
                    active: alive
                        && (intent.carcass != NONE || intent.grabs.iter().any(|&g| g != NONE)),
                    strike_slot: NONE,
                    ..Default::default()
                };
                let j = intent.attack as usize;
                if alive && intent.attack != NONE && j < n && j != i {
                    u.strike = strike(o, i, &organisms[j], j, config, tick);
                }
                if alive {
                    u.k_minerals = (fc.chemo_rate * t.chemo * r * dt).clamp(0.0, m_area);
                    let room = o.max_nutrients(config) - o.nutrients;
                    if t.uptake > 0.0 && room > 0.0 {
                        // (Only rock feeds it, not a body it's latched onto.)
                        let anchor = if o.anchored && o.latch.is_none() {
                            cc.anchor_uptake
                        } else {
                            1.0
                        };
                        u.k_nutrients =
                            (cc.uptake_rate * t.uptake * r * t.uptake_area * anchor * dt)
                                .clamp(0.0, m_area);
                        u.room = room;
                    }
                    let sweep = fc.scavenge_rate * r * (1.0 + t.filter)
                        + fc.filter_rate * 2.0 * r * o.vel.length();
                    u.k_detritus = (sweep * t.scavenge * dt).clamp(0.0, d_area);
                }
                u
            })
            .collect_into_vec(&mut scratch.uptakes);
        // Each field is updated by its own thread, in organism order (so the result doesn't
        // depend on scheduling).
        let ups = &scratch.uptakes;
        rayon::scope(|sc| {
            sc.spawn(|_| {
                for u in ups {
                    let i = u.idx as usize;
                    oxygen.data[i] = (oxygen.data[i] + u.chem.oxygen / m_area).max(0.0);
                }
            });
            sc.spawn(|_| {
                for u in ups {
                    let i = u.idx as usize;
                    co2.data[i] = (co2.data[i] + u.chem.co2 / m_area).max(0.0);
                }
            });
            sc.spawn(|_| {
                for u in ups {
                    let i = u.idx as usize;
                    minerals.data[i] = (minerals.data[i] + u.chem.minerals / m_area).max(0.0);
                }
            });
            sc.spawn(|_| {
                for u in ups {
                    nutrients.data[u.idx as usize] += u.chem.nutrients / m_area;
                }
            });
            sc.spawn(|_| {
                for u in ups.iter().filter(|u| u.chem.toxin > 0.0) {
                    let (i, c) = (u.idx as usize, u.chem.toxin);
                    *toxin_present = true;
                    toxin.data[i] += c / m_area;
                    toxin_x.data[i] += c * u.hue.x / m_area;
                    toxin_y.data[i] += c * u.hue.y / m_area;
                }
            });
            sc.spawn(|_| {
                for u in ups.iter().filter(|u| u.chem.waste > 0.0) {
                    detritus.data[u.d_idx as usize] += u.chem.waste / d_area;
                }
            });
        });
        // What every body wants from its cell, and the total wanted from each cell.
        scratch.uptakes.par_iter_mut().for_each(|u| {
            let (idx, d_idx) = (u.idx as usize, u.d_idx as usize);
            u.minerals = u.k_minerals * minerals.data[idx].max(0.0);
            u.nutrients = (u.k_nutrients * nutrients.data[idx].max(0.0)).min(u.room);
            u.detritus = u.k_detritus * detritus.data[d_idx].max(0.0);
        });
        let [demand_m, demand_n, demand_d] = &mut scratch.demand;
        for (d, len) in [
            (&mut *demand_m, minerals.data.len()),
            (&mut *demand_n, nutrients.data.len()),
            (&mut *demand_d, detritus.data.len()),
        ] {
            if d.len() != len {
                *d = vec![0.0; len];
            }
        }
        let ups = &scratch.uptakes;
        rayon::scope(|sc| {
            sc.spawn(|_| {
                ups.iter()
                    .for_each(|u| demand_m[u.idx as usize] += u.minerals)
            });
            sc.spawn(|_| {
                ups.iter()
                    .for_each(|u| demand_n[u.idx as usize] += u.nutrients)
            });
            sc.spawn(|_| {
                ups.iter()
                    .for_each(|u| demand_d[u.d_idx as usize] += u.detritus)
            });
        });
        let [demand_m, demand_n, demand_d] = &scratch.demand;
        let share = |want: f32, total: f32, held: f32| {
            if total > held && total > 0.0 {
                want * held / total
            } else {
                want
            }
        };
        let (minerals_ro, nutrients_ro, detritus_ro) = (&*minerals, &*nutrients, &*detritus);
        self.organisms
            .par_iter_mut()
            .zip(scratch.uptakes.par_iter_mut())
            .zip(intents.par_iter())
            .for_each(|((o, u), intent)| {
                if !u.alive {
                    return;
                }
                let dt = intent.span;
                let (idx, d_idx) = (u.idx as usize, u.d_idx as usize);
                u.minerals = share(u.minerals, demand_m[idx], minerals_ro.data[idx] * m_area);
                u.nutrients = share(u.nutrients, demand_n[idx], nutrients_ro.data[idx] * m_area);
                u.detritus = share(
                    u.detritus,
                    demand_d[d_idx],
                    detritus_ro.data[d_idx] * d_area,
                );
                o.nutrients += u.nutrients;
                let absorbed = u.minerals * fc.chemo_yield;
                let grazed = u.detritus;
                let gained = absorbed + grazed;
                o.energy += gained;
                o.gain_rate += gained / dt;
                // Label what it's living on, when that's a meaningful share of its needs.
                let need = o.cost_rate.max(1e-6) * dt;
                if grazed > need * 0.5 && grazed >= absorbed {
                    o.activity = Activity::Grazing;
                    o.ate_tick = tick;
                } else if absorbed > need * 0.5 {
                    o.activity = Activity::Absorbing;
                }
                if !u.active && u.strike.prey == NONE {
                    // Anything it can't store is lost: energy as detritus, nutrients excreted.
                    let excess = o.energy - o.max_energy();
                    if excess > 0.0 {
                        o.energy -= excess;
                        u.excess_energy = excess;
                    }
                    let excess = o.nutrients - o.max_nutrients(config);
                    if excess > 0.0 {
                        o.nutrients -= excess;
                        u.excess_nutrients = excess;
                    }
                }
            });
        let [demand_m, demand_n, demand_d] = &mut scratch.demand;
        let ups = &scratch.uptakes;
        rayon::scope(|sc| {
            sc.spawn(|_| {
                for u in ups {
                    let i = u.idx as usize;
                    minerals.data[i] = (minerals.data[i] - u.minerals / m_area).max(0.0);
                    demand_m[i] = 0.0;
                }
            });
            sc.spawn(|_| {
                for u in ups {
                    let i = u.idx as usize;
                    let change = (u.excess_nutrients - u.nutrients) / m_area;
                    nutrients.data[i] = (nutrients.data[i] + change).max(0.0);
                    demand_n[i] = 0.0;
                }
            });
            sc.spawn(|_| {
                for u in ups {
                    let i = u.d_idx as usize;
                    let change = (u.excess_energy - u.detritus) / d_area;
                    detritus.data[i] = (detritus.data[i] + change).max(0.0);
                    demand_d[i] = 0.0;
                }
            });
        });

        // Strikes: each prey takes the strikes at it in hunter order, then each hunter digests
        // what it got. Both in parallel (a prey has one owner, a hunter one strike).
        let strikes = &mut scratch.strikes;
        strikes.clear();
        strikes.extend(
            scratch
                .uptakes
                .iter()
                .enumerate()
                .filter(|(_, u)| u.strike.prey != NONE)
                .map(|(h, u)| (u.strike.prey, h as u32)),
        );
        strikes.sort_by_key(|&(prey, _)| prey);
        for (k, &(_, h)) in strikes.iter().enumerate() {
            scratch.uptakes[h as usize].strike_slot = k as u32;
        }
        scratch.taken.clear();
        scratch.taken.resize(strikes.len(), Taken::default());
        {
            // Hand each prey its run of strikes (and their outcomes).
            let mut runs: Vec<(&mut Organism, &[(u32, u32)], &mut [Taken])> = Vec::new();
            let (mut rest_o, mut offset) = (&mut self.organisms[..], 0usize);
            let (mut rest_s, mut rest_t) = (&strikes[..], &mut scratch.taken[..]);
            while let Some(&(prey, _)) = rest_s.first() {
                let len = rest_s.iter().take_while(|s| s.0 == prey).count();
                let (s_run, s_rest) = rest_s.split_at(len);
                let (t_run, t_rest) = std::mem::take(&mut rest_t).split_at_mut(len);
                let (_, tail) = std::mem::take(&mut rest_o).split_at_mut(prey as usize - offset);
                let (one, tail) = tail.split_at_mut(1);
                runs.push((&mut one[0], s_run, t_run));
                (rest_o, offset) = (tail, prey as usize + 1);
                (rest_s, rest_t) = (s_rest, t_rest);
            }
            let ups = &scratch.uptakes;
            runs.par_iter_mut().for_each(|(prey, run, taken)| {
                for (&(_, h), out) in run.iter().zip(taken.iter_mut()) {
                    if prey.dead.is_some() {
                        break;
                    }
                    let st = &ups[h as usize].strike;
                    *out = take_from_prey(prey, st, config, tick, min_condition);
                }
            });
        }
        let taken = &scratch.taken;
        self.organisms
            .par_iter_mut()
            .zip(scratch.uptakes.par_iter_mut())
            .for_each(|(hunter, u)| {
                if u.strike.prey == NONE {
                    return;
                }
                let got = taken[u.strike_slot as usize];
                if got.energy > 0.0 {
                    // Even a weak hunter digests much of what it catches.
                    let hunt = hunter.traits.hunt;
                    let assimilated = got.energy * fc.assimilation * (0.4 + 0.6 * hunt);
                    hunter.energy += assimilated;
                    hunter.gain_rate += assimilated / dt;
                    hunter.nutrients += got.nutrients;
                    u.undigested = got.energy - assimilated;
                    hunter.activity = Activity::Feeding;
                    hunter.ate_tick = tick;
                    if u.strike.spikes > 0.0 {
                        hunter.hp -= fc.spike_damage * u.strike.spikes * got.mass;
                        if hunter.hp <= 0.0 {
                            hunter.dead = Some(DeathCause::Spikes);
                        }
                    }
                    if got.toxin > 0.0 {
                        hunter.hp -= cc.poison_damage
                            * got.toxin
                            * got.mass
                            * (1.0 - hunter.traits.resistance);
                        if hunter.hp <= 0.0 && hunter.dead.is_none() {
                            hunter.dead = Some(DeathCause::Poison);
                        }
                    }
                    if got.killed {
                        hunter.kills += 1;
                    }
                }
                if !u.active {
                    let excess = hunter.energy - hunter.max_energy();
                    if excess > 0.0 {
                        hunter.energy -= excess;
                        u.excess_energy = excess;
                    }
                    let excess = hunter.nutrients - hunter.max_nutrients(config);
                    if excess > 0.0 {
                        hunter.nutrients -= excess;
                        u.excess_nutrients = excess;
                    }
                }
            });
        // What hunters couldn't digest or store goes back to the water; effects and the first
        // kill are noted.
        for &(prey, h) in &scratch.strikes {
            let u = &scratch.uptakes[h as usize];
            let got = taken[u.strike_slot as usize];
            if got.energy <= 0.0 && !(u.strike.engulf && u.strike.alive) {
                continue;
            }
            let (i, d_idx) = (u.idx as usize, u.d_idx as usize);
            detritus.data[d_idx] += (u.undigested + u.excess_energy) / d_area;
            nutrients.data[i] += u.excess_nutrients / m_area;
            let (hunter, p) = (&self.organisms[h as usize], &self.organisms[prey as usize]);
            if fx.len() >= MAX_FX {
                continue;
            }
            if u.strike.engulf {
                fx.push(Fx {
                    kind: FxKind::Engulf,
                    pos: p.pos,
                    radius: p.radius,
                    color: p.traits.color,
                    tick,
                    body: Some(FxBody {
                        genome: p.genome,
                        part_sizes: p.part_sizes,
                        heading: p.heading,
                        seed: ((p.id.wrapping_mul(2_654_435_761) >> 8) % 1000) as f32 / 1000.0,
                        hunter: Some(hunter.id),
                        hunter_radius: hunter.radius,
                        alive: u.strike.alive,
                    }),
                    burst: None,
                });
            }
        }
        // Hunters that weren't fed one at a time below gave back any excess just now; the rest
        // settle theirs at the end of the loop.
        for u in &scratch.uptakes {
            if u.strike.prey != NONE && taken[u.strike_slot as usize].energy <= 0.0 && !u.active {
                detritus.data[u.d_idx as usize] += u.excess_energy / d_area;
                nutrients.data[u.idx as usize] += u.excess_nutrients / m_area;
            }
        }

        // Contact feeding, one organism at a time, for those touching a carcass or prey or
        // holding something with a tentacle.
        let fx_throttle = Pace::new(dt).ticks(FX_THROTTLE_SECS);
        let touching: Vec<usize> = (0..n)
            .into_par_iter()
            .filter(|&i| scratch.uptakes[i].active)
            .collect();
        // (Organisms from the front, carcasses from the back.)
        let mut carried = vec![false; n + self.carcasses.len()];
        for i in touching {
            let u = scratch.uptakes[i];
            if self.organisms[i].dead.is_some() {
                continue;
            }
            let intent = intents[i];
            let dt = intent.span;
            let idx = u.idx as usize;
            let o = &mut self.organisms[i];

            // Only the fields feeding needs (Traits is large; don't copy it all).
            struct Diet {
                scavenge: f32,
                hunt: f32,
                jaws: f32,
            }
            let t = Diet {
                scavenge: o.traits.scavenge,
                hunt: o.traits.hunt,
                jaws: o.traits.jaws,
            };
            let r = o.radius;
            let reach = Reach::new(o.pos, o.heading, r, &o.traits, fc);
            let mut gained = 0.0;
            if intent.carcass != NONE
                && let Some(c) = self.carcasses.get_mut(intent.carcass as usize)
                && c.energy > 0.0
                && let contact = reach.touches(c.pos, c.radius)
                && contact > 0.0
            {
                let skill = t.scavenge.max(0.7 * t.hunt);
                let rate = fc.carcass_rate * skill * r * r * (0.3 + 1.7 * t.jaws) * contact;
                let take = (rate * dt).min(c.energy);
                let share = take / c.energy;
                let n = c.nutrients * share;
                c.nutrients -= n;
                o.nutrients += n;
                c.energy -= take;
                gained += take * fc.assimilation;
                detritus.add(o.pos, take * (1.0 - fc.assimilation) / d_area);
                o.activity = Activity::Scavenging;
                if tick >= o.ate_tick + fx_throttle && fx.len() < MAX_FX {
                    let dir = (c.pos - reach.mouth).normalize_or_zero();
                    fx.push(Fx {
                        kind: FxKind::Scavenge,
                        pos: reach.mouth + dir * reach.mouth_radius * 0.5,
                        radius: r.max(c.radius * 0.5),
                        color: c.color,
                        tick,
                        body: None,
                        burst: None,
                    });
                }
                o.ate_tick = tick;
                c.hurt_tick = tick;
                c.hurt_dir = wrap_angle((o.pos - c.pos).to_angle() - c.heading);
            }
            o.energy += gained;
            o.gain_rate += gained / dt;

            // Each tentacle drags what it holds toward the mouth. What it held already comes along
            // as its holder swims and turns (one holder's, if several have hold of it), but for
            // its own swimming.
            let brought = |o: &Organism, k: usize, id: Option<u64>| {
                let g = o.grasps.get(k).filter(|g| g.holding(tick) && g.organism == id)?;
                g.spot.map(|spot| o.pos + reach.facing.rotate(spot))
            };
            for (k, &target) in intent.grabs[..reach.grasp_count].iter().enumerate() {
                if target == NONE {
                    continue;
                }
                let (base, grasp_r, strength) = reach.grasps[k];
                let speed = fc.tentacle_pull * strength * r.sqrt() * dt;
                let reaches = |pos: Vec2, radius: f32| {
                    pos.distance_squared(base) < (grasp_r + radius) * (grasp_r + radius)
                };
                let (holder, pos, radius, held) = if target & CARCASS != 0 {
                    let Some(c) = self.carcasses.get_mut((target & !CARCASS) as usize) else {
                        continue;
                    };
                    let o = &mut self.organisms[i];
                    let share = pull_share(o.mass, c.radius * c.radius, o.anchored);
                    let slot = carried.len() - 1 - (target & !CARCASS) as usize;
                    let at = brought(o, k, None).filter(|_| share > 0.0 && !carried[slot]);
                    let to = at.unwrap_or(c.pos);
                    if c.energy <= 0.0 || o.dead.is_some() || !reaches(to, c.radius) {
                        continue;
                    }
                    carried[slot] |= at.is_some();
                    c.pos = to;
                    let (moved, dragged) = tentacle_pull(&reach, c.pos, c.radius, speed, share);
                    o.pos += moved;
                    c.pos += dragged;
                    terrain.collide(&mut o.pos, &mut o.vel, r);
                    terrain.collide(&mut c.pos, &mut c.vel, c.radius);
                    (o, c.pos, c.radius, None)
                } else {
                    let j = target as usize;
                    if j == i || j >= self.organisms.len() {
                        continue;
                    }
                    let (o, prey) = pair_mut(&mut self.organisms, i, j);
                    let share = pull_share(o.mass, prey.mass, o.anchored);
                    let at = brought(o, k, Some(prey.id))
                        .filter(|_| t.hunt > 0.0 && share > 0.0 && prey.latch.is_none() && !carried[j])
                        .map(|at| at + prey.vel * dt);
                    let to = at.unwrap_or(prey.pos);
                    if prey.dead.is_some() || o.dead.is_some() || !reaches(to, prey.radius) {
                        continue;
                    }
                    carried[j] |= at.is_some();
                    prey.pos = to;
                    if prey.latch.is_some() {
                        // It has to come off the body it's latched onto first: that takes a
                        // steady pull for a while.
                        let held = o.grasps.get(k).map_or(0, |g| {
                            let still = g.holding(tick) && g.organism == Some(prey.id);
                            if still { tick - g.since } else { 0 }
                        });
                        let takes = fc.latch_pull_time * prey.traits.anchor / strength.max(0.05);
                        if held as f32 * dt >= takes {
                            prey.latch = None;
                            prey.anchored = prey.touching;
                            prey.plucked_tick = tick;
                        }
                    } else {
                        if prey.traits.anchor > 0.0 {
                            prey.plucked_tick = tick;
                        }
                        let (moved, dragged) = if t.hunt > 0.0 {
                            tentacle_pull(&reach, prey.pos, prey.radius, speed, share)
                        } else {
                            // Not food: away with it.
                            let away = (prey.pos - o.pos).normalize_or(Vec2::X);
                            (Vec2::ZERO, away * speed)
                        };
                        o.pos += moved;
                        prey.pos += dragged;
                    }
                    terrain.collide(&mut o.pos, &mut o.vel, r);
                    terrain.collide(&mut prey.pos, &mut prey.vel, prey.radius);
                    (o, prey.pos, prey.radius, Some(prey.id))
                };
                if holder.grasps.len() < reach.grasp_count {
                    holder.grasps.resize(reach.grasp_count, Grasp::default());
                }
                let back = Vec2::new(reach.facing.x, -reach.facing.y);
                let spot = back.rotate(pos - holder.pos);
                holder.grasps[k].hold(pos, radius, tick, held, spot);
            }

            // Anything the organism can't store is lost: energy as detritus, nutrients excreted.
            let o = &mut self.organisms[i];
            let excess = o.energy - o.max_energy();
            if excess > 0.0 {
                o.energy -= excess;
                detritus.add(o.pos, excess / d_area);
            }
            let excess = o.nutrients - o.max_nutrients(config);
            if excess > 0.0 {
                o.nutrients -= excess;
                nutrients.data[idx] += excess / m_area;
            }
        }

        self.scratch = Some(scratch);
    }

    fn update_carcasses(&mut self) {
        let config = &self.config;
        let dt = config.time.dt;
        let phys = &config.physics;
        let time = self.time() as f32;
        let detritus = &mut self.env.detritus;
        // A body's nutrients go into the marine snow, and sink with it.
        let snow = &mut self.env.snow_nutrients;
        let storm = self.env.storm;
        let sea = self.env.sea_level;
        let area = detritus.cell_area();
        // They drift on all cores (working out the currents is slow), then rot one at a time, as
        // what they shed goes into shared water.
        let terrain = &self.terrain;
        let slowing = Pace::new(dt).keep(0.9);
        self.carcasses.par_iter_mut().with_min_len(64).for_each(|c| {
            if c.pos.y > sea {
                // Out of the water: it drops.
                c.vel = Vec2::new(0.0, -phys.fall_speed);
                c.pos += c.vel * dt;
                terrain.collide(&mut c.pos, &mut c.vel, c.radius);
            } else {
                c.vel.y = -phys.carcass_sink * c.radius.sqrt();
                c.vel.x *= slowing;
                let water = crate::currents::flow(
                    c.pos,
                    time,
                    sea,
                    &config.currents,
                    config.world.seed,
                ) + crate::currents::storm_flow(
                    c.pos,
                    time,
                    sea,
                    storm,
                    &config.events,
                    config.world.seed,
                );
                c.pos += (c.vel + water) * dt;
                terrain.collide(&mut c.pos, &mut c.vel, c.radius);
            }
        });
        for c in &mut self.carcasses {
            // Small bodies decompose faster (microbes within about a minute).
            let rate = phys.carcass_decay * (6.0 / c.radius.max(0.5)).clamp(1.0, 5.0);
            let lost = c.energy * rate * dt;
            c.energy -= lost;
            detritus.add(c.pos, lost / area);
            // Rotting sheds the body's nutrients into the marine snow.
            let released = c.nutrients * rate * dt;
            c.nutrients -= released;
            snow.add(c.pos, released / area);
        }
        self.carcasses.retain(|c| {
            // (By the fraction left, however small the body was. The energy check is for one
            // that had none to begin with.)
            if c.energy <= 1e-6 || c.consumed() > Carcass::GONE {
                detritus.add(c.pos, c.energy.max(0.0) / area);
                snow.add(c.pos, c.nutrients.max(0.0) / area);
                false
            } else {
                true
            }
        });
    }

    /// `due` gains what changes on the way: hosts among the newborn, and hosts killed.
    /// Whether one that's ready to breed does so alone, with a partner beside it, or not yet. It
    /// makes up its mind once each time it's ready, by its sex gene (as its modifiers have it then);
    /// if it finds nobody in time it breeds alone.
    fn how_it_breeds(&mut self, i: usize) -> Breeds {
        let tick = self.tick;
        if self.organisms[i].mate_until == 0 {
            let sex = self.sex_now(&self.organisms[i]);
            if sex <= 0.0 {
                return Breeds::Alone;
            }
            let wait = (self.config.reproduction.mate_wait / self.config.time.dt) as u64;
            let o = &mut self.organisms[i];
            o.mate_until = tick + if o.rng.chance(sex) { wait } else { 0 };
        }
        let o = &self.organisms[i];
        if o.mate_until <= tick {
            return Breeds::Alone;
        }
        let partner = o.mate.map(|j| j as usize);
        match partner.filter(|&j| j != i && self.organisms.get(j).is_some_and(|p| courting(p, tick))) {
            Some(j) => Breeds::With(j),
            None => Breeds::NotYet,
        }
    }

    fn reproduce(&mut self, due: &mut LifeEvents) {
        let max_population = self.config.population.max_population as usize;
        let tick = self.tick;
        let mut births: Vec<Organism> = Vec::new();
        let mut population = self.organisms.len();

        // (Whoever mates takes its partner's turn to breed along with its own.)
        let mut turns: Vec<(usize, Option<(u64, Genome)>)> = Vec::new();
        for &i in &due.ready {
            let i = i as usize;
            // (Its turn may have come already, with its partner's.)
            if population >= max_population {
                break;
            }
            if !ready_to_bud(&self.organisms[i]) {
                continue;
            }
            turns.clear();
            match self.how_it_breeds(i) {
                Breeds::NotYet => continue,
                Breeds::Alone => turns.push((i, None)),
                Breeds::With(j) => {
                    let genes = |k: usize| Some((self.organisms[k].id, self.organisms[k].genome));
                    turns.extend([(i, genes(j)), (j, genes(i))]);
                }
            }
            for (i, mate) in turns.drain(..) {
                let mut budding = Budding {
                    config: &self.config,
                    species: &mut self.species,
                    stats: &mut self.stats,
                    env: &mut self.env,
                    terrain: &self.terrain,
                    next_id: &mut self.next_id,
                    tick,
                };
                let o = &mut self.organisms[i];
                let mate = mate.as_ref().map(|(id, genome)| (*id, genome));
                let mut children = bud(o, o.traits.brood, mate, &mut budding);
                if children.is_empty() {
                    continue;
                }
                self.stats.symbiosis.handed_down +=
                    crate::symbiosis::hand_down(o, &mut children, &self.config);
                population += children.len();
                births.extend(children);
            }
        }
        let old = self.organisms.len();
        self.organisms.extend(births);
        // (The newborn may have been handed something ready to divide.)
        due.breeding.extend(
            (old..self.organisms.len())
                .filter(|&i| LifeEvents::breeds_inside(&self.organisms[i]))
                .map(|i| i as u32),
        );
        let killed = self.breed_inclusions(&due.breeding);
        if !killed.is_empty() {
            due.dead.extend(killed);
            due.dead.sort_unstable();
            // (A host can be burst out of more than once.)
            due.dead.dedup();
        }
    }

    pub(crate) fn remove_dead(&mut self) {
        let due = LifeEvents::find(&self.organisms);
        self.remove(due.dead, due.absorbing);
    }

    /// Take out the `dead`; the hosts `absorbing` take in what died inside them first.
    fn remove(&mut self, mut dead: Vec<u32>, absorbing: Vec<u32>) {
        let freed = self.settle_inclusions(&mut dead, &absorbing);
        let config = &self.config;
        let body_energy = config.metabolism.body_energy;
        let detritus = &mut self.env.detritus;
        let snow = &mut self.env.snow_nutrients;
        let area = detritus.cell_area();
        let tick = self.tick;
        for &i in &dead {
            let o = &self.organisms[i as usize];
            let Some(cause) = o.dead else { continue };
            if matches!(o.swallowed, Some((_, true))) {
                // Not dead: it lives on inside its hunter.
                continue;
            }
            self.species.on_death(o.species, tick);
            self.stats.record_death(cause);
            if cause == DeathCause::Eaten {
                continue;
            }
            let value = o.mass * body_energy + o.energy.max(0.0);
            if o.radius >= config.physics.carcass_min_radius {
                self.carcasses.push(Carcass {
                    pos: o.pos,
                    prev_pos: o.prev_pos,
                    vel: o.vel * 0.5,
                    energy: value,
                    radius: o.radius,
                    color: o.traits.color,
                    species: o.species,
                    initial_energy: value,
                    nutrients: o.body_nutrients(config),
                    heading: o.heading,
                    genome: o.genome,
                    part_sizes: o.part_sizes,
                    seed: ((o.id.wrapping_mul(2_654_435_761) >> 8) % 1000) as f32 / 1000.0,
                    hurt_tick: 0,
                    hurt_dir: 0.0,
                    died_tick: tick,
                });
            } else {
                // A small body rots into the marine snow, nutrients and all.
                detritus.add(o.pos, value / area);
                snow.add(o.pos, o.body_nutrients(config) / area);
            }
        }
        // swap_remove from the back: O(deaths) instead of shifting the whole array.
        for &i in dead.iter().rev() {
            self.organisms.swap_remove(i as usize);
        }
        self.organisms.extend(freed);
    }

    fn sample_stats(&mut self) {
        self.note_parasites();
        let mut sample = StatSample {
            tick: self.tick,
            time: self.time(),
            population: self.organisms.len() as u32,
            births: self.stats.births_since_sample,
            deaths: self.stats.deaths_since_sample,
            sun: self.env.clock.sun,
            surface_temp: self.env.clock.surface_temp,
            ..Default::default()
        };
        sample.death_causes = std::mem::take(&mut self.stats.causes_since_sample);
        let height = self.env.sea_level;
        let mut radius_sum = 0.0;
        let mut part_sum = 0u64;
        for o in &self.organisms {
            let depth = height - o.pos.y;
            let band = [300.0, 900.0, 2500.0]
                .iter()
                .filter(|&&d| depth >= d)
                .count();
            sample.depth_bands[band] += 1;
            if o.traits.part_count > 0 {
                let mut has = [false; 15];
                for p in crate::parts::decode_body_parts(&o.genome, o.part_sizes.as_ref()) {
                    if p.presence <= 0.0 {
                        continue;
                    }
                    has[p.main_kind() as usize - 1] = true;
                }
                for (n, h) in sample.part_carriers.iter_mut().zip(has) {
                    *n += h as u32;
                }
            }
            sample.biomass += o.mass;
            if !o.inclusions.is_empty() {
                sample.hosts += 1;
                sample.inside += o.inclusions.len() as u32;
            }
            if o.traits.part_count > 0 {
                sample.with_parts += 1;
            }
            part_sum += o.traits.part_count as u64;
            sample.diets[o.traits.main_diet()] += 1;
            if o.traits.is_motile() {
                sample.motile += 1;
            }
            radius_sum += o.radius;
            sample.max_radius = sample.max_radius.max(o.radius);
        }
        sample.mean_radius = radius_sum / self.organisms.len().max(1) as f32;
        sample.mean_parts = part_sum as f32 / self.organisms.len().max(1) as f32;
        let env = &self.env;
        sample.air_oxygen = env.atmosphere.oxygen;
        sample.air_co2 = env.atmosphere.co2;
        let f = &env.oxygen;
        let top_rows = ((400.0 / f.cell) as usize).clamp(1, f.ny);
        let (mut o2, mut nut, mut n) = (0.0f64, 0.0f64, 0u32);
        for y in f.ny - top_rows..f.ny {
            for x in 0..f.nx {
                let i = f.index(x, y);
                if !f.solid[i] {
                    o2 += f.data[i] as f64;
                    nut += env.nutrients.data[i] as f64;
                    n += 1;
                }
            }
        }
        sample.surface_oxygen = (o2 / n.max(1) as f64) as f32;
        sample.surface_nutrients = (nut / n.max(1) as f64) as f32;
        let water = f.solid.iter().filter(|s| !**s).count().max(1);
        let anoxic = f
            .data
            .iter()
            .zip(&f.solid)
            .filter(|(v, s)| !**s && **v < 0.1)
            .count();
        sample.anoxic_fraction = anoxic as f32 / water as f32;
        for s in self.species.living() {
            sample.species_populations.push((s.id, s.population));
        }
        sample.species = sample.species_populations.len() as u32;
        let max = self.config.stats.max_samples;
        self.stats.push(sample, max);
    }

    /// Start an event on the next tick (hotkeys, viewer commands).
    pub fn trigger(&mut self, trigger: crate::events::Trigger) {
        self.happenings.pending.push(trigger);
    }

    /// What sets off an organism's behaviour modifiers, as things are for it now.
    pub fn modifier_state(&self, o: &Organism) -> modifiers::State {
        modifier_state(o, o.in_crowd, &self.config, &self.env, self.tick)
    }

    /// How often it mates rather than budding alone (0-1), as its modifiers have it just now.
    pub fn sex_now(&self, o: &Organism) -> f32 {
        if !o.traits.modified {
            return o.traits.sex;
        }
        modifiers::sex(&o.traits.modifiers, &self.modifier_state(o), o.traits.sex)
    }

    /// Whether it's ready to breed and looking for a partner.
    pub fn is_courting(&self, o: &Organism) -> bool {
        courting(o, self.tick)
    }

    /// An organism's drives and restlessness, as its modifiers have them just now.
    pub fn drives_now(&self, o: &Organism) -> ([f32; crate::genome::drive::COUNT], f32) {
        let (mut drives, mut restlessness) = (o.traits.drives, o.traits.restlessness);
        if o.traits.modified {
            let state = self.modifier_state(o);
            modifiers::apply(&o.traits.modifiers, &state, &mut drives, &mut restlessness);
        }
        (drives, restlessness)
    }

    /// Organism by id (linear scan; fine for UI use).
    /// The living organism `id`, free or inside a host.
    pub fn find(&self, id: u64) -> Option<&Organism> {
        self.organisms.iter().find(|o| o.id == id).or_else(|| {
            self.organisms
                .iter()
                .flat_map(|o| &o.inclusions)
                .find(|o| o.id == id)
        })
    }

    /// Total energy stored in organisms, carcasses, and fields (for conservation checks).
    pub fn total_energy(&self) -> f64 {
        let body = self.config.metabolism.body_energy as f64;
        let orgs: f64 = self
            .organisms
            .iter()
            .flat_map(|o| std::iter::once(o).chain(&o.inclusions))
            .map(|o| o.mass as f64 * body + o.energy as f64)
            .sum();
        let carcasses: f64 = self.carcasses.iter().map(|c| c.energy as f64).sum();
        let (m, d) = self.env.field_totals();
        orgs + carcasses + m + d
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genome::gene;
    use crate::parts::PartKind;

    fn small_config() -> Config {
        let mut c = Config::default();
        c.world.width = 4000.0;
        c.world.height = 3000.0;
        c.terrain.mountain_width = 0.0;
        c.terrain.basin_width = 0.0;
        c.terrain.shelf_vents = false;
        c.terrain.floor_height = 900.0;
        c.terrain.shelf_depth = 700.0;
        c.terrain.trench_depth = 400.0;
        c.vents.min_depth = 1500.0;
        c.population.initial = 300;
        c.population.vent_initial = 0;
        c
    }

    #[test]
    fn when_everything_dies_the_world_goes_on_empty() {
        let mut world = World::new(small_config());
        assert!(!world.organisms.is_empty());
        for o in &mut world.organisms {
            o.hp = -1.0;
        }
        for _ in 0..300 {
            world.step();
        }
        assert!(world.organisms.is_empty(), "nothing comes back");
        let ceased = world
            .events
            .entries
            .iter()
            .filter(|e| e.text.contains("Life has ceased"))
            .count();
        assert_eq!(ceased, 1);
        assert!(world.species.living().next().is_none());
    }

    #[test]
    fn optional_vent_lineage_starts_at_vents() {
        let mut c = small_config();
        c.population.vent_initial = 30;
        c.population.vent_ancestor = "B:207060300000 C:10C040 D:00FF0000 G:400080000000 H:2030 \
            N:80808080808080808000 P:08601000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 \
            R:FF00B0 T:FFFF"
            .into();
        let world = World::new(c);
        let vent_species = world.vent_species.expect("a vent lineage");
        assert_ne!(vent_species, 0);
        let at_vents: Vec<_> = world
            .organisms
            .iter()
            .filter(|o| o.species == vent_species)
            .collect();
        assert!(!at_vents.is_empty());
        for o in at_vents {
            assert!(o.traits.chemo > 0.9);
            let near = world
                .env
                .vents
                .iter()
                .any(|v| v.pos.distance(o.pos) < 150.0);
            assert!(near, "vent life starts at a vent");
        }
    }

    #[test]
    fn world_runs_and_life_persists() {
        let mut world = World::new(small_config());
        for _ in 0..3000 {
            world.step();
        }
        assert!(
            world.organisms.len() > 50,
            "population {}",
            world.organisms.len()
        );
        assert!(world.stats.total_births > 0);
        for o in &world.organisms {
            assert!(o.pos.is_finite() && o.energy.is_finite() && o.hp.is_finite());
            assert!(o.energy >= 0.0 && o.energy <= o.max_energy() + 1e-3);
        }
    }

    #[test]
    fn same_seed_same_world() {
        let run = || {
            let mut w = World::new(small_config());
            for _ in 0..600 {
                w.step();
            }
            (
                w.organisms.len(),
                w.stats.total_births,
                w.organisms.iter().map(|o| o.pos.x).sum::<f32>(),
            )
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let mut w = World::new(small_config());
        // (Saved just before a tick that works out the light, as loading does that too.)
        for _ in 0..101 {
            w.step();
        }
        let dir = std::env::temp_dir().join(format!("evo_save_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("world.bin");
        w.save(&path).unwrap();
        let mut loaded = World::load(&path).unwrap();
        assert_eq!(loaded.tick, w.tick);
        assert_eq!(loaded.organisms.len(), w.organisms.len());
        w.step();
        loaded.step();
        // Everything goes on from where it was.
        assert_eq!(loaded.organisms.len(), w.organisms.len());
        for (a, b) in w.organisms.iter().zip(&loaded.organisms) {
            assert_eq!((a.id, a.pos), (b.id, b.pos));
            assert!((a.energy - b.energy).abs() < 1e-5, "{} and {}", a.energy, b.energy);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_plague_strikes_the_most_numerous_species_when_its_too_crowded() {
        use crate::events::WorldEvent;
        let mut config = small_config();
        config.events.upwelling_every = 0.0;
        config.events.impact_every = 0.0;
        config.events.barrier_every = 0.0;
        let mut world = World::new(config);
        let plagues = |w: &World| -> Vec<u32> {
            let of = |e: &WorldEvent| match e {
                WorldEvent::Plague { species, .. } => Some(*species),
                _ => None,
            };
            w.happenings.active.iter().filter_map(of).collect()
        };
        world.step();
        let most = world.species.living().max_by_key(|s| s.population).unwrap().id;
        // As many as it allows, and then one fewer allowed.
        world.config.events.plague_above = world.organisms.len() as u32;
        world.apply_events(Default::default(), world.time());
        assert!(plagues(&world).is_empty());
        world.config.events.plague_above = world.organisms.len() as u32 - 1;
        world.config.events.enabled = false;
        world.apply_events(Default::default(), world.time());
        assert!(plagues(&world).is_empty(), "events are off");
        world.config.events.enabled = true;
        for _ in 0..3 {
            world.apply_events(Default::default(), world.time());
            assert_eq!(plagues(&world), [most], "one, and no more while it lasts");
        }
    }

    #[test]
    fn the_more_crowded_the_more_species_have_plagues() {
        use crate::events::WorldEvent;
        let mut config = small_config();
        config.events.upwelling_every = 0.0;
        config.events.impact_every = 0.0;
        config.events.barrier_every = 0.0;
        let mut world = World::new(config);
        world.step();
        // Two more species: a few of the ancestor's kind are now of other, unrelated ones.
        let first = world.species.living().max_by_key(|s| s.population).unwrap().id;
        let (n, time) = (world.organisms.len(), world.time());
        let mut others = Vec::new();
        for count in [n / 4, n / 8] {
            let mut genome = world.organisms[0].genome;
            genome.0[gene::SIZE] = 90 + 60 * others.len() as u8;
            let id = world.species.add_root(&genome, &world.config, world.tick);
            for o in world.organisms.iter_mut().filter(|o| o.species == first).take(count) {
                o.species = id;
                world.species.on_birth(id, &world.config, world.tick);
                world.species.on_death(first, world.tick);
            }
            others.push(id);
        }
        let plagues = |w: &World| -> Vec<u32> {
            let of = |e: &WorldEvent| match e {
                WorldEvent::Plague { species, .. } => Some(*species),
                _ => None,
            };
            w.happenings.active.iter().filter_map(of).collect()
        };
        // Over the limit, but short of the next step: one.
        world.config.events.plague_above = n as u32 - 20;
        world.config.events.plague_step = 21;
        for _ in 0..3 {
            world.apply_events(Default::default(), time);
            assert_eq!(plagues(&world), [first]);
        }
        // At the next step: the next most numerous too. And then the third.
        world.config.events.plague_step = 20;
        world.apply_events(Default::default(), time);
        assert_eq!(plagues(&world), [first, others[0]]);
        world.config.events.plague_step = 10;
        world.apply_events(Default::default(), time);
        assert_eq!(plagues(&world), [first, others[0], others[1]]);
        // None left to strike.
        world.config.events.plague_step = 1;
        world.apply_events(Default::default(), time);
        assert_eq!(plagues(&world).len(), 3);
    }

    #[test]
    fn events_strike_and_pass() {
        let mut config = small_config();
        config.events.plague_every = 0.0;
        config.events.upwelling_every = 0.0;
        config.events.impact_every = 0.0;
        config.events.barrier_every = 0.0;
        let mut world = World::new(config);
        for _ in 0..200 {
            world.step();
        }
        let before = world.organisms.len();
        // Meteor at the surface in the middle of the world.
        let p = Vec2::new(2000.0, 2800.0);
        let fx = crate::events::EventEffects {
            impact: Some(p),
            ..Default::default()
        };
        world.apply_events(fx, world.time());
        world.remove_dead();
        assert!(
            world.organisms.len() < before,
            "impact should kill organisms"
        );
        assert!(world.organisms.iter().all(|o| o.pos.distance(p) >= 700.0));

        // A barrier: rock appears mid-water while it stands, and is gone afterwards.
        let t = world.time();
        world.happenings.active.push(WorldEvent::Barrier {
            id: 0,
            x: 2000.0,
            width: 200.0,
            started: t,
            rise: 10.0,
            stand: 20.0,
            built: 0.0,
        });
        let probe = Vec2::new(2000.0, 2000.0);
        assert!(world.terrain.distance(probe) > 0.0);
        for _ in 0..(20.0 / world.config.time.dt) as usize {
            world.step();
        }
        assert!(world.terrain.distance(probe) < 0.0, "wall should stand");
        assert!(
            world.env.light.level_at(Vec2::new(2000.0, 1500.0)) == 0.0,
            "wall casts shade"
        );
        for _ in 0..(30.0 / world.config.time.dt) as usize {
            world.step();
        }
        assert!(world.happenings.active.is_empty());
        assert!(world.terrain.distance(probe) > 0.0, "wall should be gone");
    }

    #[test]
    fn predator_eats_prey() {
        let mut config = small_config();
        config.population.initial = 0;
        let mut world = World::new(config.clone());
        let mut hunter_g = world.ancestor;
        hunter_g.0[crate::genome::gene::SIZE] = 0x60; // radius 8
        hunter_g.0[crate::genome::gene::PHOTO] = 0;
        hunter_g.0[crate::genome::gene::HUNT] = 0xFF;
        hunter_g.0[crate::genome::gene::HUE] = 0x00; // not kin
        let pos = Vec2::new(2000.0, 2900.0);
        let hunter = Organism::new(
            1,
            0,
            0,
            0,
            hunter_g,
            0,
            &config,
            pos,
            64.0,
            10.0,
            Rng::new(1),
            0,
        );
        let prey = Organism::new(
            2,
            0,
            0,
            0,
            world.ancestor,
            0,
            &config,
            pos + Vec2::new(3.0, 0.0),
            4.0,
            1.0,
            Rng::new(2),
            0,
        );
        world.organisms.push(hunter);
        world.organisms.push(prey);
        let other = world.species.add_root(&world.ancestor, &config, 0);
        world.organisms[1].species = other;
        // It can't swim, so it has to face its prey: it eats with its mouth.
        world.organisms[0].heading = 0.0;
        world.species.on_birth(0, &config, 0);
        world.species.on_birth(other, &config, 0);
        let e0 = world.organisms[0].energy;
        for _ in 0..120 {
            world.step();
            if world.organisms.len() == 1 {
                break;
            }
        }
        assert_eq!(world.organisms.len(), 1, "prey should be eaten");
        assert_eq!(world.organisms[0].id, 1);
        assert!(world.organisms[0].kills == 1);
        assert!(world.organisms[0].energy > e0 * 0.5);
    }

    /// An empty small world plus a helper to add organisms.
    fn empty_world() -> World {
        let mut config = small_config();
        config.population.initial = 0;
        config.events.enabled = false;
        World::new(config)
    }

    /// A crowd floating up against the surface packs side by side, not into one spot.
    #[test]
    fn crowds_dont_squeeze_together() {
        // How many of a crowd have their centre under another's body.
        let hidden = |blocking: f32| {
            let mut world = empty_world();
            world.config.physics.crowd_blocking = blocking;
            world.config.currents.gyre_speed = 0.0;
            world.config.currents.eddy_speed = 0.0;
            let mut floater = world.ancestor;
            floater.0[crate::genome::gene::BUOYANCY] = 0xFF;
            let top = world.config.world.height;
            for k in 0..800 {
                let at = Vec2::new(2000.0 + (k % 40) as f32 * 4.0, top - 3.0 - (k / 40) as f32 * 4.0);
                add(&mut world, floater, at);
            }
            let species = world.organisms[0].species;
            for o in &mut world.organisms {
                o.species = species;
                o.repro_cooldown = 1e9;
            }
            for _ in 0..600 {
                world.step();
            }
            let all = &world.organisms;
            let covered = |o: &&Organism| {
                all.iter().any(|q| q.id != o.id && q.pos.distance(o.pos) < q.radius)
            };
            (all.len(), all.iter().filter(covered).count())
        };
        let (pressed_n, pressed) = hidden(0.0);
        let (n, spread) = hidden(Config::default().physics.crowd_blocking);
        assert!(n >= 600 && pressed_n >= 600, "{n} {pressed_n}");
        assert!(pressed > 100, "without it they pile up: {pressed}");
        assert!(spread < 20, "{spread} of {n} hidden");
    }

    /// Below the size of the first plankton, jitter gets no stronger; above it, it weakens.
    #[test]
    fn jitter_is_capped_for_the_smallest() {
        // Where it is after a tick, with and without jitter.
        let after = |radius: f32, brownian: f32| {
            let mut world = empty_world();
            world.config.physics.brownian = brownian;
            let genome = world.ancestor;
            let i = add(&mut world, genome, Vec2::new(2000.0, 2900.0));
            let o = &mut world.organisms[i];
            (o.radius, o.mass, o.frame) = (radius, radius * radius, radius * radius);
            world.step();
            world.organisms[0].pos
        };
        // (Strong, to stand out from rounding.)
        let jitter = |radius: f32| after(radius, 800.0).distance(after(radius, 0.0));
        let plankton = jitter(2.0);
        assert!(plankton > 0.0);
        assert!((jitter(0.5) / plankton - 1.0).abs() < 0.02);
        assert!((jitter(1.0) / plankton - 1.0).abs() < 0.02);
        assert!((jitter(4.0) / plankton - 0.5).abs() < 0.02);
    }

    /// Jitter shakes an organism with no more others by it than the rules allow.
    #[test]
    fn drifters_live_at_full_speed_on_half_the_updates() {
        let mut world = empty_world();
        let genome = world.ancestor;
        let ids: Vec<u64> = (0..2)
            .map(|k| {
                let i = add(&mut world, genome, Vec2::new(1500.0 + 300.0 * k as f32, 2900.0));
                assert!(world.organisms[i].drifts());
                world.organisms[i].id
            })
            .collect();
        let dt = world.config.time.dt;
        let start: Vec<f32> = ids.iter().map(|&id| world.find(id).unwrap().age).collect();
        for _ in 0..40 {
            let before: Vec<f32> = ids.iter().map(|&id| world.find(id).unwrap().age).collect();
            world.step();
            let mut updated = 0;
            for (&id, age) in ids.iter().zip(before) {
                let o = world.find(id).unwrap();
                assert!(o.pos != o.prev_pos, "it moves every tick");
                updated += (o.age != age) as u32;
            }
            assert_eq!(updated, 1, "they take turns");
        }
        for (&id, from) in ids.iter().zip(start) {
            let lived = world.find(id).unwrap().age - from;
            assert!((lived - 40.0 * dt).abs() < 1e-3, "lived {lived}");
        }
    }

    #[test]
    fn no_jitter_in_a_crowd() {
        let in_crowd = |others: usize, gap: f32| {
            let mut world = empty_world();
            world.config.physics.brownian_neighbours = 2;
            let genome = world.ancestor;
            let at = Vec2::new(2000.0, 2900.0);
            let i = add(&mut world, genome, at);
            let r = world.organisms[i].radius;
            for k in 0..others {
                let out = Vec2::from_angle(k as f32 * std::f32::consts::TAU / 6.0);
                add(&mut world, genome, at + out * (2.0 + gap) * r);
            }
            let id = world.organisms[i].id;
            world.step();
            world.step();
            world.organisms.iter().find(|o| o.id == id).unwrap().in_crowd
        };
        assert!(!in_crowd(0, 0.0));
        assert!(!in_crowd(2, 0.0));
        assert!(in_crowd(3, 0.0));
        assert!(in_crowd(5, 0.5));
        assert!(!in_crowd(5, 3.0));
    }

    /// Organisms and carcasses are found by the shapes they're drawn with.
    #[test]
    fn what_is_clicked_is_what_is_drawn() {
        use crate::pick::Picked;
        let mut world = empty_world();
        let mut genome = world.ancestor;
        genome.0[gene::ELONGATION] = 255;
        genome.0[gene::SEGMENTS] = 120;
        let at = Vec2::new(2000.0, 2900.0);
        let i = add(&mut world, genome, at);
        let radius = world.config.physics.carcass_min_radius + 4.0;
        let o = &mut world.organisms[i];
        (o.radius, o.heading, o.prev_pos) = (radius, 1.0, at);
        let (id, shape) = (o.id, crate::parts::BodyShape::from_genome(&genome));
        let along = Vec2::from_angle(1.0) * radius;
        // All along a long body, but not beside its narrow waist.
        let (end, side) = (along * (shape.half_length * 0.95), along.perp() * (shape.half_width * 1.6));
        assert!(end.length() > 2.0 * radius);
        for spot in [Vec2::ZERO, end, -end] {
            assert_eq!(world.pick(at + spot, 0.0, 1.0), Some(id));
        }
        assert_eq!(world.pick(at + side, 0.0, 1.0), None);
        // A near miss counts, too.
        assert_eq!(world.pick(at + side, radius, 1.0), Some(id));
        assert_eq!(world.pick(at + end * 3.0, radius * 0.5, 1.0), None);
        // Where it's drawn between ticks.
        world.organisms[i].prev_pos = at - Vec2::X * 100.0;
        assert_eq!(world.pick(at - Vec2::X * 50.0, 0.0, 0.5), Some(id));
        assert_eq!(world.pick(at, 0.0, 0.5), None);
        world.organisms[i].prev_pos = at;
        // On a tail's end, past the body.
        let mut tailed = world.ancestor;
        tailed.0[crate::parts::slot_offset(0)..][..4].copy_from_slice(&[0x15, 0xFF, 0x80, 0x00]);
        let far = at - Vec2::X * 500.0;
        let t = add(&mut world, tailed, far);
        let o = &mut world.organisms[t];
        (o.radius, o.heading, o.prev_pos) = (radius, 0.0, far);
        let mut all = Vec::new();
        let body = crate::parts::BodyShape::from_genome(&tailed);
        crate::parts::layout(&crate::parts::decode_body_parts(&tailed, None), &body, &mut all);
        let tip = all.iter().map(|i| i.tip()).max_by(|a, b| a.length().total_cmp(&b.length())).unwrap();
        assert!(tip.length() > 1.3, "{tip}");
        assert_eq!(world.pick(far + tip * radius * 0.97, 0.0, 1.0), Some(world.organisms[t].id));
        // Dead, it's a carcass, which a living thing just beside the spot doesn't get in the way of.
        world.organisms[i].dead = Some(DeathCause::OldAge);
        world.remove_dead();
        let small = world.ancestor;
        let n = add(&mut world, small, at + side);
        let o = &mut world.organisms[n];
        (o.radius, o.prev_pos) = (0.3, o.pos);
        let small = o.id;
        assert!(matches!(world.pick_any(at + end, 0.0, 1.0), Some(Picked::Carcass(_))));
        assert!(matches!(world.pick_any(at, 100.0, 1.0), Some(Picked::Carcass(_))));
        assert!(matches!(world.pick_any(at + side, 1.0, 1.0), Some(Picked::Organism(id)) if id == small));
        assert!(world.pick_any(at + Vec2::X * 200.0, 0.5, 1.0).is_none());
    }

    /// What happens a bit each tick comes to the same per second, however long the ticks are.
    #[test]
    fn pace_is_the_same_per_second() {
        let (slow, fast) = (Pace::new(1.0 / 20.0), Pace::new(1.0 / 30.0));
        assert!((slow.keep(0.8).powi(20) - fast.keep(0.8).powi(30)).abs() < 1e-5);
        assert_eq!((fast.share(0.08), fast.keep(0.9)), (0.08, 0.9));
        assert_eq!((slow.ticks(FIELD_SECS), fast.ticks(FIELD_SECS)), (4, 6));
        assert_eq!((slow.ticks(CURRENT_SECS), fast.ticks(CURRENT_SECS)), (3, 4));
    }

    /// New rules don't change how long a running world's ticks are, so its date doesn't jump.
    #[test]
    fn a_running_world_keeps_its_clock() {
        let mut config = small_config();
        config.time.dt = 1.0 / 30.0;
        let mut world = World::new(config);
        for _ in 0..30 {
            world.step();
        }
        let time = world.time();
        world.change_rules(small_config()).unwrap();
        assert_eq!(world.time(), time);
    }

    /// Even the smallest corpse lasts a while, and rots away in the end.
    #[test]
    fn tiny_carcasses_last() {
        let mut world = empty_world();
        let genome = world.ancestor;
        let i = add(&mut world, genome, Vec2::new(2000.0, 2900.0));
        let o = &mut world.organisms[i];
        (o.radius, o.mass, o.energy) = (0.25, 0.04, 0.0);
        o.dead = Some(DeathCause::Starvation);
        world.remove_dead();
        let ticks = |secs: f32| (secs / world.config.time.dt) as u32;
        let (early, late) = (ticks(30.0), ticks(40.0));
        for _ in 0..early {
            world.update_carcasses();
        }
        assert_eq!(world.carcasses.len(), 1);
        for _ in 0..late {
            world.update_carcasses();
        }
        assert!(world.carcasses.is_empty());
    }

    /// Carcasses know where they were a tick ago (they're drawn gliding from there), and don't
    /// seem to come from elsewhere just after loading.
    #[test]
    fn carcasses_glide_between_ticks() {
        let mut world = empty_world();
        let genome = world.ancestor;
        let i = add(&mut world, genome, Vec2::new(2000.0, 2900.0));
        world.organisms[i].dead = Some(DeathCause::Starvation);
        world.remove_dead();
        for _ in 0..5 {
            let before = world.carcasses[0].pos;
            world.step();
            let c = &world.carcasses[0];
            assert_eq!(c.prev_pos, before);
            assert_ne!(c.pos, before);
        }
        let path = std::env::temp_dir().join(format!("evo_carcass_test_{}.bin", std::process::id()));
        world.save(&path).unwrap();
        let loaded = World::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(loaded.carcasses[0].prev_pos, world.carcasses[0].pos);
    }

    /// A bite opens a tear on the side it came from, which stays put on the body and heals.
    #[test]
    fn bites_leave_a_tear_that_heals() {
        let mut world = empty_world();
        let genome = world.ancestor;
        let i = add(&mut world, genome, Vec2::new(2000.0, 2900.0));
        world.step();
        let (config, tick) = (world.config.clone(), world.tick);
        let o = &mut world.organisms[i];
        o.heading = 1.0;
        let bite = |o: &mut Organism, from: f32| {
            let st = Strike {
                bite: 1e-4,
                hunter_pos: o.pos + Vec2::from_angle(from),
                ..Default::default()
            };
            take_from_prey(o, &st, &config, tick, 0.0);
        };
        bite(o, 1.5);
        assert!((o.hurt_dir - 0.5).abs() < 1e-3, "{}", o.hurt_dir);
        assert_eq!(o.torn_tick, tick);
        o.tear = 0.5;
        bite(o, 3.0);
        assert!((o.hurt_dir - 0.5).abs() < 0.1, "it jumped to {}", o.hurt_dir);
        o.tear = 0.0;
        for _ in 0..8 {
            world.step();
        }
        assert!(world.organisms[0].tear > 0.5);
        for _ in 0..90 {
            world.step();
        }
        assert_eq!(world.organisms[0].tear, 0.0);
    }

    /// The size scaling rule changes what big bodies cost to run, not the smallest.
    #[test]
    fn size_scaling_sets_what_big_bodies_cost() {
        let cost = |scaling: f32, mass: f32| {
            let mut world = empty_world();
            world.config.metabolism.size_scaling = scaling;
            let genome = world.ancestor;
            let i = add(&mut world, genome, Vec2::new(2000.0, 2900.0));
            world.organisms[i].mass = mass;
            // Healthy and full of nutrients, so it pays for no healing or nitrogen fixing.
            world.organisms[i].hp = world.organisms[i].max_hp();
            world.organisms[i].nutrients = 1e6;
            world.step();
            world.organisms[0].cost_rate
        };
        assert!((cost(0.5, 1.0) / cost(0.75, 1.0) - 1.0).abs() < 0.01);
        let big = cost(0.5, 256.0) / cost(0.75, 256.0);
        assert!((big - 0.25).abs() < 0.01, "{big}");
    }

    /// A crowd drifts with the water, in step, without shaking.
    #[test]
    fn a_crowd_floats_along_like_a_raft() {
        let mut world = empty_world();
        let genome = world.ancestor;
        for k in 0..100 {
            let at = Vec2::new(1980.0 + (k % 10) as f32 * 4.0, 2880.0 + (k / 10) as f32 * 4.0);
            add(&mut world, genome, at);
        }
        for o in &mut world.organisms {
            o.repro_cooldown = 1e9;
        }
        for _ in 0..300 {
            world.step();
        }
        let start: Vec<Vec2> = world.organisms.iter().map(|o| o.pos).collect();
        let (mut path, mut water) = (0.0, Vec2::ZERO);
        for _ in 0..90 {
            let before: Vec<Vec2> = world.organisms.iter().map(|o| o.pos).collect();
            world.step();
            for (o, b) in world.organisms.iter().zip(&before) {
                path += o.pos.distance(*b);
                water += o.water * world.config.time.dt;
            }
        }
        assert_eq!(world.organisms.len(), start.len());
        let moved: Vec<Vec2> = world.organisms.iter().zip(&start).map(|(o, s)| o.pos - *s).collect();
        let net: f32 = moved.iter().map(|m| m.length()).sum();
        // (Sideways: they also float up by themselves.)
        let along = moved.iter().map(|m| m.x).sum::<f32>() / water.x;
        assert!(path < 1.2 * net, "it shakes: {path} travelled to get {net}");
        assert!((0.8..1.2).contains(&along), "carried at {along} of the current");
    }

    /// Two bodies stuck on top of each other in a packed mat don't thrash about.
    #[test]
    fn a_stuck_pair_doesnt_shake_the_mat() {
        let mut world = empty_world();
        let genome = world.ancestor;
        let place = |world: &mut World, at: Vec2| add(world, genome, at);
        for k in 0..225 {
            let row = k / 15;
            let x = (k % 15) as f32 * 4.0 + if row % 2 == 1 { 2.0 } else { 0.0 };
            place(&mut world, Vec2::new(1970.0 + x, 2870.0 + row as f32 * 3.46));
        }
        let middle = world.organisms[112].pos;
        let stuck = place(&mut world, middle + Vec2::new(0.05, 0.02));
        for o in &mut world.organisms {
            o.repro_cooldown = 1e9;
        }
        let ids = [world.organisms[112].id, world.organisms[stuck].id];
        let mut last: Vec<(Vec2, Vec2)> = Vec::new();
        let mut worst = 0.0f32;
        for tick in 0..200 {
            world.step();
            let now: Vec<Vec2> = ids
                .iter()
                .map(|id| world.organisms.iter().find(|o| o.id == *id).unwrap().pos)
                .collect();
            if tick > 1 {
                for (p, (q, step)) in now.iter().zip(&last) {
                    worst = worst.max((*p - *q - *step).length());
                }
            }
            last = now
                .iter()
                .enumerate()
                .map(|(k, p)| (*p, last.get(k).map_or(Vec2::ZERO, |l| *p - l.0)))
                .collect();
        }
        assert!(worst < 0.12, "a jolt of {worst} units");
    }

    /// Bodies in the way hold a hunter back, but not from kin it's starving enough to eat.
    #[test]
    fn a_starving_hunter_still_eats_its_kin() {
        let mut world = empty_world();
        let mut genome = world.ancestor;
        genome.0[crate::genome::gene::SIZE] = 0x60;
        genome.0[crate::genome::gene::PHOTO] = 0;
        genome.0[crate::genome::gene::HUNT] = 0xFF;
        let pos = Vec2::new(2000.0, 2900.0);
        let hunter = add(&mut world, genome, pos);
        let young = add(&mut world, genome, pos + Vec2::new(9.0, 0.0));
        world.organisms[young].species = world.organisms[hunter].species;
        let small = &mut world.organisms[young];
        (small.mass, small.radius) = (4.0, 2.0);
        let eater = world.organisms[hunter].id;
        for _ in 0..200 {
            for o in &mut world.organisms {
                o.heading = 0.0;
                o.energy = if o.id == eater { 0.1 * o.max_energy() } else { 0.9 * o.max_energy() };
            }
            world.step();
            if world.organisms.iter().any(|o| o.id == eater && o.kills > 0) {
                return;
            }
        }
        panic!("the young one should have been eaten");
    }

    /// Add an organism of its own species (so hunters don't spare it as kin).
    fn add(world: &mut World, genome: Genome, pos: Vec2) -> usize {
        let id = world.next_id;
        world.next_id += 1;
        let t = crate::traits::Traits::decode(&genome, &world.config);
        let o = Organism::new(
            id,
            0,
            id as u32,
            0,
            genome,
            0,
            &world.config,
            pos,
            t.full_mass,
            t.adult_mass * t.reserve_factor * 0.8,
            Rng::new(id),
            0,
        );
        world.species.on_birth(0, &world.config, 0);
        world.organisms.push(o);
        world.organisms.len() - 1
    }

    fn with_part(
        mut g: Genome,
        slot: usize,
        kind: PartKind,
        sym: u8,
        size: u8,
        place: u8,
    ) -> Genome {
        let o = crate::parts::slot_offset(slot);
        g.0[o] = sym << 4 | kind.code();
        g.0[o + 1] = size;
        g.0[o + 2] = place;
        g
    }

    #[test]
    fn photosynthesis_releases_oxygen_and_breathing_uses_it() {
        let mut world = empty_world();
        let h = world.config.world.height;
        let ancestor = world.ancestor;
        let plant = add(&mut world, ancestor, Vec2::new(2000.0, h - 20.0));
        let mut animal_g = world.ancestor;
        animal_g.0[gene::PHOTO] = 0;
        animal_g.0[gene::SCAVENGE] = 0xFF;
        animal_g.0[gene::RESPIRATION] = 0xFF;
        let animal = add(&mut world, animal_g, Vec2::new(2600.0, h - 20.0));
        for _ in 0..DRIFTER_INTERVAL {
            world.step();
        }
        let (p, a) = (&world.organisms[plant].chem, &world.organisms[animal].chem);
        assert!(p.oxygen > 0.0 && p.co2 < 0.0, "plant {p:?}");
        assert!(a.oxygen < 0.0 && a.co2 > 0.0, "animal {a:?}");
        assert!(a.aerobic_share > 0.99);
    }

    #[test]
    fn aerobes_suffocate_without_oxygen_and_fermenters_do_not() {
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut aerobe = world.ancestor;
        aerobe.0[gene::RESPIRATION] = 0xFF;
        let mut fermenter = world.ancestor;
        fermenter.0[gene::RESPIRATION] = 0x00;
        let a = add(&mut world, aerobe, Vec2::new(1000.0, h - 1500.0));
        let f = add(&mut world, fermenter, Vec2::new(3000.0, h - 1500.0));
        for _ in 0..DRIFTER_INTERVAL {
            world.env.oxygen.data.fill(0.0);
            world.step();
        }
        let (ca, cf) = (world.organisms[a].chem, world.organisms[f].chem);
        assert!(ca.shortfall > 0.5, "aerobe {ca:?}");
        assert_eq!(cf.shortfall, 0.0, "fermenter {cf:?}");
        assert!(cf.waste > 0.0, "fermentation leaks organic waste");
    }

    #[test]
    fn the_shelf_vent_has_a_warm_ledge_beside_it() {
        let mut config = Config::default();
        config.population.initial = 0;
        let world = World::new(config);
        let vent = world.terrain.vent_sites[0];
        let ledge_top = vent.y + 40.0;
        let (near, far) = (
            Vec2::new(vent.x + 150.0, ledge_top),
            Vec2::new(vent.x + 250.0, ledge_top),
        );
        for p in [near, far] {
            assert!(
                world.terrain.is_solid(p - Vec2::new(0.0, 20.0)),
                "rock under the ledge at {p:?}"
            );
            assert!(
                !world.terrain.is_solid(p + Vec2::new(0.0, 30.0)),
                "water over it at {p:?}"
            );
        }
        let temp = |p: Vec2| world.env.temperature.sample(p + Vec2::new(0.0, 30.0));
        let (core, warm, cooler) = (temp(vent), temp(near), temp(far));
        assert!(core > warm && warm > cooler, "{core} {warm} {cooler}");
        assert!(
            (30.0..48.0).contains(&warm) && cooler > 20.0,
            "near {warm}, far {cooler}"
        );
    }

    #[test]
    fn holdfasts_anchor_and_legs_walk_on_rock() {
        let mut world = empty_world();
        let x = 2000.0;
        let floor = world.terrain.floor_at(x);
        // Cold-hardy, so the deep floor doesn't kill them.
        let mut base = world.ancestor;
        base.0[gene::TEMP_PREF] = 0x20;
        base.0[gene::TEMP_TOL] = 0xFF;
        // Sinks, has a holdfast.
        let mut g = with_part(base, 0, PartKind::Holdfast, 0, 0xC0, 24);
        g.0[gene::BUOYANCY] = 0x00;
        let anchored = add(&mut world, g, Vec2::new(x, floor + 60.0));
        // A walker: legs only, wanders.
        let mut w = with_part(base, 0, PartKind::Leg, 1, 0xFF, 6 << 5 | 12);
        w.0[gene::BUOYANCY] = 0x00;
        w.0[gene::RESTLESSNESS] = 0xFF;
        let walker = add(&mut world, w, Vec2::new(x + 400.0, floor + 60.0));
        let t = &world.organisms[walker].traits;
        assert!(
            t.crawl_coeff > 0.0 && t.speed_coeff > 0.0,
            "legs walk and row"
        );
        for o in &mut world.organisms {
            o.repro_cooldown = 1e9;
        }
        // The walker wanders, and may end up pushing against a rock, so look at how far it
        // gets from where it started at any point, not just at the end.
        let start = world.organisms[walker].pos;
        let mut farthest = 0.0f32;
        for _ in 0..(40.0 / world.config.time.dt) as usize {
            world.step();
            farthest = farthest.max(world.organisms[walker].pos.distance(start));
        }
        let o = &world.organisms[anchored];
        assert!(o.anchored, "should have settled and anchored");
        let pos = o.pos;
        for _ in 0..(10.0 / world.config.time.dt) as usize {
            world.step();
            farthest = farthest.max(world.organisms[walker].pos.distance(start));
        }
        assert!(
            world.organisms[anchored].pos.distance(pos) < 1.0,
            "anchored bodies stay put"
        );
        let wk = &world.organisms[walker];
        assert!(wk.touching, "walker should be on the floor");
        assert!(farthest > 30.0, "walker moves along the rock: {farthest}");
    }

    #[test]
    fn toxins_harm_strangers_but_not_kin() {
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut producer = world.ancestor;
        producer.0[gene::TOXIN] = 0xFF;
        let mut stranger = world.ancestor;
        stranger.0[gene::HUE] = world.ancestor.0[gene::HUE].wrapping_add(128);
        let pos = Vec2::new(2000.0, h - 200.0);
        for k in 0..30 {
            add(
                &mut world,
                producer,
                pos + Vec2::new(k as f32 % 6.0 * 5.0, (k / 6) as f32 * 5.0),
            );
        }
        let s = add(&mut world, stranger, pos + Vec2::new(12.0, 12.0));
        let ancestor = world.ancestor;
        let kin = add(&mut world, ancestor, pos + Vec2::new(14.0, 8.0));
        let (sid, kid) = (world.organisms[s].id, world.organisms[kin].id);
        for _ in 0..60 {
            world.step();
        }
        let poisoned = |id| world.find(id).map(|o| o.chem.poisoned).unwrap_or(1.0);
        assert!(poisoned(sid) > 0.0, "the stranger is poisoned");
        assert_eq!(poisoned(kid), 0.0, "kin are immune");
    }

    #[test]
    fn growth_needs_nutrients() {
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = world.ancestor;
        g.0[gene::UPTAKE] = 0;
        let a = add(&mut world, g, Vec2::new(2000.0, h - 20.0));
        let b = add(&mut world, g, Vec2::new(2600.0, h - 20.0));
        for i in [a, b] {
            let o = &mut world.organisms[i];
            o.set_mass(o.traits.full_mass * 0.5);
        }
        world.organisms[a].nutrients = 0.0;
        for _ in 0..300 {
            world.step();
        }
        let (ma, mb) = (world.organisms[a].mass, world.organisms[b].mass);
        assert!(mb > ma * 1.2, "fed {mb} starved {ma}");
    }

    #[test]
    fn dead_bodies_nutrients_sink_with_the_marine_snow() {
        let mut world = empty_world();
        let h = world.config.world.height;
        world.env.vents.clear();
        world.env.snow_nutrients.data.fill(0.0);
        let start = Vec2::new(2000.0, h - 100.0);
        world.env.snow_nutrients.add(start, 10.0);
        let total = |w: &World| {
            let area = w.env.snow_nutrients.cell_area() as f64;
            (
                w.env.snow_nutrients.total() * area,
                w.env.nutrients.total() * w.env.nutrients.cell_area() as f64,
            )
        };
        let (snow0, water0) = total(&world);
        let centroid = |f: &crate::field::Field| {
            let (mut sum, mut weight) = (0.0f64, 0.0f64);
            for y in 0..f.ny {
                for x in 0..f.nx {
                    let v = f.data[f.index(x, y)] as f64;
                    sum += v * y as f64;
                    weight += v;
                }
            }
            sum / weight.max(1e-12)
        };
        let y0 = centroid(&world.env.snow_nutrients);
        world.config.chemistry.ventilation = 0.0; // keep the water's nutrients to themselves
        for _ in 0..1800 {
            world.step();
        }
        let (snow1, water1) = total(&world);
        assert!(
            centroid(&world.env.snow_nutrients) < y0 - 0.5,
            "the snow sank"
        );
        assert!(snow1 < snow0 * 0.95, "it rots: {snow0} -> {snow1}");
        let released = snow0 - snow1;
        assert!(
            ((water1 - water0) - released).abs() < 0.05 * released,
            "what it sheds goes into the water: {released} vs {}",
            water1 - water0
        );
    }

    #[test]
    fn everyone_senses_the_light_all_round() {
        // No eyes, facing down, away from the light: it still turns up toward it.
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = with_part(world.ancestor, 0, PartKind::Flagellum, 0, 0xFF, 16);
        g.0[gene::DRIVES + drive::LIGHT] = 0xFF;
        let i = add(&mut world, g, Vec2::new(2000.0, h - 700.0));
        world.organisms[i].heading = -std::f32::consts::FRAC_PI_2;
        world.organisms[i].steer_heading = -std::f32::consts::FRAC_PI_2;
        world.step();
        world.step();
        let o = &world.organisms[i];
        assert_eq!(o.activity, Activity::Foraging);
        assert!(Vec2::from_angle(o.steer_heading).y > 0.5);
    }

    #[test]
    fn antennae_smell_further_but_eyes_dont() {
        let run = |part: Option<PartKind>| {
            let mut world = empty_world();
            let h = world.config.world.height;
            let mut g = with_part(world.ancestor, 0, PartKind::Flagellum, 0, 0xFF, 16);
            if let Some(kind) = part {
                // Facing backward: direction doesn't matter.
                g = with_part(g, 1, kind, 0, 0xFF, 16);
            }
            g.0[gene::SIZE] = 0x40;
            g.0[gene::DRIVES + drive::MINERALS] = 0xFF;
            let pos = Vec2::new(2000.0, h - 1500.0);
            let i = add(&mut world, g, pos);
            world.organisms[i].heading = 0.0;
            world.organisms[i].steer_heading = 0.0;
            // Clean water, with minerals well beyond the basic sense, straight ahead.
            world.env.minerals.data.fill(0.0);
            world.env.vents.clear();
            let r = world.organisms[i].radius;
            world.env.minerals.add(pos + Vec2::new(12.0 * r, 0.0), 5.0);
            world.step();
            world.step();
            world.organisms[i].activity
        };
        assert_eq!(run(Some(PartKind::Antenna)), Activity::Foraging, "an antenna smells it");
        assert_ne!(run(Some(PartKind::Eye)), Activity::Foraging, "an eye can't");
        assert_ne!(run(None), Activity::Foraging, "too far without either");
    }

    #[test]
    fn kin_are_the_same_species_not_look_alikes() {
        // A fed hunter touching a same-coloured body bites it unless it's its own species.
        let bitten = |same_species: bool| {
            let mut world = empty_world();
            let h = world.config.world.height;
            let mut g = world.ancestor;
            g.0[gene::SIZE] = 0x60;
            g.0[gene::PHOTO] = 0;
            g.0[gene::HUNT] = 0xFF;
            let pos = Vec2::new(2000.0, h - 300.0);
            let hunter = add(&mut world, g, pos);
            let r = world.organisms[hunter].radius;
            let mut prey_g = g;
            prey_g.0[gene::HUNT] = 0;
            let prey = add(&mut world, prey_g, pos + Vec2::new(1.5 * r, 0.0));
            world.organisms[hunter].heading = 0.0;
            if same_species {
                world.organisms[prey].species = world.organisms[hunter].species;
            }
            for _ in 0..3 {
                world.step();
            }
            world
                .organisms
                .iter()
                .find(|o| o.genome.0[gene::HUNT] == 0)
                .is_none_or(|o| o.hurt_tick > 0)
        };
        assert!(bitten(false), "a look-alike of another species is prey");
        assert!(!bitten(true), "its own species is spared");
    }

    #[test]
    fn eyes_see_bodies_in_every_direction_but_antennae_dont() {
        let run = |organ: PartKind, angle: u8| {
            let mut world = empty_world();
            let h = world.config.world.height;
            let mut hunter = with_part(world.ancestor, 0, organ, 0, 0xFF, angle);
            hunter = with_part(hunter, 1, PartKind::Flagellum, 0, 0xFF, 16);
            hunter.0[gene::SIZE] = 0x60;
            hunter.0[gene::PHOTO] = 0;
            hunter.0[gene::HUNT] = 0xFF;
            hunter.0[gene::DRIVES + drive::SMALLER] = 0xFF;
            let pos = Vec2::new(2000.0, h - 300.0);
            let i = add(&mut world, hunter, pos);
            world.organisms[i].heading = 0.0;
            world.organisms[i].steer_heading = 0.0;
            let mut prey = world.ancestor;
            prey.0[gene::HUE] = 0xD0;
            add(&mut world, prey, pos + Vec2::new(80.0, 0.0));
            world.step();
            world.step();
            world.organisms[i].activity
        };
        assert_eq!(run(PartKind::Eye, 0), Activity::Hunting, "an eye facing the prey sees it");
        assert_eq!(run(PartKind::Eye, 16), Activity::Hunting, "so does one facing away");
        assert_ne!(run(PartKind::Antenna, 0), Activity::Hunting, "an antenna can't");
    }

    #[test]
    fn mouths_eat_in_front_and_not_behind() {
        // A sessile hunter facing right biting large prey in front of it or against its back.
        let bite = |behind: bool, body: f32| {
            let mut world = empty_world();
            world.config.feeding.body_contact = body;
            let h = world.config.world.height;
            let mut g = world.ancestor;
            g.0[gene::SIZE] = 0x60;
            g.0[gene::PHOTO] = 0x00;
            g.0[gene::HUNT] = 0xFF;
            let pos = Vec2::new(2000.0, h - 300.0);
            let hunter = add(&mut world, g, pos);
            world.organisms[hunter].heading = 0.0;
            let mut prey = world.ancestor;
            prey.0[gene::SIZE] = 0x58;
            prey.0[gene::HUE] = 0xD0;
            let side = if behind { -1.0 } else { 1.0 };
            let p = add(&mut world, prey, pos + Vec2::new(side * 12.0, 0.0));
            let (id, m0) = (world.organisms[p].id, world.organisms[p].mass);
            for o in &mut world.organisms {
                o.repro_cooldown = 1e9;
            }
            world.step();
            world.find(id).map(|o| m0 - o.mass).unwrap_or(m0)
        };
        assert!(bite(false, 0.0) > 0.0, "eats in front");
        assert_eq!(bite(true, 0.0), 0.0, "never from its back");
        // The rules can let the whole body eat a little.
        let (front, back) = (bite(false, 0.3), bite(true, 0.3));
        assert!(front > 0.0 && back > 0.0, "front {front} back {back}");
        assert!(
            back < front * 0.5,
            "the body eats poorly: front {front} back {back}"
        );
    }

    #[test]
    fn the_mouth_eats_only_within_its_arc() {
        let mut world = empty_world();
        // A round cell and a long body.
        for elongation in [0x00, 0xFF] {
            let mut g = world.ancestor;
            g.0[gene::ELONGATION] = elongation;
            let t = crate::traits::Traits::decode(&g, &world.config);
            let r = t.full_radius;
            let eats = |world: &World, degrees: f32| {
                let reach = Reach::new(Vec2::ZERO, 0.0, r, &t, &world.config.feeding);
                // Just touching the front of the head, at an angle from straight ahead.
                let at = reach.head
                    + Vec2::from_angle(degrees.to_radians()) * (reach.bite_reach + 0.9);
                reach.touches(at, 1.0) > 0.0
            };
            world.config.feeding.mouth_arc = 90.0;
            for (angle, expect) in
                [(0.0, true), (40.0, true), (-40.0, true), (50.0, false), (-50.0, false), (180.0, false)]
            {
                assert_eq!(eats(&world, angle), expect, "at {angle}°");
            }
            world.config.feeding.mouth_arc = 180.0;
            assert!(eats(&world, 80.0) && !eats(&world, 100.0), "a wider arc");
            world.config.feeding.mouth_arc = 360.0;
            assert!(eats(&world, 180.0), "all round");
        }
    }

    #[test]
    fn holding_on_makes_prey_harder_to_swallow() {
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0x70;
        g.0[gene::PHOTO] = 0x00;
        g.0[gene::HUNT] = 0xFF;
        let hunter = add(&mut world, g, Vec2::new(2000.0, h - 300.0));
        let mut small = world.ancestor;
        small.0[gene::SIZE] = 0x20;
        small.0[gene::HUE] = 0xD0;
        let prey = add(&mut world, small, Vec2::new(2000.0, h - 300.0));
        // Right at its mouth.
        let ahead = world.organisms[hunter].radius;
        world.organisms[hunter].heading = 0.0;
        world.organisms[prey].pos.x += ahead;
        world.config.feeding.anchor_engulf_resist = 3.0;
        world.config.feeding.latch_engulf_resist = 6.0;
        let on_host = Latch { host: 0, index: 0, at: 0.0, offset: Vec2::ZERO, turn: 0.0 };
        let mut swallowed = |anchored: bool, latch: Option<Latch>| {
            world.organisms[prey].anchored = anchored;
            world.organisms[prey].latch = latch;
            let (hunter, prey) = (&world.organisms[hunter], &world.organisms[prey]);
            (0..200_000)
                .filter(|&tick| strike(hunter, 0, prey, 1, &world.config, tick).engulf)
                .count() as f32
        };
        let free = swallowed(false, None);
        // Rock and a bigger organism each have their own rule.
        let (rock, host) = (swallowed(true, None), swallowed(true, Some(on_host)));
        assert!(rock > 0.0 && (free / rock - 3.0).abs() < 0.4, "free {free}, on rock {rock}");
        assert!(host > 0.0 && (free / host - 6.0).abs() < 0.9, "free {free}, on a host {host}");
    }

    /// A hunter swallows about the same mass per second whatever the size of its prey.
    #[test]
    fn small_prey_goes_down_faster() {
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0x70;
        g.0[gene::PHOTO] = 0x00;
        g.0[gene::HUNT] = 0xFF;
        let hunter = add(&mut world, g, Vec2::new(2000.0, h - 300.0));
        let small = world.ancestor;
        let prey = add(&mut world, small, Vec2::new(2000.0, h - 300.0));
        let r = world.organisms[hunter].radius;
        world.organisms[hunter].heading = 0.0;
        world.organisms[prey].pos.x += r;
        let mut swallowed = |size: f32, power: f32| {
            world.config.feeding.engulf_size_power = power;
            // (Just within the limit.)
            world.organisms[prey].radius = 0.599 * r * size;
            let (hunter, prey) = (&world.organisms[hunter], &world.organisms[prey]);
            (0..200_000)
                .filter(|&tick| strike(hunter, 0, prey, 1, &world.config, tick).engulf)
                .count() as f32
        };
        let (large, half) = (swallowed(1.0, 2.0), swallowed(0.5, 2.0));
        assert!((half / large - 4.0).abs() < 0.4, "large {large}, half as large {half}");
        let (large, half) = (swallowed(1.0, 0.0), swallowed(0.5, 0.0));
        assert!((half / large - 1.0).abs() < 0.1, "with it off: {large} and {half}");
    }

    /// A big sessile cell and a small one with a holdfast touching its side.
    fn latch_pair(small: u8) -> (World, u64, u64) {
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0xA0;
        let host = add(&mut world, g, Vec2::new(2000.0, h - 400.0));
        let mut g = with_part(world.ancestor, 0, PartKind::Holdfast, 0, 0xFF, 0);
        g.0[gene::SIZE] = small;
        let at = world.organisms[host].pos + Vec2::new(0.0, world.organisms[host].radius);
        let rider = add(&mut world, g, at);
        for o in &mut world.organisms {
            o.repro_cooldown = 1e9;
        }
        let ids = (world.organisms[host].id, world.organisms[rider].id);
        (world, ids.0, ids.1)
    }

    #[test]
    fn holdfasts_latch_onto_much_bigger_organisms() {
        let (mut world, host, rider) = latch_pair(0x10);
        let ratio = world.find(rider).unwrap().radius / world.find(host).unwrap().radius;
        assert!(ratio < world.config.symbiosis.latch_max_radius, "small enough: {ratio}");
        for _ in 0..120 {
            world.step();
        }
        let o = world.find(rider).unwrap();
        assert_eq!(o.latch.map(|l| l.host), Some(host), "latched on");
        assert!(o.anchored);
        // It goes where its host goes, turning with it, also across a save.
        let bytes = rmp_serde::to_vec_named(&world).unwrap();
        world = rmp_serde::from_slice(&bytes).unwrap();
        world.after_load();
        let from = world.find(host).unwrap().pos;
        for _ in 0..200 {
            let big = world.organisms.iter_mut().find(|o| o.id == host).unwrap();
            big.pos.x += 1.0;
            big.heading += 0.01;
            world.step();
        }
        let (big, o) = (world.find(host).unwrap(), world.find(rider).unwrap());
        assert!(big.pos.x > from.x + 150.0, "the host moved");
        let gap = o.pos.distance(big.pos) / big.radius;
        assert!((0.6..1.8).contains(&gap), "still on its outside: {gap}");
        // The host dies: it's let go.
        let i = world.organisms.iter().position(|o| o.id == host).unwrap();
        world.organisms.remove(i);
        world.step();
        let o = world.find(rider).unwrap();
        assert!(o.latch.is_none() && !o.anchored, "let go");
    }

    #[test]
    fn holdfasts_only_latch_onto_much_bigger_organisms() {
        let (mut world, host, rider) = latch_pair(0x70);
        let ratio = world.find(rider).unwrap().radius / world.find(host).unwrap().radius;
        assert!(ratio > world.config.symbiosis.latch_max_radius && ratio < 1.0, "{ratio}");
        for _ in 0..120 {
            world.step();
            assert!(world.find(rider).unwrap().latch.is_none());
        }
        // One that outgrows its host's limit lets go.
        let (mut world, _, rider) = latch_pair(0x10);
        for _ in 0..60 {
            world.step();
        }
        assert!(world.find(rider).unwrap().latch.is_some());
        world.config.symbiosis.latch_max_radius = 0.01;
        world.step();
        assert!(world.find(rider).unwrap().latch.is_none(), "too big now");
    }

    /// Many crammed onto the same spot spread out or let go; the larger ones stay.
    #[test]
    fn those_latched_on_dont_bunch_up() {
        let (mut world, host, big) = latch_pair(0x18);
        let small = with_part(world.ancestor, 0, PartKind::Holdfast, 0, 0xFF, 0);
        let mut rng = Rng::new(3);
        let at = world.find(big).unwrap().pos;
        for _ in 0..60 {
            let mut g = small;
            g.0[gene::SIZE] = 0x04;
            let off = Vec2::new(rng.signed(), rng.signed() * 0.3);
            let i = add(&mut world, g, at + off);
            world.organisms[i].repro_cooldown = 1e9;
        }
        for _ in 0..200 {
            world.step();
        }
        let on: Vec<&Organism> = world.organisms.iter().filter(|o| o.latch.is_some()).collect();
        assert!(on.len() > 2, "some hold on: {}", on.len());
        assert_eq!(world.find(big).unwrap().latch.map(|l| l.host), Some(host), "the biggest stays");
        for (n, a) in on.iter().enumerate() {
            for b in &on[..n] {
                let overlap = a.radius + b.radius - a.pos.distance(b.pos);
                let most = world.config.symbiosis.latch_overlap * 2.0 * a.radius.min(b.radius);
                assert!(overlap < most * 1.1 + 0.01, "{overlap} of {most}");
            }
        }
    }

    /// Tentacles pull off what's latched onto their own body: hunters eat it, others throw it
    /// away.
    #[test]
    fn tentacles_pull_off_what_is_latched_on() {
        for hunts in [true, false] {
            let run = |tentacles: bool| {
                let mut world = empty_world();
                let h = world.config.world.height;
                let mut g = world.ancestor;
                g.0[gene::SIZE] = 0xA0;
                if hunts {
                    g.0[gene::PHOTO] = 0x00;
                    g.0[gene::HUNT] = 0xFF;
                }
                if tentacles {
                    g = with_part(g, 0, PartKind::Tentacle, 0, 0xFF, 8);
                }
                let host = add(&mut world, g, Vec2::new(2000.0, h - 400.0));
                world.organisms[host].heading = 0.0;
                let mut g = with_part(world.ancestor, 0, PartKind::Holdfast, 0, 0xFF, 0);
                g.0[gene::SIZE] = 0x10;
                g.0[gene::HUE] = 0xD0;
                let r = world.organisms[host].radius;
                let at = world.organisms[host].pos + Vec2::new(0.0, r);
                let rider = add(&mut world, g, at);
                for o in &mut world.organisms {
                    o.repro_cooldown = 1e9;
                }
                // Already holding on.
                world.organisms[rider].latch = Some(Latch {
                    host: world.organisms[host].id,
                    index: host as u32,
                    at: std::f32::consts::FRAC_PI_2,
                    offset: Vec2::Y,
                    turn: 0.0,
                });
                let (host, rider) = (world.organisms[host].id, world.organisms[rider].id);
                let (mut latched, mut off, mut gone) = (false, false, false);
                for _ in 0..400 {
                    world.step();
                    match world.find(rider) {
                        Some(o) if o.latch.is_some() => latched = true,
                        Some(o) => {
                            off |= latched;
                            let far = o.pos.distance(world.find(host).unwrap().pos);
                            gone |= latched && far > 1.5 * r;
                        }
                        None => return (latched, off, true),
                    }
                }
                (latched, off, gone)
            };
            assert_eq!(run(true), (true, true, true), "with tentacles (hunts: {hunts})");
            assert_eq!(run(false), (true, false, false), "without (hunts: {hunts})");
        }
    }

    /// A long hunter among still prey at these places (in its radii; it faces +x): which it
    /// heads for first, and how many of them it has caught and how far it is after `secs`.
    fn long_hunter(prey: &[Vec2], secs: f32, edible: bool) -> (f32, u32, f32) {
        let (first, kills, away, _) = long_hunter_with(prey, secs, edible, false);
        (first, kills, away)
    }

    /// (Also how far the nearest prey left is from it, in its radii.)

    fn long_hunter_with(
        prey: &[Vec2],
        secs: f32,
        edible: bool,
        tentacle: bool,
    ) -> (f32, u32, f32, f32) {
        let mut world = empty_world();
        world.config.currents.gyre_speed = 0.0;
        world.config.physics.brownian = 0.0;
        let at = Vec2::new(2000.0, world.config.world.height - 600.0);
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0x60;
        g.0[gene::ELONGATION] = 0xC0;
        g.0[gene::SEGMENTS] = 0x60;
        g.0[gene::BUOYANCY] = 0x80;
        g.0[gene::PHOTO] = 0;
        g.0[gene::HUNT] = if edible { 0xFF } else { 0 };
        g.0[gene::RESTLESSNESS] = 0;
        for k in 0..drive::COUNT {
            g.0[gene::DRIVES + k] = 0x80;
        }
        g.0[gene::DRIVES + drive::SMALLER] = 0xFF;
        g = with_part(g, 0, PartKind::Flagellum, 0, 0xFF, 5 << 5 | 16);
        g = with_part(g, 1, PartKind::Eye, 1, 0xC0, 2);
        if tentacle {
            g = with_part(g, 2, PartKind::Tentacle, 0, 0xC0, 4);
        }
        let hunter = add(&mut world, g, at);
        world.organisms[hunter].heading = 0.0;
        world.organisms[hunter].steer_heading = 0.0;
        let (id, r) = (world.organisms[hunter].id, world.organisms[hunter].radius);
        let mut p = world.ancestor;
        p.0[gene::SIZE] = 0x20;
        p.0[gene::BUOYANCY] = 0x80;
        for &offset in prey {
            add(&mut world, p, at + offset * r);
        }
        let mut first = f32::NAN;
        for k in 0..(secs / world.config.time.dt) as u32 {
            for o in &mut world.organisms {
                o.repro_cooldown = 1e9;
                o.energy = 0.5 * o.max_energy();
            }
            world.step();
            if k == STEER_INTERVAL as u32 {
                first = wrap_angle(world.find(id).unwrap().steer_heading);
            }
        }
        let o = world.find(id).unwrap();
        let left = world.organisms.iter().filter(|p| p.id != id);
        let nearest = left.map(|p| p.pos.distance(o.pos) / r).fold(f32::MAX, f32::min);
        (first, o.kills, o.pos.distance(at) / r, nearest)
    }

    /// Hunters go for the prey their mouth gets to soonest, not the one nearest their middle.
    #[test]
    fn hunters_go_for_what_is_near_the_mouth() {
        let (ahead, beside) = (Vec2::new(6.5, 0.3), Vec2::new(0.0, 2.5));
        assert!(long_hunter(&[beside], 1.0, true).0 > 1.0, "alone, the one beside it will do");
        let (first, kills, _) = long_hunter(&[beside, ahead], 6.0, true);
        assert!(first.abs() < 0.3, "heads {first}");
        assert!(kills >= 1);
    }

    /// Prey tucked in behind a long hunter's mouth isn't pushed along for ever: the hunter shakes
    /// it off, or, with a tentacle on it, reels it in round its side and eats it.
    #[test]
    fn prey_tucked_in_behind_the_mouth_isnt_carried_along() {
        let beside = [Vec2::new(2.6, 0.9), Vec2::new(2.4, -0.8), Vec2::new(1.1, 1.1), Vec2::new(1.6, 1.0)];
        for spot in beside {
            let (_, kills, ..) = long_hunter_with(&[spot], 4.0, true, true);
            assert_eq!(kills, 1, "at {spot}, with a tentacle");
        }
        for spot in [Vec2::new(1.5, 0.0), Vec2::new(1.4, -0.3)] {
            let (_, kills, _, nearest) = long_hunter_with(&[spot], 15.0, true, false);
            assert!(kills == 1 || nearest > 3.0, "at {spot}: {nearest} radii away");
            let (_, kills, ..) = long_hunter_with(&[spot], 5.0, true, true);
            assert_eq!(kills, 1, "at {spot}, with a tentacle");
        }
    }

    /// What a tentacle holds comes along with a hunter swimming at full speed, and moves steadily
    /// up its side into the middle of its bite, rather than slip back or get stuck on the way.
    #[test]
    fn tentacles_reel_in_while_swimming() {
        let mut world = empty_world();
        world.config.currents.gyre_speed = 0.0;
        world.config.physics.brownian = 0.0;
        world.config.feeding.engulf_rate = 0.0; // (Nothing gets eaten.)
        let at = Vec2::new(2000.0, world.config.world.height - 600.0);
        let mut g = world.ancestor;
        for (k, v) in [
            (gene::SIZE, 0x60),
            (gene::ELONGATION, 0xC0),
            (gene::SEGMENTS, 0x60),
            (gene::BUOYANCY, 0x80),
            (gene::PHOTO, 0),
            (gene::HUNT, 0xFF),
            (gene::RESTLESSNESS, 0xFF),
        ] {
            g.0[k] = v;
        }
        g = with_part(g, 0, PartKind::Flagellum, 0, 0xFF, 5 << 5 | 16);
        g = with_part(g, 1, PartKind::Tentacle, 0, 0xC0, 4);
        let hunter = add(&mut world, g, at);
        world.organisms[hunter].heading = 0.0;
        let (id, r) = (world.organisms[hunter].id, world.organisms[hunter].radius);
        let mut p = world.ancestor;
        p.0[gene::SIZE] = 0x20;
        p.0[gene::BUOYANCY] = 0x80;
        add(&mut world, p, at + Vec2::new(1.3, 1.0) * r);
        let (mut along, mut fastest) = (0.0f32, 0.0f32);
        for k in 0..60 {
            for o in &mut world.organisms {
                o.repro_cooldown = 1e9;
                o.energy = 0.5 * o.max_energy();
            }
            world.step();
            let h = world.find(id).unwrap();
            let q = world.organisms.iter().find(|o| o.id != id).unwrap();
            let reach = Reach::new(h.pos, h.heading, h.radius, &h.traits, &world.config.feeding);
            let now = (q.pos - h.pos).dot(reach.facing) / r;
            fastest = fastest.max(h.vel.length());
            if k > 5 && !reach.at_mouth(q.pos, q.radius) {
                assert!(now > along, "slipped back from {along} to {now} at {k}");
            }
            along = now;
            if k > 50 {
                let out = (q.pos - reach.head).dot(reach.facing);
                assert!(reach.at_mouth(q.pos, q.radius) && out > 0.3 * reach.bite_reach, "{out} at {k}");
            }
        }
        assert!(fastest > 5.0, "it does swim: {fastest}");
    }

    /// With prey behind it on both sides, a hunter goes on round the way it's turning.
    #[test]
    fn hunters_make_up_their_mind() {
        let p = |turning_to: f32| Pursuit {
            pos: Vec2::ZERO,
            mouth: Vec2::X * 10.0,
            bite: 4.0,
            ahead: Vec2::X,
            turning: 20.0,
            mouth_circle: 22.0,
            turning_to,
            speed: 25.0,
            turn_rate: 1.2,
        };
        // (The one on the right would be a little sooner.)
        let (left, right) = (Vec2::new(-8.0, 12.0), Vec2::new(-7.0, -12.0));
        let way = |turning_to: f32, at: Vec2| p(turning_to).way_to(at, 1.0);
        assert!(way(0.0, right) < way(0.0, left));
        assert!(way(1.0, left) < way(1.0, right), "already turning left");
        // What's ahead is as near as ever.
        let ahead = Vec2::new(15.0, -2.0);
        assert_eq!(way(1.0, ahead), way(0.0, ahead));
    }

    /// A long hunter's front is solid to prey: none stays in its neck, and what it swims into
    /// stays in front of its mouth.
    #[test]
    fn nothing_gets_stuck_in_a_long_hunters_neck() {
        let mut world = empty_world();
        world.config.currents.gyre_speed = 0.0;
        world.config.physics.brownian = 0.0;
        let at = Vec2::new(2000.0, world.config.world.height - 600.0);
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0x60;
        g.0[gene::ELONGATION] = 0xC0;
        g.0[gene::SEGMENTS] = 0x60;
        g.0[gene::BUOYANCY] = 0x80;
        g.0[gene::HUNT] = 0x40;
        g = with_part(g, 0, PartKind::Flagellum, 0, 0xFF, 5 << 5 | 16);
        let hunter = add(&mut world, g, at);
        world.organisms[hunter].heading = 0.0;
        assert!(hunter == 0 && has_neck(&world.organisms[0].traits));
        let (id, r) = (world.organisms[hunter].id, world.organisms[hunter].radius);
        let mut p = world.ancestor;
        p.0[gene::SIZE] = 0x20;
        p.0[gene::BUOYANCY] = 0x80;
        for x in [1.3, 2.0, 2.7] {
            add(&mut world, p, at + Vec2::new(x, 0.0) * r);
        }
        for _ in 0..20 {
            let grid = {
                let mut grid = SpatialGrid::new(4000.0, 3000.0, 64.0, 4.0, 3);
                let entries: Vec<Entry> = world.organisms.iter().enumerate().map(|(i, o)| Entry {
                    index: i as u32, pos: o.pos, radius: o.radius, species: o.species, ..Default::default()
                }).collect();
                grid.rebuild(&entries);
                grid
            };
            clear_fronts(&mut world.organisms, &[0], &grid, &world.terrain, &world.config.feeding);
        }
        let h = world.find(id).unwrap();
        let reach = Reach::new(h.pos, h.heading, h.radius, &h.traits, &world.config.feeding);
        for o in world.organisms.iter().filter(|o| o.id != id) {
            let to = o.pos - h.pos;
            assert!(to.y.abs() > 0.9 * (reach.half_width() + o.radius), "still in it at {to}");
        }
        // Swum into, head on: it stays in reach of the mouth.
        world.organisms.truncate(1);
        let prey = add(&mut world, p, reach.head + Vec2::X * (reach.bite_reach + 1.0));
        for _ in 0..40 {
            world.organisms[0].pos.x += 1.0;
            let entries: Vec<Entry> = world.organisms.iter().enumerate().map(|(i, o)| Entry {
                index: i as u32, pos: o.pos, radius: o.radius, species: o.species, ..Default::default()
            }).collect();
            let mut grid = SpatialGrid::new(4000.0, 3000.0, 64.0, 4.0, 3);
            grid.rebuild(&entries);
            clear_fronts(&mut world.organisms, &[0], &grid, &world.terrain, &world.config.feeding);
        }
        let (h, o) = (&world.organisms[0], &world.organisms[prey]);
        let reach = Reach::new(h.pos, h.heading, h.radius, &h.traits, &world.config.feeding);
        assert!(reach.at_mouth(o.pos, o.radius), "{} from the head", o.pos - reach.head);
    }

    /// One that can't get at what's right by it gives up after a while and leaves.
    #[test]
    fn fruitless_chases_end() {
        // (It can't eat them at all, so it would be at it forever.)
        let (_, kills, away) = long_hunter(&[Vec2::new(0.0, 2.5), Vec2::new(-1.0, -2.5)], 30.0, false);
        assert_eq!(kills, 0);
        assert!(away > 6.0, "only {away} radii away");
    }

    /// A lure passes for a creature the size of its bulb: to others, big enough to take it for a
    /// smaller one but not so big that they'd overlook it. Its light is only for show.
    #[test]
    fn lures_pass_for_small_creatures() {
        // How far something of this size, with this drive, gets toward an angler's lure.
        let drawn = |size: u8, drive: usize, lure: bool, same_species: bool| {
            let mut world = empty_world();
            world.config.currents.gyre_speed = 0.0;
            world.config.physics.brownian = 0.0;
            let at = Vec2::new(2000.0, world.config.world.height - 400.0);
            let mut g = world.ancestor;
            g.0[gene::SIZE] = 0x90;
            g.0[gene::BUOYANCY] = 0x80;
            if lure {
                g = with_part(g, 0, PartKind::Lure, 0, 0xFF, 0);
            }
            let angler = add(&mut world, g, at);
            world.organisms[angler].heading = 0.0;
            let r = world.organisms[angler].radius;
            let mut g = with_part(world.ancestor, 0, PartKind::Flagellum, 0, 0xFF, 16);
            g = with_part(g, 1, PartKind::Eye, 1, 0xFF, 2);
            g.0[gene::SIZE] = size;
            g.0[gene::BUOYANCY] = 0x80;
            g.0[gene::RESTLESSNESS] = 0;
            for k in 0..drive::COUNT {
                g.0[gene::DRIVES + k] = 0x80;
            }
            g.0[gene::DRIVES + drive] = 0xFF;
            let start = at + Vec2::X * r * 5.0;
            let fish = add(&mut world, g, start);
            if same_species {
                world.organisms[fish].species = world.organisms[angler].species;
            }
            let ids = [world.organisms[angler].id, world.organisms[fish].id];
            for o in &mut world.organisms {
                o.repro_cooldown = 1e9;
            }
            let bulb = world.organisms[angler].traits.decoys.first().map_or(0.0, |d| d.z * r);
            let size = world.organisms[fish].radius / bulb.max(1e-6);
            let gap = |w: &World| {
                let p = ids.map(|id| w.find(id).unwrap().pos);
                p[0].distance(p[1]) / r
            };
            let before = gap(&world);
            let mut hunted = false;
            for _ in 0..30 {
                world.step();
                hunted |= world.find(ids[1]).unwrap().activity == Activity::Hunting;
            }
            (hunted, before - gap(&world) > 0.05, size)
        };
        let (hunted, nearer, size) = drawn(0x60, drive::SMALLER, true, false);
        assert!((1.25..8.0).contains(&size), "{size}");
        assert!(hunted && nearer, "goes for the lure: {hunted}, {nearer}");
        assert!(!drawn(0x60, drive::SMALLER, false, false).0, "without one there's nothing to hunt");
        assert!(!drawn(0x60, drive::SMALLER, true, true).0, "its own kind isn't fooled");
        let (hunted, _, size) = drawn(0x00, drive::SMALLER, true, false);
        assert!(size < 1.25 && !hunted, "{size} times the bulb: it isn't smaller");
    }

    /// Saves and rules from when lures lit the water around them still load.
    #[test]
    fn worlds_with_the_old_lure_rules_load() {
        let text = "[parts]\nlure_brightness = 0.5\nlure_radius = 99.0\nstalk_bonus = 1.5";
        let config = Config::from_toml(text).unwrap();
        assert_eq!(config.parts.stalk_bonus, 1.5);
        assert!(crate::rules::differences(&config, &Config::default()).iter().all(|d| !d.contains("lure")));
    }

    /// A hunter without tentacles goes after what's latched onto it only if that's at its mouth.
    #[test]
    fn hunters_ignore_what_is_latched_on_out_of_reach() {
        // Whether it goes after a rider on its side `at` (0 = the front), and whether it ate it.
        let run = |at: f32, latched: bool, tentacles: bool, body_contact: f32| {
            let mut world = empty_world();
            world.config.feeding.body_contact = body_contact;
            let h = world.config.world.height;
            let mut g = world.ancestor;
            g.0[gene::SIZE] = 0xA0;
            g.0[gene::PHOTO] = 0x00;
            g.0[gene::HUNT] = 0xFF;
            g.0[gene::RESTLESSNESS] = 0;
            for k in 0..drive::COUNT {
                g.0[gene::DRIVES + k] = 0x80;
            }
            g.0[gene::DRIVES + drive::SMALLER] = 0xFF;
            g = with_part(g, 0, PartKind::Flagellum, 0, 0xFF, 16);
            if tentacles {
                g = with_part(g, 1, PartKind::Tentacle, 0, 0xFF, 8);
            }
            let host = add(&mut world, g, Vec2::new(2000.0, h - 400.0));
            world.organisms[host].heading = 0.0;
            let r = world.organisms[host].radius;
            // Big enough to be noticed (1/8 of its radius), small enough to hold on (15%).
            let mut g = with_part(world.ancestor, 0, PartKind::Holdfast, 0, 0xFF, 0);
            g.0[gene::HUE] = 0xD0;
            g.0[gene::SIZE] = 0xA0 - (2.86 * world.config.genes.size_doubling).round() as u8;
            let out = Vec2::from_angle(at);
            let rider = add(&mut world, g, Vec2::new(2000.0, h - 400.0) + out * r);
            let ratio = world.organisms[rider].radius / r;
            assert!((0.126..0.149).contains(&ratio), "{ratio}");
            for o in &mut world.organisms {
                o.repro_cooldown = 1e9;
            }
            let (host_id, rider_id) = (world.organisms[host].id, world.organisms[rider].id);
            if latched {
                world.organisms[rider].latch = Some(Latch {
                    host: host_id,
                    index: host as u32,
                    at,
                    offset: out,
                    turn: 0.0,
                });
            }
            let mut hunted = false;
            for _ in 0..if tentacles { 200 } else { 40 } {
                world.step();
                hunted |= world.find(host_id).unwrap().activity == Activity::Hunting;
            }
            (hunted, world.find(rider_id).is_none())
        };
        use std::f32::consts::{FRAC_PI_2, PI};
        for at in [FRAC_PI_2, PI] {
            assert_eq!(run(at, true, false, 0.0), (false, false), "out of reach at {at}");
            // Nor through its skin, where the rules let hunters eat that way.
            assert_eq!(run(at, true, false, 1.0), (false, false), "out of reach at {at}");
        }
        assert!(run(0.0, true, false, 0.0).0, "at the mouth");
        assert!(run(FRAC_PI_2, false, false, 0.0).0, "not holding on");
        // (It pulls it off and eats it, without turning after it.)
        assert!(run(FRAC_PI_2, true, true, 0.0).1, "with a tentacle");
    }

    #[test]
    fn tentacles_grab_near_their_base() {
        // One tentacle on the left side: it grabs things on the left, not on the right, and
        // doesn't eat them there.
        let world = empty_world();
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0x60;
        g = with_part(g, 0, PartKind::Tentacle, 0, 0xFF, 8);
        let t = crate::traits::Traits::decode(&g, &world.config);
        assert_eq!(t.grasp_count, 1);
        assert!(
            t.grasps[0].y > 0.5,
            "the grasp is around the base: {:?}",
            t.grasps[0]
        );
        let r = t.full_radius;
        let reach = Reach::new(Vec2::ZERO, 0.0, r, &t, &world.config.feeding);
        let out = r * (1.0 + t.grasps[0].radius * 0.8);
        let (left, right) = (Vec2::new(0.0, out), Vec2::new(0.0, -out));
        assert_eq!(reach.grasping(left, 1.0), 1, "grabbed on its side");
        assert_eq!(reach.touches(left, 1.0), 0.0, "but not eaten there");
        assert_eq!(
            reach.grasping(right, 1.0),
            0,
            "out of reach on the other side"
        );
    }

    #[test]
    fn tentacles_pull_food_around_to_the_mouth() {
        // Large prey held just behind a sessile hunter gets dragged around to its mouth.
        // (`tentacle`: which way it points, in 32nds of a turn.)
        let run = |tentacle: Option<u8>| {
            let mut world = empty_world();
            let h = world.config.world.height;
            let mut g = world.ancestor;
            g.0[gene::SIZE] = 0x60;
            g.0[gene::PHOTO] = 0x00;
            g.0[gene::HUNT] = 0xFF;
            if let Some(dir) = tentacle {
                g = with_part(g, 0, PartKind::Tentacle, 2, 0xFF, dir);
            }
            let pos = Vec2::new(2000.0, h - 300.0);
            let hunter = add(&mut world, g, pos);
            world.organisms[hunter].heading = 0.0;
            let r = world.organisms[hunter].radius;
            let mut prey = world.ancestor;
            prey.0[gene::SIZE] = 0x58;
            prey.0[gene::HUE] = 0xD0;
            let pr = crate::traits::Traits::decode(&prey, &world.config).full_radius;
            let p = add(&mut world, prey, pos - Vec2::new(r + pr + 0.3 * r, 0.0));
            let id = world.organisms[p].id;
            let m0 = world.organisms[p].mass;
            // Nobody buds during the test.
            for o in &mut world.organisms {
                o.repro_cooldown = 1e9;
            }
            for _ in 0..180 {
                world.step();
            }
            world.find(id).map(|o| m0 - o.mass).unwrap_or(m0)
        };
        assert_eq!(run(None), 0.0, "nothing behind it gets eaten without");
        for dir in [4, 8, 12, 16, 20, 24, 28] {
            let eaten = run(Some(dir));
            assert!(eaten > 3.0, "a tentacle toward {dir}/32 brings it to be eaten: {eaten}");
        }
    }

    #[test]
    fn a_tentacle_keeps_hold_of_its_catch() {
        // A big hunter with a dozen small prey around one tentacle: the tentacle reels in one
        // and holds it until it's eaten, rather than swapping between whatever is nearest.
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0xC0;
        g.0[gene::PHOTO] = 0x00;
        g.0[gene::HUNT] = 0xFF;
        g = with_part(g, 0, PartKind::Tentacle, 2, 0xFF, 16);
        let pos = Vec2::new(2000.0, h - 300.0);
        let hunter = add(&mut world, g, pos);
        world.organisms[hunter].heading = 0.0;
        let id = world.organisms[hunter].id;
        let r = world.organisms[hunter].radius;
        let z = world.organisms[hunter].traits.grasps[0];
        let mut prey = world.ancestor;
        prey.0[gene::SIZE] = 0x10;
        prey.0[gene::HUE] = 0xD0;
        let mut rng = Rng::new(7);
        for _ in 0..12 {
            let off = Vec2::new(rng.f32() - 0.5, rng.f32() - 0.5) * z.radius * r * 1.2;
            add(&mut world, prey, pos + Vec2::new(z.x, z.y) * r + off);
        }
        for o in &mut world.organisms {
            o.repro_cooldown = 1e9;
        }
        let mut first = None;
        for _ in 0..150 {
            world.step();
            let held = world.find(id).unwrap().grasps[0].organism;
            let Some(catch) = *first.get_or_insert(held) else {
                continue;
            };
            if world.find(catch).is_none() {
                return; // Eaten, never let go of.
            }
            assert_eq!(held, Some(catch), "swapped its catch at tick {}", world.tick);
        }
        panic!("the first catch was never eaten");
    }

    #[test]
    fn each_tentacle_holds_one_thing() {
        // A ring of three tentacles with a small prey beside each, and a fourth prey beside the
        // first: three are held, one per tentacle.
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0x60;
        g.0[gene::PHOTO] = 0x00;
        g.0[gene::HUNT] = 0xFF;
        g = with_part(g, 0, PartKind::Tentacle, 2, 0xFF, 16);
        let pos = Vec2::new(2000.0, h - 300.0);
        let hunter = add(&mut world, g, pos);
        world.organisms[hunter].heading = 0.0;
        let t = world.organisms[hunter].traits.clone();
        assert_eq!(t.grasp_count, 3);
        let r = world.organisms[hunter].radius;
        let mut prey = world.ancestor;
        prey.0[gene::SIZE] = 0x10;
        prey.0[gene::HUE] = 0xD0;
        for (k, z) in t.grasps[..3].iter().enumerate() {
            let base = Vec2::new(z.x, z.y) * r;
            let out = base.normalize() * (z.radius * r * 0.6);
            add(&mut world, prey, pos + base + out);
            if k == 0 {
                add(&mut world, prey, pos + base + out * 1.3);
            }
        }
        for o in &mut world.organisms {
            o.repro_cooldown = 1e9;
        }
        world.step();
        let o = &world.organisms[hunter];
        let holding: Vec<&Grasp> = o.grasps.iter().filter(|g| g.tick == world.tick).collect();
        assert_eq!(holding.len(), 3, "each tentacle holds one: {:?}", o.grasps);
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            assert!(
                holding[a].pos.distance(holding[b].pos) > 1.0,
                "different prey"
            );
        }
    }

    #[test]
    fn modifiers_change_behaviour_with_state() {
        use crate::modifiers::{Trigger, slot_offset};
        // A restless swimmer that stops wandering when it's starving.
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = with_part(world.ancestor, 0, PartKind::Flagellum, 0, 0xFF, 16);
        g.0[gene::RESTLESSNESS] = 0xFF;
        let plain = g;
        let at = slot_offset(0);
        g.0[at] = 12 << 4 | Trigger::Hungry.code();
        g.0[at + 1] = drive::COUNT as u8;
        g.0[at + 2] = 0;
        let throttle = |genome: Genome, reserves: f32, world: &mut World| {
            let i = add(world, genome, Vec2::new(2000.0, h - 300.0));
            for _ in 0..STEER_INTERVAL {
                let o = &mut world.organisms[i];
                o.energy = reserves * o.max_energy();
                world.step();
            }
            let throttle = world.organisms[i].steer_throttle;
            world.organisms.clear();
            throttle
        };
        assert!(throttle(g, 0.6, &mut world) > 0.5, "fed, it wanders");
        assert_eq!(throttle(g, 0.05, &mut world), 0.0, "starving, it rests");
        assert!(throttle(plain, 0.05, &mut world) > 0.5, "without the modifier it doesn't");
    }

    #[test]
    fn parts_change_as_it_lives_and_stay_so_in_a_save() {
        use crate::modifiers::{Trigger, slot_offset};
        // It sheds its spines while it's emaciated.
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = world.ancestor;
        let p = crate::parts::slot_offset(0);
        (g.0[p], g.0[p + 1]) = (0x10 | crate::parts::PartKind::Spine.code(), 0xC0);
        let at = slot_offset(0);
        g.0[at] = Trigger::Emaciated.code();
        g.0[at + 1] = modifiers::BEHAVIOURS as u8;
        g.0[at + 2] = 0;
        let i = add(&mut world, g, Vec2::new(2000.0, h - 300.0));
        let spiky = world.organisms[i].traits.spikes;
        assert!(spiky > 0.0);
        let ticks = (0.3 * world.config.parts.remodel_time / world.config.time.dt) as u32;
        for _ in 0..ticks {
            let o = &mut world.organisms[0];
            o.mass = 0.5 * o.frame;
            o.repro_cooldown = 1e9;
            world.step();
        }
        let left = world.organisms[0].traits.spikes;
        assert!(left > 0.0 && left < spiky, "partway: {left} of {spiky}");
        // It stays that way through a save.
        let bytes = rmp_serde::to_vec_named(&world.organisms[0]).unwrap();
        let mut o: Organism = rmp_serde::from_slice(&bytes).unwrap();
        o.decode_traits(&world.config);
        assert_eq!(o.traits, world.organisms[0].traits);
    }

    /// The ancestor with offspring size and newborn energy genes of its own, at full term.
    fn mother(world: &mut World, size: u8, energy: u8) -> usize {
        let h = world.config.world.height;
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0x40;
        g.0[gene::OFFSPRING_SIZE] = size;
        g.0[gene::NEWBORN_ENERGY] = energy;
        let i = add(world, g, Vec2::new(2000.0, h - 300.0));
        let o = &mut world.organisms[i];
        o.energy = o.max_energy() * 0.8;
        o.nutrients = o.max_nutrients(&world.config);
        i
    }

    #[test]
    fn a_life_from_child_to_mother() {
        use crate::organism::Stage;
        let mut world = empty_world();
        let i = mother(&mut world, 0x90, 0x80);
        let t = world.organisms[i].traits.clone();
        assert_eq!(world.organisms[i].stage(), Stage::Reproductive);
        assert_eq!(world.organisms[i].gestation(), 1.0);
        world.reproduce(&mut LifeEvents::find(&world.organisms));
        assert_eq!(world.organisms.len(), 2);
        // Back to its adult size, and healthy.
        let o = &world.organisms[i];
        assert!((o.mass - t.adult_mass).abs() < 1e-3 && (o.radius - t.adult_radius).abs() < 1e-3);
        assert_eq!((o.stage(), o.condition()), (Stage::Adult, 1.0));
        // Its young is a child until it reaches adult size, and grown up for good after.
        let child = &mut world.organisms[1];
        assert_eq!(child.stage(), Stage::Juvenile);
        child.repro_cooldown = 1e9;
        child.set_mass(t.adult_mass);
        for _ in 0..DRIFTER_INTERVAL {
            world.step();
        }
        assert!(world.organisms[1].grown);
        world.organisms[1].set_mass(0.6 * t.adult_mass);
        world.step();
        assert!(world.organisms[1].grown && world.organisms[1].is_emaciated());
    }

    #[test]
    fn giving_birth_costs_energy_as_well_as_mass() {
        for (size, energy) in [(0xFF, 0x80), (0xFF, 0xFF), (0x90, 0x80)] {
            let mut world = empty_world();
            let i = mother(&mut world, size, energy);
            let o = &mut world.organisms[i];
            o.energy = o.max_energy();
            let (before, most) = (o.energy, o.max_energy());
            world.reproduce(&mut LifeEvents::find(&world.organisms));
            let (o, child) = (&world.organisms[i], &world.organisms[1]);
            assert_eq!(o.max_energy(), most, "its store is as big as before");
            assert!(o.energy < before);
            assert!((o.energy + child.energy - before).abs() < 1e-3, "the young got what it lost");
            assert!((child.energy / child.max_energy() - energy as f32 / 255.0).abs() < 1e-3);
        }
    }

    /// Two of a kind that always mate, ready to breed, `gap` apart.
    fn a_pair(gap: f32, swims: bool) -> World {
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0x60;
        g.0[gene::SEX] = 0xFF;
        g.0[gene::DRIVES..gene::DRIVES + drive::COUNT].fill(0x80);
        g.0[gene::RESTLESSNESS] = 0;
        if swims {
            let at = crate::parts::slot_offset(0);
            (g.0[at], g.0[at + 1]) = (crate::parts::PartKind::Flagellum.code(), 0xFF);
        }
        let mut b = g;
        (b.0[gene::LONGEVITY], b.0[gene::TEMP_TOL]) = (g.0[gene::LONGEVITY] ^ 8, g.0[gene::TEMP_TOL] ^ 8);
        let pos = Vec2::new(2000.0, h - 300.0);
        let i = add(&mut world, g, pos);
        let r = world.organisms[i].radius;
        let j = add(&mut world, b, pos + Vec2::new(2.0 * r + gap, 0.0));
        world.organisms[j].species = world.organisms[i].species;
        for o in &mut world.organisms {
            breed_now(o);
        }
        world
    }

    fn breed_now(o: &mut Organism) {
        o.repro_cooldown = 0.0;
        let full = o.traits.full_mass;
        o.set_mass(full);
        o.grown = true;
        o.energy = o.max_energy();
        o.nutrients = 1e3;
    }

    #[test]
    fn partners_side_by_side_mix_their_genes() {
        let mut world = a_pair(0.0, false);
        world.config.mutation = crate::config::MutationConfig {
            rate: 0.0, part_new: 0.0, part_delete: 0.0, part_duplicate: 0.0, diet_shift: 0.0,
            modifier_new: 0.0, ..Default::default()
        };
        let (a, b) = (world.organisms[0].genome, world.organisms[1].genome);
        let ids = [world.organisms[0].id, world.organisms[1].id];
        for _ in 0..20 {
            world.step();
            if world.organisms.len() > 2 {
                break;
            }
        }
        let young: Vec<&Organism> = world.organisms.iter().filter(|o| !ids.contains(&o.id)).collect();
        assert!(young.len() >= 2, "each has its own: {}", young.len());
        for id in ids {
            assert!(young.iter().any(|o| o.parent == id));
        }
        for o in young {
            assert!(ids.contains(&o.other_parent) && o.other_parent != o.parent);
            for k in 0..crate::genome::GENOME_LEN {
                assert!([a.0[k], b.0[k]].contains(&o.genome.0[k]));
            }
            assert_eq!(o.mutations, 0);
        }
        assert!(world.organisms.iter().filter(|o| ids.contains(&o.id)).all(|o| o.mate_until == 0));
    }

    #[test]
    fn with_no_partner_it_waits_then_buds_alone() {
        let mut world = a_pair(0.0, false);
        world.config.reproduction.mate_wait = 2.0;
        world.organisms.truncate(1);
        let waits = (2.0 / world.config.time.dt) as usize;
        for _ in 0..waits - 2 {
            world.step();
            assert_eq!(world.organisms.len(), 1);
            assert!(world.is_courting(&world.organisms[0]));
            breed_now(&mut world.organisms[0]);
        }
        for _ in 0..5 {
            world.step();
        }
        assert!(world.organisms.len() > 1);
        assert!(world.organisms.iter().all(|o| o.other_parent == 0));
    }

    #[test]
    fn strangers_dont_mate() {
        let mut world = a_pair(0.0, false);
        let o = &mut world.organisms[1];
        o.species = 999;
        for k in gene::DRIVES..gene::DRIVES + 9 {
            o.genome.0[k] = 0xFF;
        }
        (o.genome.0[gene::HUNT], o.genome.0[gene::TOXIN]) = (0x40, 0xFF);
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.organisms.len(), 2);
    }

    #[test]
    fn swimmers_go_to_a_partner_in_sight() {
        let mut world = a_pair(20.0, true);
        world.organisms[0].heading = 2.0;
        for _ in 0..(30.0 / world.config.time.dt) as usize {
            world.step();
            for o in &mut world.organisms {
                breed_now(o);
            }
            if world.organisms.iter().any(|o| o.other_parent != 0) {
                return;
            }
        }
        panic!("they never met");
    }

    #[test]
    fn a_modifier_can_bring_mating_on() {
        use crate::modifiers::{self, Trigger};
        let mut world = a_pair(0.0, false);
        let config = world.config.clone();
        for o in &mut world.organisms {
            let at = modifiers::slot_offset(0);
            let g = &mut o.details.genome.0;
            g[gene::SEX] = 0;
            (g[at], g[at + 1], g[at + 2]) = (Trigger::Adult.code(), modifiers::SEX as u8, 0xFF);
            o.decode_traits(&config);
        }
        assert_eq!(world.sex_now(&world.organisms[0]), 1.0);
        for _ in 0..20 {
            world.step();
        }
        assert!(world.organisms.iter().any(|o| o.other_parent != 0));
    }

    #[test]
    fn a_hungry_mother_spares_her_young() {
        let bitten = |just_gave_birth: bool| {
            let mut world = empty_world();
            let h = world.config.world.height;
            let mut g = world.ancestor;
            g.0[gene::SIZE] = 0x60;
            g.0[gene::PHOTO] = 0;
            g.0[gene::HUNT] = 0xFF;
            let pos = Vec2::new(2000.0, h - 300.0);
            let i = add(&mut world, g, pos);
            let r = world.organisms[i].radius;
            let j = add(&mut world, g, pos + Vec2::new(1.5 * r, 0.0));
            world.organisms[j].species = world.organisms[i].species;
            world.tick = 1000;
            for o in &mut world.organisms {
                o.repro_cooldown = 1e9;
            }
            let o = &mut world.organisms[i];
            o.heading = 0.0;
            o.energy = 0.2 * o.max_energy();
            o.budded_tick = if just_gave_birth { 999 } else { 1 };
            world.step();
            world.organisms[j].hurt_tick > 0
        };
        assert!(!bitten(true));
        assert!(bitten(false), "after a while it's as hungry as any");
    }

    #[test]
    fn newborns_can_be_tiny_and_empty() {
        let mut world = empty_world();
        // (Little enough in store that nothing is left over for the young.)
        let i = mother(&mut world, 0x00, 0x00);
        world.organisms[i].energy *= 0.99;
        world.organisms[i].traits.repro_threshold = 0.3;
        let smallest = world.config.reproduction.min_newborn_radius;
        world.reproduce(&mut LifeEvents::find(&world.organisms));
        let child = &world.organisms[1];
        assert!((child.radius - smallest).abs() < 1e-4, "{}", child.radius);
        assert_eq!(child.energy, 0.0);
        // A cell that splits in two makes two adults.
        let mut world = empty_world();
        mother(&mut world, 0xFF, 0x80);
        world.reproduce(&mut LifeEvents::find(&world.organisms));
        assert!(world.organisms.iter().all(|o| o.grown));
        // Even the smallest organisms can breed.
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0;
        let t = Traits::decode(&g, &world.config);
        assert!(t.adult_mass > 0.0 && t.child_mass <= 0.5 * t.full_mass);
    }

    #[test]
    fn starving_wastes_the_body_before_it_kills() {
        let config = Config::default();
        let mut world = empty_world();
        let i = mother(&mut world, 0x90, 0x80);
        let o = &mut world.organisms[i];
        let adult = o.traits.adult_mass;
        let (radius, nutrients) = (o.traits.adult_radius, o.mass + o.nutrients);
        // First what it had grown for its young, and its size with it.
        o.energy = -(o.mass - adult);
        assert_eq!(starve(o, &config), 0.0);
        assert!((o.mass - adult).abs() < 1e-3 && (o.condition() - 1.0).abs() < 1e-3);
        // Then its own body: it keeps its size but not its weight.
        o.energy = -0.4 * adult;
        assert_eq!(starve(o, &config), 0.0);
        assert!((o.radius - radius).abs() < 1e-3 && (o.condition() - 0.6).abs() < 1e-3);
        assert!(o.is_emaciated());
        // Only once wasted away does it lose health.
        o.energy = -adult;
        let lost = starve(o, &config);
        assert!((lost - 0.8 * adult).abs() < 1e-2, "{lost}");
        assert!((o.condition() - config.metabolism.wasting_floor).abs() < 1e-3);
        assert!((o.mass + o.nutrients - nutrients).abs() < 1e-3, "nutrients are kept");
        // Fed again, it fills out before it grows.
        o.energy = o.max_energy();
        let before = o.condition();
        grow(o, &config, config.time.dt, f32::INFINITY);
        assert!(o.condition() > before && (o.radius - radius).abs() < 1e-3);
    }

    #[test]
    fn shells_guard_the_side_they_cover() {
        // Prey with a plate on its back, bitten from behind or from the front.
        let bites = |from_behind: bool| {
            let mut world = empty_world();
            let h = world.config.world.height;
            let mut hunter = world.ancestor;
            hunter.0[gene::SIZE] = 0x60;
            hunter.0[gene::PHOTO] = 0;
            hunter.0[gene::HUNT] = 0xFF;
            let mut prey = with_part(world.ancestor, 0, PartKind::Shell, 0, 0xFF, 16);
            prey.0[gene::SIZE] = 0x58;
            prey.0[gene::HUE] = 0xD0;
            let pos = Vec2::new(2000.0, h - 300.0);
            let hi = add(&mut world, hunter, pos);
            world.organisms[hi].heading = 0.0;
            let pi = add(&mut world, prey, pos + Vec2::new(14.0, 0.0));
            // The prey faces away from the hunter (back toward it) or toward it.
            world.organisms[pi].heading = if from_behind {
                0.0
            } else {
                std::f32::consts::PI
            };
            let m0 = world.organisms[pi].mass;
            world.step();
            m0 - world.organisms[pi].mass
        };
        let (behind, front) = (bites(true), bites(false));
        assert!(
            front > 0.0 && behind < front * 0.6,
            "behind {behind} front {front}"
        );
    }

    #[test]
    fn a_body_with_nowhere_to_go_keeps_still() {
        // Its organs push it sideways: with nothing to swim to it doesn't turn round and round.
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = with_part(world.ancestor, 0, PartKind::Flagellum, 0, 0xFF, 8);
        g.0[gene::RESTLESSNESS] = 0;
        for k in 0..drive::COUNT {
            g.0[gene::DRIVES + k] = 0x80;
        }
        let i = add(&mut world, g, Vec2::new(2000.0, h - 300.0));
        let t = &world.organisms[i].traits;
        assert!(t.turn_rate > 0.0 && t.move_axis.abs() > 0.5);
        let heading = world.organisms[i].heading;
        for _ in 0..60 {
            world.step();
        }
        let turned = wrap_angle(world.organisms[i].heading - heading);
        assert!(turned.abs() < 1e-3, "turned {turned}");
    }

    #[test]
    fn organs_set_which_way_a_body_can_move() {
        // Flagella pointing up and down: it swims up without facing up.
        let mut world = empty_world();
        let h = world.config.world.height;
        let mut g = with_part(world.ancestor, 0, PartKind::Flagellum, 1, 0xFF, 8);
        g.0[gene::BUOYANCY] = 0x80;
        g.0[gene::DRIVES + drive::WARMTH] = 0xFF; // the water is warmer up
        // (Away from the vents, whose warmth it would swim to.)
        let vents: Vec<Vec2> = world.env.vents.iter().map(|v| v.pos).collect();
        let far = |x: f32| vents.iter().map(|v| (v.x - x).abs()).fold(f32::MAX, f32::min);
        let x = (10..80)
            .map(|k| k as f32 * 100.0)
            .filter(|&x| world.terrain.floor_at(x) < h - 2000.0)
            .max_by(|&a, &b| far(a).total_cmp(&far(b)))
            .unwrap();
        let i = add(&mut world, g, Vec2::new(x, h - 1500.0));
        for _ in 0..60 {
            world.step();
        }
        let o = &world.organisms[i];
        assert!(o.vel.y > 0.4, "swims up: {:?}", o.vel);
        let facing = Vec2::from_angle(o.heading);
        assert!(
            facing.y.abs() < 0.5,
            "sideways to its motion: heading {}",
            o.heading
        );

        // No turning organ (a fluke facing back gives some): without any, it can't turn.
        let mut world = empty_world();
        let mut g = world.ancestor;
        g.0[gene::DRIVES + drive::WARMTH] = 0xFF;
        let i = add(&mut world, g, Vec2::new(2000.0, h - 1500.0));
        let heading = world.organisms[i].heading;
        for _ in 0..30 {
            world.step();
        }
        assert_eq!(world.organisms[i].heading, heading);
    }

    #[test]
    fn budding_takes_the_body_from_the_parent() {
        let run = |offspring_size: u8| {
            let mut world = empty_world();
            let h = world.config.world.height;
            let mut g = world.ancestor;
            g.0[gene::OFFSPRING_SIZE] = offspring_size;
            g.0[gene::BROOD] = 0;
            g.0[gene::SIZE] = 0x60;
            let i = add(&mut world, g, Vec2::new(2000.0, h - 50.0));
            let o = &mut world.organisms[i];
            o.energy = o.max_energy();
            o.nutrients = o.max_nutrients(&world.config);
            let (mass, energy) = (o.mass, o.energy);
            world.reproduce(&mut LifeEvents::find(&world.organisms));
            assert_eq!(world.organisms.len(), 2, "one child");
            let (p, c) = (&world.organisms[0], &world.organisms[1]);
            // Mass moves from parent to child; no reserves are lost.
            assert!((p.mass + c.mass - mass).abs() < 1e-3);
            assert!((p.energy + c.energy - energy).abs() < 1e-3);
            assert!(p.bud_scale > 1.0 && c.bud_offset.length() > 0.0);
            (p.mass / mass, c.mass / mass)
        };
        let (parent, child) = run(0xFF);
        assert!(
            (parent - 0.5).abs() < 0.01 && (child - 0.5).abs() < 0.01,
            "fission halves"
        );
        let (parent, child) = run(0x90);
        assert!(
            parent > 0.9 && child < 0.1,
            "a small bud: parent {parent}, child {child}"
        );
    }
}
