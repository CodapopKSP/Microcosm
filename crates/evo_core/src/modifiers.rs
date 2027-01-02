//! Behaviour modifiers (M chromosome): up to three rules of "while *this*, *that* gene reads as
//! *this much*". See docs/DESIGN.md §6.
//!
//! A slot is three bytes:
//! - **Trigger:** the low 4 bits say which state sets it off (0 = empty slot), the high 4 bits
//!   the threshold it comes on at.
//! - **Target:** the gene it changes (see [`Target`]).
//! - **Value:** what that gene reads as while the trigger is on, written as the gene itself is.

use serde::{Deserialize, Serialize};

use crate::genome::{Genome, drive, gene};
use crate::organism::EMACIATED;
use crate::parts::{self, PartKind};

pub const SLOTS: usize = 3;
pub const SLOT_BYTES: usize = 3;

/// Targets that change behaviour: the nine drives and restlessness, in the order of the N genes.
pub const BEHAVIOURS: usize = drive::COUNT + 1;
/// How often it mates (see `World::reproduce`), which comes after the size of each part slot.
pub const SEX: usize = BEHAVIOURS + parts::SLOTS;
/// All the targets a modifier can have: the behaviours, the parts' sizes and that. (Bytes past
/// the last do nothing.)
pub const TARGETS: usize = SEX + 1;

/// Width of the ramp a trigger fades in over, as a fraction of its full range.
const FADE: f32 = 0.1;

/// Offset of modifier slot `slot` in the genome.
#[inline]
pub const fn slot_offset(slot: usize) -> usize {
    gene::MODIFIERS + slot * SLOT_BYTES
}

/// The state that sets a modifier off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Trigger {
    /// Reserves emptier than the threshold.
    Hungry,
    /// Reserves fuller than the threshold.
    Sated,
    /// Hasn't reached adult size yet.
    Juvenile,
    /// Has reached adult size (once is for good), whether or not it's carrying young.
    Adult,
    /// Its young are grown further than the threshold.
    Reproductive,
    /// Bitten in the last while (the threshold says how long).
    Bitten,
    /// Several others packed right around it.
    Crowded,
    /// Dimmer than the threshold.
    Dark,
    /// Brighter than the threshold.
    Bright,
    /// Has lost much of its weight, by starving or being bitten.
    Emaciated,
}

impl Trigger {
    pub const ALL: [Trigger; 10] = [
        Trigger::Hungry,
        Trigger::Sated,
        Trigger::Juvenile,
        Trigger::Adult,
        Trigger::Reproductive,
        Trigger::Bitten,
        Trigger::Crowded,
        Trigger::Dark,
        Trigger::Bright,
        Trigger::Emaciated,
    ];

    /// The trigger of a trigger byte; `None` for an empty slot (or an unused code).
    pub fn from_code(byte: u8) -> Option<Trigger> {
        let code = (byte & 0x0F) as usize;
        Trigger::ALL.get(code.checked_sub(1)?).copied()
    }

    /// Its low 4 bits in a trigger byte.
    pub fn code(self) -> u8 {
        self as u8 + 1
    }

    /// Whether its threshold means anything (the others are simply on or off).
    pub fn has_threshold(self) -> bool {
        !matches!(
            self,
            Trigger::Juvenile | Trigger::Adult | Trigger::Crowded | Trigger::Emaciated
        )
    }

    /// The condition in words, after "When", with threshold `level` (0..15): "energy is below 30%".
    pub fn describe(self, level: u8) -> String {
        let pct = threshold(level) * 100.0;
        match self {
            Trigger::Hungry => format!("energy is below {:.0}%", 100.0 - pct),
            Trigger::Sated => format!("energy is above {pct:.0}%"),
            Trigger::Juvenile => "juvenile".into(),
            Trigger::Adult => "adult".into(),
            Trigger::Reproductive => format!("{pct:.0}% reproductive"),
            Trigger::Bitten => format!("bitten in the last {:.0} s", bitten_seconds(level)),
            Trigger::Crowded => "crowded".into(),
            Trigger::Dark => format!("light is below {}", light_percent(level)),
            Trigger::Bright => format!("light is above {}", light_percent(level)),
            Trigger::Emaciated => "emaciated".into(),
        }
    }
}

