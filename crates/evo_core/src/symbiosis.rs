//! Endosymbiosis: organisms living inside others (docs/DESIGN.md §5, "Symbiosis").
//!
//! Something swallowed whole that resists digestion (gene S0) can survive to live inside its
//! hunter as an *inclusion*: a whole organism carried in the host's `inclusions`, out of the
//! world's list. Inside, it lives on the light that gets through the host's body, the minerals
//! in the water around it, the nitrogen it fixes, and whatever it draws from the host's stores
//! (S2, Take, for energy; nutrients as it needs them); it gives the host part of what it makes
//! and fixes (S1, Share). The host may digest it (S3). It leaves in one of three ways:
//!
//! - **Handed down:** when the host buds, its inclusions are shared out between it and its
//!   offspring. A lineage passed down this way does well when its host does.
//! - **Bursting out:** an inclusion ready to divide in a host with no room bursts out as
//!   free-living offspring, wounding the host. One with no room left to grow bursts out itself.
//! - **Escaping:** when the host dies, they get out into the water; if the host was swallowed
//!   whole, each tries to survive inside the new hunter instead.
//!
//! Inclusions keep their species, count toward its population and breed by the usual rules,
//! so the family tree and the species list include them.

use std::collections::BTreeMap;

use glam::Vec2;

use crate::World;
use crate::config::Config;
use crate::environment::Environment;
use crate::organism::{Activity, DeathCause, Organism};
use crate::parts::BodyShape;
use crate::stats::EventKind;
use crate::world::{Budding, Fx, FxBurst, FxKind, MAX_FX, bud, grow, ready_to_bud, regenerate, starve};

/// Chance that `prey`, swallowed whole by `hunter`, survives to live inside it: its resistance
/// against the hunter's digestion, if the hunter has room for it. Never inside its own species:
/// cannibals digest what they swallow.
pub fn survival(prey: &Organism, hunter: &Organism, config: &Config) -> f32 {
    let resist = prey.traits.resist_digestion;
    if resist <= 0.0 || prey.species == hunter.species || !has_room(hunter, prey, config) {
        return 0.0;
    }
    config.symbiosis.survival * resist * (1.0 - hunter.traits.digest)
}

/// Whether `host` has room for `inc` as another inclusion: it's small enough to live inside it,
/// and there's space left.
pub fn has_room(host: &Organism, inc: &Organism, config: &Config) -> bool {
    let sc = &config.symbiosis;
    !too_big(host, inc, config)
        && host.inclusions.len() < sc.max_inclusions
        && carried(host) + inc.mass <= sc.room * host.mass
}

/// Whether `inc` is too big to live inside `host` at all.
pub fn too_big(host: &Organism, inc: &Organism, config: &Config) -> bool {
    inc.mass > max_mass(host, inc, config)
}

/// The most `inc` may weigh inside `host`: its body is at most `symbiosis.max_radius` × as long
/// as the host's is wide, so that a long one, or one in a thin host, doesn't stick out. (Bodies
/// only, without their parts.)
pub fn max_mass(host: &Organism, inc: &Organism, config: &Config) -> f32 {
    let width = shape_of(host).half_width * host.radius;
    (config.symbiosis.max_radius * width / shape_of(inc).half_length).powi(2)
}

/// Whether an inclusion has had no room to grow for so long that it's bursting out.
pub fn outgrown(inc: &Organism) -> bool {
    inc.dead.is_none() && inc.cramped >= 1.0
}

/// The mass of everything a host carries.
pub fn carried(host: &Organism) -> f32 {
    host.inclusions.iter().map(|i| i.mass).sum()
}

/// Where the `index`th inclusion rests inside a host facing `heading`, as an offset from the
/// host's center: partway out toward its wall (whatever its `shape`), each at its own angle,
/// none in front (where the mouth is). The viewer draws it here, and a swallowing ends here.
pub fn rest_offset(index: usize, heading: f32, host_radius: f32, shape: &BodyShape) -> Vec2 {
    const ANGLES: [f32; 6] = [140.0, 220.0, 80.0, 280.0, 180.0, 110.0];
    let angle = match ANGLES.get(index) {
        Some(a) => a.to_radians(),
        None => std::f32::consts::PI * (0.4 + 1.2 * ((index as f32 * 0.618_034).fract())),
    };
    let x = 0.42 * angle.cos() * shape.half_length;
    let y = 0.42 * angle.sin() * shape.width_at(x);
    Vec2::from_angle(heading).rotate(Vec2::new(x, y)) * host_radius
}

/// Where the `k`th thing living inside a host is drawn (offset from the host's center), and its
/// radius: as big as it is, unless it would poke out through the host's wall.
pub fn guest_place(
    k: usize,
    heading: f32,
    radius: f32,
    host: &BodyShape,
    guest_radius: f32,
    guest: &BodyShape,
) -> (Vec2, f32) {
    let at = rest_offset(k, 0.0, 1.0, host);
    let wall = host.width_at(at.x) * (1.0 - (at.x / host.half_length).powi(2)).max(0.0).sqrt();
    let room = (wall - at.y.abs()) / (1.2 * guest.half_length);
    (
        Vec2::from_angle(heading).rotate(at) * radius,
        guest_radius.min(room.min(0.4) * radius),
    )
}

/// The body shape of a living organism.
fn shape_of(o: &Organism) -> BodyShape {
    BodyShape::new(o.traits.elongation, o.traits.segments)
}

/// How many of a species have to be harming their hosts at once for it to count as a parasite.
const PARASITES: u32 = 5;

/// How much an inclusion is helping (+) or harming (−) its host right now, from −1 to 1: what it
/// gives less what it takes (energy, and nutrients at what they cost to build with), as a share
/// of the host's basal upkeep. A tenth of the host's upkeep either way is as strong as it gets.
/// The viewer shows it around the inclusion.
pub fn effect(host: &Organism, inc: &Organism, config: &Config) -> f32 {
    let met = &config.metabolism;
    let basal = met.basal * host.mass.powf(met.size_scaling) * host.traits.upkeep;
    let flow = inc.host_flow + inc.host_nutrient_flow * met.build_cost;
    (flow / (0.1 * basal).max(1e-9)).clamp(-1.0, 1.0)
}

