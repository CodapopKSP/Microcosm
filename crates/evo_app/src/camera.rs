//! Camera: pan, zoom, follow, and click-to-select (`director.rs` moves it on its own).

use bevy::camera::Hdr;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::input::EguiWantsInput;
use evo_core::pick::Picked;

use crate::sim::{Selection, SimState};

/// The pointer may move this far (pixels) between press and release and still have clicked.
pub const CLICK_SLOP: f32 = 8.0;
/// A click this close (pixels) to something still gets it, if nothing is nearer.
pub const PICK_SLACK: f32 = 10.0;

/// What a press of the mouse was on.
#[derive(Clone, Copy)]
enum Pressed {
    Organism(u64),
    Carcass(crate::sim::CarcassMark),
}

#[derive(Component)]
pub struct MainCamera;

/// Camera state kept in world units (the projection scale is derived from `zoom`).
#[derive(Resource)]
pub struct CameraState {
    pub center: Vec2,
    /// World units per screen pixel.
    pub zoom: f32,
    /// Smoothed targets.
    target_center: Vec2,
    target_zoom: f32,
    /// The auto camera is on: `director.rs` chooses the view.
    pub director: bool,
    /// Move to where these can be seen (on the next frame).
    frame: Option<Frame>,
    drag_origin: Option<Vec2>,
    /// What was under the pointer when the left button went down: by its release, it may have
    /// moved on.
    pressed: Option<Pressed>,
    /// Where a right-button press started (a release close by is a click, not a pan).
    right_origin: Option<Vec2>,
}

impl CameraState {
    /// A still camera on `center` at `zoom` (the menu's backdrop).
    pub fn fixed(center: Vec2, zoom: f32) -> Self {
        Self {
            center,
            zoom,
            target_center: center,
            target_zoom: zoom,
            director: false,
            frame: None,
            drag_origin: None,
            pressed: None,
            right_origin: None,
        }
    }

    /// Jump straight to a view (no easing).
    pub fn set_now(&mut self, center: Vec2, zoom: f32) {
        self.center = center;
        self.target_center = center;
        self.zoom = zoom;
        self.target_zoom = zoom;
    }

    /// Move to where all of `points` can be seen, as near as that allows, in one of the parts of
    /// the window that `free` lists (in pixels from its top left).
    pub fn show_all(&mut self, points: Vec<Vec2>, free: Vec<Rect>) {
        if !points.is_empty() {
            self.director = false;
            self.frame = Some(Frame { points, free });
        }
    }

    pub fn focus(&mut self, center: Vec2, zoom: Option<f32>) {
        self.frame = None;
        self.target_center = center;
        if let Some(z) = zoom {
            self.target_zoom = z;
        }
    }
}

struct Frame {
    points: Vec<Vec2>,
    free: Vec<Rect>,
}

impl Frame {
    /// The closest view, for showing a lone organism.
    const CLOSEST: f32 = 0.4;
    /// Room around the points (pixels).
    const MARGIN: f32 = 40.0;

    /// The view (center, zoom) that shows the most of them, and of those the closest. `limit`
    /// keeps a view inside what the camera may show; `most` is as far out as it goes.
    fn view(&self, window: Vec2, most: f32, limit: impl Fn(Vec2, f32) -> Vec2) -> Option<(Vec2, f32)> {
        let views = self.free.iter().map(|free| {
            let room = (free.size() - 2.0 * Self::MARGIN).max(Vec2::splat(80.0));
            let (min, max) = self.points.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), &p| (a.min(p), b.max(p)));
            let zoom = ((max - min) / room).max_element().clamp(Self::CLOSEST.min(most), most);
            let span = room * zoom;
            let x = busiest(self.points.iter().map(|p| p.x), span.x);
            let near = self.points.iter().filter(|p| (p.x - x).abs() <= 0.5 * span.x + 1.0);
            let y = busiest(near.map(|p| p.y), span.y);
            // The middle of the free part, from the middle of the window (up is up).
            let off = (free.center() - 0.5 * window) * Vec2::new(1.0, -1.0);
            let center = limit(Vec2::new(x, y) - off * zoom, zoom);
            let seen = self.points.iter().filter(|&&p| {
                free.contains((p - center) / zoom * Vec2::new(1.0, -1.0) + 0.5 * window)
            });
            (seen.count(), center, zoom)
        });
        views
            .max_by(|a, b| a.0.cmp(&b.0).then(b.2.total_cmp(&a.2)))
            .map(|(_, center, zoom)| (center, zoom))
    }
}

