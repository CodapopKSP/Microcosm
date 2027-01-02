//! Runs the simulation inside the frame loop: fixed ticks at the chosen speed, within a time budget.
//!
//! Frames can stop coming, or come very slowly, while the monitor is off or the window is hidden
//! (it depends on the system and the graphics driver). So between frames the simulation is left
//! in [`Parked`], where a background thread keeps it running if the next frame is late.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use evo_core::World;

use crate::Args;

/// Playback speeds (multiples of real time). 0 = paused.
pub const SPEEDS: [f64; 8] = [0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 64.0];

/// Most of a frame the simulation may use before the frame is allowed to render.
const FRAME_BUDGET: Duration = Duration::from_millis(13);

/// The most real time one frame makes up for. When the next frame is later than this, the
/// background thread runs the simulation from there on, so no time is lost or counted twice.
const MAX_FRAME_TIME: Duration = Duration::from_millis(250);

/// How often the background thread looks for a late frame, and steps the world during one.
const STALL_STEP: Duration = Duration::from_millis(33);

/// The most work the background thread does at once (a returning frame waits for it).
const STALL_BUDGET: Duration = Duration::from_millis(100);

/// The background thread always leaves this long between steps, so a returning frame gets in.
const STALL_GAP: Duration = Duration::from_millis(5);

#[derive(Resource)]
pub struct SimState {
    pub world: World,
    /// Index into [`SPEEDS`].
    pub speed_index: usize,
    /// Speed to go back to when unpausing.
    resume_speed: usize,
    /// Real seconds of sim time owed (scaled by speed).
    accumulator: f64,
    /// Interpolation factor between the previous and current tick positions.
    pub alpha: f32,
    /// Measured ticks per real second.
    pub tps: f64,
    /// Measured speed as a multiple of real time (may be below the target when the sim can't keep up).
    pub actual_speed: f64,
    tps_ticks: u64,
    tps_since: Instant,
    pub save_dir: PathBuf,
    autosave_every: Option<Duration>,
    last_save: Instant,
    pub last_save_message: Option<(String, Instant)>,
    /// Mean milliseconds of sim work per frame (for the debug readout).
    pub sim_ms: f64,
}

impl SimState {
    pub fn new(world: World, args: &Args) -> Self {
        Self {
            world,
            speed_index: 2,
            resume_speed: 2,
            accumulator: 0.0,
            alpha: 1.0,
            tps: 0.0,
            actual_speed: 0.0,
            tps_ticks: 0,
            tps_since: Instant::now(),
            save_dir: args.save_dir.clone(),
            autosave_every: (args.autosave_minutes > 0.0)
                .then(|| Duration::from_secs_f64(args.autosave_minutes * 60.0)),
            last_save: Instant::now(),
            last_save_message: None,
            sim_ms: 0.0,
        }
    }

    /// Never saves (the menu's backdrop world).
    pub fn without_autosave(mut self) -> Self {
        self.autosave_every = None;
        self
    }

    pub fn speed(&self) -> f64 {
        SPEEDS[self.speed_index]
    }

    pub fn paused(&self) -> bool {
        self.speed() == 0.0
    }

    /// Pause, or resume at the speed it had before.
    pub fn toggle_pause(&mut self) {
        if self.paused() {
            self.speed_index = self.resume_speed.max(1);
        } else {
            self.resume_speed = self.speed_index;
            self.speed_index = 0;
        }
    }

    /// Run the world for `elapsed` real time at the chosen speed, working at most about `budget`,
    /// and autosave when it's due.
    fn advance(&mut self, elapsed: Duration, budget: Duration) {
        let start = Instant::now();
        let tick_dt = self.world.config.time.dt as f64;
        if !self.paused() {
            self.accumulator += elapsed.as_secs_f64() * self.speed();
            while self.accumulator >= tick_dt {
                self.world.step();
                self.accumulator -= tick_dt;
                self.tps_ticks += 1;
                if start.elapsed() > budget {
                    // Can't keep up: drop the backlog instead of spiraling.
                    self.accumulator = self.accumulator.min(tick_dt * 0.999);
                    break;
                }
            }
            self.alpha = (self.accumulator / tick_dt).clamp(0.0, 1.0) as f32;
        } else {
            self.alpha = 1.0;
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        self.sim_ms = self.sim_ms * 0.95 + ms * 0.05;

        let since = self.tps_since.elapsed().as_secs_f64();
        if since >= 1.0 {
            self.tps = self.tps_ticks as f64 / since;
            self.actual_speed = self.tps * tick_dt;
            self.tps_ticks = 0;
            self.tps_since = Instant::now();
        }

        if let Some(every) = self.autosave_every
            && self.last_save.elapsed() >= every
        {
            self.save("autosave.bin");
        }
    }

    /// Save to `save_dir/name`, keeping the previous file as `*.prev.bin`.
    pub fn save(&mut self, name: &str) {
        let path = self.save_dir.join(name);
        let result = std::fs::create_dir_all(&self.save_dir)
            .map_err(|e| e.to_string())
            .and_then(|_| {
                if path.exists() {
                    std::fs::rename(&path, path.with_extension("prev.bin"))
                        .map_err(|e| e.to_string())?;
                }
                self.world.save(&path)
            });
        let msg = match result {
            Ok(()) => format!("Saved {}", path.display()),
            Err(e) => format!("Save failed: {e}"),
        };
        info!("{msg}");
        self.last_save_message = Some((msg, Instant::now()));
        self.last_save = Instant::now();
    }
}

/// Tells one carcass from the others (they have no ids).
#[derive(Clone, Copy, PartialEq)]
pub struct CarcassMark {
    species: u32,
    died_tick: u64,
    seed: f32,
}

impl CarcassMark {
    pub fn of(c: &evo_core::organism::Carcass) -> Self {
        Self {
            species: c.species,
            died_tick: c.died_tick,
            seed: c.seed,
        }
    }