/// An organism's look seed (0..1), from its id: the same one the viewer uses.
pub fn seed(id: u64) -> f32 {
    ((id.wrapping_mul(2_654_435_761) >> 8) % 1000) as f32 / 1000.0
}

/// One tick of the inclusions' lives inside `host` (called from its `act`, after its own).
pub(crate) fn carry(host: &mut Organism, cfg: &Config, env: &Environment, tick: u64) {
    let mut inclusions = std::mem::take(&mut host.inclusions);
    let mut room = cfg.symbiosis.room * host.mass - carried_of(&inclusions);
    let shape = shape_of(host);
    for (k, inc) in inclusions.iter_mut().enumerate() {
        inc.prev_pos = inc.pos;
        inc.pos = host.pos + rest_offset(k, host.heading, host.radius, &shape);
        if inc.dead.is_some() {
            continue;
        }
        let before = inc.mass;
        let grow_room = room.min(max_mass(host, inc, cfg) - inc.mass).max(0.0);
        live_inside(host, inc, cfg, env, grow_room);
        // It would grow on, but there's no room left for it.
        let left = grow_room - (inc.mass - before);
        let stuck = inc.mass < inc.traits.full_mass
            && left < 1e-3 * inc.mass
            && inc.energy > cfg.metabolism.growth_buffer * inc.max_energy()
            && inc.nutrients > 0.0;
        let step = cfg.time.dt / cfg.symbiosis.burst_delay.max(1e-3);
        inc.cramped = (inc.cramped + if stuck { step } else { -step }).clamp(0.0, 1.0);
        crate::world::remodel_in_turn(inc, false, cfg, env, tick);
        room -= inc.mass - before;
    }
    host.inclusions = inclusions;
}

fn carried_of(inclusions: &[Organism]) -> f32 {
    inclusions.iter().map(|i| i.mass).sum()
}

/// One tick of one inclusion: it may be digested; it makes what it can from the light and the
/// water and fixes nitrogen, gives the host its share of both, draws on the host's stores, pays
/// its upkeep, heals and grows (by at most `room` mass), and ages.
fn live_inside(host: &mut Organism, inc: &mut Organism, cfg: &Config, env: &Environment, room: f32) {
    let dt = cfg.time.dt;
    let met = &cfg.metabolism;
    let cc = &cfg.chemistry;
    let sc = &cfg.symbiosis;
    let t = &inc.traits;

    inc.age += dt;
    inc.repro_cooldown -= dt;
    inc.activity = Activity::Inside;
    inc.vel = host.vel;
    inc.temperature = host.temperature;
    inc.anchored = false;
    inc.latch = None;
    inc.touching = false;

    // Digested by its host.
    let digest = sc.digest_rate * host.traits.digest * (1.0 - t.resist_digestion);
    if digest > 0.0 && host.rng.chance(digest * dt) {
        inc.dead = Some(DeathCause::Eaten);
        return;
    }

    let scaled_mass = inc.mass.powf(met.size_scaling);
    let stress = ((host.temperature - t.temp_pref) / t.temp_tol).powi(2);
    let basal = met.basal * scaled_mass * t.upkeep * (1.0 + met.temp_stress_cost * stress.min(4.0));

    // What it makes (energy/s): photosynthesis by the light that gets through the host's body,
    // chemosynthesis from the minerals in the water around it. Its exchange with the water
    // goes through the host's.
    let idx = env.oxygen.water_index_at(host.pos);
    let mut made = 0.0;
    if t.pigment > 0.0 {
        let light = &env.light;
        let mut absorbed = 0.0;
        light.for_each_covered(host.prev_pos, inc.radius * t.light_span, |i, w| {
            absorbed += light.share[i] * w
        });
        let raw =
            absorbed * t.pigment * cfg.light.photo_yield * (1.0 - host.traits.absorptance);
        let co2 = env.co2.data[idx];
        let k = cc.co2_half;
        let oxygenic = raw * t.oxygenic * (co2 * (1.0 + k) / (co2 + k)).max(0.0);
        let minerals = env.minerals.data[idx].max(0.0);
        let sulfur = raw * (1.0 - t.oxygenic) * minerals / (minerals + cc.sulfur_half);
        made += oxygenic + sulfur;
        host.chem.oxygen += oxygenic * cc.oxygen_per_energy * dt;
        host.chem.co2 -= oxygenic * cc.co2_per_energy * dt;
        host.chem.minerals -= sulfur * cc.sulfur_minerals * dt;
    }
    if t.chemo > 0.0 {
        let fc = &cfg.feeding;
        let m_area = env.minerals.cell_area();
        let taken = (fc.chemo_rate * t.chemo * inc.radius * dt).clamp(0.0, m_area)
            * env.minerals.data[idx].max(0.0);
        made += taken * fc.chemo_yield / dt;
        host.chem.minerals -= taken;
    }

    // Its share to the host, and what it draws from the host's stores.
    let give = t.share * made;
    host.energy += give * dt;
    host.gain_rate += give;
    let draw = (t.take * sc.take_rate * met.basal * scaled_mass * dt).min(host.energy.max(0.0));
    host.energy -= draw;
    host.cost_rate += draw / dt;
    inc.details.host_flow = give - draw / dt;
    inc.energy += (made - give - basal) * dt + draw;
    inc.gain_rate = made - give + draw / dt;
    inc.cost_rate = basal;

    // Nitrogen fixation (hampered by oxygen in the water), as living free; the host gets its
    // share. It fixes only what it and its host have room to store.
    let room_own = (inc.max_nutrients(cfg) - inc.nutrients).max(0.0);
    let mut given = 0.0;
    if t.fixation > 0.0 {
        let oxygen = env.oxygen.data[idx];
        let inhibition = 1.0 - 0.6 * oxygen.min(1.0);
        let keep = 1.0 - t.share;
        let mut fixed = cc.fixation_rate * t.fixation * inc.mass * inhibition * dt;
        if keep > 0.0 {
            fixed = fixed.min(room_own / keep);
        }
        if t.share > 0.0 {
            let room_host = (host.max_nutrients(cfg) - host.nutrients).max(0.0);
            fixed = fixed.min(room_host / t.share);
        }
        given = fixed * t.share;
        inc.nutrients += fixed - given;
        host.nutrients += given;
        let cost = fixed * cc.fixation_cost;
        inc.energy -= cost;
        inc.cost_rate += cost / dt;
    }
    // Whatever it still lacks comes from the host's store.
    let want = (inc.max_nutrients(cfg) - inc.nutrients).max(0.0);
    let drawn = (sc.nutrient_rate * inc.mass * dt).min(want).min(host.nutrients.max(0.0));
    host.nutrients -= drawn;
    inc.nutrients += drawn;
    inc.details.host_nutrient_flow = (given - drawn) / dt;

    let max_hp = inc.max_hp();
    let mut temperature_damage = 0.0;
    if stress > 1.0 {
        temperature_damage = met.temp_damage * (stress - 1.0).min(10.0) * max_hp * dt;
    }
    let starvation = starve(inc, cfg);
    inc.hp -= temperature_damage + starvation;
    regenerate(inc, cfg, dt);
    grow(inc, cfg, dt, room);
    inc.energy = inc.energy.min(inc.max_energy());
    inc.hp = inc.hp.min(inc.max_hp());
    // (What it can't store, from the body it burns when starving, goes to its host.)
    let excess = (inc.nutrients - inc.max_nutrients(cfg)).max(0.0);
    inc.nutrients -= excess;
    host.nutrients += excess;

    if inc.age > inc.traits.lifespan && inc.rng.chance(met.old_age_death_rate * dt) {
        inc.dead = Some(DeathCause::OldAge);
    } else if inc.hp <= 0.0 {
        inc.dead = Some(if temperature_damage > starvation {
            DeathCause::Temperature
        } else {
            DeathCause::Starvation
        });
    }
}

