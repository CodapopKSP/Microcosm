//! `--gallery`: a paused world with rows of organisms, each row sweeping one gene from 00 to FF.
//! Used to check that the art for each part and trait reads clearly and scales smoothly.

use evo_core::genome::gene;
use evo_core::parts::{BodyShape, PartKind, slot_offset};
use evo_core::rng::Rng;
use evo_core::{Config, Genome, Organism, World};

const COLUMNS: usize = 9;
const SPACING: f32 = 48.0;
const TOP: f32 = 180.0;
const LEFT: f32 = 1000.0;

/// Camera x and zoom that frame the gallery (y comes from `view_for`).
const VIEW: (f32, f32, f32) = (LEFT + SPACING * 4.0, 0.0, 0.3);

/// Rows: label and how to set the swept gene (value 0..=255).
type Setter = fn(&mut Genome, u8);

/// Put a part in slot `k`: kind, symmetry (0 single, 1 pair, 2–5 rings of 3–6), size, placement
/// (`where` 0–5 segment, 6 every segment, 7 on the previous part; angle 0–31, 0 = forward).
fn set_part(g: &mut Genome, k: usize, kind: PartKind, sym: u8, size: u8, place: u8, angle: u8) {
    let o = slot_offset(k);
    g.0[o] = sym << 4 | kind.code();
    g.0[o + 1] = size;
    g.0[o + 2] = place << 5 | angle;
}

/// Turn the part in slot `k` partway into `other` (a kind related to it): the swept value
/// 0–255 runs from not at all to almost all the way.
fn set_form(g: &mut Genome, k: usize, other: PartKind, v: u8) {
    let o = slot_offset(k);
    let kind = PartKind::from_code(g.0[o]).expect("a part to change");
    let path = kind.path_to(other).expect("related kinds");
    g.0[o + 3] = path << 6 | (v / 4);
}

pub fn rows() -> Vec<(&'static str, Setter)> {
    vec![
        ("Flagellum", |g, v| {
            set_part(g, 0, PartKind::Flagellum, 0, v, 0, 16)
        }),
        ("Cilia bands", |g, v| {
            set_part(g, 0, PartKind::Cilia, 1, v, 0, 8)
        }),
        ("Tentacles", |g, v| {
            set_part(g, 0, PartKind::Tentacle, 2, v, 0, 2)
        }),
        ("Fronds", |g, v| set_part(g, 0, PartKind::Frond, 1, v, 0, 7)),
        ("Fins", |g, v| set_part(g, 0, PartKind::Fin, 1, v, 0, 11)),
        ("Tail fluke", |g, v| {
            g.0[gene::ELONGATION] = 0x60;
            set_part(g, 0, PartKind::Fluke, 0, v, 0, 16)
        }),
        ("Legs", |g, v| {
            g.0[gene::ELONGATION] = 0x80;
            g.0[gene::SEGMENTS] = 0x60;
            set_part(g, 0, PartKind::Leg, 1, v, 6, 10)
        }),
        ("Holdfast", |g, v| {
            set_part(g, 0, PartKind::Holdfast, 0, v, 0, 24)
        }),
        ("Stalked eye", |g, v| {
            set_part(g, 0, PartKind::Stalk, 0, v, 0, 5);
            set_part(g, 1, PartKind::Eye, 0, 0xC0, 7, 0);
        }),
        ("Fronds on tentacles", |g, v| {
            // Parts on a swaying tip should ride along with it.
            set_part(g, 0, PartKind::Tentacle, 2, v, 0, 4);
            set_part(g, 1, PartKind::Frond, 0, 0x60, 7, 0);
        }),
        ("Eyes", |g, v| set_part(g, 0, PartKind::Eye, 1, v, 0, 3)),
        ("Antennae", |g, v| {
            set_part(g, 0, PartKind::Antenna, 1, v, 0, 2)
        }),
        ("Lure", |g, v| set_part(g, 0, PartKind::Lure, 0, v, 0, 4)),
        ("Spines", |g, v| set_part(g, 0, PartKind::Spine, 5, v, 0, 3)),
        ("Jaws", |g, v| {
            g.0[gene::HUNT] = 0xC0;
            g.0[gene::PHOTO] = 0x20;
            set_part(g, 0, PartKind::Jaw, 1, v, 0, 2)
        }),
        ("Shell plates", |g, v| {
            set_part(g, 0, PartKind::Shell, 4, v, 0, 0)
        }),
        ("Elongation", |g, v| g.0[gene::ELONGATION] = v),
        ("Segments", |g, v| {
            g.0[gene::ELONGATION] = 0x20;
            g.0[gene::SEGMENTS] = v;
        }),
        ("Hunting mouth", |g, v| {
            g.0[gene::HUNT] = v;
            g.0[gene::PHOTO] = 255 - v;
            // A pink body with fronds: leaves should stay leaf-coloured as photosynthesis weakens.
            g.0[gene::HUE] = 0xEA;
            g.0[gene::SATURATION] = 0xC0;
            set_part(g, 0, PartKind::Frond, 1, 0x80, 0, 7)
        }),
        ("Scavenging", |g, v| {
            g.0[gene::SCAVENGE] = v;
            g.0[gene::PHOTO] = 255 - v;
        }),
        ("Oxygenic share", |g, v| {
            g.0[gene::OXYGENIC] = v;
            set_part(g, 0, PartKind::Frond, 1, 0x80, 0, 7)
        }),
        ("Toxin", |g, v| g.0[gene::TOXIN] = v),
        ("Nitrogen fixation", |g, v| g.0[gene::FIXATION] = v),
    ]
}