/// The middle of the stretch, no longer than `span`, that has the most of `values`.
fn busiest(values: impl Iterator<Item = f32>, span: f32) -> f32 {
    let mut v: Vec<f32> = values.collect();
    v.sort_by(f32::total_cmp);
    let (mut from, mut best) = (0, (0, 0.0));
    for to in 0..v.len() {
        while v[to] - v[from] > span + 1.0 {
            from += 1;
        }
        if to + 1 - from > best.0 {
            best = (to + 1 - from, 0.5 * (v[from] + v[to]));
        }
    }
    best.1
}

/// A scripted camera move, for recording footage (set up in the hidden god panel): readied, it
/// waits on the start view with the game paused; when the game is unpaused it holds there for
/// `lead` seconds, then glides to the end view, the same every take. It runs with the game:
/// pausing pauses it too.
#[derive(Resource)]
pub struct CameraMove {
    /// Views as (center, zoom).
    pub start: Option<(Vec2, f32)>,
    pub end: Option<(Vec2, f32)>,
    /// Seconds of gliding.
    pub duration: f32,
    /// Seconds held on the start view first (time to get the recording going).
    pub lead: f32,
    /// Seconds it has run (while the game was running); `None` when it isn't playing.
    pub playing: Option<f32>,
    /// Waiting on the start view for the game to be unpaused.
    pub ready: bool,
}

impl Default for CameraMove {
    fn default() -> Self {
        Self {
            start: None,
            end: None,
            duration: 6.0,
            lead: 1.0,
            playing: None,
            ready: false,
        }
    }
}

impl CameraMove {
    /// Get ready to play, if both views are set: it starts when the game next runs.
    pub fn ready_up(&mut self) {
        if self.start.is_some() && self.end.is_some() {
            self.ready = true;
            self.playing = None;
        }
    }

    /// The view `elapsed` seconds in, and whether the move is over. Eases in and out; zoom
    /// changes evenly in scale, and the center moves with it so one point stays put on screen
    /// (a zoom out reveals around where it started rather than sliding off).
    pub fn view_at(&self, elapsed: f32) -> Option<(Vec2, f32, bool)> {
        let ((c0, z0), (c1, z1)) = (self.start?, self.end?);
        let p = ((elapsed - self.lead) / self.duration.max(0.01)).clamp(0.0, 1.0);
        let e = p * p * p * (p * (p * 6.0 - 15.0) + 10.0);
        let zoom = z0 * (z1 / z0).powf(e);
        let w = if (z1 - z0).abs() > 1e-6 * z0 {
            (zoom - z0) / (z1 - z0)
        } else {
            e
        };
        Some((c0 + (c1 - c0) * w, zoom, p >= 1.0))
    }
}

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CameraMove>()
            .add_systems(Startup, spawn_camera)
            .add_systems(
                OnEnter(crate::AppState::Running),
                (start_camera, open_probe).chain(),
            )
            .add_systems(
                Update,
                note_press
                    .before(crate::sim::SimStep)
                    .run_if(in_state(crate::AppState::Running)),
            )
            .add_systems(
                Update,
                (
                    camera_input.run_if(crate::ui::pause::closed),
                    crate::director::direct,
                    follow_selection,
                    play_move,
                    apply_camera,
                )
                    .chain()
                    .after(crate::sim::SimStep)
                    .run_if(in_state(crate::AppState::Running)),
            )
            .add_systems(
                Update,
                apply_camera
                    .after(crate::sim::SimStep)
                    .run_if(
                        in_state(crate::AppState::Menu)
                            .or_else(in_state(crate::AppState::GenomeEditor)),
                    )
                    .run_if(resource_exists::<CameraState>)
                    .run_if(resource_exists::<SimState>),
            );
    }
}

