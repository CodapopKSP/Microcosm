//! Parts that change with an organism's state: a modifier (M chromosome) can say how big a part
//! is while its trigger is on, and the body slowly grows or sheds the part to match. See
//! docs/DESIGN.md §6.
//!
//! The genome stays as inherited. What the body has just now is in `Organism::part_sizes` (only
//! for those with such modifiers), and its traits are decoded from that.

use crate::config::Config;
use crate::genome::Genome;
use crate::modifiers::{self, Modifier, State, Trigger};
use crate::organism::Organism;
use crate::parts::{self, PartSizes};
use crate::traits::Traits;

/// Ticks between looks at whether a part should change.
pub const INTERVAL: u64 = 8;
/// Differences up to this (of 255) are left alone while a trigger is only partly on, so that a
/// part doesn't grow and shrink with every flicker of what sets it off.
const SLACK: i32 = 6;

/// The part sizes the genome itself says.
pub fn inherited(genome: &Genome) -> PartSizes {
    std::array::from_fn(|k| genome.0[parts::slot_offset(k) + 1])
}

/// The part sizes its modifiers call for, each on as far as `on` says, and whether they're all
/// fully on or off.
fn wanted(
    genome: &Genome,
    modifiers: &[Option<Modifier>; modifiers::SLOTS],
    on: impl Fn(&Modifier) -> f32,
) -> (PartSizes, bool) {
    let mut sizes = inherited(genome).map(|b| b as f32);
    let mut settled = true;
    for m in modifiers.iter().flatten() {
        if let Some(slot) = m.part_slot() {
            let a = on(m);
            settled &= a <= 0.0 || a >= 1.0;
            sizes[slot] += (m.value * 255.0 - sizes[slot]) * a;
        }
    }
    (sizes.map(|s| s.round() as u8), settled)
}

/// The part sizes something is born with: as its stage of life has them.
pub fn at_birth(
    genome: &Genome,
    modifiers: &[Option<Modifier>; modifiers::SLOTS],
    grown: bool,
) -> PartSizes {
    let on = |m: &Modifier| match m.trigger {
        Trigger::Juvenile if !grown => 1.0,
        Trigger::Adult if grown => 1.0,
        _ => 0.0,
    };
    wanted(genome, modifiers, on).0
}

