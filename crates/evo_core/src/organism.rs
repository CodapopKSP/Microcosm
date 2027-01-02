//! Organisms and carcasses.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::genome::{GeneMask, Genome};
use crate::rng::Rng;
use crate::parts::PartSizes;
use crate::remodel;
use crate::traits::Traits;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Activity {
    #[default]
    Drifting,
    Wandering,
    Foraging,
    Hunting,
    Fleeing,
    Schooling,
    Feeding,
    /// Eating a carcass.
    Scavenging,
    /// Filtering marine snow / sediment.
    Grazing,
    /// Absorbing vent minerals.
    Absorbing,
    /// Living inside a host.
    Inside,
    /// Going to a partner to mate.
    Courting,
}

impl Activity {
    pub fn label(self) -> &'static str {
        match self {
            Activity::Drifting => "Drifting",
            Activity::Wandering => "Wandering",
            Activity::Foraging => "Foraging",
            Activity::Hunting => "Hunting",
            Activity::Fleeing => "Fleeing",
            Activity::Schooling => "Schooling",
            Activity::Feeding => "Feeding",
            Activity::Scavenging => "Eating a carcass",
            Activity::Grazing => "Eating marine snow",
            Activity::Absorbing => "Absorbing minerals",
            Activity::Inside => "Living inside a host",
            Activity::Courting => "Courting",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeathCause {
    Starvation,
    OldAge,
    Eaten,
    Predation,
    Temperature,
    Spikes,
    Disease,
    Catastrophe,
    /// Couldn't breathe (too little oxygen for an aerobe).
    Suffocation,
    /// Toxins in the water, oxygen (for strict fermenters), or poisonous prey.
    Poison,
}

impl DeathCause {
    pub const ALL: [DeathCause; 10] = [
        DeathCause::Starvation,
        DeathCause::OldAge,
        DeathCause::Eaten,
        DeathCause::Predation,
        DeathCause::Temperature,
        DeathCause::Spikes,
        DeathCause::Disease,
        DeathCause::Catastrophe,
        DeathCause::Suffocation,
        DeathCause::Poison,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DeathCause::Starvation => "starvation",
            DeathCause::OldAge => "old age",
            DeathCause::Eaten => "eaten whole",
            DeathCause::Predation => "predation",
            DeathCause::Temperature => "temperature",
            DeathCause::Spikes => "spikes",
            DeathCause::Disease => "disease",
            DeathCause::Catastrophe => "catastrophe",
            DeathCause::Suffocation => "suffocation",
            DeathCause::Poison => "poison",
        }
    }
}

/// Fraction of a size that counts as having reached it.
const GROWN: f32 = 0.999;
/// Lighter than this fraction of what a body its size should weigh is emaciated.
pub const EMACIATED: f32 = 0.75;

/// Where an organism is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Growing up.
    Juvenile,
    /// Grown up, not carrying young yet.
    Adult,
    /// Growing beyond its adult size: the extra becomes its young.
    Reproductive,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Juvenile => "Juvenile",
            Stage::Adult => "Adult",
            Stage::Reproductive => "Reproductive",
        }
    }
}

/// What an organism took from and gave to the water this tick (amounts, not rates),
/// plus how its breathing went. Written in the parallel act phase, applied to the fields after.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chem {
    /// Positive = released into the water, negative = taken from it.
    pub oxygen: f32,
    pub co2: f32,
    pub minerals: f32,
    pub nutrients: f32,
    pub toxin: f32,
    /// Organic waste (energy) leaked into the marine snow.
    pub waste: f32,
    /// Share of the energy needs met by breathing oxygen (the rest fermented or unmet).
    pub aerobic_share: f32,
    /// Share of the energy needs that couldn't be met at all (suffocating).
    pub shortfall: f32,
    /// HP lost to toxins.
    pub poisoned: f32,
}

/// A body held by a tentacle: where it is and how big, since when, and the last tick it was held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grasp {
    pub pos: Vec2,
    pub radius: f32,
    pub since: u64,
    pub tick: u64,
    /// The organism held, by id; `None` for a carcass (found again by where it was).
    #[serde(default)]
    pub organism: Option<u64>,
    /// Where that is on its holder, which takes it along: from its center, turned with it.
    #[serde(default)]
    pub spot: Option<Vec2>,
}