/// Rows below the animation rows: parts partway to a related kind, from not at all (left) to
/// almost all the way (right). (After the others, so the manual's crops keep their rows.)
pub fn form_rows() -> Vec<(&'static str, Setter)> {
    vec![
        ("Flagellum → tentacle", |g, v| {
            set_part(g, 0, PartKind::Flagellum, 0, 0xC0, 0, 16);
            set_form(g, 0, PartKind::Tentacle, v);
        }),
        ("Frond → fin", |g, v| {
            set_part(g, 0, PartKind::Frond, 1, 0xA0, 0, 9);
            set_form(g, 0, PartKind::Fin, v);
        }),
        ("Fin → leg", |g, v| {
            set_part(g, 0, PartKind::Fin, 1, 0xA0, 0, 10);
            set_form(g, 0, PartKind::Leg, v);
        }),
        ("Eye → lure", |g, v| {
            set_part(g, 0, PartKind::Eye, 0, 0xC0, 0, 3);
            set_form(g, 0, PartKind::Lure, v);
        }),
        ("Spine → jaw", |g, v| {
            g.0[gene::HUNT] = 0xC0;
            g.0[gene::PHOTO] = 0x20;
            set_part(g, 0, PartKind::Spine, 1, 0xC0, 0, 2);
            set_form(g, 0, PartKind::Jaw, v);
        }),
        ("Flagellum → cilia band", |g, v| {
            set_part(g, 0, PartKind::Flagellum, 0, 0xC0, 0, 16);
            set_form(g, 0, PartKind::Cilia, v);
        }),
        ("Cilia band → fin", |g, v| {
            set_part(g, 0, PartKind::Cilia, 1, 0xC0, 0, 8);
            set_form(g, 0, PartKind::Fin, v);
        }),
        ("Fin → tail fluke", |g, v| {
            g.0[gene::ELONGATION] = 0x60;
            set_part(g, 0, PartKind::Fin, 0, 0xC0, 0, 16);
            set_form(g, 0, PartKind::Fluke, v);
        }),
        ("Leg → holdfast", |g, v| {
            set_part(g, 0, PartKind::Leg, 1, 0xC0, 0, 12);
            set_form(g, 0, PartKind::Holdfast, v);
        }),
        ("Tentacle → antenna", |g, v| {
            set_part(g, 0, PartKind::Tentacle, 1, 0xC0, 0, 2);
            set_form(g, 0, PartKind::Antenna, v);
        }),
        ("Stalk → antenna", |g, v| {
            set_part(g, 0, PartKind::Stalk, 1, 0xC0, 0, 3);
            set_form(g, 0, PartKind::Antenna, v);
        }),
        ("Eye → antenna", |g, v| {
            set_part(g, 0, PartKind::Eye, 1, 0xC0, 0, 3);
            set_form(g, 0, PartKind::Antenna, v);
        }),
        ("Spine → shell plate", |g, v| {
            set_part(g, 0, PartKind::Spine, 4, 0xC0, 0, 0);
            set_form(g, 0, PartKind::Shell, v);
        }),
        ("Tentacle → holdfast", |g, v| {
            set_part(g, 0, PartKind::Tentacle, 1, 0xC0, 0, 4);
            set_form(g, 0, PartKind::Holdfast, v);
        }),
        ("Holdfast → spine", |g, v| {
            set_part(g, 0, PartKind::Holdfast, 1, 0xE0, 0, 4);
            set_form(g, 0, PartKind::Spine, v);
        }),
        ("Frond → tail fluke", |g, v| {
            set_part(g, 0, PartKind::Frond, 1, 0xC0, 0, 7);
            set_form(g, 0, PartKind::Fluke, v);
        }),
        ("Stalk → spine", |g, v| {
            set_part(g, 0, PartKind::Stalk, 1, 0xE0, 0, 4);
            set_form(g, 0, PartKind::Spine, v);
        }),
    ]
}