/// A threshold as a fraction of a trigger's range (never quite the ends, so it can always be
/// crossed).
fn threshold(level: u8) -> f32 {
    0.05 + 0.9 * level.min(15) as f32 / 15.0
}

/// How long being bitten counts, in sim seconds.
fn bitten_seconds(level: u8) -> f32 {
    2.0 * (1 + level.min(15)) as f32
}

/// Light thresholds are in halvings of the surface's light at noon, as it fades with depth: two
/// levels to a halving, from full light down.
fn light_halvings(level: u8) -> f32 {
    0.5 * (15 - level.min(15)) as f32
}

fn light_percent(level: u8) -> String {
    let p = 100.0 * 0.5f32.powf(light_halvings(level));
    if p < 10.0 { format!("{p:.1}%") } else { format!("{p:.0}%") }
}

/// What an organism's triggers go by.
#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    /// Reserves, 0 (empty) .. 1 (full).
    pub fullness: f32,
    /// How far its young are grown, 0..1.
    pub gestation: f32,
    pub grown: bool,
    /// Its weight, of a healthy body's its size.
    pub condition: f32,
    /// Sim seconds since it was last bitten (infinite if it never was).
    pub since_bitten: f32,
    pub crowded: bool,
    /// Light where it is, relative to the surface at noon.
    pub light: f32,
}

/// A decoded modifier.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Modifier {
    pub trigger: Trigger,
    /// Threshold, 0..15.
    pub level: u8,
    /// Which gene it changes (0..[`TARGETS`]).
    pub target: u8,
    /// What that gene reads as: −1..1 for a drive, 0..1 for the others.
    pub value: f32,
}

impl Modifier {
    /// The modifier in `slot`, or `None` if it's empty.
    pub fn decode(genome: &Genome, slot: usize) -> Option<Modifier> {
        let at = slot_offset(slot);
        let byte = genome.get(at);
        let trigger = Trigger::from_code(byte)?;
        let target = genome.get(at + 1);
        ((target as usize) < TARGETS).then(|| Modifier {
            trigger,
            level: byte >> 4,
            target,
            value: target_value(target, genome.get(at + 2)),
        })
    }

    /// What sets it off, in words: "juvenile".
    pub fn when(&self) -> String {
        self.trigger.describe(self.level)
    }

    /// What it does, in words: "seeks its own kind (80%)", "sheds its fins".
    pub fn effect(&self, genome: &Genome) -> String {
        match self.part_slot() {
            Some(slot) => describe_part_effect(genome, slot, self.value),
            None => describe_effect(self.target, self.value),
        }
    }

    /// The part slot whose size it changes, if that's what it does.
    pub fn part_slot(&self) -> Option<usize> {
        part_slot(self.target)
    }

    /// How far on it is, 0..1.
    pub fn activation(&self, s: &State) -> f32 {
        let above = |x: f32| ((x - threshold(self.level)) / FADE + 0.5).clamp(0.0, 1.0);
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        // Halvings brighter than the threshold, fading over one of them.
        let brighter = || {
            let halvings = s.light.max(1e-6).log2() + light_halvings(self.level);
            (halvings + 0.5).clamp(0.0, 1.0)
        };
        match self.trigger {
            Trigger::Hungry => above(1.0 - s.fullness),
            Trigger::Sated => above(s.fullness),
            Trigger::Juvenile => on(!s.grown),
            Trigger::Adult => on(s.grown),
            Trigger::Reproductive => above(s.gestation),
            // (Fading out over the last fifth of the time.)
            Trigger::Bitten => ((1.0 - s.since_bitten / bitten_seconds(self.level)) * 5.0).clamp(0.0, 1.0),
            Trigger::Crowded => on(s.crowded),
            Trigger::Dark => 1.0 - brighter(),
            Trigger::Bright => brighter(),
            Trigger::Emaciated => ((EMACIATED - s.condition) / FADE + 0.5).clamp(0.0, 1.0),
        }
    }
}