/// Make `o` an inclusion of `host`, got in at `tick` by being swallowed (the viewer shows the
/// swallowing first), or 0 when it got in another way.
fn take_in(o: &mut Organism, host: &Organism, tick: u64) {
    o.swallowed = None;
    o.inside_since = tick;
    o.cramped = 0.0;
    o.activity = Activity::Inside;
    o.grasps.clear();
    o.bud_offset = Vec2::ZERO;
    o.pos = host.pos
        + rest_offset(host.inclusions.len(), host.heading, host.radius, &shape_of(host));
    o.prev_pos = o.pos;
    o.vel = host.vel;
}

/// Let `o` out of its host into the water at `pos`, living free again.
fn let_out(o: &mut Organism, pos: Vec2, vel: Vec2) {
    o.inside_since = 0;
    o.cramped = 0.0;
    o.swallowed = None;
    o.activity = Activity::Drifting;
    o.host_flow = 0.0;
    o.host_nutrient_flow = 0.0;
    o.pos = pos;
    o.prev_pos = pos;
    o.vel = vel;
    o.bud_offset = Vec2::ZERO;
}

/// A host buds: each of its inclusions goes with one of the `children`, or stays, at random
/// (so each body, parent and children alike, is as likely to get it). One that's too big for
/// the offspring it would go with (or finds it full) stays. Returns how many went.
pub(crate) fn hand_down(parent: &mut Organism, children: &mut [Organism], config: &Config) -> u64 {
    let mut went = 0;
    if parent.inclusions.is_empty() {
        return went;
    }
    let n = children.len();
    let mut k = 0;
    while k < parent.inclusions.len() {
        let pick = (parent.rng.f32() * (n + 1) as f32) as usize;
        // (The dead stay, for the parent to absorb.)
        if pick < n
            && parent.inclusions[k].dead.is_none()
            && has_room(&children[pick], &parent.inclusions[k], config)
        {
            let mut inc = parent.inclusions.swap_remove(k);
            let child = &mut children[pick];
            take_in(&mut inc, child, 0);
            child.inclusions.push(inc);
            went += 1;
        } else {
            k += 1;
        }
    }
    went
}

impl World {
    /// Inclusions ready to divide do so: inside the host while it has room, else bursting out
    /// of it as free-living offspring. One that has outgrown its room bursts out itself.
    /// `hosts` are those with something ready to do either; returns those it killed.
    pub(crate) fn breed_inclusions(&mut self, hosts: &[u32]) -> Vec<u32> {
        let mut killed = Vec::new();
        let tick = self.tick;
        let max_population = self.config.population.max_population as usize;
        let mut freed: Vec<Organism> = Vec::new();
        let mut breeding: Vec<(u32, u32)> = Vec::new();
        for &h in hosts {
            let h = h as usize;
            let mut k = 0;
            while k < self.organisms[h].inclusions.len() {
                let mut budding = Budding {
                    config: &self.config,
                    species: &mut self.species,
                    stats: &mut self.stats,
                    env: &mut self.env,
                    terrain: &self.terrain,
                    next_id: &mut self.next_id,
                    tick,
                };
                let host = &mut self.organisms[h];
                let inc = &host.inclusions[k];
                if !ready_to_bud(inc) {
                    let biggest = |i: &Organism| !outgrown(i) || i.mass <= inc.mass;
                    if host.dead.is_none() && outgrown(inc) && host.inclusions.iter().all(biggest) {
                        let inc = host.inclusions.swap_remove(k);
                        // (The others have more room now.)
                        for other in &mut host.inclusions {
                            other.cramped = 0.0;
                        }
                        self.stats.symbiosis.burst_out += 1;
                        self.burst_out(h, k, vec![inc], &mut freed, &mut killed);
                    } else {
                        k += 1;
                    }
                    continue;
                }
                let sc = &budding.config.symbiosis;
                let child_mass = inc.traits.child_mass;
                let slots = sc.max_inclusions.saturating_sub(host.inclusions.len());
                let by_mass = ((sc.room * host.mass - carried(host)) / child_mass).max(0.0) as usize;
                let fits = slots.min(by_mass) as u32;
                let brood = inc.traits.brood;
                let mut inc = host.inclusions.swap_remove(k);
                if fits > 0 {
                    let children = bud(&mut inc, brood.min(fits), None, &mut budding);
                    if !children.is_empty() {
                        breeding.push((inc.species, host.species));
                    }
                    budding.stats.symbiosis.born_inside += children.len() as u64;
                    for mut child in children {
                        take_in(&mut child, host, 0);
                        host.inclusions.push(child);
                    }
                } else if self.organisms.len() + freed.len() < max_population {
                    // No room: the offspring burst out through the wall nearest their parent,
                    // side by side, wounding the host.
                    let children = bud(&mut inc, brood, None, &mut budding);
                    budding.stats.symbiosis.burst_out += children.len() as u64;
                    self.burst_out(h, k, children, &mut freed, &mut killed);
                }
                // Back where it was (after any newborns): every inclusion is visited once.
                let host = &mut self.organisms[h];
                let last = host.inclusions.len();
                host.inclusions.push(inc);
                host.inclusions.swap(k, last);
                k += 1;
            }
        }
        self.organisms.extend(freed);
        for (inside, host) in breeding {
            self.note_symbiont(inside, host);
        }
        killed
    }