/// Rows of animations between the gene rows and the form rows.
const ANIMATION_ROWS: usize = 6;

pub fn build() -> World {
    let mut config = Config::default();
    config.population.initial = 0;
    config.events.enabled = false;
    let mut world = World::new(config);
    let config = world.config.clone();
    let h = config.world.height;
    let base = world.ancestor;
    let mut id = 1_000_000;
    let genes = rows().len();
    let form_rows = form_rows()
        .into_iter()
        .enumerate()
        .map(|(k, r)| (genes + ANIMATION_ROWS + k, r));
    for (row, (_, set)) in rows().into_iter().enumerate().chain(form_rows) {
        for col in 0..COLUMNS {
            let value = ((col * 255) / (COLUMNS - 1)) as u8;
            let mut genome = base;
            genome.0[gene::SIZE] = 0x40; // radius 4, big enough to see detail
            set(&mut genome, value);
            let x = LEFT + col as f32 * SPACING;
            let y = h - TOP - row as f32 * SPACING;
            let traits = evo_core::Traits::decode(&genome, &config);
            let mut o = Organism::new(
                id,
                0,
                0,
                0,
                genome,
                0,
                &config,
                glam::Vec2::new(x, y),
                traits.full_mass,
                traits.full_mass,
                Rng::new(id),
                0,
            );
            o.heading = 0.0;
            o.steer_heading = 0.0;
            world.organisms.push(o);
            id += 1;
        }
    }
    animation_rows(&mut world, genes, &mut id);
    let row = genes + ANIMATION_ROWS + self::form_rows().len();
    symbiosis_row(&mut world, row, &mut id);
    burst_row(&mut world, row + 1, &mut id);
    emaciated_row(&mut world, row + 2, &mut id);
    world
}

/// Rows after the form rows (the symbiosis row, the bursting row and the emaciated row).
const SYMBIOSIS_ROWS: usize = 3;