impl Grasp {
    /// Note that a body is held this tick.
    pub fn hold(&mut self, pos: Vec2, radius: f32, tick: u64, organism: Option<u64>, spot: Vec2) {
        if self.tick + 1 < tick || self.organism != organism {
            self.since = tick;
        }
        self.pos = pos;
        self.radius = radius;
        self.tick = tick;
        self.organism = organism;
        self.spot = Some(spot);
    }

    /// Whether it held something last tick (and so keeps hold of it if it can).
    pub fn holding(&self, tick: u64) -> bool {
        self.tick > 0 && self.tick + 1 >= tick
    }
}

/// The part of an [`Organism`] only needed now and then: at births and deaths, for drawing and
/// for the inspector. Saved as if it were part of the organism.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Details {
    pub parent: u64,
    /// The parent that only gave genes, if it had two (0 if it was budded alone).
    #[serde(default)]
    pub other_parent: u64,
    pub generation: u32,
    pub genome: Genome,
    /// Genes that differ from the parent's (bit i = gene i).
    #[serde(with = "crate::genome::gene_mask_serde")]
    pub mutations: GeneMask,
    /// The size of each of its parts just now, if modifiers change them (see `remodel.rs`);
    /// otherwise they're as its genome says.
    #[serde(default)]
    pub part_sizes: Option<PartSizes>,
    /// Tick this organism was last bitten, and where on its body (an angle from its heading).
    #[serde(default)]
    pub hurt_tick: u64,
    #[serde(default)]
    pub hurt_dir: f32,
    /// The tear bites leave there, for the viewer: how far open it is (0-1; it closes again once
    /// left alone), and the tick it was made.
    #[serde(default)]
    pub tear: f32,
    #[serde(default)]
    pub torn_tick: u64,
    pub born: u64,
    /// Where it budded off its parent: offset from the parent's center at birth (zero for
    /// founders). Used for the budding animation.
    #[serde(default)]
    pub bud_offset: Vec2,
    /// Tick it last budded off offspring, and how much it shrank doing so (radius before ÷
    /// after). Used for the budding animation.
    #[serde(default)]
    pub budded_tick: u64,
    #[serde(default)]
    pub bud_scale: f32,
    pub offspring: u32,
    pub kills: u32,
    /// Living inside a host: the tick it was swallowed into it (0 if it got there another way,
    /// or lives free).
    #[serde(default)]
    pub inside_since: u64,
    /// Living inside a host: how long lack of room has kept it from growing, × the time it puts
    /// up with that (`symbiosis.burst_delay`). At 1 it bursts out.
    #[serde(default)]
    pub cramped: f32,
    /// How its chase after something close by is going.
    #[serde(default)]
    pub chase: Chase,
    /// Tick a tentacle last had hold of it, loose: its holdfast can't grip for a while after.
    #[serde(default)]
    pub plucked_tick: u64,
    /// Living inside a host: the energy it gives the host per second (less what it takes).
    #[serde(default)]
    pub host_flow: f32,
    /// Living inside a host: the nutrients it gives the host per second, of those it fixes
    /// (less what it draws from the host's store).
    #[serde(default)]
    pub host_nutrient_flow: f32,
}

/// A creature after food it can't get to its mouth (it's inside the circle it turns in, or beside
/// its long body) gives up after a while, and leaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chase {
    /// Seconds it has been right by what it's after without getting a bite.
    pub spent: f32,
    /// It's leaving until this tick: it swims straight on, after only what's ahead of it.
    pub leave_until: u64,
}

impl std::ops::Deref for Organism {
    type Target = Details;

    #[inline]
    fn deref(&self) -> &Details {
        &self.details
    }
}

impl std::ops::DerefMut for Organism {
    #[inline]
    fn deref_mut(&mut self) -> &mut Details {
        &mut self.details
    }
}