fn part_slot(target: u8) -> Option<usize> {
    (target as usize).checked_sub(BEHAVIOURS).filter(|&slot| slot < parts::SLOTS)
}

/// How a target's gene byte reads: drives as in `Traits::decode`, the others as a fraction.
pub fn target_value(target: u8, byte: u8) -> f32 {
    if (target as usize) < drive::COUNT {
        drive_value(byte)
    } else {
        byte as f32 / 255.0
    }
}

/// A drive gene's strength, −1..1. Drives reach full strength halfway to either end of the
/// byte's range, so a few mutations are enough to change behavior.
#[inline]
pub fn drive_value(byte: u8) -> f32 {
    let signed = ((byte as f32 - 128.0) / 127.0).clamp(-1.0, 1.0);
    (signed * 2.0).clamp(-1.0, 1.0)
}

/// The gene a target byte stands for, if any.
pub fn target_gene(target: u8) -> Option<usize> {
    match target as usize {
        t if t < BEHAVIOURS => Some(gene::DRIVES + t),
        t if t < SEX => Some(parts::slot_offset(t - BEHAVIOURS) + 1),
        SEX => Some(gene::SEX),
        _ => None,
    }
}

/// Whether a genome has a part in `slot`.
fn has_part(genome: &Genome, slot: usize) -> bool {
    PartKind::from_code(genome.0[parts::slot_offset(slot)]).is_some()
}

/// Whether a target means anything to a genome: a part's size does nothing without the part.
pub fn has_target(genome: &Genome, target: u8) -> bool {
    match part_slot(target) {
        Some(slot) => has_part(genome, slot),
        None => (target as usize) < TARGETS,
    }
}

/// Whether a modifier changes the size of the part in `slot`.
pub fn changes_part(genome: &Genome, slot: usize) -> bool {
    has_part(genome, slot)
        && decode_all(genome).iter().flatten().any(|m| m.part_slot() == Some(slot))
}

/// The modifiers of a genome, in order (`None` where a slot is empty).
pub fn decode_all(genome: &Genome) -> [Option<Modifier>; SLOTS] {
    std::array::from_fn(|k| Modifier::decode(genome, k))
}

/// The drives and restlessness once the modifiers that are on have changed them. Where two
/// change the same one, the later slot has the last word.
pub fn apply(
    modifiers: &[Option<Modifier>; SLOTS],
    state: &State,
    drives: &mut [f32; drive::COUNT],
    restlessness: &mut f32,
) {
    for m in modifiers.iter().flatten() {
        // (Parts take time to change: see `remodel.rs`. And for mating, see `sex`.)
        if m.target as usize >= BEHAVIOURS {
            continue;
        }
        let a = m.activation(state);
        if a > 0.0 {
            let v = drives.get_mut(m.target as usize).unwrap_or(restlessness);
            *v += (m.value - *v) * a;
        }
    }
}

/// How often it mates, where its gene says `own`, once the modifiers that are on have changed it.
pub fn sex(modifiers: &[Option<Modifier>; SLOTS], state: &State, own: f32) -> f32 {
    let changing = modifiers.iter().flatten().filter(|m| m.target as usize == SEX);
    changing.fold(own, |v, m| v + (m.value - v) * m.activation(state))
}

/// A modifier in plain English: "When juvenile, seek its own kind (80%)", or `None` when the
/// slot is empty.
pub fn describe(genome: &Genome, slot: usize) -> Option<String> {
    let m = Modifier::decode(genome, slot)?;
    Some(format!("When {}, {}", m.when(), m.effect(genome)))
}

fn describe_part_effect(genome: &Genome, slot: usize, value: f32) -> String {
    let at = parts::slot_offset(slot);
    let Some(kind) = PartKind::from_code(genome.0[at]) else {
        return format!("resize part {}, which it doesn't have", slot + 1);
    };
    let single = parts::symmetry_count(genome.0[at]) == 1;
    let part = if single { kind.name() } else { kind.plural() };
    let own = genome.0[at + 1] as f32 / 255.0;
    if value <= 0.0 {
        format!("shed its {part}")
    } else if (value - own).abs() < 0.005 {
        format!("keep its {part} the same size")
    } else {
        let how = if value > own { "grow" } else { "shrink" };
        format!("{how} its {part} to {:.0}% size", value * 100.0)
    }
}