/// Play the camera move: wait on its start view while it's ready, start when the game runs,
/// and advance only while the game runs (Escape cancels it). It overrides the other camera
/// controls meanwhile.
fn play_move(
    mut cam: ResMut<CameraState>,
    mut shot: ResMut<CameraMove>,
    mut selection: ResMut<Selection>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time<Real>>,
    state: Res<SimState>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        shot.ready = false;
        shot.playing = None;
        return;
    }
    if shot.ready {
        if !state.paused() {
            shot.ready = false;
            shot.playing = Some(0.0);
        } else if let Some((center, zoom)) = shot.start {
            cam.set_now(center, zoom);
            cam.director = false;
            selection.follow = false;
            return;
        }
    }
    let Some(elapsed) = shot.playing else { return };
    let running = if state.paused() { 0.0 } else { time.delta_secs() };
    let elapsed = elapsed + running;
    let Some((center, zoom, done)) = shot.view_at(elapsed) else {
        shot.playing = None;
        return;
    };
    cam.set_now(center, zoom);
    cam.director = false;
    selection.follow = false;
    shot.playing = (!done).then_some(elapsed);
}

/// `--probe x,y`: open the water inspector there at startup.
fn open_probe(options: Res<crate::ViewerOptions>, mut selection: ResMut<Selection>) {
    if let Some((x, y)) = options.probe {
        selection.probe = Some(glam::Vec2::new(x, y));
    }
}

/// The one camera, for the whole app (the menus draw on it too).
fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        MainCamera,
        Hdr,
        Bloom {
            intensity: 0.18,
            ..Bloom::NATURAL
        },
        Transform::from_xyz(0.0, 0.0, 100.0),
    ));
}

/// Point the camera at a world that has just started.
fn start_camera(
    mut commands: Commands,
    state: Res<SimState>,
    options: Res<crate::ViewerOptions>,
    mut cameras: Query<&mut Transform, With<MainCamera>>,
) {
    commands.insert_resource(Selection::default());
    let (w, h) = (
        state.world.config.world.width,
        state.world.config.world.height,
    );
    // Start looking at the sunlit shallows in the middle of the world.
    let (center, zoom) = match options.view {
        Some((x, y, z)) => (Vec2::new(x, y), z),
        None => (Vec2::new(w * 0.5, h - 450.0), 1.6),
    };
    let mut center = center;
    let mut zoom = zoom;
    if options.follow.as_deref() == Some("carcass") {
        // Dev helper: look at the largest carcass.
        if let Some(c) = state
            .world
            .carcasses
            .iter()
            .max_by(|a, b| a.radius.partial_cmp(&b.radius).unwrap())
        {
            center = Vec2::new(c.pos.x, c.pos.y);
            zoom = options.follow_zoom;
            commands.insert_resource(crate::sim::Selection {
                carcass: Some(crate::sim::CarcassMark::of(c)),
                ..Default::default()
            });
        }
    } else if let Some(name) = &options.follow {
        let needle = name.to_lowercase();
        let species = state
            .world
            .species
            .living()
            .find(|s| state.world.species.full_name(s.id).to_lowercase().contains(&needle))
            .map(|s| s.id);
        let member = species.and_then(|id| state.world.organisms.iter().find(|o| o.species == id));
        if let Some(o) = member {
            center = Vec2::new(o.pos.x, o.pos.y);
            zoom = options.follow_zoom;
            commands.insert_resource(crate::sim::Selection {
                organism: Some(o.id),
                species,
                follow: true,
                ..default()
            });
        } else {
            eprintln!("--follow: no living species matching '{name}'");
        }
    }
    if options.select {
        let target = glam::Vec2::new(center.x, center.y);
        let nearest = state.world.organisms.iter().min_by(|a, b| {
            a.pos
                .distance(target)
                .partial_cmp(&b.pos.distance(target))
                .unwrap()
        });
        if let Some(o) = nearest {
            commands.insert_resource(crate::sim::Selection {
                organism: Some(o.id),
                species: None,
                follow: true,
                ..default()
            });
        }
    }
    commands.insert_resource(CameraState {
        center,
        zoom,
        target_center: center,
        target_zoom: zoom,
        director: options.stream,
        frame: None,
        drag_origin: None,
        pressed: None,
        right_origin: None,
    });
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    commands.insert_resource(crate::director::Director::new(seed));
    for mut t in &mut cameras {
        t.translation = Vec3::new(center.x, center.y, 100.0);
    }
}