    /// The carcass, while there's something left of it.
    pub fn find(self, world: &evo_core::World) -> Option<&evo_core::organism::Carcass> {
        world.carcasses.iter().find(|c| Self::of(c) == self)
    }
}

/// Organism and species the viewer is focused on.
#[derive(Resource, Default)]
pub struct Selection {
    pub organism: Option<u64>,
    /// The carcass looked at, when no organism is.
    pub carcass: Option<CarcassMark>,
    /// Highlight every member of this species.
    pub species: Option<u32>,
    /// The species whose card is open, while it's the highlighted one.
    pub species_card: Option<u32>,
    /// Scroll the species list, if it's open, to the highlighted species on the next frame.
    pub reveal_species: bool,
    /// Keep the camera on the selected organism.
    pub follow: bool,
    /// A spot whose water is being inspected (right-click).
    pub probe: Option<glam::Vec2>,
}

/// The simulation step for this frame; camera, rendering and UI run after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SimStep;

pub struct SimPlugin;

impl Plugin for SimPlugin {
    fn build(&self, app: &mut App) {
        let parked = Parked::default();
        parked.watch();
        app.init_resource::<Selection>()
            .insert_resource(parked)
            .add_systems(First, unpark)
            .add_systems(
                Update,
                (
                    speed_keys
                        .run_if(in_state(crate::AppState::Running))
                        .run_if(crate::ui::pause::closed),
                    run_simulation.run_if(resource_exists::<SimState>),
                )
                    .chain()
                    .in_set(SimStep),
            )
            .add_systems(
                Last,
                (
                    save_on_exit,
                    // (Not when closing: an autosave could be cut short.)
                    park.run_if(
                        in_state(crate::AppState::Running).and_then(not(on_message::<AppExit>)),
                    ),
                )
                    .chain()
                    // Closing the window asks to exit in this same schedule: look after that, or
                    // the world isn't saved.
                    .after(bevy::window::ExitSystems),
            )
            .add_systems(
                OnExit(crate::AppState::Running),
                |mut commands: Commands| {
                    commands.remove_resource::<SimState>();
                },
            );
    }
}

fn run_simulation(mut state: ResMut<SimState>, time: Res<Time<Real>>) {
    state.advance(time.delta().min(MAX_FRAME_TIME), FRAME_BUDGET);
}

/// The simulation between frames: put here when a frame's systems are done, and taken back when
/// the next frame starts. (Waiting for the screen happens in between.)
#[derive(Resource, Clone, Default)]
struct Parked(Arc<Mutex<Option<ParkedSim>>>);

struct ParkedSim {
    state: Box<SimState>,
    /// Real time up to which the simulation is accounted for; the next frame covers the first
    /// `MAX_FRAME_TIME` after parking.
    run_from: Instant,
}

impl Parked {
    fn lock(&self) -> MutexGuard<'_, Option<ParkedSim>> {
        self.0.lock().expect("the simulation crashed between frames")
    }

    fn park(&self, state: SimState) {
        *self.lock() = Some(ParkedSim {
            state: Box::new(state),
            run_from: Instant::now() + MAX_FRAME_TIME,
        });
    }

    fn take(&self) -> Option<SimState> {
        self.lock().take().map(|p| *p.state)
    }

    /// Run the parked simulation up to now, if the next frame is late.
    fn catch_up(&self) {
        if let Some(parked) = self.lock().as_mut() {
            let now = Instant::now();
            let late = now.saturating_duration_since(parked.run_from);
            if !late.is_zero() {
                parked.run_from = now;
                parked.state.advance(late, STALL_BUDGET);
            }
        }
    }

