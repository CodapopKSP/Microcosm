//! The auto camera: goes from scene to scene on its own, for streaming.
//!
//! It settles on a lively spot, holding still or panning slowly, then visits the most
//! interesting organisms there one at a time (a different species each, if it can), and then
//! pulls back and travels to another spot. World events interrupt it, each framed to fit.

use std::collections::{HashMap, HashSet, VecDeque};

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use evo_core::World;
use evo_core::events::WorldEvent;
use evo_core::organism::Organism;
use evo_core::rng::Rng;
use evo_core::stats::{Event, EventKind};

use crate::camera::{CameraState, MIN_ZOOM, max_zoom, view_bounds};
use crate::sim::{Selection, SimState};

/// Seconds spent looking at a scene as a whole before visiting its organisms.
const SCENE_HOLD: f32 = 14.0;
/// Seconds spent with each organism.
const SUBJECT_HOLD: f32 = 30.0;
/// Seconds to stay where an organism died before moving on.
const LINGER: f32 = 3.0;
/// Most organisms visited in one scene.
const MAX_SUBJECTS: usize = 4;
/// Size of an ordinary scene (world units across the window's shorter side).
const SCENE_EXTENT: (f32, f32) = (260.0, 420.0);
/// An organism's radius as a share of the window's shorter side, when visiting it...
const SUBJECT_SIZE: f32 = 0.045;
/// ...but always showing at least this much around it.
const MIN_SUBJECT_EXTENT: f32 = 90.0;
/// An event stays on screen at least this long before another may interrupt it.
const MIN_EVENT_HOLD: f32 = 12.0;
/// Seconds an event is worth going to, if something else is on.
const EVENT_EXPIRES: f32 = 90.0;
/// How fast the camera glides, in units of [`Path::length`] per second: between
/// organisms, to another scene, and to an event.
const GLIDE_SPEED: f32 = 0.55;
const TRAVEL_SPEED: f32 = 0.37;
const EVENT_GLIDE_SPEED: f32 = 0.85;