fn describe_effect(target: u8, value: f32) -> String {
    if target as usize == SEX {
        return if value < 0.005 {
            "breed alone".into()
        } else {
            format!("mate {:.0}% of the time", value * 100.0)
        };
    }
    if target as usize >= drive::COUNT {
        return if value < 0.02 {
            "stop wandering".into()
        } else {
            format!("be {:.0}% restless", value * 100.0)
        };
    }
    let what = match target as usize {
        drive::LIGHT => "light",
        drive::WARMTH => "warmth",
        drive::MINERALS => "minerals",
        drive::CARRION => "carrion",
        drive::SMALLER => "smaller organisms",
        drive::LARGER => "larger organisms",
        drive::KIN => "its own kind",
        drive::CROWDING => "crowds",
        _ => "oxygen",
    };
    if value.abs() < 0.02 {
        format!("ignore {what}")
    } else if value > 0.0 {
        format!("seek {what} ({:.0}%)", value * 100.0)
    } else {
        format!("avoid {what} ({:.0}%)", -value * 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modifier(trigger: Trigger, level: u8, target: usize, value: f32) -> Modifier {
        Modifier { trigger, level, target: target as u8, value }
    }

    fn calm() -> State {
        State {
            fullness: 0.5,
            gestation: 0.5,
            grown: true,
            condition: 1.0,
            since_bitten: f32::INFINITY,
            crowded: false,
            light: 0.1,
        }
    }

    #[test]
    fn triggers_come_on_when_they_should() {
        let on = |t: Trigger, level: u8, s: State| modifier(t, level, 0, 1.0).activation(&s);
        let s = calm();
        let state = |f: &dyn Fn(&mut State)| {
            let mut s = calm();
            f(&mut s);
            s
        };
        let starving = state(&|s| s.fullness = 0.02);
        let stuffed = state(&|s| s.fullness = 1.0);
        assert_eq!((on(Trigger::Hungry, 12, s), on(Trigger::Hungry, 12, starving)), (0.0, 1.0));
        assert_eq!((on(Trigger::Sated, 12, s), on(Trigger::Sated, 12, stuffed)), (0.0, 1.0));
        let child = state(&|s| s.grown = false);
        assert_eq!((on(Trigger::Juvenile, 0, s), on(Trigger::Juvenile, 0, child)), (0.0, 1.0));
        assert_eq!((on(Trigger::Adult, 0, s), on(Trigger::Adult, 0, child)), (1.0, 0.0));
        let ripe = state(&|s| s.gestation = 1.0);
        assert_eq!((on(Trigger::Reproductive, 12, s), on(Trigger::Reproductive, 12, ripe)), (0.0, 1.0));
        let wasted = state(&|s| s.condition = 0.6);
        assert_eq!((on(Trigger::Emaciated, 0, s), on(Trigger::Emaciated, 0, wasted)), (0.0, 1.0));
        let bitten = state(&|s| s.since_bitten = 5.0);
        assert_eq!((on(Trigger::Bitten, 15, s), on(Trigger::Bitten, 15, bitten)), (0.0, 1.0));
        assert_eq!(on(Trigger::Bitten, 0, bitten), 0.0, "long enough ago");
        let packed = state(&|s| s.crowded = true);
        assert_eq!((on(Trigger::Crowded, 0, s), on(Trigger::Crowded, 0, packed)), (0.0, 1.0));
        let night = state(&|s| s.light = 0.001);
        let noon = state(&|s| s.light = 1.0);
        assert_eq!((on(Trigger::Dark, 8, noon), on(Trigger::Dark, 8, night)), (0.0, 1.0));
        assert_eq!((on(Trigger::Bright, 8, noon), on(Trigger::Bright, 8, night)), (1.0, 0.0));
    }

    #[test]
    fn every_threshold_can_be_crossed_and_fades_in() {
        for level in 0..16 {
            for t in [Trigger::Hungry, Trigger::Sated, Trigger::Reproductive] {
                let m = modifier(t, level, 0, 1.0);
                let at = |x: f32| {
                    let fullness = if t == Trigger::Hungry { 1.0 - x } else { x };
                    m.activation(&State { fullness, gestation: x, ..calm() })
                };
                assert_eq!((at(0.0), at(1.0)), (0.0, 1.0), "{t:?} {level}");
                let mid = at(threshold(level));
                assert!((mid - 0.5).abs() < 1e-3, "{t:?} {level}: {mid}");
            }
        }
    }

    #[test]
    fn values_replace_and_later_slots_win() {
        let mut drives = [0.0; drive::COUNT];
        drives[drive::KIN] = -0.5;
        let mut restlessness = 0.8;
        let m = [
            Some(modifier(Trigger::Adult, 0, drive::KIN, 1.0)),
            Some(modifier(Trigger::Crowded, 0, drive::KIN, -1.0)),
            Some(modifier(Trigger::Adult, 0, drive::COUNT, 0.0)),
        ];
        let (mut d, mut r) = (drives, restlessness);
        apply(&m, &calm(), &mut d, &mut r);
        assert_eq!((d[drive::KIN], r), (1.0, 0.0));
        apply(&m, &State { crowded: true, ..calm() }, &mut drives, &mut restlessness);
        assert_eq!(drives[drive::KIN], -1.0, "the later one has the last word");
    }

    #[test]
    fn codes_and_descriptions() {
        assert_eq!(Trigger::from_code(0x70), None);
        assert_eq!(Trigger::from_code(0x0F), None);
        for t in Trigger::ALL {
            assert_eq!(Trigger::from_code(0xA0 | t.code()), Some(t));
        }
        let mut g = Genome::default();
        assert_eq!(describe(&g, 1), None);
        let at = slot_offset(1);
        g.0[at] = Trigger::Juvenile.code();
        g.0[at + 1] = drive::KIN as u8;
        g.0[at + 2] = 0xFF;
        assert_eq!(describe(&g, 1).unwrap(), "When juvenile, seek its own kind (100%)");
        g.0[at + 1] = drive::COUNT as u8;
        g.0[at + 2] = 0;
        assert_eq!(describe(&g, 1).unwrap(), "When juvenile, stop wandering");
        // A part's size, if it has that part.
        g.0[at + 1] = BEHAVIOURS as u8 + 2;
        assert!(!has_target(&g, g.0[at + 1]) && !changes_part(&g, 2));
        assert!(describe(&g, 1).unwrap().contains("part 3, which it doesn't have"));
        g.0[parts::slot_offset(2)] = 0x10 | PartKind::Fin.code();
        g.0[parts::slot_offset(2) + 1] = 0x80;
        assert!(has_target(&g, g.0[at + 1]) && changes_part(&g, 2) && !changes_part(&g, 1));
        assert_eq!(describe(&g, 1).unwrap(), "When juvenile, shed its fins");
        g.0[at + 2] = 0xFF;
        assert_eq!(describe(&g, 1).unwrap(), "When juvenile, grow its fins to 100% size");
        assert_eq!(target_gene(g.0[at + 1]), Some(parts::slot_offset(2) + 1));
        // How often it mates.
        g.0[at + 1] = SEX as u8;
        assert_eq!(target_gene(SEX as u8), Some(gene::SEX));
        assert_eq!(describe(&g, 1).unwrap(), "When juvenile, mate 100% of the time");
        let (all, mut state) = (decode_all(&g), State::default());
        assert_eq!(sex(&all, &state, 0.2), 1.0);
        state.grown = true;
        assert_eq!(sex(&all, &state, 0.2), 0.2);
        let (mut drives, mut restless) = ([0.0; drive::COUNT], 0.5);
        apply(&all, &State::default(), &mut drives, &mut restless);
        assert_eq!((drives, restless), ([0.0; drive::COUNT], 0.5), "it changes nothing else");
        g.0[at + 1] = TARGETS as u8;
        assert_eq!(describe(&g, 1), None, "no such target");
    }
}