/// The simulation goes through all of these many times a tick, and together they're much bigger
/// than the CPU's cache, so every byte here slows it down. What isn't read for most organisms
/// every tick belongs in [`Details`] (or [`crate::traits::TraitDetails`]).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Organism {
    /// What's rarely needed, kept out of the way (see [`Details`]). Its fields read as if they
    /// were the organism's own: `o.genome`, `o.kills`.
    #[serde(flatten)]
    pub details: Box<Details>,
    pub id: u64,
    pub species: u32,
    /// Decoded from the genome; not saved (re-decoded on load).
    #[serde(skip)]
    pub traits: Traits,

    pub pos: Vec2,
    /// Position at the start of the tick (for render interpolation).
    pub prev_pos: Vec2,
    pub vel: Vec2,
    pub heading: f32,
    /// What it weighs. Less than `frame` when it has been bitten or has starved.
    pub mass: f32,
    /// What a healthy body its size weighs (radius²). It doesn't shrink as the organism wastes
    /// away, except that what it had grown beyond its adult size, for its young, is lost first.
    #[serde(default)]
    pub frame: f32,
    pub radius: f32,
    pub energy: f32,
    pub hp: f32,
    /// Stored nutrients (needed to build body mass).
    #[serde(default)]
    pub nutrients: f32,
    /// Held in place by a holdfast.
    #[serde(default)]
    pub anchored: bool,
    /// The bigger organism its holdfast is latched onto, if any (it's `anchored` too).
    #[serde(default)]
    pub latch: Option<Latch>,
    /// Touching rock or the seafloor (only tracked for organisms with legs or holdfasts).
    #[serde(default)]
    pub touching: bool,
    /// What the bodies in its way take off its velocity (units/s).
    #[serde(default)]
    pub held: Vec2,
    /// How hard it's squeezed by those around it (units/s), built up while they overlap.
    #[serde(default)]
    pub pressure: f32,
    /// How it moved last tick (units/s), other than being pushed out of others.
    #[serde(default)]
    pub moved: Vec2,
    /// How far the bodies overlapping it push it each tick (kept while it isn't looking).
    #[serde(default)]
    pub push: Vec2,
    /// Several others are right by it (then there's no Brownian jitter).
    #[serde(default)]
    pub in_crowd: bool,
    /// Sim seconds.
    pub age: f32,
    pub repro_cooldown: f32,
    /// Whether it breeds alone this time: 0 until it's ready and has made up its mind, then the
    /// tick it gives up looking for a mate (at once, if it won't look for one).
    #[serde(default)]
    pub mate_until: u64,
    /// Where in the list the partner beside it is, if it found one this tick.
    #[serde(skip)]
    pub mate: Option<u32>,
    pub rng: Rng,
    /// Has reached adult size (once is for good).
    #[serde(default)]
    pub grown: bool,

    pub activity: Activity,
    /// Last steering decision (reused between decision ticks).
    #[serde(default)]
    pub steer_heading: f32,
    #[serde(default)]
    pub steer_throttle: f32,
    /// Tick this organism last ate (for the feeding animation).
    #[serde(default)]
    pub ate_tick: u64,
    /// What each tentacle is holding, by grasp (`traits.grasps`), for drawing them wrapped
    /// around it. Empty until a tentacle first grabs something.
    #[serde(default)]
    pub grasps: Vec<Grasp>,
    /// Last-tick diagnostics (energy/s), for the inspector.
    pub gain_rate: f32,
    pub cost_rate: f32,
    pub temperature: f32,
    /// Its latest exchange with the water, over `update_secs`.
    #[serde(skip)]
    pub chem: Chem,
    /// The water current where it is, refreshed every few ticks (it changes slowly).
    #[serde(default)]
    pub water: Vec2,
    pub dead: Option<DeathCause>,
    /// What lives inside it (`symbiosis.rs`): whole organisms, carried along, that live on the
    /// light and water where it is and on its stores.
    #[serde(default)]
    pub inclusions: Vec<Organism>,
    /// Swallowed whole this tick: by the organism at this index, and whether it survived
    /// (to live inside it) or was digested.
    #[serde(skip)]
    pub swallowed: Option<(u32, bool)>,
}