    /// Start the background thread. It ends when the app has dropped its `Parked`.
    fn watch(&self) {
        let shared = Arc::downgrade(&self.0);
        std::thread::Builder::new()
            .name("late frames".into())
            .spawn(move || {
                while let Some(parked) = shared.upgrade().map(Parked) {
                    let start = Instant::now();
                    parked.catch_up();
                    drop(parked);
                    std::thread::sleep(STALL_STEP.saturating_sub(start.elapsed()).max(STALL_GAP));
                }
            })
            .expect("can't start a thread");
    }
}

/// Leave the simulation where the background thread can reach it until the next frame.
fn park(world: &mut bevy::prelude::World) {
    if let Some(state) = world.remove_resource::<SimState>() {
        world.resource::<Parked>().park(state);
    }
}

fn unpark(world: &mut bevy::prelude::World) {
    if let Some(state) = world.resource::<Parked>().take() {
        world.insert_resource(state);
    }
}

fn speed_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<SimState>,
    egui_input: Res<bevy_egui::input::EguiWantsInput>,
) {
    if egui_input.wants_any_keyboard_input() {
        return;
    }
    // (Ctrl + digits pick up Acts of God, not speeds.)
    if keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight) {
        return;
    }
    if keys.just_pressed(KeyCode::Space) {
        state.toggle_pause();
    }
    let digits = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
    ];
    for (i, key) in digits.iter().enumerate() {
        if keys.just_pressed(*key) {
            state.speed_index = i + 1;
        }
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
        state.speed_index = (state.speed_index + 1).min(SPEEDS.len() - 1);
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
        state.speed_index = state.speed_index.saturating_sub(1);
    }
    if keys.just_pressed(KeyCode::F5) {
        state.save("quicksave.bin");
    }
}

/// Save when the app is closing (window closed or quit), unless autosave is off.
fn save_on_exit(
    mut exits: MessageReader<AppExit>,
    state: Option<ResMut<SimState>>,
    options: Res<crate::ViewerOptions>,
    app_state: Res<State<crate::AppState>>,
) {
    let Some(mut state) = state else { return };
    if *app_state.get() != crate::AppState::Running {
        return;
    }
    if exits.read().next().is_some()
        && state.autosave_every.is_some()
        && options.screenshot.is_none()
    {
        state.save("autosave.bin");
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    fn state(speed_index: usize) -> SimState {
        let args = Args::parse_from(["microcosm", "--autosave-minutes", "0"]);
        let mut state = SimState::new(World::new(evo_core::Config::default()), &args);
        state.speed_index = speed_index;
        state
    }

    /// An app whose frames only park and unpark the simulation, as the real one does around them.
    fn app(state: SimState) -> App {
        let parked = Parked::default();
        parked.watch();
        let mut app = App::new();
        app.insert_resource(parked)
            .insert_resource(state)
            .add_systems(First, unpark)
            .add_systems(Last, park);
        app
    }

    fn parked_ticks(app: &App) -> u64 {
        app.world().resource::<Parked>().lock().as_ref().unwrap().state.world.tick
    }

    #[test]
    fn the_world_runs_on_when_frames_stop() {
        let mut app = app(state(2));
        app.update();
        std::thread::sleep(Duration::from_millis(1500));
        // About 1.25 s at 30 ticks per second (fewer if the machine is busy), never more.
        let ticks = parked_ticks(&app);
        assert!((5..=40).contains(&ticks), "{ticks} ticks");
        // The next frame gets the world back.
        unpark(app.world_mut());
        assert!(app.world().resource::<SimState>().world.tick >= ticks);
        assert!(app.world().resource::<Parked>().lock().is_none());
    }

    #[test]
    fn steady_frames_and_pauses_are_left_alone() {
        let mut steady = app(state(2));
        for _ in 0..30 {
            steady.update();
            std::thread::sleep(Duration::from_millis(16));
        }
        assert_eq!(parked_ticks(&steady), 0);
        let mut paused = app(state(0));
        paused.update();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(parked_ticks(&paused), 0);
    }

    #[test]
    fn autosaves_go_on_when_frames_stop() {
        let dir = std::env::temp_dir().join(format!("microcosm-stall-{}", std::process::id()));
        let mut s = state(0);
        s.save_dir = dir.clone();
        s.autosave_every = Some(Duration::from_millis(100));
        let mut app = app(s);
        app.update();
        std::thread::sleep(Duration::from_millis(1000));
        unpark(app.world_mut());
        let saved = World::load(&dir.join("autosave.bin"));
        std::fs::remove_dir_all(&dir).ok();
        assert!(saved.is_ok());
    }
}