fn vec(p: glam::Vec2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

/// A path between two views that pulls back on the way when they're far apart, so the scenery
/// goes by at an even pace (van Wijk & Nuij, "Smooth and efficient zooming and panning").
/// Views are (center, extent).
struct Path {
    from: (Vec2, f32),
    to: (Vec2, f32),
    distance: f64,
    r0: f64,
    length: f64,
}

impl Path {
    /// How much it pulls back.
    const RHO: f64 = 1.25;

    fn new(from: (Vec2, f32), to: (Vec2, f32)) -> Self {
        let (w0, w1) = (from.1 as f64, to.1 as f64);
        let distance = from.0.distance(to.0) as f64;
        let rho2 = Self::RHO * Self::RHO;
        let (r0, length) = if distance < 1e-3 * w0.min(w1) {
            (0.0, (w1 / w0).ln().abs() / Self::RHO)
        } else {
            let pull = rho2 * rho2 * distance * distance;
            let b0 = (w1 * w1 - w0 * w0 + pull) / (2.0 * w0 * rho2 * distance);
            let b1 = (w1 * w1 - w0 * w0 - pull) / (2.0 * w1 * rho2 * distance);
            let (r0, r1) = (-b0.asinh(), -b1.asinh());
            (r0, (r1 - r0) / Self::RHO)
        };
        Self { from, to, distance, r0, length }
    }

    /// The view a share `f` (0..1) of the way along.
    fn at(&self, f: f32) -> (Vec2, f32) {
        let (w0, w1) = (self.from.1 as f64, self.to.1 as f64);
        if f >= 1.0 {
            return self.to;
        }
        if self.distance < 1e-3 * w0.min(w1) {
            let extent = w0 * (w1 / w0).powf(f as f64);
            return (self.from.0.lerp(self.to.0, f), extent as f32);
        }
        let r = self.r0 + Self::RHO * self.length * f as f64;
        let along = w0 / (Self::RHO * Self::RHO * self.distance)
            * (self.r0.cosh() * r.tanh() - self.r0.sinh());
        let extent = w0 * self.r0.cosh() / r.cosh();
        (self.from.0.lerp(self.to.0, along as f32), extent as f32)
    }
}

/// A move under way to the current shot.
struct Glide {
    from: (Vec2, f32),
    elapsed: f32,
    duration: f32,
}

/// A place to look at.
#[derive(Clone, Debug)]
struct Scene {
    center: Vec2,
    /// World units across the window's shorter side.
    extent: f32,
    /// Pans from `center - pan` to `center + pan` (zero: holds still).
    pan: Vec2,
    hold: f32,
    /// Visit organisms here afterwards.
    visit: bool,
    /// The species to visit first, if it's about one.
    lead: Option<u32>,
    /// How much it matters, if it's an event: from [`URGENT`] up it interrupts.
    event: Option<u8>,
}

/// New species, and things that end, wait for the current scene to end; the rest don't.
const MINOR: u8 = 0;
const URGENT: u8 = 1;
const CATACLYSM: u8 = 2;

impl Scene {
    fn event(center: Vec2, extent: f32, hold: f32, rank: u8) -> Self {
        Self {
            center,
            extent,
            pan: Vec2::ZERO,
            hold,
            visit: false,
            lead: None,
            event: Some(rank),
        }
    }

    fn then_visit(mut self, lead: Option<u32>) -> Self {
        self.visit = true;
        self.lead = lead;
        self
    }

    fn view(&self, held: f32) -> (Vec2, f32) {
        let t = (held / self.hold).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        (self.center + self.pan * (2.0 * t - 1.0), self.extent)
    }
}

enum Shot {
    /// The scene as a whole.
    Wide,
    Subject {
        id: u64,
        /// Where it was last seen.
        at: Vec2,
        extent: f32,
    },
}

#[derive(Resource)]
pub struct Director {
    /// Was running last frame.
    on: bool,
    rng: Rng,
    /// Events already seen (so it only reacts to new ones).
    seen_events: u64,
    /// The most important event not gone to yet, and the seconds it's still worth it.
    pending: Option<(Scene, f32)>,
    scene: Option<Scene>,
    shot: Shot,
    glide: Option<Glide>,
    /// Seconds in this shot since the camera arrived.
    held: f32,
    /// Species still to visit in this scene.
    queue: VecDeque<u32>,
    /// Organisms already visited in this scene.
    visited: Vec<u64>,
    /// The organism it last selected (any other selection is the user's).
    shown: Option<u64>,
    recent_spots: VecDeque<Vec2>,
    recent_species: VecDeque<u32>,
}

impl Director {
    pub fn new(seed: u64) -> Self {
        Self {
            on: false,
            rng: Rng::new(seed),
            seen_events: 0,
            pending: None,
            scene: None,
            shot: Shot::Wide,
            glide: None,
            held: 0.0,
            queue: VecDeque::new(),
            visited: Vec::new(),
            shown: None,
            recent_spots: VecDeque::new(),
            recent_species: VecDeque::new(),
        }
    }

    /// Advance by `dt` real seconds from the current `view`; returns the view to show.
    /// `aspect` is the window's longer side over its shorter one, as (x, y).
    fn update(
        &mut self,
        world: &World,
        alpha: f32,
        selection: &mut Selection,
        view: (Vec2, f32),
        aspect: Vec2,
        dt: f32,
    ) -> (Vec2, f32) {
        if !self.on {
            self.on = true;
            self.seen_events = world.events.count;
            self.pending = None;
            self.scene = None;
            self.queue.clear();
            self.shown = None;
            selection.organism = None;
        }
        if let Some((_, left)) = &mut self.pending {
            *left -= dt;
            if *left <= 0.0 {
                self.pending = None;
            }
        }
        self.note_events(world, view.0);

        // An organism the user picked is visited like any other.
        if selection.organism != self.shown
            && let Some(o) = selection.organism.and_then(|id| world.find(id))
        {
            self.scene.get_or_insert_with(|| Scene {
                center: vec(o.pos),
                extent: SCENE_EXTENT.1,
                pan: Vec2::ZERO,
                hold: SCENE_HOLD,
                visit: true,
                lead: None,
                event: None,
            });
            self.visit(o, selection, view);
        }

        let busy = matches!(self.shot, Shot::Wide)
            && self.held < MIN_EVENT_HOLD
            && self.scene.as_ref().is_some_and(|s| s.event >= Some(URGENT));
        let urgent = self.pending.as_ref().is_some_and(|(s, _)| s.event >= Some(URGENT));
        if self.scene.is_none() || (urgent && !busy) {
            self.next_scene(world, selection, view, aspect);
        } else if self.shot_over(world) {
            self.next_shot(world, selection, view, aspect);
        }

        // Where the shot is now (its subject may be moving).
        let goal = match &mut self.shot {
            Shot::Wide => match &self.scene {
                Some(scene) => scene.view(self.held),
                None => view,
            },
            Shot::Subject { id, at, extent } => {
                if let Some(o) = world.find(*id) {
                    *at = vec(o.prev_pos.lerp(o.pos, alpha));
                }
                (*at, *extent)
            }
        };
        let Some(glide) = &mut self.glide else {
            self.held += dt;
            return goal;
        };
        glide.elapsed += dt;
        let p = (glide.elapsed / glide.duration).min(1.0);
        let eased = p * p * p * (p * (p * 6.0 - 15.0) + 10.0);
        let now = Path::new(glide.from, goal).at(eased);
        if p >= 1.0 {
            self.glide = None;
            selection.follow = matches!(self.shot, Shot::Subject { .. });
        }
        now
    }

    fn shot_over(&mut self, world: &World) -> bool {
        match self.shot {
            Shot::Wide => {
                self.glide.is_none() && self.scene.as_ref().is_none_or(|s| self.held >= s.hold)
            }
            Shot::Subject { id, .. } => {
                if world.find(id).is_none() {
                    self.held = self.held.max(SUBJECT_HOLD - LINGER);
                }
                self.glide.is_none() && self.held >= SUBJECT_HOLD
            }
        }
    }

    /// Start moving from `view` to the shot just set, `to` being about where it is.
    fn go(&mut self, view: (Vec2, f32), to: (Vec2, f32), speed: f32) {
        let duration = (Path::new(view, to).length as f32 / speed).clamp(2.5, 15.0);
        self.glide = Some(Glide { from: view, elapsed: 0.0, duration });
        self.held = 0.0;
    }

    fn visit(&mut self, o: &Organism, selection: &mut Selection, view: (Vec2, f32)) {
        let (at, extent) = (vec(o.pos), (o.radius / SUBJECT_SIZE).max(MIN_SUBJECT_EXTENT));
        self.shot = Shot::Subject { id: o.id, at, extent };
        self.visited.push(o.id);
        self.shown = Some(o.id);
        selection.organism = Some(o.id);
        // The glide leads the camera until it arrives.
        selection.follow = false;
        self.go(view, (at, extent), GLIDE_SPEED);
    }

    /// The next organism in this scene, or else another scene.
    fn next_shot(
        &mut self,
        world: &World,
        selection: &mut Selection,
        view: (Vec2, f32),
        aspect: Vec2,
    ) {
        if let Some(scene) = self.scene.clone().filter(|s| s.visit) {
            // They may have drifted off a little since the scene began.
            let half = aspect * scene.extent * 0.5 * 1.3 + scene.pan.abs();
            let near = |o: &Organism| {
                let d = (vec(o.pos) - scene.center).abs();
                d.x < half.x && d.y < half.y
            };
            if matches!(self.shot, Shot::Wide) {
                self.queue = self.cast(world, near, scene.lead);
            }
            while let Some(species) = self.queue.pop_front() {
                let mut rater = Rater::new(world, &self.recent_species);
                let best = world
                    .organisms
                    .iter()
                    .filter(|o| near(o) && !self.visited.contains(&o.id))
                    .filter(|o| rater.root(o.species) == species)
                    .map(|o| (individual_interest(o), o))
                    .max_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, o)) = best {
                    remember(&mut self.recent_species, species, 8);
                    self.visit(o, selection, view);
                    return;
                }
            }
        }
        self.next_scene(world, selection, view, aspect);
    }

    /// The species to visit in a scene, most interesting first.
    fn cast(
        &self,
        world: &World,
        near: impl Fn(&Organism) -> bool,
        lead: Option<u32>,
    ) -> VecDeque<u32> {
        let mut rater = Rater::new(world, &self.recent_species);
        let mut best: HashMap<u32, f32> = HashMap::new();
        for o in world.organisms.iter().filter(|o| near(o)) {
            let (species, interest) = rater.rate(o);
            let b = best.entry(species).or_insert(f32::MIN);
            *b = b.max(interest);
        }
        if let Some(lead) = lead
            && let Some(b) = best.get_mut(&rater.root(lead))
        {
            *b = f32::MAX;
        }
        let mut ranked: Vec<(u32, f32)> = best.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut queue: VecDeque<u32> =
            ranked.iter().take(MAX_SUBJECTS).map(|&(id, _)| id).collect();
        // Only one kind here: see two of them.
        if queue.len() == 1 {
            queue.push_back(queue[0]);
        }
        queue
    }

    /// Go to the waiting event if there is one, or else to a lively spot.
    fn next_scene(
        &mut self,
        world: &World,
        selection: &mut Selection,
        view: (Vec2, f32),
        aspect: Vec2,
    ) {
        let scene = match self.pending.take() {
            Some((scene, _)) => scene,
            None => self.pick_scene(world, aspect).unwrap_or(Scene {
                // Nothing lives: take in the empty sea.
                center: view.0,
                extent: 2000.0,
                pan: Vec2::ZERO,
                hold: SCENE_HOLD,
                visit: true,
                lead: None,
                event: None,
            }),
        };
        remember(&mut self.recent_spots, scene.center, 6);
        self.shot = Shot::Wide;
        self.queue.clear();
        self.visited.clear();
        self.shown = None;
        selection.organism = None;
        selection.follow = false;
        let speed = if scene.event >= Some(URGENT) { EVENT_GLIDE_SPEED } else { TRAVEL_SPEED };
        self.go(view, scene.view(0.0), speed);
        self.scene = Some(scene);
    }

    /// A spot with several interesting species close together, away from the last few.
    fn pick_scene(&mut self, world: &World, aspect: Vec2) -> Option<Scene> {
        let extent = self.rng.range(SCENE_EXTENT.0, SCENE_EXTENT.1);
        let half = aspect * extent * 0.5;
        // A sample is enough in a crowded world.
        let stride = world.organisms.len() / 20_000 + 1;
        let mut rater = Rater::new(world, &self.recent_species);
        let life: Vec<(Vec2, u32, f32)> = world
            .organisms
            .iter()
            .step_by(stride)
            .map(|o| {
                let (species, interest) = rater.rate(o);
                (vec(o.pos), species, interest)
            })
            .collect();
        if life.is_empty() {
            return None;
        }
        let mut best: Option<(f32, Vec2)> = None;
        for _ in 0..40 {
            let center = life[self.rng.below(life.len() as u32) as usize].0;
            let mut species: Vec<(u32, f32)> = Vec::new();
            let mut count = 0;
            for &(p, id, interest) in &life {
                let d = (p - center).abs();
                if d.x > half.x || d.y > half.y {
                    continue;
                }
                count += 1;
                match species.iter_mut().find(|s| s.0 == id) {
                    Some(s) => s.1 = s.1.max(interest),
                    None => species.push((id, interest)),
                }
            }
            species.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut score: f32 = species.iter().take(MAX_SUBJECTS).map(|s| s.1).sum();
            score += (count as f32).ln_1p() + self.rng.range(0.0, 4.0);
            if self.recent_spots.iter().any(|r| r.distance(center) < 1500.0) {
                score *= 0.5;
            }
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, center));
            }
        }
        // Hold still, or pan slowly, mostly sideways.
        let pan = if self.rng.chance(0.4) {
            Vec2::ZERO
        } else {
            let side = if self.rng.chance(0.5) { 1.0 } else { -1.0 };
            Vec2::new(side, self.rng.range(-0.35, 0.35)) * extent * 0.3
        };
        best.map(|(_, center)| Scene {
            center,
            extent,
            pan,
            hold: SCENE_HOLD,
            visit: true,
            lead: None,
            event: None,
        })
    }

    /// Keep the most important of the new events (the latest, among equals).
    fn note_events(&mut self, world: &World, looking_at: Vec2) {
        let new = world.events.count.saturating_sub(self.seen_events) as usize;
        self.seen_events = world.events.count;
        let entries = &world.events.entries;
        for e in entries.iter().skip(entries.len().saturating_sub(new)) {
            if let Some(scene) = event_scene(world, e, looking_at)
                && self.pending.as_ref().is_none_or(|(p, _)| scene.event >= p.event)
            {
                self.pending = Some((scene, EVENT_EXPIRES));
            }
        }
    }
}