/// A row of pale hosts carrying others inside: none, then one to four algae, a parasite, a
/// mix, a small swimmer (its parts tucked in), and a green host whose pigment hides them. The
/// world is paused, so nothing flows between them: each is given how it's treating its host
/// (as `symbiosis::effect` measures it), to show that too. The lone alga helps a little, the
/// other algae more, the parasite harms, and the swimmer does neither.
fn symbiosis_row(world: &mut World, row: usize, id: &mut u64) {
    let config = world.config.clone();
    let y = config.world.height - TOP - row as f32 * SPACING;
    let mut host_g = world.ancestor;
    host_g.0[gene::SIZE] = 0x60;
    host_g.0[gene::SATURATION] = 0x20;
    host_g.0[gene::HUE] = 0xA0;
    host_g.0[gene::PHOTO] = 0;
    host_g.0[gene::HUNT] = 0xFF;
    let alga = world.ancestor;
    let mut parasite = world.ancestor;
    parasite.0[gene::HUE] = 0x00;
    parasite.0[gene::PHOTO] = 0;
    parasite.0[gene::TAKE] = 0xFF;
    let mut swimmer = world.ancestor;
    swimmer.0[gene::HUE] = 0x30;
    set_part(&mut swimmer, 0, PartKind::Flagellum, 0, 0xA0, 0, 16);
    let mut green_host = host_g;
    green_host.0[gene::HUE] = 0x55;
    green_host.0[gene::SATURATION] = 0xC0;
    green_host.0[gene::PHOTO] = 0xFF;
    green_host.0[gene::HUNT] = 0;
    let (helps, harms) = ((alga, 0.6), (parasite, -0.8));
    let columns: [(Genome, Vec<(Genome, f32)>); COLUMNS] = [
        (host_g, vec![]),
        (host_g, vec![(alga, 0.15)]),
        (host_g, vec![helps; 2]),
        (host_g, vec![helps; 3]),
        (host_g, vec![helps; 4]),
        (host_g, vec![harms]),
        (host_g, vec![helps, harms, helps]),
        (host_g, vec![(swimmer, 0.0)]),
        (green_host, vec![helps; 2]),
    ];
    let make = |genome: Genome, id: u64, pos: glam::Vec2| {
        let traits = evo_core::Traits::decode(&genome, &config);
        Organism::new(
            id,
            0,
            0,
            0,
            genome,
            0,
            &config,
            pos,
            traits.full_mass,
            traits.full_mass,
            Rng::new(id),
            0,
        )
    };
    for (col, (host, inside)) in columns.into_iter().enumerate() {
        let pos = glam::Vec2::new(LEFT + col as f32 * SPACING, y);
        let mut o = make(host, *id, pos);
        *id += 1;
        o.heading = 0.0;
        o.steer_heading = 0.0;
        let met = &config.metabolism;
        let basal = met.basal * o.mass.powf(met.size_scaling) * o.traits.upkeep;
        for (k, (g, effect)) in inside.into_iter().enumerate() {
            let mut i = make(g, *id, pos);
            *id += 1;
            i.host_flow = effect * 0.1 * basal;
            i.pos = pos + evo_core::symbiosis::rest_offset(
                k,
                0.0,
                o.radius,
                &BodyShape::new(o.traits.elongation, o.traits.segments),
            );
            i.activity = evo_core::organism::Activity::Inside;
            o.inclusions.push(i);
        }
        world.organisms.push(o);
    }
}

/// A newborn bursting out of the host its parent lives in, frozen at nine stages: pushing the
/// wall out, tearing it, slipping out, and the wall healing. The sizes are ones that happen in
/// the game (the parent as big as may live inside).
fn burst_row(world: &mut World, row: usize, id: &mut u64) {
    use crate::render::{BURST_HEAL, BURST_OUT, BURST_PUSH};
    use evo_core::world::{Fx, FxBurst, FxKind};
    let config = world.config.clone();
    let y = config.world.height - TOP - row as f32 * SPACING;
    let mut host_g = world.ancestor;
    host_g.0[gene::SIZE] = 0x70;
    host_g.0[gene::SATURATION] = 0x20;
    host_g.0[gene::HUE] = 0xA0;
    host_g.0[gene::PHOTO] = 0;
    host_g.0[gene::HUNT] = 0xFF;
    let make = |genome: Genome, id: u64, pos: glam::Vec2, radius: Option<f32>| {
        let traits = evo_core::Traits::decode(&genome, &config);
        let mass = radius.map_or(traits.full_mass, |r| r * r);
        let rng = Rng::new(id);
        let mut o = Organism::new(id, 0, 0, 0, genome, 0, &config, pos, mass, mass, rng, 0);
        o.heading = 0.0;
        o.steer_heading = 0.0;
        o
    };
    let after = BURST_OUT - BURST_PUSH;
    let times = [
        0.0,
        0.4 * BURST_PUSH,
        0.7 * BURST_PUSH,
        0.97 * BURST_PUSH,
        BURST_PUSH + 0.15 * after,
        BURST_PUSH + 0.4 * after,
        BURST_OUT,
        0.5 * (BURST_OUT + BURST_HEAL),
        BURST_HEAL,
    ];
    for (col, secs) in times.into_iter().enumerate() {
        let tick = world.tick - (secs / config.time.dt).round() as u64;
        let pos = glam::Vec2::new(LEFT + col as f32 * SPACING, y);
        let mut host = make(host_g, *id, pos, None);
        let r = host.radius * 0.15;
        let guest = make(world.ancestor, *id + 1, pos, Some(r));
        let shape = BodyShape::new(host.traits.elongation, host.traits.segments);
        let exit = evo_core::symbiosis::rest_offset(0, 0.0, 1.0, &shape).to_angle();
        // As far as it has drifted since.
        let away = glam::Vec2::from_angle(exit) * (host.radius + r + 0.5 + 2.0 * secs);
        let mut child = make(world.ancestor, *id + 2, pos + away, Some(r));
        child.parent = guest.id;
        world.fx.push(Fx {
            kind: FxKind::Burst,
            pos,
            radius: host.radius,
            color: host.traits.color,
            tick,
            body: None,
            burst: Some(FxBurst {
                host: host.id,
                child: child.id,
                heading: 0.0,
                exit,
                first: true,
            }),
        });
        host.inclusions.push(guest);
        world.organisms.push(host);
        world.organisms.push(child);
        *id += 3;
    }
}