    /// `out` burst out of the host at `h` through the wall nearest where its `k`th inclusion
    /// rests, side by side, wounding it. They're added to `freed`, and the host to `killed` if
    /// it dies of it.
    fn burst_out(
        &mut self,
        h: usize,
        k: usize,
        out: Vec<Organism>,
        freed: &mut Vec<Organism>,
        killed: &mut Vec<u32>,
    ) {
        let mass: f32 = out.iter().map(|c| c.mass).sum();
        let host = &mut self.organisms[h];
        let out_at = rest_offset(k, host.heading, host.radius, &shape_of(host)).to_angle();
        for (n, mut child) in out.into_iter().enumerate() {
            // The first straight out, the rest to either side of it in turn.
            let apart = (2.0 * child.radius + 0.5) / (host.radius + child.radius);
            let side = if n % 2 == 1 { 1.0 } else { -1.0 };
            let angle = out_at + side * n.div_ceil(2) as f32 * apart;
            let dir = Vec2::from_angle(angle);
            let pos = host.pos + dir * (host.radius + child.radius + 0.5);
            let pos = if self.terrain.is_free(pos, child.radius) {
                pos
            } else {
                host.pos
            };
            let vel = host.vel + dir * 2.0;
            let_out(&mut child, pos, vel);
            if self.fx.len() < MAX_FX {
                self.fx.push(Fx {
                    kind: FxKind::Burst,
                    pos: host.pos,
                    radius: host.radius,
                    color: host.traits.color,
                    tick: self.tick,
                    body: None,
                    burst: Some(FxBurst {
                        host: host.id,
                        child: child.id,
                        heading: host.heading,
                        exit: angle - host.heading,
                        first: n == 0,
                    }),
                });
            }
            freed.push(child);
        }
        if mass > 0.0 {
            let damage = self.config.symbiosis.burst_damage * mass / host.mass;
            host.hp -= damage * host.max_hp();
            if host.hp <= 0.0 && host.dead.is_none() {
                host.dead = Some(DeathCause::Disease);
                killed.push(h as u32);
            }
        }
    }

    /// Mark the named species that have become parasites: several of their members live inside
    /// hosts right now, and at least half of those are out to take more than they give and
    /// clearly cost the host.
    pub fn note_parasites(&mut self) {
        // Of each named species: how many live inside hosts, and how many of them harm those.
        let mut guests: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
        for host in &self.organisms {
            for inc in &host.inclusions {
                let Some(id) = self.species.established_ancestor(inc.species) else {
                    continue;
                };
                let (all, harming) = guests.entry(id).or_default();
                *all += 1;
                if inc.traits.take > inc.traits.share && effect(host, inc, &self.config) <= -0.25 {
                    *harming += 1;
                }
            }
        }
        for (id, (all, harming)) in guests {
            if harming >= PARASITES
                && 2 * harming >= all
                && let Some(s) = self.species.species.get_mut(&id)
            {
                s.parasite = true;
            }
        }
    }

    /// The first time a named species breeds inside a host, say so.
    fn note_symbiont(&mut self, inside: u32, host: u32) {
        let (Some(a), Some(b)) = (
            self.species.established_ancestor(inside),
            self.species.established_ancestor(host),
        ) else {
            return;
        };
        let Some(s) = self.species.species.get_mut(&a) else {
            return;
        };
        if s.symbiont {
            return;
        }
        s.symbiont = true;
        let text = format!(
            "Symbiosis: {} now lives and breeds inside {}.",
            self.species.full_name(a),
            self.species.full_name(b)
        );
        self.log(EventKind::Species, text, None, Some(a));
    }