/// How to show an event, if there's anything to see.
fn event_scene(world: &World, e: &Event, looking_at: Vec2) -> Option<Scene> {
    let cfg = &world.config.events;
    let height = world.config.world.height;
    let active = &world.happenings.active;
    if let Some(p) = e.pos {
        let at = vec(p);
        if e.kind == EventKind::Disaster {
            // A meteor: the whole blast and the water around it.
            return Some(Scene::event(at, (cfg.impact_radius * 4.5).max(1500.0), 25.0, CATACLYSM));
        }
        let upwelling = active
            .iter()
            .any(|a| matches!(a, WorldEvent::Upwelling { x, .. } if (x - p.x).abs() < 1.0));
        if upwelling {
            let extent = cfg.upwelling_width * 1.2;
            return Some(Scene::event(at, extent, 20.0, URGENT).then_visit(None));
        }
        if world.env.vents.iter().any(|v| v.pos.distance(p) < 1.0) {
            return Some(Scene::event(at, 700.0, 18.0, URGENT).then_visit(None));
        }
        let wall = active
            .iter()
            .any(|a| matches!(a, WorldEvent::Barrier { x, .. } if (x - p.x).abs() < 1.0));
        if wall {
            // From the seafloor to the surface: it grows all the way up.
            let floor = world.terrain.floor_at(p.x);
            let center = Vec2::new(p.x, (floor + height) * 0.5);
            return Some(Scene::event(center, (height - floor) * 1.15, 45.0, CATACLYSM));
        }
        // A wall that sank, or a vent that died.
        return Some(Scene::event(at, 1200.0, 15.0, MINOR).then_visit(None));
    }
    let species = match (e.kind, e.species) {
        (EventKind::Species, Some(id)) => Some((id, MINOR, 320.0)),
        (EventKind::Disaster, Some(id)) => Some((id, URGENT, 600.0)),
        _ => None,
    };
    if let Some((id, rank, extent)) = species {
        let mut rater = Rater::new(world, &VecDeque::new());
        let member = world.organisms.iter().find(|o| rater.root(o.species) == id)?;
        return Some(Scene::event(vec(member.pos), extent, 10.0, rank).then_visit(Some(id)));
    }
    if e.kind != EventKind::Environment {
        return None;
    }
    // Something across the whole sea that has just begun (not one that's over).
    let began = |started: f64| (started - e.time).abs() < 1.0;
    active.iter().find_map(|a| match a {
        WorldEvent::Storm { started, .. } if began(*started) => {
            let at = Vec2::new(looking_at.x, height - 900.0);
            Some(Scene::event(at, 2400.0, 25.0, URGENT))
        }
        WorldEvent::SeaLevel { drop, started, .. } if began(*started) => {
            let at = Vec2::new(looking_at.x, height - drop * 0.5);
            Some(Scene::event(at, (drop * 1.6).max(2400.0), 35.0, URGENT))
        }
        _ => None,
    })
}