/// Rows below the gene rows showing the budding, dying, swallowing, bitten and grasping
/// animations frozen at nine stages.
fn animation_rows(world: &mut World, first_row: usize, id: &mut u64) {
    use crate::render::{BUD_TIME, CORPSE_BURST, GRASP_TIME, SPROUT_TIME};
    use evo_core::world::{Fx, FxBody, FxKind};
    let config = world.config.clone();
    let dt = config.time.dt;
    let h = config.world.height;
    // The world is paused, so each animation stays at the stage it started at.
    world.tick = 10_000;
    let now = world.tick;
    let ago = |secs: f32| now - (secs / dt).round() as u64;
    let mut base = world.ancestor;
    base.0[gene::SIZE] = 0x40;
    base.0[gene::PATTERN] = 0x50;
    let y_of = |row: usize| h - TOP - row as f32 * SPACING;

    // Dividing, with its parts growing out afterwards: a small bud, then fission (two halves).
    let budding = BUD_TIME + SPROUT_TIME;
    for (k, offspring_size) in [0xD0u8, 0xFF].into_iter().enumerate() {
        let mut genome = base;
        genome.0[gene::OFFSPRING_SIZE] = offspring_size;
        set_part(&mut genome, 0, PartKind::Cilia, 1, 0x90, 0, 8);
        let traits = evo_core::Traits::decode(&genome, &config);
        let child_mass = traits.child_mass;
        let parent_mass = traits.full_mass - child_mass;
        let y = y_of(first_row + k);
        for col in 0..COLUMNS {
            let stage = col as f32 / (COLUMNS - 1) as f32;
            let x = LEFT + col as f32 * SPACING - 6.0;
            let make = |id: u64, pos: glam::Vec2, mass: f32| {
                let mut o = Organism::new(
                    id,
                    0,
                    0,
                    0,
                    genome,
                    0,
                    &config,
                    pos,
                    mass,
                    mass,
                    Rng::new(id),
                    0,
                );
                o.heading = 0.0;
                o.steer_heading = 0.0;
                o
            };
            let mut parent = make(*id, glam::Vec2::new(x, y), parent_mass);
            parent.budded_tick = ago(stage * budding);
            parent.bud_scale = (traits.full_mass / parent_mass).sqrt();
            let offset = glam::Vec2::new(parent.radius + child_mass.sqrt() + 0.5, 0.0);
            let mut child = make(*id + 1, parent.pos + offset, child_mass);
            child.born = ago(stage * budding);
            child.bud_offset = offset;
            world.organisms.push(parent);
            world.organisms.push(child);
            *id += 2;
        }
    }

    // Dying: the colours drain to grey.
    let traits = evo_core::Traits::decode(&base, &config);
    let y = y_of(first_row + 2);
    for col in 0..COLUMNS {
        // One bursting open, then the four ways they do, then one partly eaten
        // and one fading away.
        let (secs, kind, left) = match col {
            0..3 => (CORPSE_BURST * [0.0, 0.35, 0.6][col], 0, 1.0),
            3..7 => (5.0, col as u32 - 3, 1.0),
            _ => (5.0, col as u32 - 6, [0.6, 0.15][col - 7]),
        };
        let pos = glam::Vec2::new(LEFT + col as f32 * SPACING, y);
        let value = traits.full_mass * 2.0;
        world.carcasses.push(evo_core::organism::Carcass {
            part_sizes: None,
            pos,
            prev_pos: pos,
            vel: glam::Vec2::ZERO,
            energy: value * left,
            radius: traits.full_radius,
            color: traits.color,
            species: 0,
            initial_energy: value,
            nutrients: 0.0,
            heading: 0.0,
            genome: base,
            seed: (120 + kind) as f32 / 1000.0,
            hurt_tick: 0,
            hurt_dir: 0.0,
            died_tick: ago(secs),
        });
    }

    // Swallowed whole: the prey slides into a hunter's mouth, passes inside and is digested.
    let y = y_of(first_row + 3);
    let mut hunter = base;
    hunter.0[gene::SIZE] = 0x58;
    hunter.0[gene::PHOTO] = 0x20;
    hunter.0[gene::HUNT] = 0xC0;
    hunter.0[gene::HUE] = 0xE0;
    let hunter_traits = evo_core::Traits::decode(&hunter, &config);
    // Seconds since the swallow: the quick slide and entry first, then digestion.
    let times = [0.0, 0.08, 0.16, 0.25, 0.35, 0.5, 1.2, 2.0, 2.7];
    for (col, &secs) in times.iter().enumerate().take(COLUMNS) {
        let mut o = Organism::new(
            *id,
            0,
            0,
            0,
            hunter,
            0,
            &config,
            glam::Vec2::new(LEFT + col as f32 * SPACING - 4.0, y),
            hunter_traits.full_mass,
            hunter_traits.full_mass,
            Rng::new(*id),
            0,
        );
        o.heading = 0.0;
        o.steer_heading = 0.0;
        let prey_at = o.pos + glam::Vec2::new(o.radius + traits.full_radius + 1.0, 0.0);
        world.fx.push(Fx {
            kind: FxKind::Engulf,
            pos: prey_at,
            radius: traits.full_radius,
            color: traits.color,
            tick: ago(secs),
            body: Some(FxBody {
                part_sizes: None,
                genome: base,
                heading: 0.0,
                seed: col as f32 * 0.13,
                hunter: Some(o.id),
                hunter_radius: o.radius,
                alive: false,
            }),
            burst: None,
        });
        world.organisms.push(o);
        *id += 1;
    }

    // Bitten: live organisms (left) and carcasses being eaten (right), from the moment of the
    // bite until the effect is gone.
    let y = y_of(first_row + 4);
    for col in 0..COLUMNS {
        let stage = col as f32 / (COLUMNS - 1) as f32;
        let pos = glam::Vec2::new(LEFT + col as f32 * SPACING, y);
        if col % 2 == 0 {
            let mut o = Organism::new(
                *id,
                0,
                0,
                0,
                base,
                0,
                &config,
                pos,
                traits.full_mass,
                traits.full_mass,
                Rng::new(*id),
                0,
            );
            o.heading = 0.0;
            // Opening, open, and healing.
            let secs = stage * 1.8;
            o.torn_tick = ago(secs);
            o.tear = (secs / 0.3 + 0.1).min((1.8 - secs) / 1.2 + 0.1).clamp(0.0, 1.0);
            o.hurt_dir = 0.6;
            world.organisms.push(o);
            *id += 1;
        } else {
            let value = traits.full_mass * 2.0;
            world.carcasses.push(evo_core::organism::Carcass {
                part_sizes: None,
                pos,
                prev_pos: pos,
                vel: glam::Vec2::ZERO,
                energy: value * 0.7,
                radius: traits.full_radius,
                color: traits.color,
                species: 0,
                initial_energy: value,
                nutrients: 0.0,
                heading: 0.0,
                genome: base,
                seed: col as f32 * 0.11,
                hurt_tick: ago(stage * 0.5).max(1),
                hurt_dir: 0.6,
                died_tick: ago(5.0),
            });
        }
    }

    // Grasping: a tentacle closing on prey behind (first columns), then holding prey around the
    // body, one more at a time, each tentacle its own.
    let mut hunter = base;
    hunter.0[gene::PHOTO] = 0x20;
    hunter.0[gene::HUNT] = 0xC0;
    hunter.0[gene::HUE] = 0xE0;
    set_part(&mut hunter, 0, PartKind::Tentacle, 2, 0xB0, 0, 16);
    let traits = evo_core::Traits::decode(&hunter, &config);
    let mut prey = base;
    prey.0[gene::SIZE] = 0x28;
    let prey_mass = evo_core::Traits::decode(&prey, &config).full_mass;
    let y = y_of(first_row + 5);
    for col in 0..COLUMNS {
        let x = LEFT + col as f32 * SPACING;
        let closing = (col as f32 / 4.0).min(1.0);
        let held = if col < 5 { 1 } else { (col - 3).min(3) };
        let mut o = Organism::new(
            *id,
            0,
            0,
            0,
            hunter,
            0,
            &config,
            glam::Vec2::new(x, y),
            traits.full_mass,
            1.0,
            Rng::new(*id),
            0,
        );
        o.heading = 0.0;
        o.steer_heading = 0.0;
        *id += 1;
        for (k, zone) in traits.grasps[..traits.grasp_count as usize]
            .iter()
            .enumerate()
            .take(held)
        {
            let base_at = glam::Vec2::new(zone.x, zone.y) * o.radius;
            let turn = if col < 5 { 0.5 } else { 0.9 - 0.2 * col as f32 };
            let dir = glam::Vec2::from_angle(base_at.to_angle() + turn);
            let at = o.pos + base_at + dir * (zone.radius * o.radius * 0.7);
            o.grasps.resize(k + 1, evo_core::organism::Grasp::default());
            o.grasps[k] = evo_core::organism::Grasp {
                pos: at,
                radius: prey_mass.sqrt(),
                since: ago(closing * GRASP_TIME),
                tick: now,
                organism: Some(*id),
                spot: None,
            };
            let mut p = Organism::new(
                *id,
                0,
                0,
                0,
                prey,
                0,
                &config,
                at,
                prey_mass,
                prey_mass,
                Rng::new(*id),
                0,
            );
            p.heading = 0.0;
            world.organisms.push(p);
            *id += 1;
        }
        world.organisms.push(o);
    }
}