/// Note what the mouse was pressed on: before the world moves on, so it's what was on screen.
fn note_press(
    mut cam: ResMut<CameraState>,
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    state: Res<SimState>,
) {
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    let (Ok(window), Ok((camera, transform))) = (windows.single(), cameras.single()) else {
        return;
    };
    let at = window
        .cursor_position()
        .and_then(|c| camera.viewport_to_world_2d(transform, c).ok());
    cam.pressed = at.and_then(|p| {
        let at = glam::Vec2::new(p.x, p.y);
        let picked = state.world.pick_any(at, PICK_SLACK * cam.zoom, state.alpha)?;
        Some(match picked {
            Picked::Organism(id) => Pressed::Organism(id),
            Picked::Carcass(c) => Pressed::Carcass(crate::sim::CarcassMark::of(c)),
        })
    });
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn camera_input(
    mut cam: ResMut<CameraState>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    motion: Res<AccumulatedMouseMotion>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    egui_input: Res<EguiWantsInput>,
    mut selection: ResMut<Selection>,
    state: Res<SimState>,
    time: Res<Time<Real>>,
    mut sound: ResMut<crate::ui_sfx::UiSoundRequest>,
) {
    let Ok(window) = windows.single() else { return };
    let Ok((camera, cam_transform)) = cameras.single() else {
        return;
    };
    let dt = time.delta_secs().min(0.1);
    let world = &state.world;
    let pointer_free = !egui_input.wants_any_pointer_input();
    let keys_free = !egui_input.wants_any_keyboard_input();
    let cursor_world = window
        .cursor_position()
        .and_then(|c| camera.viewport_to_world_2d(cam_transform, c).ok());

    // Keyboard pan.
    if keys_free {
        let mut dir = Vec2::ZERO;
        if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
            dir.x -= 1.0;
        }
        if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
            dir.x += 1.0;
        }
        if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
            dir.y += 1.0;
        }
        if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
            dir.y -= 1.0;
        }
        if dir != Vec2::ZERO {
            let step = dir.normalize() * 900.0 * cam.zoom * dt;
            cam.target_center += step;
            selection.follow = false;
            cam.director = false;
        }
        if keys.just_pressed(KeyCode::KeyF) {
            selection.follow = !selection.follow && selection.organism.is_some();
        }
        if keys.just_pressed(KeyCode::KeyC) {
            cam.director = !cam.director;
        }
        if keys.just_pressed(KeyCode::Home) {
            // As much of the world as fits.
            let bounds = view_bounds(world);
            let zoom = max_zoom(bounds, window);
            cam.focus(bounds.center(), Some(zoom));
            selection.follow = false;
            cam.director = false;
        }
    }

    // Zoom toward the cursor.
    if pointer_free && scroll.delta.y != 0.0 {
        let lines = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
        };
        let factor = 0.85f32.powf(lines);
        let old_zoom = cam.target_zoom;
        let new_zoom = (old_zoom * factor).clamp(MIN_ZOOM, max_zoom(view_bounds(world), window));
        if let Some(cursor) = cursor_world {
            // Keep the point under the cursor fixed.
            let offset = cursor - cam.target_center;
            cam.target_center = cursor - offset * (new_zoom / old_zoom);
        }
        cam.target_zoom = new_zoom;
        cam.director = false;
    }

    // Drag to pan (left, right, or middle button).
    let dragging = mouse.pressed(MouseButton::Right)
        || mouse.pressed(MouseButton::Middle)
        || (mouse.pressed(MouseButton::Left) && cam.drag_origin.is_some());
    if mouse.just_pressed(MouseButton::Left) && pointer_free {
        cam.drag_origin = window.cursor_position();
    }
    if dragging && pointer_free && motion.delta != Vec2::ZERO {
        let moved_far = match (cam.drag_origin, window.cursor_position()) {
            (Some(a), Some(b)) => a.distance(b) > CLICK_SLOP,
            _ => true,
        };
        if moved_far || !mouse.pressed(MouseButton::Left) {
            let delta = Vec2::new(-motion.delta.x, motion.delta.y) * cam.zoom;
            cam.target_center += delta;
            cam.center += delta;
            selection.follow = false;
            cam.director = false;
        }
    }

    // Right-click (without dragging) inspects the water there.
    if mouse.just_pressed(MouseButton::Right) && pointer_free {
        cam.right_origin = window.cursor_position();
    }
    if mouse.just_released(MouseButton::Right) {
        let was_click = match (cam.right_origin.take(), window.cursor_position()) {
            (Some(a), Some(b)) => a.distance(b) <= CLICK_SLOP,
            _ => false,
        };
        if was_click
            && pointer_free
            && let Some(p) = cursor_world
            && (0.0..=world.config.world.width).contains(&p.x)
        {
            selection.probe = Some(glam::Vec2::new(p.x, p.y));
        }
    }

    // Click (without dragging) selects.
    if mouse.just_released(MouseButton::Left) {
        let was_click = match (cam.drag_origin, window.cursor_position()) {
            (Some(a), Some(b)) => a.distance(b) <= CLICK_SLOP,
            _ => false,
        };
        cam.drag_origin = None;
        if was_click && pointer_free {
            (selection.organism, selection.carcass) = match cam.pressed {
                Some(Pressed::Organism(id)) => (Some(id), None),
                Some(Pressed::Carcass(mark)) => (None, Some(mark)),
                None => (None, None),
            };
            if selection.organism.is_some() {
                selection.follow = true;
                sound.0 = Some(crate::ui_sfx::UiSound::OrganismSelect);
            } else {
                // Empty water lets go of the highlighted species too (and its card closes).
                selection.species = None;
            }
        }
    }
}