fn remember<T: PartialEq>(recent: &mut VecDeque<T>, item: T, most: usize) {
    recent.retain(|r| *r != item);
    recent.push_back(item);
    while recent.len() > most {
        recent.pop_front();
    }
}

/// How interesting an organism is in itself: large, a hunter, on the move, elaborate.
fn individual_interest(o: &Organism) -> f32 {
    o.radius.ln_1p() * 2.0
        + o.traits.hunt * 2.0
        + o.traits.is_motile() as u32 as f32
        + (o.traits.part_count as f32).min(12.0) * 0.25
        + (o.traits.lure > 0.0) as u32 as f32
}

/// Rates organisms, remembering what it worked out about each species.
struct Rater<'a> {
    world: &'a World,
    recent: HashSet<u32>,
    /// Species → its established ancestor, and what its rarity and youth add.
    species: HashMap<u32, (u32, f32)>,
}

impl<'a> Rater<'a> {
    fn new(world: &'a World, recent: &VecDeque<u32>) -> Self {
        Self {
            world,
            recent: recent.iter().copied().collect(),
            species: HashMap::new(),
        }
    }

    fn look_up(&mut self, id: u32) -> (u32, f32) {
        let world = self.world;
        *self.species.entry(id).or_insert_with(|| {
            let root = world.species.established_ancestor(id).unwrap_or(id);
            let bonus = world.species.get(root).map_or(0.0, |s| {
                let age = world.tick.saturating_sub(s.founded) as f32;
                3.0 / (s.population.max(1) as f32).sqrt() + 2.0 / (1.0 + age / 20_000.0)
            });
            (root, bonus)
        })
    }