    /// Part of `remove_dead`, before the dead are taken out. Inclusions that died inside their
    /// hosts are absorbed by them; the swallowed that survived move into their hunters; and
    /// the dead let out what they carried, or hand it on to whatever swallowed them (a
    /// catastrophe kills it with them). Returns
    /// those let out into the water, to add once the dead are gone.
    pub(crate) fn settle_inclusions(
        &mut self,
        dead: &mut Vec<u32>,
        absorbing: &[u32],
    ) -> Vec<Organism> {
        let tick = self.tick;
        let mut freed = Vec::new();
        self.absorb_dead_inclusions(absorbing);
        if dead.is_empty() {
            return freed;
        }
        // The swallowed that survived go into their hunters (if those are alive with room),
        // with whatever they carried. If not, they got away.
        for &i in dead.iter() {
            let i = i as usize;
            let Some((h, true)) = self.organisms[i].swallowed else {
                continue;
            };
            let h = h as usize;
            let fits = h < self.organisms.len()
                && h != i
                && self.organisms[h].dead.is_none()
                && has_room(&self.organisms[h], &self.organisms[i], &self.config);
            if !fits {
                let o = &mut self.organisms[i];
                o.dead = None;
                o.swallowed = None;
                continue;
            }
            let mut o = self.organisms[i].clone();
            o.dead = None;
            let carried = std::mem::take(&mut o.inclusions);
            self.organisms[i].inclusions.clear();
            let host = &mut self.organisms[h];
            take_in(&mut o, host, tick);
            host.inclusions.push(o);
            self.stats.symbiosis.survived += 1;
            for mut c in carried {
                if has_room(host, &c, &self.config) {
                    take_in(&mut c, host, tick);
                    host.inclusions.push(c);
                } else {
                    let (pos, vel) = (host.pos, host.vel);
                    let_out(&mut c, pos, vel);
                    freed.push(c);
                }
            }
        }
        dead.retain(|&i| self.organisms[i as usize].dead.is_some());
        // The dead (not moved inside) let out what they carried, or it tries to survive
        // inside whatever swallowed them.
        for &i in dead.iter() {
            let o = &mut self.organisms[i as usize];
            if o.inclusions.is_empty() || matches!(o.swallowed, Some((_, true))) {
                continue;
            }
            let carried = std::mem::take(&mut o.inclusions);
            let (pos, vel, radius, swallowed, cause) = (o.pos, o.vel, o.radius, o.swallowed, o.dead);
            // A catastrophe (a meteor, the Kill act) takes them with it.
            if cause == Some(DeathCause::Catastrophe) {
                for c in carried {
                    self.species.on_death(c.species, tick);
                    self.stats.record_death(DeathCause::Catastrophe);
                }
                continue;
            }
            let hunter = match swallowed {
                Some((h, false))
                    if (h as usize) < self.organisms.len()
                        && self.organisms[h as usize].dead.is_none() =>
                {
                    Some(h as usize)
                }
                _ => None,
            };
            for (n, mut c) in carried.into_iter().enumerate() {
                if let Some(h) = hunter {
                    let roll = {
                        let p = survival(&c, &self.organisms[h], &self.config);
                        c.rng.chance(p)
                    };
                    if roll {
                        let host = &mut self.organisms[h];
                        take_in(&mut c, host, tick);
                        host.inclusions.push(c);
                        self.stats.symbiosis.survived += 1;
                    } else {
                        // Digested along with its host.
                        let value = c.body_value(&self.config) * self.config.feeding.assimilation;
                        let host = &mut self.organisms[h];
                        host.energy = (host.energy + value).min(host.max_energy());
                        self.species.on_death(c.species, tick);
                        self.stats.record_death(DeathCause::Eaten);
                    }
                    continue;
                }
                // Out into the water, spread around where the host was.
                let angle = std::f32::consts::TAU * (n as f32 / 4.0 + seed(c.id));
                let at = pos + Vec2::from_angle(angle) * (radius * 0.5);
                let at = if self.terrain.is_free(at, c.radius) { at } else { pos };
                let_out(&mut c, at, vel);
                freed.push(c);
                self.stats.symbiosis.escaped += 1;
            }
        }
        freed
    }

    /// Inclusions that died inside their hosts (digested, starved, old): the host takes in
    /// what's left of them.
    fn absorb_dead_inclusions(&mut self, hosts: &[u32]) {
        let tick = self.tick;
        let config = &self.config;
        for &h in hosts {
            let host = &mut self.organisms[h as usize];
            let mut k = 0;
            while k < host.inclusions.len() {
                let Some(cause) = host.inclusions[k].dead else {
                    k += 1;
                    continue;
                };
                let inc = host.inclusions.swap_remove(k);
                self.species.on_death(inc.species, tick);
                self.stats.record_death(cause);
                if cause == DeathCause::Eaten {
                    self.stats.symbiosis.digested += 1;
                }
                let value = inc.body_value(config) * config.feeding.assimilation;
                let spare = (host.energy + value - host.max_energy()).max(0.0);
                host.energy += value - spare;
                let nutrients = inc.body_nutrients(config);
                let spare_n = (host.nutrients + nutrients - host.max_nutrients(config)).max(0.0);
                host.nutrients += nutrients - spare_n;
                if spare > 0.0 {
                    self.env
                        .detritus
                        .add(host.pos, spare / self.env.detritus.cell_area());
                }
                if spare_n > 0.0 {
                    self.env
                        .nutrients
                        .add(host.pos, spare_n / self.env.nutrients.cell_area());
                }
            }
        }
    }