/// Wasting away: three bodies, each from a healthy weight to the least it starves down to.
fn emaciated_row(world: &mut World, row: usize, id: &mut u64) {
    let config = world.config.clone();
    let y = config.world.height - TOP - row as f32 * SPACING;
    let mut base = world.ancestor;
    base.0[gene::SIZE] = 0x40;
    base.0[gene::PATTERN] = 0x50;
    let traits = evo_core::Traits::decode(&base, &config);
    for col in 0..COLUMNS {
        let mut genome = base;
        // (A round body, a long one and a segmented one, each in three states.)
        genome.0[gene::ELONGATION] = [0, 0x90, 0x60][col / 3];
        genome.0[gene::SEGMENTS] = [0, 0, 0x60][col / 3];
        let mass = traits.adult_mass;
        let mut o = Organism::new(
            *id,
            0,
            0,
            0,
            genome,
            0,
            &config,
            glam::Vec2::new(LEFT + col as f32 * SPACING, y),
            mass,
            mass,
            Rng::new(*id),
            0,
        );
        o.heading = 0.0;
        o.set_mass(mass * [1.0, 0.7, 0.4][col % 3]);
        o.energy = o.max_energy() * [0.8, 0.4, 0.1][col % 3];
        o.hp = o.max_hp();
        world.organisms.push(o);
        *id += 1;
    }
}

/// The gallery's view centre depends on the world height, so compute it at runtime.
pub fn view_for(config: &Config) -> (f32, f32, f32) {
    let rows = (rows().len() + ANIMATION_ROWS + form_rows().len() + SYMBIOSIS_ROWS) as f32;
    (
        VIEW.0,
        config.world.height - TOP - (rows - 1.0) * SPACING * 0.5,
        VIEW.2,
    )
}