    /// The named species it counts as (itself, or what an unnamed variant came from).
    fn root(&mut self, id: u32) -> u32 {
        self.look_up(id).0
    }

    /// An organism's named species, and how interesting it is.
    fn rate(&mut self, o: &Organism) -> (u32, f32) {
        let (root, bonus) = self.look_up(o.species);
        let interest = individual_interest(o) + bonus;
        // Something new beats something seen a moment ago.
        let seen = if self.recent.contains(&root) { 0.4 } else { 1.0 };
        (root, interest * seen)
    }
}

pub fn direct(
    mut director: ResMut<Director>,
    mut cam: ResMut<CameraState>,
    mut selection: ResMut<Selection>,
    windows: Query<&Window, With<PrimaryWindow>>,
    state: Res<SimState>,
    time: Res<Time<Real>>,
) {
    if !cam.director {
        director.on = false;
        return;
    }
    let Ok(window) = windows.single() else { return };
    let size = Vec2::new(window.width(), window.height()).max(Vec2::ONE);
    let short = size.min_element();
    let most = max_zoom(view_bounds(&state.world), window);
    let (center, extent) = director.update(
        &state.world,
        state.alpha,
        &mut selection,
        (cam.center, cam.zoom * short),
        size / short,
        time.delta_secs().min(0.1),
    );
    cam.focus(center, Some((extent / short).max(MIN_ZOOM).min(most)));
}