/// Grow and shed parts toward what its state calls for, over `seconds`. Shedding is free and
/// gives nothing back. Growing costs what building the body with the bigger part would have. Unlike
/// the body's own growth it keeps nothing in reserve: spines are needed now, fed or not.
pub fn remodel(o: &mut Organism, state: &State, cfg: &Config, seconds: f32) {
    let have = o.part_sizes.unwrap_or_else(|| inherited(&o.genome));
    let (want, settled) = wanted(&o.genome, &o.traits.modifiers, |m| m.activation(state));
    let step = (255.0 * seconds / cfg.parts.remodel_time.max(1e-3)).round().clamp(1.0, 255.0) as i32;
    let (mut shed, mut grown) = (have, have);
    for k in 0..parts::SLOTS {
        let diff = want[k] as i32 - have[k] as i32;
        if diff == 0 || diff.abs() <= SLACK && !settled {
            continue;
        }
        let next = (have[k] as i32 + diff.clamp(-step, step)) as u8;
        if diff < 0 {
            (shed[k], grown[k]) = (next, next);
        } else {
            grown[k] = next;
        }
    }
    if shed != have {
        o.set_part_sizes(shed, cfg);
    }
    if grown != shed {
        if o.energy <= 0.0 {
            return;
        }
        let bigger = Traits::decode_body(&o.genome, Some(&grown), cfg);
        let heavier = (bigger.build_factor - o.traits.build_factor).max(0.0);
        let cost = heavier * cfg.metabolism.build_cost * o.mass;
        if cost <= o.energy {
            o.energy -= cost;
            o.part_sizes = Some(grown);
            o.traits = bigger;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genome::gene;
    use crate::parts::PartKind;
    use crate::rng::Rng;
    use glam::Vec2;

    /// A genome with a part of `kind` in the first slot at size `own`, and a modifier that makes
    /// it `value` while `trigger` is on.
    fn genome(kind: PartKind, own: u8, trigger: Trigger, level: u8, value: u8) -> Genome {
        let mut g = Genome::default();
        g.0[gene::SIZE] = 0x60;
        g.0[gene::OFFSPRING_SIZE] = 0x80;
        let at = parts::slot_offset(0);
        (g.0[at], g.0[at + 1]) = (0x10 | kind.code(), own);
        let m = modifiers::slot_offset(0);
        g.0[m] = level << 4 | trigger.code();
        (g.0[m + 1], g.0[m + 2]) = (modifiers::BEHAVIOURS as u8, value);
        g
    }

    fn organism(g: Genome, cfg: &Config, share: f32) -> Organism {
        let t = Traits::decode(&g, cfg);
        let mass = t.full_mass * share;
        Organism::new(1, 0, 0, 0, g, 0, cfg, Vec2::ZERO, mass, f32::MAX, Rng::new(1), 0)
    }

    fn state(grown: bool) -> State {
        let since_bitten = f32::INFINITY;
        State { fullness: 1.0, grown, condition: 1.0, since_bitten, light: 1.0, ..State::default() }
    }

    #[test]
    fn a_larva_settles_when_it_grows_up() {
        // It has a holdfast only once grown.
        let cfg = Config::default();
        let g = genome(PartKind::Holdfast, 0xC0, Trigger::Juvenile, 0, 0);
        let mut o = organism(g, &cfg, 0.1);
        assert_eq!((o.traits.anchor, o.traits.part_count), (0.0, 0));
        let bare = Traits::decode(&Genome({ let mut b = g.0; b[parts::slot_offset(0)] = 0; b }), &cfg);
        assert_eq!((o.traits.upkeep, o.traits.drag), (bare.upkeep, bare.drag), "no part at all");
        // Grown up, it grows one, bit by bit, paying for it.
        let (full, start) = (Traits::decode(&g, &cfg), o.energy);
        let (mut last, mut steps) = (0.0, 0);
        while o.part_sizes != Some(inherited(&g)) {
            remodel(&mut o, &state(true), &cfg, 0.5);
            assert!(o.traits.build_factor > last, "a little more each time");
            (last, steps) = (o.traits.build_factor, steps + 1);
        }
        let time = steps as f32 * 0.5 / cfg.parts.remodel_time;
        assert!((time - 0.75).abs() < 0.06, "{time}");
        assert_eq!((o.traits.anchor, o.traits.upkeep), (full.anchor, full.upkeep));
        let price = (full.build_factor - bare.build_factor) * cfg.metabolism.build_cost * o.mass;
        assert!((start - o.energy - price).abs() < 1e-3 * price.max(1.0), "{price}");
    }

    #[test]
    fn growing_takes_energy_and_shedding_none() {
        let cfg = Config::default();
        let g = genome(PartKind::Spine, 0x40, Trigger::Bitten, 15, 0xFF);
        let mut o = organism(g, &cfg, 1.0);
        let hurt = State { since_bitten: 0.0, ..state(true) };
        o.energy = 0.0;
        let before = o.part_sizes;
        remodel(&mut o, &hurt, &cfg, 1.0);
        assert_eq!((o.energy, o.part_sizes), (0.0, before), "nothing to pay with");
        // It needn't be well fed, though.
        o.energy = 0.2 * o.max_energy();
        remodel(&mut o, &hurt, &cfg, 1.0);
        assert!(o.part_sizes > before && o.energy < 0.2 * o.max_energy() && o.energy >= 0.0);
        o.energy = o.max_energy();
        for _ in 0..40 {
            remodel(&mut o, &hurt, &cfg, 1.0);
        }
        assert_eq!(o.part_sizes.unwrap()[0], 0xFF);
        assert!(o.traits.spikes > Traits::decode(&g, &cfg).spikes);
        o.energy = 0.0;
        for _ in 0..40 {
            remodel(&mut o, &state(true), &cfg, 1.0);
        }
        assert_eq!((o.part_sizes.unwrap()[0], o.energy), (0x40, 0.0));
    }

    #[test]
    fn small_parts_are_as_they_were_unless_a_modifier_changes_them() {
        let cfg = Config::default();
        let mut g = genome(PartKind::Shell, 0, Trigger::Bitten, 0, 0xFF);
        let shed = organism(g, &cfg, 1.0);
        assert_eq!((shed.traits.armor, shed.traits.part_count), (0.0, 0));
        g.0[modifiers::slot_offset(0)] = 0;
        let small = organism(g, &cfg, 1.0);
        assert!(small.part_sizes.is_none() && small.traits.armor > 0.0);
    }

    #[test]
    fn a_new_modifier_changes_nothing_yet() {
        let cfg = Config::default();
        let g = genome(PartKind::Fin, 0x90, Trigger::Adult, 0, 0x90);
        let mut plain = g;
        plain.0[modifiers::slot_offset(0)] = 0;
        let (mut a, b) = (organism(g, &cfg, 1.0), organism(plain, &cfg, 1.0));
        remodel(&mut a, &state(true), &cfg, 1.0);
        assert_eq!((a.traits.swim_dirs, a.traits.upkeep), (b.traits.swim_dirs, b.traits.upkeep));
        assert_eq!(a.energy, b.energy);
    }
}