impl Organism {
    /// A new organism of `mass` with `energy` reserves.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u64,
        parent: u64,
        species: u32,
        generation: u32,
        genome: Genome,
        mutations: GeneMask,
        config: &Config,
        pos: Vec2,
        mass: f32,
        energy: f32,
        rng: Rng,
        tick: u64,
    ) -> Self {
        let mut traits = Traits::decode(&genome, config);
        // (Halves of a cell that split in two are as big as adults get.)
        let grown = mass >= traits.adult_mass * GROWN;
        let part_sizes =
            traits.remodels.then(|| remodel::at_birth(&genome, &traits.modifiers, grown));
        if part_sizes.is_some() {
            traits = Traits::decode_body(&genome, part_sizes.as_ref(), config);
        }
        let mut o = Self {
            details: Box::new(Details {
                parent,
                other_parent: 0,
                generation,
                genome,
                mutations,
                part_sizes,
                hurt_tick: 0,
                hurt_dir: 0.0,
                tear: 0.0,
                torn_tick: 0,
                born: tick,
                bud_offset: Vec2::ZERO,
                budded_tick: 0,
                bud_scale: 1.0,
                offspring: 0,
                kills: 0,
                inside_since: 0,
                cramped: 0.0,
                chase: Chase::default(),
                plucked_tick: 0,
                host_flow: 0.0,
                host_nutrient_flow: 0.0,
            }),
            id,
            species,
            traits,
            pos,
            prev_pos: pos,
            vel: Vec2::ZERO,
            heading: 0.0,
            mass,
            frame: mass,
            radius: mass.sqrt(),
            energy: 0.0,
            hp: 0.0,
            nutrients: 0.0,
            anchored: false,
            latch: None,
            touching: false,
            held: Vec2::ZERO,
            moved: Vec2::ZERO,
            pressure: 0.0,
            push: Vec2::ZERO,
            in_crowd: false,
            age: 0.0,
            repro_cooldown: 0.0,
            mate_until: 0,
            mate: None,
            rng,
            grown,
            activity: Activity::Drifting,
            steer_heading: 0.0,
            steer_throttle: 0.0,
            ate_tick: 0,
            grasps: Vec::new(),
            gain_rate: 0.0,
            cost_rate: 0.0,
            temperature: 0.0,
            chem: Chem::default(),
            water: Vec2::ZERO,
            dead: None,
            inclusions: Vec::new(),
            swallowed: None,
        };
        o.heading = o.rng.angle();
        o.steer_heading = o.heading;
        o.energy = energy.min(o.max_energy());
        o.hp = o.max_hp();
        o.nutrients = 0.5 * o.max_nutrients(config);
        o
    }

    /// Work out its traits afresh, from its genome and the parts it has just now.
    pub fn decode_traits(&mut self, config: &Config) {
        self.traits = Traits::decode_body(&self.genome, self.part_sizes.as_ref(), config);
    }

    /// Give its parts these sizes.
    pub fn set_part_sizes(&mut self, sizes: PartSizes, config: &Config) {
        self.part_sizes = Some(sizes);
        self.decode_traits(config);
    }

    #[inline]
    pub fn max_nutrients(&self, config: &Config) -> f32 {
        self.mass * config.chemistry.nutrient_store
    }

    /// Nutrients locked in the body and its store (released when it dies or is eaten).
    pub fn body_nutrients(&self, config: &Config) -> f32 {
        self.mass * config.chemistry.nutrient_per_mass + self.nutrients.max(0.0)
    }

    /// The most energy it can store: by the size of its body, not counting what it has grown for
    /// its young. So neither giving birth nor wasting away changes how full a given amount is.
    #[inline]
    pub fn max_energy(&self) -> f32 {
        self.frame.min(self.traits.adult_mass) * self.traits.reserve_factor
    }

    #[inline]
    pub fn max_hp(&self) -> f32 {
        self.mass * self.traits.hp_factor
    }

    /// Whether it has grown as big as it gets, carrying all its young.
    #[inline]
    pub fn is_full_term(&self) -> bool {
        self.mass >= self.traits.full_mass * GROWN
    }

    /// Whether its body is as big as an adult's, or bigger.
    #[inline]
    pub fn is_adult_size(&self) -> bool {
        self.mass >= self.traits.adult_mass * GROWN
    }

    /// How far along it is growing its young, 0 (a bare adult, or a juvenile) .. 1 (full term).
    pub fn gestation(&self) -> f32 {
        let t = &self.traits;
        if !self.grown {
            return 0.0;
        }
        ((self.mass - t.adult_mass) / (t.full_mass - t.adult_mass).max(1e-6)).clamp(0.0, 1.0)
    }

    /// Its weight as a fraction of a healthy body's its size: 1 unless it has lost mass.
    #[inline]
    pub fn condition(&self) -> f32 {
        (self.mass / self.frame.max(1e-6)).min(1.0)
    }

    pub fn is_emaciated(&self) -> bool {
        self.condition() < EMACIATED
    }

    pub fn stage(&self) -> Stage {
        if !self.grown {
            Stage::Juvenile
        } else if self.gestation() > 0.02 {
            Stage::Reproductive
        } else {
            Stage::Adult
        }
    }

    #[inline]
    pub fn alive(&self) -> bool {
        self.dead.is_none()
    }

    /// Energy value of the whole body when eaten or decomposed.
    pub fn body_value(&self, config: &Config) -> f32 {
        self.mass * config.metabolism.body_energy + self.energy.max(0.0)
    }

    #[inline]
    pub fn set_mass(&mut self, mass: f32) {
        self.mass = mass.max(1e-4);
        self.frame = self.mass.max(self.frame.min(self.traits.adult_mass));
        self.radius = self.frame.sqrt();
    }
}