#[cfg(test)]
mod tests {
    use evo_core::Config;
    use evo_core::events::Trigger;

    use super::*;

    const DT: f32 = 1.0 / 30.0;
    const ASPECT: Vec2 = Vec2::new(16.0 / 9.0, 1.0);

    /// A director filming a world, with the camera going exactly where it says.
    struct Set {
        world: World,
        director: Director,
        selection: Selection,
        view: (Vec2, f32),
        frames: u32,
    }

    impl Set {
        fn new() -> Self {
            let world = World::new(Config::default());
            let view = (vec(world.organisms[0].pos), 800.0);
            Self {
                world,
                director: Director::new(7),
                selection: Selection::default(),
                view,
                frames: 0,
            }
        }

        fn frame(&mut self) {
            // The world runs slower than the camera, to keep the tests quick.
            if self.frames % 3 == 0 {
                self.world.step();
            }
            self.frames += 1;
            self.view = self.director.update(
                &self.world,
                1.0,
                &mut self.selection,
                self.view,
                ASPECT,
                DT,
            );
        }
    }

    #[test]
    fn a_path_joins_its_ends_and_pulls_back_between_them() {
        let (a, b) = ((Vec2::new(100.0, 50.0), 90.0), (Vec2::new(9000.0, 2000.0), 300.0));
        let path = Path::new(a, b);
        let (start, end) = (path.at(0.0), path.at(1.0));
        assert!(start.0.distance(a.0) < 0.1 && (start.1 - a.1).abs() < 0.1);
        assert!(end.0.distance(b.0) < 0.1 && (end.1 - b.1).abs() < 0.1);
        let nearly = path.at(0.99999);
        assert!(nearly.0.distance(b.0) < 5.0 && (nearly.1 - b.1).abs() < 5.0);
        assert!(path.at(0.5).1 > 1000.0);
        // Just zooming works too.
        let zoom = Path::new(a, (a.0, 900.0));
        assert!((zoom.at(0.5).1 - 284.6).abs() < 0.5);
    }

    #[test]
    fn it_settles_and_visits_without_jumping() {
        let mut set = Set::new();
        let (mut still, mut visits) = (0, HashSet::new());
        for _ in 0..(120.0 / DT) as usize {
            let before = set.view;
            set.frame();
            let moved = set.view.0.distance(before.0) / before.1;
            let zoomed = (set.view.1 / before.1).ln().abs();
            assert!(moved < 0.1 && zoomed < 0.1, "jumped: {moved} {zoomed}");
            still += (moved < 0.005 && zoomed < 0.005) as u32;
            visits.extend(set.selection.organism);
        }
        assert!(still as f32 * DT > 70.0, "restless: still for {}", still as f32 * DT);
        assert!((1..=5).contains(&visits.len()), "{} visits", visits.len());
    }

    #[test]
    fn events_are_gone_to_and_framed_by_kind() {
        let mut extents = Vec::new();
        for trigger in [Trigger::Upwelling, Trigger::Impact, Trigger::Barrier] {
            let mut set = Set::new();
            for _ in 0..(5.0 / DT) as usize {
                set.frame();
            }
            set.world.trigger(trigger);
            for _ in 0..(14.0 / DT) as usize {
                set.frame();
            }
            let at = set.world.events.entries.iter().rev().find_map(|e| e.pos).unwrap();
            assert!((set.view.0.x - at.x).abs() < 1.0, "{trigger:?} isn't on screen");
            extents.push(set.view.1);
        }
        assert!(extents[0] < extents[1] && extents[1] < extents[2], "{extents:?}");
    }

    #[test]
    fn a_picked_organism_is_visited() {
        let mut set = Set::new();
        set.frame();
        let id = set.world.organisms[3].id;
        set.selection.organism = Some(id);
        set.frame();
        assert!(matches!(set.director.shot, Shot::Subject { id: shown, .. } if shown == id));
    }
}