    /// Acts of God: put organism `guest` inside organism `host`, as if it had survived being
    /// swallowed. It must be living free, and the host must have room for it.
    pub fn implant(&mut self, guest: u64, host: u64) -> Result<(), &'static str> {
        if guest == host {
            return Err("It can't live inside itself");
        }
        let g = self
            .organisms
            .iter()
            .position(|o| o.id == guest && o.dead.is_none())
            .ok_or("That one isn't living free")?;
        let h = self
            .organisms
            .iter()
            .position(|o| o.id == host && o.dead.is_none())
            .ok_or("No host there")?;
        if too_big(&self.organisms[h], &self.organisms[g], &self.config) {
            return Err("Too big to live inside that one");
        }
        if !has_room(&self.organisms[h], &self.organisms[g], &self.config) {
            return Err("No room inside: it carries too much already");
        }
        let mut o = self.organisms.swap_remove(g);
        let h = if h == self.organisms.len() { g } else { h };
        let carried = std::mem::take(&mut o.inclusions);
        let host = &mut self.organisms[h];
        take_in(&mut o, host, 0);
        host.inclusions.push(o);
        let (pos, vel) = (host.pos, host.vel);
        for mut c in carried {
            let_out(&mut c, pos, vel);
            self.organisms.push(c);
        }
        Ok(())
    }

    /// The organism carrying the inclusion `id`, if it lives inside one.
    pub fn host_of(&self, id: u64) -> Option<&Organism> {
        self.organisms
            .iter()
            .find(|o| o.inclusions.iter().any(|i| i.id == id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::LifeEvents;
    use crate::genome::{Genome, gene};
    use crate::rng::Rng;

    fn world() -> World {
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
        c.population.initial = 0;
        c.population.vent_initial = 0;
        c.events.enabled = false;
        // The tests' hunters and algae are sized for inclusions up to 0.3 × the host's radius.
        c.symbiosis.max_radius = 0.3;
        World::new(c)
    }

    /// Add a well-fed adult of its own species (that won't bud by itself); returns its id.
    fn add(world: &mut World, genome: impl FnOnce(&World) -> Genome, pos: Vec2) -> u64 {
        let genome = genome(world);
        let id = world.next_id;
        world.next_id += 1;
        let species = world.species.add_root(&genome, &world.config, 0);
        let t = crate::traits::Traits::decode(&genome, &world.config);
        let mut o = Organism::new(
            id,
            0,
            species,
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
        o.repro_cooldown = 1e9;
        world.species.on_birth(species, &world.config, 0);
        world.organisms.push(o);
        id
    }

    /// A big pale hunter that can't make its own food.
    fn hunter(world: &World) -> Genome {
        let mut g = world.ancestor;
        g.0[gene::SIZE] = 0x60;
        g.0[gene::PHOTO] = 0;
        g.0[gene::HUNT] = 0xFF;
        g.0[gene::HUE] = 0x00;
        g
    }

    /// A small alga, with symbiosis genes as given.
    fn alga(world: &World, resist: u8, share: u8, take: u8) -> Genome {
        let mut g = world.ancestor;
        g.0[gene::HUE] = 0x55;
        g.0[gene::RESIST_DIGESTION] = resist;
        g.0[gene::SHARE] = share;
        g.0[gene::TAKE] = take;
        g
    }

    const SUNLIT: Vec2 = Vec2::new(2000.0, 2900.0);

    fn host(world: &World, id: u64) -> &Organism {
        world.organisms.iter().find(|o| o.id == id).unwrap()
    }

    #[test]
    fn the_ancestors_never_survive_being_swallowed() {
        let mut w = world();
        let h = add(&mut w, hunter, SUNLIT);
        let prey = add(&mut w, |w| w.ancestor, SUNLIT);
        let (h, prey) = (host(&w, h), host(&w, prey));
        assert_eq!(survival(prey, h, &w.config), 0.0);
    }

    #[test]
    fn nothing_survives_being_swallowed_by_its_own_species() {
        let mut w = world();
        let h = add(&mut w, hunter, SUNLIT);
        let prey = add(&mut w, |w| alga(w, 0xFF, 0, 0), SUNLIT);
        assert!(survival(host(&w, prey), host(&w, h), &w.config) > 0.0);
        let species = host(&w, h).species;
        w.organisms.iter_mut().find(|o| o.id == prey).unwrap().species = species;
        assert_eq!(survival(host(&w, prey), host(&w, h), &w.config), 0.0);
    }

    #[test]
    fn a_resistant_prey_lives_on_inside_its_hunter() {
        let mut w = world();
        w.config.symbiosis.survival = 1.0;
        let h = add(&mut w, hunter, SUNLIT);
        let prey = add(&mut w, |w| alga(w, 0xFF, 0, 0), SUNLIT + Vec2::new(3.0, 0.0));
        w.organisms[0].heading = 0.0;
        let species = w.find(prey).unwrap().species;
        for _ in 0..120 {
            w.step();
            if w.organisms.len() == 1 {
                break;
            }
        }
        assert_eq!(w.organisms.len(), 1, "the prey should be swallowed");
        let carrier = host(&w, h);
        assert_eq!(carrier.inclusions.len(), 1);
        assert_eq!(carrier.inclusions[0].id, prey);
        assert_eq!(carrier.kills, 0);
        assert_eq!(w.host_of(prey).map(|o| o.id), Some(h));
        assert_eq!(w.find(prey).map(|o| o.activity), Some(Activity::Inside));
        // Still alive, as far as its species is concerned.
        assert_eq!(w.species.get(species).unwrap().population, 1);
        assert_eq!(w.stats.symbiosis.survived, 1);
    }

    #[test]
    fn a_species_whose_members_harm_their_hosts_is_a_parasite() {
        for (share, take, harms) in [(0, 0xFF, true), (0xFF, 0, false)] {
            let mut w = world();
            let mut species = 0;
            for n in 0..PARASITES {
                let at = SUNLIT + Vec2::new(150.0 * n as f32, 0.0);
                let h = add(&mut w, hunter, at);
                let a = add(&mut w, |w| alga(w, 0, share, take), at + Vec2::new(30.0, 0.0));
                let s = w.find(a).unwrap().species;
                if n == 0 {
                    species = s;
                }
                w.implant(a, h).unwrap();
                for o in &mut w.organisms {
                    for i in &mut o.inclusions {
                        i.species = species;
                    }
                }
                if n + 1 < PARASITES {
                    w.step();
                    w.note_parasites();
                    assert!(!w.species.get(species).unwrap().parasite, "too few yet");
                }
            }
            for _ in 0..20 {
                w.step();
            }
            w.note_parasites();
            assert_eq!(w.species.get(species).unwrap().parasite, harms, "{share} {take}");
        }
    }

    /// The host's energy after a while carrying one alga with these genes (or nothing).
    fn carried_for_a_while(share: u8, take: u8, carry: bool) -> (f32, f32) {
        let mut w = world();
        let h = add(&mut w, hunter, SUNLIT);
        if carry {
            let a = add(&mut w, |w| alga(w, 0, share, take), SUNLIT + Vec2::new(30.0, 0.0));
            w.implant(a, h).unwrap();
        }
        let start = host(&w, h).energy;
        for _ in 0..200 {
            w.step();
        }
        let o = host(&w, h);
        let flow = o.inclusions.first().map_or(0.0, |i| i.host_flow);
        (o.energy - start, flow)
    }

    #[test]
    fn sharers_feed_their_hosts_and_takers_drain_them() {
        let (alone, _) = carried_for_a_while(0, 0, false);
        let (fed, given) = carried_for_a_while(0xFF, 0, true);
        let (drained, taken) = carried_for_a_while(0, 0xFF, true);
        assert!(given > 0.0 && fed > alone, "{fed} vs {alone}, flow {given}");
        assert!(taken < 0.0 && drained < alone, "{drained} vs {alone}, flow {taken}");
    }

    /// The nutrients one alga gives its host per second (less what it draws), after a while,
    /// starting with its own store `full` or empty.
    fn nutrient_flow(fixation: u8, full: f32) -> f32 {
        let mut w = world();
        let h = add(&mut w, hunter, SUNLIT);
        let a = add(
            &mut w,
            |w| {
                let mut g = alga(w, 0, 0xFF, 0);
                g.0[gene::FIXATION] = fixation;
                g
            },
            SUNLIT + Vec2::new(30.0, 0.0),
        );
        w.implant(a, h).unwrap();
        let o = w.organisms.iter_mut().find(|o| o.id == h).unwrap();
        o.nutrients = 0.3 * o.max_nutrients(&w.config);
        let inc = &mut o.inclusions[0];
        inc.nutrients = full * inc.max_nutrients(&w.config);
        for _ in 0..30 {
            w.step();
        }
        host(&w, h).inclusions[0].host_nutrient_flow
    }

    #[test]
    fn fixers_inside_share_nutrients_and_the_rest_draw_them() {
        assert!(nutrient_flow(0xFF, 1.0) > 0.0, "a sharing fixer feeds its host nutrients");
        assert!(nutrient_flow(0, 0.0) < 0.0, "a non-fixer draws on its host's store");
    }

    #[test]
    fn hosts_that_digest_kill_what_they_carry_and_gain_from_it() {
        let mut w = world();
        w.config.symbiosis.digest_rate = 1000.0;
        let mut g = hunter(&w);
        g.0[gene::DIGEST] = 0xFF;
        let h = add(&mut w, |_| g, SUNLIT);
        let a = add(&mut w, |w| alga(w, 0, 0, 0), SUNLIT + Vec2::new(30.0, 0.0));
        let species = w.find(a).unwrap().species;
        w.implant(a, h).unwrap();
        w.step();
        assert!(host(&w, h).inclusions.is_empty());
        assert!(w.find(a).is_none());
        assert_eq!(w.stats.symbiosis.digested, 1);
        assert_eq!(w.species.get(species).unwrap().population, 0);
    }

    /// A host carrying one alga that's ready to divide, with room for `max` inclusions.
    fn ready_inside(max: usize) -> (World, u64) {
        let mut w = world();
        w.config.symbiosis.max_inclusions = max;
        let h = add(&mut w, hunter, SUNLIT);
        let a = add(&mut w, |w| alga(w, 0, 0, 0), SUNLIT + Vec2::new(30.0, 0.0));
        w.implant(a, h).unwrap();
        let o = w.organisms.iter_mut().find(|o| o.id == h).unwrap();
        let inc = &mut o.inclusions[0];
        inc.energy = inc.max_energy();
        inc.nutrients = inc.max_nutrients(&w.config);
        inc.repro_cooldown = 0.0;
        (w, h)
    }

    #[test]
    fn inclusions_breed_inside_while_there_is_room_then_burst_out() {
        let (mut w, h) = ready_inside(4);
        w.breed_inclusions(&LifeEvents::find(&w.organisms).breeding);
        assert!(host(&w, h).inclusions.len() > 1);
        assert_eq!(w.organisms.len(), 1);
        assert!(w.stats.symbiosis.born_inside > 0);

        let (mut w, h) = ready_inside(1);
        let hp = host(&w, h).hp;
        w.breed_inclusions(&LifeEvents::find(&w.organisms).breeding);
        assert_eq!(host(&w, h).inclusions.len(), 1);
        assert!(w.organisms.len() > 1, "offspring should burst out");
        assert!(host(&w, h).hp < hp, "bursting out wounds the host");
        let freed = w.organisms.iter().find(|o| o.id != h).unwrap();
        assert_eq!(freed.inside_since, 0);
        assert!(freed.pos.distance(host(&w, h).pos) > host(&w, h).radius);
        // The viewer is told who came out of whom, and the wall tears once.
        let bursts: Vec<_> = w.fx.iter().filter_map(|f| f.burst).collect();
        assert_eq!(bursts.len(), w.organisms.len() - 1);
        assert!(bursts.iter().all(|b| b.host == h && w.find(b.child).is_some()));
        assert_eq!(bursts.iter().filter(|b| b.first).count(), 1);
    }

    #[test]
    fn inclusions_rest_inside_whatever_the_hosts_shape() {
        for elongation in [0.0, 0.5, 1.0] {
            for segments in 1..=6 {
                let shape = BodyShape::new(elongation, segments);
                for k in 0..12 {
                    let at = rest_offset(k, 0.0, 1.0, &shape);
                    let across = at.y / shape.width_at(at.x);
                    assert!((at.x / shape.half_length).hypot(across) < 0.5);
                }
            }
        }
    }

    #[test]
    fn a_dying_host_lets_out_what_it_carries() {
        let mut w = world();
        let h = add(&mut w, hunter, SUNLIT);
        let a = add(&mut w, |w| alga(w, 0, 0, 0), SUNLIT + Vec2::new(30.0, 0.0));
        w.implant(a, h).unwrap();
        w.organisms[0].dead = Some(DeathCause::OldAge);
        w.remove_dead();
        assert_eq!(w.organisms.len(), 1);
        assert_eq!(w.organisms[0].id, a);
        assert!(w.organisms[0].alive());
        assert_eq!(w.organisms[0].activity, Activity::Drifting);
    }

    #[test]
    fn a_catastrophe_takes_what_a_host_carries_with_it() {
        let mut w = world();
        let h = add(&mut w, hunter, SUNLIT);
        let a = add(&mut w, |w| alga(w, 0, 0, 0), SUNLIT + Vec2::new(30.0, 0.0));
        let species = w.find(a).unwrap().species;
        w.implant(a, h).unwrap();
        w.smite(&[h]);
        assert!(w.organisms.is_empty());
        assert_eq!(w.species.get(species).unwrap().population, 0);
    }

    #[test]
    fn a_budding_host_shares_out_what_it_carries() {
        let mut w = world();
        let h = add(&mut w, hunter, SUNLIT);
        for k in 0..4 {
            let a = add(&mut w, |w| alga(w, 0, 0, 0), SUNLIT + Vec2::new(30.0 + 10.0 * k as f32, 0.0));
            w.implant(a, h).unwrap();
        }
        let mut parent = w.organisms.remove(0);
        let mut children = vec![parent.clone(), parent.clone()];
        for c in &mut children {
            c.inclusions.clear();
        }
        let went = hand_down(&mut parent, &mut children, &w.config);
        let kept = parent.inclusions.len() as u64;
        let given: u64 = children.iter().map(|c| c.inclusions.len() as u64).sum();
        assert_eq!(went, given);
        assert_eq!(kept + given, 4);
    }

    #[test]
    fn only_the_small_live_inside_or_grow_there() {
        let mut w = world();
        w.config.symbiosis.survival = 1.0;
        let h = add(&mut w, hunter, SUNLIT);
        // Small enough to swallow (radius 4 of 8), too big to live inside (over 0.3 × 8).
        let big = add(
            &mut w,
            |w| {
                let mut g = alga(w, 0xFF, 0, 0);
                g.0[gene::SIZE] = 0x40;
                g
            },
            SUNLIT + Vec2::new(30.0, 0.0),
        );
        let small = add(&mut w, |w| alga(w, 0xFF, 0, 0), SUNLIT + Vec2::new(60.0, 0.0));
        let (hst, b, s) = (host(&w, h), w.find(big).unwrap(), w.find(small).unwrap());
        assert!(b.radius <= w.config.feeding.engulf_ratio * hst.radius);
        assert_eq!(survival(b, hst, &w.config), 0.0);
        assert!(survival(s, hst, &w.config) > 0.0);
        assert!(w.implant(big, h).is_err());
    }

    /// One that outgrows its host bursts out, wounding it, and grows on.
    /// What counts is how long the one inside is and how wide the host.
    #[test]
    fn long_bodies_need_wider_hosts() {
        let mut w = world();
        let shaped = |elongation: u8, segments: u8| {
            move |w: &World| {
                let mut g = alga(w, 0xFF, 0, 0);
                g.0[gene::ELONGATION] = elongation;
                g.0[gene::SEGMENTS] = segments;
                g
            }
        };
        let wide = add(&mut w, hunter, SUNLIT);
        let thin = add(&mut w, |w| { let mut g = hunter(w); g.0[gene::ELONGATION] = 0xFF; g }, SUNLIT);
        let ids = [(0, 0), (0xFF, 0), (0, 0xFF)].map(|(e, s)| add(&mut w, shaped(e, s), SUNLIT));
        // All of the same mass: as much as a round one can have inside the wide host, nearly.
        let r = 0.9 * w.config.symbiosis.max_radius * host(&w, wide).radius;
        for o in &mut w.organisms {
            if ids.contains(&o.id) {
                o.set_mass(r * r);
            }
        }
        let lives = |h: u64, id: u64| survival(host(&w, id), host(&w, h), &w.config) > 0.0;
        assert!(lives(wide, ids[0]), "round in a wide host");
        assert!(!lives(wide, ids[1]) && !lives(wide, ids[2]), "long or segmented");
        assert!(!lives(thin, ids[0]), "round in a thin host");
    }

    #[test]
    fn what_outgrows_its_host_bursts_out() {
        let mut w = world();
        let h = add(&mut w, hunter, SUNLIT);
        let small = add(&mut w, |w| alga(w, 0xFF, 0, 0), SUNLIT + Vec2::new(60.0, 0.0));
        w.implant(small, h).unwrap();
        let o = w.organisms.iter_mut().find(|o| o.id == h).unwrap();
        let limit = max_mass(o, &o.inclusions[0], &w.config);
        o.inclusions[0].traits.full_mass = limit * 4.0;
        let mut largest_inside = 0.0f32;
        let mut wounded = false;
        for _ in 0..3000 {
            let find = |o: &&mut Organism| o.id == h || o.id == small;
            for o in w.organisms.iter_mut().filter(find) {
                let o = if o.id == h { o.inclusions.first_mut() } else { Some(o) };
                if let Some(o) = o {
                    o.energy = o.max_energy();
                    o.nutrients = o.max_nutrients(&w.config);
                }
            }
            let hp = host(&w, h).hp;
            w.step();
            match host(&w, h).inclusions.first() {
                Some(inc) => largest_inside = largest_inside.max(inc.mass),
                None => wounded |= host(&w, h).hp < hp,
            }
            // (Not for its hunter to catch again.)
            if let Some(o) = w.organisms.iter_mut().find(|o| o.id == small) {
                o.pos = SUNLIT + Vec2::new(200.0, 0.0);
            }
        }
        assert!(largest_inside > 0.9 * limit, "it grows up to the limit: {largest_inside}");
        assert!(largest_inside < 1.01 * limit, "and no further inside: {largest_inside}");
        assert!(wounded, "it wounds its host");
        let o = w.organisms.iter().find(|o| o.id == small).expect("it lives free");
        assert!(o.mass > 1.2 * limit, "it grows on: {} of {limit}", o.mass);
        assert_eq!(w.stats.symbiosis.burst_out, 1);
    }

    #[test]
    fn implanting_needs_room() {
        let mut w = world();
        let h = add(&mut w, |w| w.ancestor, SUNLIT);
        let big = add(&mut w, hunter, SUNLIT + Vec2::new(50.0, 0.0));
        assert!(w.implant(big, h).is_err());
        assert!(w.implant(h, h).is_err());
        assert!(w.implant(h, big).is_ok());
    }
}