fn follow_selection(mut cam: ResMut<CameraState>, selection: Res<Selection>, state: Res<SimState>) {
    if !selection.follow {
        return;
    }
    if let Some(o) = selection.organism.and_then(|id| state.world.find(id)) {
        let p = o.prev_pos.lerp(o.pos, state.alpha);
        cam.target_center = Vec2::new(p.x, p.y);
    }
}

/// How much sky may show above the water surface, in world units.
const SKY: f32 = 1600.0;

/// The part of the world the camera may show: the ocean and a strip of sky.
/// The closest zoom in (world units per screen pixel).
pub(crate) const MIN_ZOOM: f32 = 0.05;

pub(crate) fn view_bounds(world: &evo_core::World) -> Rect {
    let (w, h) = (world.config.world.width, world.config.world.height);
    // Room for the tallest land on a painted map, too.
    let land = world.terrain.land.iter().cloned().fold(0.0, f32::max);
    Rect::new(0.0, 0.0, w, h + SKY.max(land + 300.0))
}

/// The furthest zoom out (world units per pixel) at which the window still sees only `bounds`.
/// UI panels float over the world and don't change it, so the world's edges stay put when
/// they open and close.
pub(crate) fn max_zoom(bounds: Rect, window: &Window) -> f32 {
    (bounds.width() / window.width().max(1.0)).min(bounds.height() / window.height().max(1.0))
}

/// How far past a side of the world the view may go (world units), so what's there isn't stuck
/// under the panels on that side, `panel` pixels wide. All the way in, that's their width and a
/// little more; the further out, the further the edge can come in, up to 30% of the way across
/// the window.
fn room_beside(zoom: f32, most: f32, window: &Window, panel: f32) -> f32 {
    let near = panel + 50.0;
    let far = (0.3 * window.width()).max(near);
    let out = ((zoom / MIN_ZOOM).ln() / (most / MIN_ZOOM).ln().max(1e-3)).clamp(0.0, 1.0);
    zoom * (near + (far - near) * out)
}