/// Held onto the outside of a bigger organism by a holdfast, carried along with it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Latch {
    /// The organism it's on, and where that is in the world's list now (checked every tick).
    pub host: u64,
    #[serde(skip)]
    pub index: u32,
    /// Where on the host's outline: an angle around its body, stretched to a circle.
    pub at: f32,
    /// Its center (host radii from the host's center) and heading, in the host's frame. They
    /// ease to rest against the outline with the holdfast on it.
    pub offset: Vec2,
    pub turn: f32,
}

/// A dead body: sinks, can be eaten on contact, and decays into detritus.
/// It keeps the look of the organism it was (drawn burst open and grey).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Carcass {
    pub pos: Vec2,
    /// Where it was a tick ago, for drawing it gliding between ticks (set again on loading).
    #[serde(skip)]
    pub prev_pos: Vec2,
    pub vel: Vec2,
    /// Remaining energy.
    pub energy: f32,
    /// Size of the body when it died (constant; eating takes bites out of it).
    pub radius: f32,
    pub color: [f32; 3],
    pub species: u32,
    #[serde(default)]
    pub initial_energy: f32,
    /// Nutrients still in the body (released as it rots or is eaten).
    #[serde(default)]
    pub nutrients: f32,
    #[serde(default)]
    pub heading: f32,
    /// The dead organism's genome (its body plan, for drawing) and an id-derived seed.
    #[serde(default)]
    pub genome: Genome,
    #[serde(default)]
    pub part_sizes: Option<PartSizes>,
    #[serde(default)]
    pub seed: f32,
    /// Tick it was last eaten from, and on which side (an angle from its heading).
    #[serde(default)]
    pub hurt_tick: u64,
    #[serde(default)]
    pub hurt_dir: f32,
    /// Tick the organism died (for the dying animation).
    #[serde(default)]
    pub died_tick: u64,
}

impl Carcass {
    /// Once this fraction has been eaten or has decayed, what's left becomes marine snow.
    pub const GONE: f32 = 0.92;

    /// Fraction already eaten or decayed (0 = fresh).
    pub fn consumed(&self) -> f32 {
        if self.initial_energy <= 0.0 {
            0.0
        } else {
            (1.0 - self.energy / self.initial_energy).clamp(0.0, 1.0)
        }
    }
}