/// Keep a view of `zoom` centered on `center` inside `bounds`.
fn clamp_center(center: Vec2, zoom: f32, bounds: Rect, window: &Window) -> Vec2 {
    let half = Vec2::new(window.width(), window.height()) * 0.5 * zoom;
    let lo = bounds.min + half;
    let hi = bounds.max - half;
    let fit = |c: f32, lo: f32, hi: f32| {
        if hi < lo {
            (lo + hi) * 0.5
        } else {
            c.clamp(lo, hi)
        }
    };
    Vec2::new(fit(center.x, lo.x, hi.x), fit(center.y, lo.y, hi.y))
}

fn apply_camera(
    mut cam: ResMut<CameraState>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<MainCamera>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    state: Res<SimState>,
    settings: Res<crate::settings::Settings>,
    time: Res<Time<Real>>,
) {
    let dt = time.delta_secs().min(0.1);
    let bounds = view_bounds(&state.world);
    let k = 1.0 - (-dt * 10.0).exp();
    if let Ok(window) = windows.single() {
        // Never zoom out past the edges of the world, and never look past them but for some
        // room at the sides (which the auto camera doesn't use).
        let most = max_zoom(bounds, window);
        let scale = settings
            .ui_scale
            .min(crate::settings::largest_scale(Vec2::new(window.width(), window.height())));
        let with_room = |zoom: f32| {
            let room = |panel: f32| Vec2::new(room_beside(zoom, most, window, panel * scale), 0.0);
            Rect {
                min: bounds.min - room(crate::ui::LEFT_PANEL),
                max: bounds.max + room(crate::ui::RIGHT_PANEL),
            }
        };
        if let Some(frame) = cam.frame.take() {
            let size = Vec2::new(window.width(), window.height());
            let limit = |center: Vec2, zoom: f32| clamp_center(center, zoom, with_room(zoom), window);
            if let Some((center, zoom)) = frame.view(size, most, limit) {
                (cam.target_center, cam.target_zoom) = (center, zoom);
            }
        }
        cam.target_zoom = cam.target_zoom.min(most);
        cam.zoom += (cam.target_zoom - cam.zoom) * k;
        cam.zoom = cam.zoom.min(most);
        cam.target_center = {
            let allowed = if cam.director { bounds } else { with_room(cam.target_zoom) };
            clamp_center(cam.target_center, cam.target_zoom, allowed, window)
        };
        let center = cam.center + (cam.target_center - cam.center) * k;
        cam.center = clamp_center(center, cam.zoom, with_room(cam.zoom), window);
    } else {
        cam.zoom += (cam.target_zoom - cam.zoom) * k;
        let target = cam.target_center.clamp(bounds.min, bounds.max);
        cam.target_center = target;
        let center = cam.center;
        cam.center = center + (target - center) * k;
    }
    let Ok((mut transform, mut projection)) = cameras.single_mut() else {
        return;
    };
    transform.translation.x = cam.center.x;
    transform.translation.y = cam.center.y;
    if let Projection::Orthographic(ortho) = &mut *projection {
        ortho.scale = cam.zoom;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edges_can_clear_the_panels() {
        let window = Window { resolution: (1920, 1080).into(), ..default() };
        for panel in [crate::ui::LEFT_PANEL, crate::ui::RIGHT_PANEL] {
            let edge = |zoom| room_beside(zoom, 8.0, &window, panel) / zoom;
            assert!((panel..panel + 100.0).contains(&edge(MIN_ZOOM)), "{}", edge(MIN_ZOOM));
            assert!((edge(8.0) - 0.3 * 1920.0).abs() < 0.1);
            assert!(edge(1.0) > edge(0.2) && edge(1.0) < edge(8.0));
            // In a small window, or with a large UI, it still fits.
            let small = Window { resolution: (900, 600).into(), ..default() };
            assert!(room_beside(8.0, 8.0, &small, 1.5 * panel) / 8.0 > 1.5 * panel);
        }
        let bounds = Rect::new(-100.0, 0.0, 5000.0, 4000.0);
        let c = clamp_center(Vec2::new(-9e9, 2000.0), 1.0, bounds, &window);
        assert_eq!(c.x - 960.0, -100.0);
        assert_eq!(clamp_center(Vec2::new(9e9, 2000.0), 1.0, bounds, &window).x + 960.0, 5000.0);
    }

    #[test]
    fn a_whole_range_is_shown_clear_of_the_panels() {
        let window = Vec2::new(1600.0, 900.0);
        let free = Rect::new(310.0, 110.0, 1540.0, 890.0);
        let on_screen = |p: Vec2, (c, z): (Vec2, f32)| (p - c) / z * Vec2::new(1.0, -1.0) + 0.5 * window;
        let show = |points: &[Vec2], free: Vec<Rect>, most: f32| {
            Frame { points: points.to_vec(), free }.view(window, most, |c, _| c).unwrap()
        };
        let points = [Vec2::new(1000.0, 5900.0), Vec2::new(4000.0, 5000.0), Vec2::new(2000.0, 5500.0)];
        let view = show(&points, vec![free], 10.0);
        for p in points {
            assert!(free.contains(on_screen(p, view)), "{p} at {}", on_screen(p, view));
        }
        // As near as that allows.
        assert!((view.1 - 3000.0 / (1230.0 - 80.0)).abs() < 1e-3, "{}", view.1);
        // One alone isn't shown from too near.
        let one = show(&points[..1], vec![free], 10.0);
        assert_eq!(one.1, Frame::CLOSEST);
        assert!(on_screen(points[0], one).distance(free.center()) < 0.5);
        // Too widely spread for the furthest view: where most of them are.
        let far = [Vec2::ZERO, Vec2::new(9000.0, 0.0), Vec2::new(9100.0, 50.0)];
        let view = show(&far, vec![free], 2.0);
        assert!(free.contains(on_screen(far[1], view)) && free.contains(on_screen(far[2], view)));
        // Of two places for them, the one that shows them from nearer.
        let tall = Rect::new(800.0, 110.0, 1540.0, 890.0);
        let flat = Rect::new(310.0, 400.0, 1540.0, 890.0);
        let wide = [Vec2::ZERO, Vec2::new(5000.0, 0.0)];
        assert!(flat.contains(on_screen(wide[0], show(&wide, vec![tall, flat], 20.0))));
        let high = [Vec2::ZERO, Vec2::new(0.0, 5000.0)];
        assert!(tall.contains(on_screen(high[0], show(&high, vec![tall, flat], 20.0))));
    }

    #[test]
    fn a_camera_move_holds_then_glides_end_to_end() {
        let shot = CameraMove {
            start: Some((Vec2::new(100.0, 50.0), 0.5)),
            end: Some((Vec2::new(2000.0, 900.0), 8.0)),
            duration: 4.0,
            lead: 1.0,
            playing: None,
            ready: false,
        };
        let at = |t: f32| shot.view_at(t).unwrap();
        assert_eq!(at(0.5), (Vec2::new(100.0, 50.0), 0.5, false), "held on the start");
        let (c, z, done) = at(5.0);
        assert!(done && (z - 8.0).abs() < 1e-4 && c.distance(Vec2::new(2000.0, 900.0)) < 1e-2);
        // Zoom grows steadily, and one world point stays put on screen throughout.
        let (c0, c1) = (Vec2::new(100.0, 50.0), Vec2::new(2000.0, 900.0));
        let fixed = c0 + (c0 - c1) * 0.5 / (8.0 - 0.5);
        let screen = |(c, z, _): (Vec2, f32, bool)| (fixed - c) / z;
        let mut last = 0.5;
        for k in 1..40 {
            let v = at(1.0 + k as f32 * 0.1);
            assert!(v.1 >= last, "zoom only grows");
            last = v.1;
            assert!(screen(v).distance(screen(at(0.0))) < 1e-2, "anchor drifted at {k}");
        }
    }
}
