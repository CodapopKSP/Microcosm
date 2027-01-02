//! Rendering: a background material driven by the environment fields, and one dynamic mesh
//! holding a quad per visible organism, shaded procedurally in `organism.wgsl`.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::image::ImageSampler;
use bevy::mesh::{
    Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology,
    VertexAttributeValues, VertexFormat,
};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dKey, Material2dPlugin};
use bevy::window::PrimaryWindow;

use crate::camera::CameraState;
use crate::sim::{Selection, SimState};
use evo_core::Genome;
use evo_core::organism::Carcass;
use evo_core::parts::{self, BodyShape, Instance, PartKind, PartSizes};

pub const ATTRIBUTE_SHAPE: MeshVertexAttribute =
    MeshVertexAttribute::new("Organism_Shape", 0x5EED_0001, VertexFormat::Float32x4);
pub const ATTRIBUTE_TINT: MeshVertexAttribute =
    MeshVertexAttribute::new("Organism_Tint", 0x5EED_0002, VertexFormat::Unorm8x4);
pub const ATTRIBUTE_BODY: MeshVertexAttribute =
    MeshVertexAttribute::new("Organism_Body", 0x5EED_0003, VertexFormat::Unorm8x4);
pub const ATTRIBUTE_DIET: MeshVertexAttribute =
    MeshVertexAttribute::new("Organism_Diet", 0x5EED_0004, VertexFormat::Unorm8x4);
pub const ATTRIBUTE_STATE: MeshVertexAttribute =
    MeshVertexAttribute::new("Organism_State", 0x5EED_0005, VertexFormat::Unorm8x4);
/// movement (speed / max speed), walking, eating flash, hurt flash
pub const ATTRIBUTE_MOTION: MeshVertexAttribute =
    MeshVertexAttribute::new("Organism_Motion", 0x5EED_0006, VertexFormat::Unorm8x4);
/// oxygenic share, toxin, nitrogen fixation, lure
pub const ATTRIBUTE_CHEM: MeshVertexAttribute =
    MeshVertexAttribute::new("Organism_Chem", 0x5EED_0007, VertexFormat::Unorm8x4);
/// direction the last bite came from (body-relative angle / 2π); while a newborn divides off its
/// parent: the side the parent is on (body-relative angle / 2π), where the two part (radius
/// units from the center, mapped -2..2 to 0..1), and how far their new walls have formed
pub const ATTRIBUTE_WOUND: MeshVertexAttribute =
    MeshVertexAttribute::new("Organism_Wound", 0x5EED_0008, VertexFormat::Unorm8x4);

/// Flags packed into the state attribute's blue channel.
const FLAG_SELECTED: u8 = 1;
const FLAG_HIGHLIGHT: u8 = 2;
const FLAG_DEAD: u8 = 4;
const FLAG_MOTILE: u8 = 8;
/// A visual effect quad (kind in shape.z, age in shape.w).
const FLAG_FX: u8 = 16;
/// Member of a species struck by plague.
const FLAG_SICK: u8 = 32;
/// A body part (kind, size, mirror/index, seed in the body attribute).
const FLAG_PART: u8 = 64;
/// A newborn still dividing off its parent (where they part in the wound attribute).
const FLAG_DIVIDING: u8 = 128;

#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct OrganismMaterial {
    /// x = time, y = world units per pixel.
    #[uniform(0)]
    pub params: Vec4,
}

impl Material2d for OrganismMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://evo_app/render/organism.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://evo_app/render/organism.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }

    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: Material2dKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let vertex_layout = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            ATTRIBUTE_SHAPE.at_shader_location(2),
            ATTRIBUTE_TINT.at_shader_location(3),
            ATTRIBUTE_BODY.at_shader_location(4),
            ATTRIBUTE_DIET.at_shader_location(5),
            ATTRIBUTE_STATE.at_shader_location(6),
            ATTRIBUTE_MOTION.at_shader_location(7),
            ATTRIBUTE_CHEM.at_shader_location(8),
            ATTRIBUTE_WOUND.at_shader_location(9),
        ])?;
        descriptor.vertex.buffers = vec![vertex_layout];
        Ok(())
    }
}

/// Most vents drawn (as in background.wgsl); the simulation itself has no limit.
pub const MAX_VENTS: usize = 64;

#[derive(ShaderType, Clone)]
pub struct BackgroundUniform {
    /// width, height, time, world units per pixel
    pub world: Vec4,
    /// sun (0..1 of max), surface temperature, day phase, number of vents
    pub sun: Vec4,
    /// x, y, strength, radius
    pub vents: [Vec4; MAX_VENTS],
    /// impact-winter darkness (0..1), number of events, map mode (0 none, 1 oxygen,
    /// 2 nutrients, 3 toxin), 0
    pub effects: Vec4,
    /// air oxygen, air CO₂ (1 = today), storm strength (0..1), 0
    pub air: Vec4,
    /// Active visible events: x, width, kind (1 upwelling, 2 wall), param
    /// (upwelling: remaining strength; wall: top y, negative while rising).
    pub events: [Vec4; MAX_EVENTS],
    /// The land texture's lowest edge (world y) and height, and whether there's land above the
    /// water, 0.
    pub land: Vec4,
    /// Year phase (0 = start of spring), surface ice (0..1), moon phase (0..1, 0 = full),
    /// snowfall (0..1, winter only)
    pub sky: Vec4,
    /// The sun's and moon's path: center x, half its width, its height above the surface, 0
    pub orbit: Vec4,
    /// Rock over each vent: how far above it (`NO_CEILING` if none within reach), and how far
    /// it reaches out to the left and right of the vent, 0. Its smoke spreads out under it.
    pub vent_ceilings: [Vec4; MAX_VENTS],
}

impl Default for BackgroundUniform {
    fn default() -> Self {
        Self {
            world: Vec4::ZERO,
            sun: Vec4::ZERO,
            vents: [Vec4::ZERO; _],
            effects: Vec4::ZERO,
            air: Vec4::ZERO,
            events: [Vec4::ZERO; _],
            land: Vec4::ZERO,
            sky: Vec4::ZERO,
            orbit: Vec4::ZERO,
            vent_ceilings: [Vec4::ZERO; _],
        }
    }
}

pub const MAX_EVENTS: usize = 8;

#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct BackgroundMaterial {
    #[uniform(0)]
    pub uniform: BackgroundUniform,
    #[texture(1)]
    #[sampler(2)]
    pub terrain: Handle<Image>,
    #[texture(3)]
    #[sampler(4)]
    pub light: Handle<Image>,
    #[texture(5)]
    #[sampler(6)]
    pub fields: Handle<Image>,
    /// oxygen, nutrients, toxin, CO₂
    #[texture(7)]
    #[sampler(8)]
    pub chem: Handle<Image>,
    /// The land above the water: its SDF and caves, encoded like the terrain's.
    #[texture(9)]
    #[sampler(10)]
    pub land: Handle<Image>,
}

impl Material2d for BackgroundMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://evo_app/render/background.wgsl".into()
    }
}

/// Something the player has just poured into the water, shown as a cloud that spreads and thins
/// out. (It goes by real time, so it shows while the game is paused too.)
pub struct Pour {
    pub at: glam::Vec2,
    pub radius: f32,
    pub color: [f32; 3],
    /// Real time it was poured (`Time<Real>::elapsed_secs_f64`).
    pub started: f64,
}

#[derive(Resource, Default)]
pub struct Pours(Vec<Pour>);

impl Pours {
    /// Seconds a cloud lasts.
    const TIME: f32 = 4.0;

    pub fn add(&mut self, pour: Pour) {
        self.0.retain(|p| ((pour.started - p.started) as f32) < Self::TIME);
        self.0.push(pour);
    }
}

fn clear_pours(mut pours: ResMut<Pours>) {
    pours.0.clear();
}

#[derive(Resource)]
struct RenderHandles {
    organism_mesh: Handle<Mesh>,
    organism_material: Handle<OrganismMaterial>,
    background_material: Handle<BackgroundMaterial>,
    terrain_image: Handle<Image>,
    terrain_version: u64,
    light_image: Handle<Image>,
    fields_image: Handle<Image>,
    chem_image: Handle<Image>,
    frame: u64,
}

/// A distance to rock as a texture holds it: ±64 units around the surface.
fn sdf_byte(distance: f32) -> u8 {
    ((distance / 128.0 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Caves as a soft share (0..1) of the open space around each cell, so that their edge against
/// the open air can be drawn smooth. It carries on into the rock beside them, so nothing shows
/// between the two.
fn soft_caves(land: &evo_core::terrain::LandView) -> Vec<f32> {
    let (nx, ny) = (land.sdf.nx, land.sdf.ny);
    // (cave, open) in each cell, blurred together.
    let mut cells: Vec<(f32, f32)> = land
        .cave
        .iter()
        .zip(&land.sdf.data)
        .map(|(&cave, &d)| (cave as u32 as f32, (cave || d > 0.0) as u32 as f32))
        .collect();
    for _ in 0..4 {
        let from = cells.clone();
        for (i, cell) in cells.iter_mut().enumerate() {
            let (x, y) = (i % nx, i / nx);
            let mut add = |j: usize| {
                cell.0 += from[j].0;
                cell.1 += from[j].1;
            };
            if x > 0 { add(i - 1) }
            if x + 1 < nx { add(i + 1) }
            if y > 0 { add(i - nx) }
            if y + 1 < ny { add(i + nx) }
        }
    }
    cells
        .iter()
        .map(|&(cave, open)| if open > 0.0 { cave / open } else { 0.0 })
        .collect()
}

/// The land above the water as a texture (encoded like the terrain's), and the uniform that
/// places it.
fn land_image(terrain: &evo_core::terrain::Terrain) -> (Image, Vec4) {
    let Some(land) = terrain.land_view() else {
        return (empty_image(1, 1, TextureFormat::Rg8Unorm, 2), Vec4::ZERO);
    };
    let sdf = &land.sdf;
    let caves = soft_caves(&land);
    let mut image = empty_image(sdf.nx as u32, sdf.ny as u32, TextureFormat::Rg8Unorm, 2);
    let top_down = (0..sdf.ny).rev().flat_map(|y| y * sdf.nx..(y + 1) * sdf.nx);
    image.data = Some(
        top_down
            .flat_map(|i| [sdf_byte(sdf.data[i]), (caves[i] * 255.0).round() as u8])
            .collect(),
    );
    (image, Vec4::new(land.bottom, sdf.ny as f32 * sdf.cell, 1.0, 0.0))
}

/// Encode the terrain into an RG8 texture: the SDF (±64 units around the surface) in red, and
/// caves in green.
fn write_terrain(image: &mut Image, terrain: &evo_core::terrain::Terrain) {
    let sdf = &terrain.sdf;
    if let Some(data) = image.data.as_mut() {
        for y in 0..sdf.ny {
            for x in 0..sdf.nx {
                let i = sdf.index(x, y);
                let o = 2 * ((sdf.ny - 1 - y) * sdf.nx + x);
                data[o] = sdf_byte(sdf.data[i]);
                data[o + 1] = if terrain.cave.get(i).copied().unwrap_or(false) {
                    255
                } else {
                    0
                };
            }
        }
    }
}

pub struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "organism.wgsl");
        embedded_asset!(app, "background.wgsl");
        app.add_plugins((
            Material2dPlugin::<OrganismMaterial>::default(),
            Material2dPlugin::<BackgroundMaterial>::default(),
        ))
        .init_resource::<Pours>()
        .add_systems(OnExit(crate::AppState::Running), clear_pours)
        .add_systems(
            OnEnter(crate::AppState::Running),
            setup.in_set(WorldViewSetup),
        )
        .add_systems(OnEnter(crate::AppState::Menu), setup.in_set(WorldViewSetup))
        .add_systems(
            OnEnter(crate::AppState::GenomeEditor),
            setup.in_set(WorldViewSetup),
        )
        .add_systems(
            PostUpdate,
            (update_background, update_organisms, draw_overlays)
                .before(bevy::transform::TransformSystems::Propagate)
                .run_if(resource_exists::<SimState>),
        );
    }
}

fn empty_image(width: u32, height: u32, format: TextureFormat, bytes_per_pixel: usize) -> Image {
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        vec![0; width as usize * height as usize * bytes_per_pixel],
        format,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image
}

/// Builds the view of the current world (the game's, or the menu's backdrop).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorldViewSetup;

fn setup(
    mut commands: Commands,
    app_state: Res<State<crate::AppState>>,
    state: Res<SimState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut organism_materials: ResMut<Assets<OrganismMaterial>>,
    mut background_materials: ResMut<Assets<BackgroundMaterial>>,
) {
    let world = &state.world;
    let (w, h) = (world.config.world.width, world.config.world.height);

    // Terrain SDF texture (static until terrain changes).
    let sdf = &world.terrain.sdf;
    let mut terrain = empty_image(sdf.nx as u32, sdf.ny as u32, TextureFormat::Rg8Unorm, 2);
    write_terrain(&mut terrain, &world.terrain);
    let light = &world.env.light;
    let light_image = images.add(empty_image(
        light.nx as u32,
        light.ny as u32,
        TextureFormat::R8Unorm,
        1,
    ));
    let m = &world.env.minerals;
    let fields_image = images.add(empty_image(
        m.nx as u32,
        m.ny as u32,
        TextureFormat::Rgba8Unorm,
        4,
    ));
    let chem_image = images.add(empty_image(
        m.nx as u32,
        m.ny as u32,
        TextureFormat::Rgba8Unorm,
        4,
    ));
    let terrain = images.add(terrain);
    let (land_image, land) = land_image(&world.terrain);

    let background_material = background_materials.add(BackgroundMaterial {
        uniform: BackgroundUniform { land, ..default() },
        terrain: terrain.clone(),
        light: light_image.clone(),
        fields: fields_image.clone(),
        chem: chem_image.clone(),
        land: images.add(land_image),
    });
    // Larger than the world, for the room the camera has beyond its edge.
    let margin = 4000.0 + 0.5 * w;
    commands.spawn((
        Mesh2d(meshes.add(Rectangle::new(w + margin * 2.0, h + margin * 2.0))),
        MeshMaterial2d(background_material.clone()),
        Transform::from_xyz(w * 0.5, h * 0.5, 0.0),
        DespawnOnExit(*app_state.get()),
    ));

    let organism_mesh = meshes.add(Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    ));
    let organism_material = organism_materials.add(OrganismMaterial { params: Vec4::ZERO });
    commands.spawn((
        Mesh2d(organism_mesh.clone()),
        MeshMaterial2d(organism_material.clone()),
        Transform::from_xyz(0.0, 0.0, 1.0),
        NoFrustumCulling,
        DespawnOnExit(*app_state.get()),
    ));

    commands.insert_resource(RenderHandles {
        organism_mesh,
        organism_material,
        background_material,
        terrain_image: terrain,
        terrain_version: world.terrain.version,
        light_image,
        fields_image,
        chem_image,
        frame: 0,
    });
}

fn update_background(
    state: Res<SimState>,
    cam: Res<CameraState>,
    ui: Res<crate::ui::UiState>,
    time: Res<Time<Real>>,
    mut handles: ResMut<RenderHandles>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<BackgroundMaterial>>,
) {
    let world = &state.world;
    let cfg = &world.config;
    handles.frame += 1;
    let max_sun = cfg.light.surface_intensity * (1.0 + cfg.light.season_amplitude);

    // Terrain changes only through events (rising barriers).
    if world.terrain.version != handles.terrain_version {
        handles.terrain_version = world.terrain.version;
        if let Some(mut image) = images.get_mut(&handles.terrain_image) {
            write_terrain(&mut image, &world.terrain);
        }
    }

    // Field textures change slowly; refresh every few frames.
    if handles.frame % 4 == 1 {
        let light = &world.env.light;
        if let Some(mut image) = images.get_mut(&handles.light_image)
            && let Some(data) = image.data.as_mut()
        {
            let (nx, ny) = (light.nx, light.ny);
            data.fill(0);
            for x in 0..nx {
                let column = &light.level[x * ny..(x + 1) * ny];
                // (Down to where it's dark: under rock it is all the way.)
                for (y, &level) in column.iter().enumerate().rev() {
                    if level <= 0.0 {
                        break;
                    }
                    let v = (level / max_sun).clamp(0.0, 1.0).sqrt();
                    data[(ny - 1 - y) * nx + x] = (v * 255.0) as u8;
                }
            }
        }
    }
    if handles.frame % 8 == 5 {
        let env = &world.env;
        if let Some(mut image) = images.get_mut(&handles.fields_image)
            && let Some(data) = image.data.as_mut()
        {
            let m = &env.minerals;
            let (nx, ny) = (m.nx, m.ny);
            for y in 0..ny {
                for x in m.near_water(y) {
                    let p = glam::Vec2::new((x as f32 + 0.5) * m.cell, (y as f32 + 0.5) * m.cell);
                    let minerals = m.data[m.index(x, y)];
                    // (Averages the finer detritus cells under it.)
                    let detritus = env.detritus.sample(p);
                    let temp = env.temperature.sample(p);
                    let i = ((ny - 1 - y) * nx + x) * 4;
                    data[i] = ((1.0 - (-minerals * 3.0).exp()) * 255.0) as u8;
                    data[i + 1] = ((1.0 - (-detritus * 40.0).exp()) * 255.0) as u8;
                    data[i + 2] = ((temp / 50.0).clamp(0.0, 1.0) * 255.0) as u8;
                    data[i + 3] = 255;
                }
            }
        }
    }
    if handles.frame % 8 == 1 {
        let env = &world.env;
        if let Some(mut image) = images.get_mut(&handles.chem_image)
            && let Some(data) = image.data.as_mut()
        {
            let f = &env.oxygen;
            let (nx, ny) = (f.nx, f.ny);
            let scale = |v: f32, max: f32| ((v / max).clamp(0.0, 1.0) * 255.0) as u8;
            let deep = cfg.chemistry.nutrient_deep.max(1e-3);
            for y in 0..ny {
                for x in f.near_water(y) {
                    let k = f.index(x, y);
                    let i = ((ny - 1 - y) * nx + x) * 4;
                    data[i] = scale(f.data[k], 1.5);
                    data[i + 1] = scale(env.nutrients.data[k], deep * 1.5);
                    data[i + 2] = ((1.0 - (-env.toxin.data[k] * 20.0).exp()) * 255.0) as u8;
                    data[i + 3] = scale(env.co2.data[k], 2.0);
                }
            }
        }
    }

    if let Some(mut material) = materials.get_mut(&handles.background_material) {
        let clock = &world.env.clock;
        let u = &mut material.uniform;
        u.world = Vec4::new(
            cfg.world.width,
            cfg.world.height,
            time.elapsed_secs_wrapped(),
            cam.zoom,
        );
        u.sun = Vec4::new(
            clock.sun / max_sun,
            clock.surface_temp,
            clock.day_phase,
            world.env.vents.len().min(MAX_VENTS) as f32,
        );
        u.vents = [Vec4::ZERO; MAX_VENTS];
        u.vent_ceilings = [Vec4::new(NO_CEILING, 0.0, 0.0, 0.0); MAX_VENTS];
        for (i, vent) in world.env.vents.iter().take(MAX_VENTS).enumerate() {
            u.vents[i] = Vec4::new(
                vent.pos.x,
                vent.pos.y,
                vent.strength,
                vent_root(&world.terrain, vent.pos),
            );
            u.vent_ceilings[i] = vent_ceiling(&world.terrain, vent.pos);
        }
        let now = world.time();
        u.events = [Vec4::ZERO; MAX_EVENTS];
        let mut n = 0;
        for e in &world.happenings.active {
            use evo_core::events::WorldEvent;
            let slot = match e {
                WorldEvent::Upwelling {
                    x, width, until, ..
                } => {
                    let left = ((until - now) as f32 / cfg.events.upwelling_duration.max(1.0))
                        .clamp(0.0, 1.0);
                    // Fade in over the first 10% and out over the last 20%.
                    let strength = ((1.0 - left) * 10.0).min(1.0).min(left * 5.0);
                    Some(Vec4::new(*x, *width, 1.0, strength))
                }
                WorldEvent::Barrier {
                    x,
                    width,
                    started,
                    rise,
                    stand,
                    built,
                    ..
                } => {
                    let t = now - started;
                    let moving = t < *rise || t > rise + stand;
                    Some(Vec4::new(
                        *x,
                        *width,
                        2.0,
                        if moving { -built } else { *built },
                    ))
                }
                _ => None,
            };
            if let Some(v) = slot
                && n < MAX_EVENTS
            {
                u.events[n] = v;
                n += 1;
            }
        }
        u.effects = Vec4::new(
            1.0 - world.happenings.sun_factor(now),
            n as f32,
            ui.map_mode as u32 as f32,
            0.0,
        );
        let air = &world.env.atmosphere;
        u.air = Vec4::new(air.oxygen, air.co2, world.env.storm, 0.0);
        u.sky = Vec4::new(
            clock.year_phase,
            surface_ice(clock, cfg),
            ((clock.day as f32 + clock.day_phase) / MOON_DAYS).fract(),
            winter(clock),
        );
        // Rising out of the sea partway across the ocean and setting further along.
        let ocean = cfg.ocean_width();
        u.orbit = Vec4::new(ocean * 0.5, ocean * 0.22, SUN_HEIGHT, world.sea_level());
    }
}

/// Highest the sun and moon climb above the surface, in world units (the camera shows up to
/// 1600 of sky, and the HUD covers the top of it).
const SUN_HEIGHT: f32 = 800.0;

/// How far below a vent its chimney reaches: down to the first rock beneath it and a little
/// into it, so it stands on that rock and never shows through open water or a cave further
/// down. (A vent with no rock close below gets a short stub.)
fn vent_root(terrain: &evo_core::terrain::Terrain, pos: glam::Vec2) -> f32 {
    const MAX: f32 = 600.0;
    const INTO: f32 = 24.0;
    let mut d = 0.0;
    while d < MAX {
        if terrain.is_solid(pos - glam::Vec2::new(0.0, d)) {
            return d + INTO;
        }
        d += 4.0;
    }
    INTO
}

/// A vent's ceiling when there's no rock within reach of its smoke overhead.
const NO_CEILING: f32 = 1e4;

/// The rock over a vent's smoke: (how far above the vent, how far it reaches to the left, to
/// the right, 0). Looked for straight up from above its chimneys and a little to either side
/// (the plume is wide), the lowest found; then followed sideways while there's rock just over
/// that height.
fn vent_ceiling(terrain: &evo_core::terrain::Terrain, pos: glam::Vec2) -> Vec4 {
    const FROM: f32 = 70.0;
    const MAX: f32 = 900.0;
    const SPREAD: f32 = 420.0;
    let mut lowest = NO_CEILING;
    for dx in [-24.0, 0.0, 24.0] {
        let mut d = FROM;
        while d < MAX.min(lowest) {
            if terrain.is_solid(pos + glam::Vec2::new(dx, d)) {
                lowest = d;
                break;
            }
            d += 4.0;
        }
    }
    if lowest >= NO_CEILING {
        return Vec4::new(NO_CEILING, 0.0, 0.0, 0.0);
    }
    let covered = |dx: f32| {
        (0..10).any(|k| terrain.is_solid(pos + glam::Vec2::new(dx, lowest + 4.0 + 8.0 * k as f32)))
    };
    let reach = |dir: f32| {
        let mut d = 0.0;
        while d < SPREAD && covered(dir * (d + 8.0)) {
            d += 8.0;
        }
        d
    };
    Vec4::new(lowest, reach(-1.0), reach(1.0), 0.0)
}

/// Days from one full moon to the next.
const MOON_DAYS: f32 = 8.0;

/// How far into winter it is: 0 outside winter (the last quarter of the year), rising early in
/// winter, full through its middle, and back to 0 as it ends.
fn winter(clock: &evo_core::environment::Clock) -> f32 {
    let p = clock.year_phase;
    smoothstep(0.75, 0.8, p) * (1.0 - smoothstep(0.96, 1.0, p))
}

/// How much of the surface is iced over (0..1), for the look only: floes form early in winter,
/// cover the most in midwinter and melt as it ends. A warmer climate makes less ice, a colder
/// one more.
fn surface_ice(clock: &evo_core::environment::Clock, cfg: &evo_core::Config) -> f32 {
    let p = clock.year_phase;
    // Grows through the first part of winter; melts away in its last days.
    let season = smoothstep(0.75, 0.85, p) * (1.0 - smoothstep(0.93, 0.995, p));
    // Compare with how warm this time of year normally is.
    let warmer = clock.climate + clock.greenhouse;
    let climate = (1.0 - warmer / cfg.temperature.season_amplitude.max(1.0)).clamp(0.0, 1.5);
    (season * climate).clamp(0.0, 1.0)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// sRGB (0..1) → linear, for vertex colors going into an HDR pipeline.
fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB color → linear RGBA8 via a lookup table (called for every organism every frame).
fn linear_tint(rgb: [f32; 3]) -> [u8; 4] {
    static LUT: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    let lut = LUT.get_or_init(|| std::array::from_fn(|i| unorm(to_linear(i as f32 / 255.0))));
    let idx = |c: f32| lut[(c.clamp(0.0, 1.0) * 255.0 + 0.5) as usize];
    [idx(rgb[0]), idx(rgb[1]), idx(rgb[2]), 255]
}

/// The colour of an organism's parts, and in place of transparency, which they don't have, how
/// like its body's that is (255 = the same).
fn part_tint((rgb, apart): ([f32; 3], f32)) -> [u8; 4] {
    let [r, g, b, _] = linear_tint(rgb);
    [r, g, b, 255 - unorm(apart)]
}

/// Where a dead body bursts open (an angle as the shader measures it, on the body stretched to a
/// circle): of a few sides picked by its seed, the one furthest from any part, so none is left
/// hanging in the gap.
fn burst_side(instances: &[Instance], shape: &BodyShape, seed: f32) -> f32 {
    use std::f32::consts::TAU;
    const SIDES: usize = 8;
    let start = (seed * 7.13).fract() * TAU;
    let room = |angle: f32| {
        instances
            .iter()
            .filter(|i| i.attached_to.is_none())
            .map(|i| {
                let on_body =
                    glam::Vec2::new(i.base.x / shape.half_length, i.base.y / shape.half_width);
                wrap_angle(on_body.to_angle() - angle).abs()
            })
            .fold(TAU, f32::min)
    };
    let sides = (0..SIDES).map(|k| (start + k as f32 * TAU / SIDES as f32) % TAU);
    let mut best = (start, room(start));
    for angle in sides.skip(1) {
        let r = room(angle);
        if r > best.1 + 0.05 {
            best = (angle, r);
        }
    }
    best.0
}

/// The wound attribute: where on the body it was bitten (an angle from its heading), as the
/// shader measures it, on the body stretched to a circle.
fn wound(hurt_dir: f32, shape: &BodyShape) -> [u8; 4] {
    let out = glam::Vec2::from_angle(hurt_dir);
    let on_body = glam::Vec2::new(out.x / shape.half_length, out.y / shape.half_width);
    let turn = on_body.to_angle().rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
    [unorm(turn), 0, 0, 0]
}

fn unorm(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Per-quad data (the same for all four corners).
#[derive(Clone, Copy, Default)]
struct Quad {
    shape: [f32; 4],
    tint: [u8; 4],
    body: [u8; 4],
    diet: [u8; 4],
    state: [u8; 4],
    motion: [u8; 4],
    chem: [u8; 4],
    wound: [u8; 4],
}

#[derive(Default)]
struct QuadBuffers {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    shape: Vec<[f32; 4]>,
    tint: Vec<[u8; 4]>,
    body: Vec<[u8; 4]>,
    diet: Vec<[u8; 4]>,
    state: Vec<[u8; 4]>,
    motion: Vec<[u8; 4]>,
    chem: Vec<[u8; 4]>,
    wound: Vec<[u8; 4]>,
}

impl QuadBuffers {
    /// An axis-aligned square quad.
    fn push(&mut self, center: glam::Vec2, half: f32, q: Quad) {
        self.push_oriented(center, glam::Vec2::splat(half), glam::Vec2::X, q);
    }

    /// A rectangle with half extents `half` whose local x axis points along `axis` (unit).
    fn push_oriented(&mut self, center: glam::Vec2, half: glam::Vec2, axis: glam::Vec2, q: Quad) {
        let side = glam::Vec2::new(-axis.y, axis.x);
        for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = center + axis * (dx * half.x) + side * (dy * half.y);
            self.positions.push([p.x, p.y, 0.0]);
            self.uvs.push([dx, dy]);
            self.shape.push(q.shape);
            self.tint.push(q.tint);
            self.body.push(q.body);
            self.diet.push(q.diet);
            self.state.push(q.state);
            self.motion.push(q.motion);
            self.chem.push(q.chem);
            self.wound.push(q.wound);
        }
    }
}

/// Laid-out body parts per genome, and the sizes they have just now if that's not as it says
/// (many organisms share a genome exactly).
#[derive(Default)]
struct LayoutCache {
    map: std::collections::HashMap<(Genome, Option<PartSizes>), std::sync::Arc<Vec<Instance>>>,
}

impl LayoutCache {
    fn get(&mut self, genome: &Genome, sizes: Option<PartSizes>) -> std::sync::Arc<Vec<Instance>> {
        if self.map.len() > 50_000 {
            self.map.clear();
        }
        self.map
            .entry((*genome, sizes))
            .or_insert_with(|| {
                let body = BodyShape::from_genome(genome);
                let mut out = Vec::new();
                parts::layout(&parts::decode_body_parts(genome, sizes.as_ref()), &body, &mut out);
                std::sync::Arc::new(out)
            })
            .clone()
    }
}

/// Seconds a newborn takes to divide off its parent (the animation): the cell pinches in two,
/// new walls form across the waist, and the two come apart at `SPLIT` of the way through.
pub const BUD_TIME: f32 = 1.3;
const SPLIT: f32 = 0.8;
/// Seconds a parent takes to shrink back to its new size (the inspector's dials slide with it).
pub const SHRINK_TIME: f32 = BUD_TIME * SPLIT;
/// Seconds a newborn's parts take to grow out once it has come apart.
pub const SPROUT_TIME: f32 = 0.4;
/// Seconds for a dead body's colours to drain to grey.
pub const DEATH_FADE: f32 = 0.4;
/// Seconds a dying body takes to burst open, and the ways it can (the shader's `corpse`).
pub const CORPSE_BURST: f32 = 0.7;
pub const CORPSE_KINDS: u8 = 4;
/// A carcass starts to fade away once this fraction of it is gone.
const CARCASS_FADE: f32 = 0.75;
/// Seconds tentacles take to reach for something they grab, and to let go of it.
pub const GRASP_TIME: f32 = 0.25;
const RELEASE_TIME: f32 = 0.35;

/// Bursting out of a host: seconds the newborn spends pushing against the host's wall from
/// inside (which bulges), until it's through the tear and out where it was born, and until the
/// wall has healed (the shader's `BURST_*` repeat the first and last; keep them in step).
pub const BURST_PUSH: f32 = 0.8;
pub const BURST_OUT: f32 = 1.35;
pub const BURST_HEAL: f32 = 2.1;
/// Seconds the fluid from a fresh bite takes to thin out.
pub const BITE_SPURT: f32 = 0.9;

/// Something living inside a host is seen dimly through the host's body: how faded it's drawn,
/// and how far its colour is taken toward the host's.
const GUEST_FADE: f32 = 0.55;
const GUEST_TINT: f32 = 0.35;

/// A guest's colour through `amount` (0..1) of its host's body.
fn through_host(guest: [u8; 4], host: [u8; 4], amount: f32) -> [u8; 4] {
    let t = GUEST_TINT * amount;
    std::array::from_fn(|i| (guest[i] as f32 + (host[i] as f32 - guest[i] as f32) * t) as u8)
}

/// The pocket something inside a host lies in: a soft, slightly darker hollow in the host's
/// body, drawn under it. `radius` is the guest's, `size` how far the pocket has
/// formed (0..1), `host_tint` the host's colour.
#[allow(clippy::too_many_arguments)]
fn push_pocket(
    b: &mut QuadBuffers,
    at: glam::Vec2,
    heading: f32,
    radius: f32,
    host_radius: f32,
    shape: &BodyShape,
    host_tint: [u8; 4],
    size: f32,
    px: f32,
) {
    // Small guests get relatively more room, so they still stand out.
    let r = (1.3 * radius + 0.03 * host_radius) * size;
    if r < 2.5 * px {
        return;
    }
    let ext = glam::Vec2::new(shape.half_length, shape.half_width) * r * 1.15;
    b.push_oriented(
        at,
        ext,
        glam::Vec2::from_angle(heading),
        Quad {
            shape: [ext.x / r, ext.y / r, r / px, 0.0],
            tint: host_tint,
            body: [unorm(shape.elongation), unorm(shape.segments as f32 / 6.0), 0, 0],
            state: [0, 0, FLAG_DEAD, 255],
            chem: [64, 0, 0, 0],
            ..Default::default()
        },
    );
}

pub fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Extra room around a part (in part lengths) for its bending animation (for one between two
/// kinds, the more of the two).
fn part_margin(inst: &Instance) -> f32 {
    inst.shares()
        .iter()
        .filter(|s| s.1 > 0.0)
        .map(|s| kind_margin(s.0))
        .fold(0.0, f32::max)
}

fn kind_margin(kind: PartKind) -> f32 {
    match kind {
        PartKind::Flagellum => 0.2,
        PartKind::Cilia => 0.25,
        PartKind::Tentacle => 0.4,
        PartKind::Frond => 0.15,
        PartKind::Fin => 0.2,
        PartKind::Fluke => 0.25,
        PartKind::Leg => 0.45,
        PartKind::Holdfast => 0.3,
        PartKind::Stalk => 0.12,
        PartKind::Eye => 0.02,
        PartKind::Antenna => 0.3,
        PartKind::Lure => 0.6,
        PartKind::Spine => 0.05,
        PartKind::Jaw => 0.35,
        PartKind::Shell => 0.08,
    }
}

/// The longest a body gets (half its length, in radii): fully elongated, with six segments.
const MAX_HALF_LENGTH: f32 = 7.0;

/// The farthest a body with this many parts could reach from its center (in radii), without
/// working out where they are: each on the tip of the one before.
fn farthest(half_length: f32, part_count: usize) -> f32 {
    half_length * 1.4 + part_count.min(parts::SLOTS) as f32 * parts::MAX_LENGTH + parts::MAX_WIDTH
}

/// Which pixels of the view have a dot already.
struct DotMap {
    /// The pixel (in the world's grid of them, so dots don't flicker as the view moves) at the
    /// view's corner, and how many there are across and up.
    corner: glam::IVec2,
    size: glam::IVec2,
    px: f32,
    taken: Vec<u64>,
}

impl DotMap {
    fn new(view_min: glam::Vec2, view_max: glam::Vec2, px: f32) -> DotMap {
        // (With a margin: dots just outside the view reach into it.)
        let corner = (view_min / px).floor().as_ivec2() - 2;
        let size = (view_max / px).ceil().as_ivec2() + 2 - corner;
        DotMap {
            corner,
            size,
            px,
            taken: vec![0; (size.x as usize * size.y as usize).div_ceil(64)],
        }
    }

    /// Take the pixel at `pos`. False if it's taken already, or out of view.
    fn claim(&mut self, pos: glam::Vec2) -> bool {
        let at = (pos / self.px).floor().as_ivec2() - self.corner;
        if at.cmplt(glam::IVec2::ZERO).any() || at.cmpge(self.size).any() {
            return false;
        }
        let i = at.y as usize * self.size.x as usize + at.x as usize;
        let bit = 1 << (i % 64);
        let free = self.taken[i / 64] & bit == 0;
        self.taken[i / 64] |= bit;
        free
    }
}

/// Angle wrapped to (−π, π].
fn wrap_angle(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// Seconds a swallowed prey takes to slide into the mouth, and to pass inside.
const SWALLOW_SLIDE: f32 = 0.25;
const SWALLOW_ENTER: f32 = 0.5;

/// Where and how to draw a swallowed prey `t` seconds after it was swallowed.
struct SwallowPose {
    pos: glam::Vec2,
    radius: f32,
    heading: f32,
    /// Freshness (colour) and fade-out of the body, and fade-out of its parts.
    fresh: f32,
    fade: f32,
    parts_fade: f32,
}

/// The swallowing animation: the prey slides into the hunter's mouth head first, squeezing to
/// fit, passes inside, and is digested there as a shrinking, fading food vacuole that moves
/// with the hunter. Without a hunter (it died or is gone) the prey just fades where it was.
fn swallow_pose(
    f: &evo_core::world::Fx,
    body: &evo_core::world::FxBody,
    hunter: Option<&evo_core::Organism>,
    t: f32,
    alpha: f32,
) -> Option<SwallowPose> {
    let duration = f.kind.duration();
    // One that survives is drawn living inside the hunter once it's in.
    if body.alive && t >= SWALLOW_ENTER {
        return None;
    }
    let fresh = 1.0 - smooth((t - 0.3) / 0.5);
    let Some(h) = hunter else {
        let age = t / SWALLOW_ENTER;
        return (age < 1.0).then_some(SwallowPose {
            pos: f.pos,
            radius: f.radius,
            heading: body.heading,
            fresh: 1.0 - age * 3.0,
            fade: age,
            parts_fade: age,
        });
    };
    let at = h.prev_pos.lerp(h.pos, alpha);
    let rot = glam::Vec2::from_angle(h.heading);
    let hr = h.radius;
    // The mouth's opening, at the front edge of the head.
    let lip = (h.traits.mouth_offset + 0.6 * h.traits.mouth_radius) * hr;
    // A resting place inside, off-center by the prey's seed (where it lives on, if it survives).
    let inside = if body.alive {
        // Its place among what the hunter carries (it got in on the effect's tick).
        let k = h
            .inclusions
            .iter()
            .position(|i| i.inside_since == f.tick)
            .unwrap_or(h.inclusions.len());
        let shape = BodyShape::new(h.traits.elongation, h.traits.segments);
        at + evo_core::symbiosis::rest_offset(k, h.heading, hr, &shape)
    } else {
        at + rot.rotate(glam::Vec2::new(-0.1, 0.5 * (body.seed - 0.5)) * hr)
    };
    let fit = f.radius.min(h.traits.mouth_radius * hr * 0.7);
    let small = f.radius.min(0.4 * hr);
    // Slide until it's half in the opening.
    let mouth = at + rot.rotate(glam::Vec2::new(lip + 0.3 * fit, 0.0));
    let into_mouth = (mouth - f.pos).to_angle();
    let resting = h.heading + std::f32::consts::PI * (body.seed - 0.5);
    let turn = |from: f32, to: f32, e: f32| from + wrap_angle(to - from) * e;
    let pose = if t < SWALLOW_SLIDE {
        let e = smooth(t / SWALLOW_SLIDE);
        SwallowPose {
            pos: f.pos.lerp(mouth, e),
            radius: f.radius + (fit - f.radius) * e,
            heading: turn(body.heading, into_mouth, e),
            fresh,
            fade: 0.0,
            parts_fade: e,
        }
    } else if t < SWALLOW_ENTER {
        let e = smooth((t - SWALLOW_SLIDE) / (SWALLOW_ENTER - SWALLOW_SLIDE));
        SwallowPose {
            pos: mouth.lerp(inside, e),
            radius: fit + (small - fit) * e,
            heading: turn(into_mouth, resting, e),
            fresh,
            // Seen through the hunter's body as soon as it's in.
            fade: if body.alive { GUEST_FADE } else { 0.45 } * smooth(e * 2.5),
            parts_fade: 1.0,
        }
    } else {
        let e = ((t - SWALLOW_ENTER) / (duration - SWALLOW_ENTER)).clamp(0.0, 1.0);
        SwallowPose {
            pos: inside,
            radius: small * (1.0 - 0.6 * smooth(e)),
            heading: resting,
            fresh,
            fade: 0.45 + 0.55 * smooth((e - 0.4) / 0.6),
            parts_fade: 1.0,
        }
    };
    Some(pose)
}

/// Everything about the owner that its part quads share.
struct PartOwner {
    pos: glam::Vec2,
    shape: BodyShape,
    radius: f32,
    heading: f32,
    seed: f32,
    quad: Quad,
    /// Its parts' colour (`part_tint`).
    part_tint: [u8; 4],
    /// How far its parts have grown out (0..1; a newborn sprouts them after dividing).
    grow: f32,
    /// What its tentacles hold: the tentacle (part index), the held body's center and radius,
    /// and how far the tentacle has closed on it (0..1).
    holds: Vec<(usize, glam::Vec2, f32, f32)>,
}

/// Where a part's midline sits across it, at `a` along it: each of its kinds' sway, by its
/// share (as the shader blends them).
#[allow(clippy::too_many_arguments)]
fn part_midline(
    inst: &Instance,
    a: f32,
    time: f32,
    phase: f32,
    activity: f32,
    grip: f32,
    arch: f32,
) -> f32 {
    inst.shares()
        .iter()
        .filter(|s| s.1 > 0.0)
        .map(|&(kind, share)| share * midline(kind, a, time, phase, activity, grip, arch))
        .sum()
}

/// Where a kind's midline sits across it, at `a` along it (0 base, 1 tip): in part lengths,
/// in the part's mirrored frame. The same sway as in `organism.wgsl` (keep them in step), so
/// parts attached to a tip can follow it. Flagella are left out: parts on a flagellum stay on
/// its resting tip rather than whipping about with it.
#[allow(clippy::too_many_arguments)]
fn midline(
    kind: PartKind,
    a: f32,
    time: f32,
    phase: f32,
    activity: f32,
    grip: f32,
    arch: f32,
) -> f32 {
    use std::f32::consts::PI;
    match kind {
        PartKind::Tentacle => {
            let sway = 0.16 * (a * 3.0 - time * 1.6 + phase).sin() * a;
            let curl = (0.18 + 0.12 * (time * 0.45 + phase).sin()) * a * a * a;
            let t = ((a - 0.75) / 0.25).clamp(0.0, 1.0);
            let hook = -arch * 0.6 * t * t * (3.0 - 2.0 * t);
            let held = arch * (PI * a.clamp(0.0, 1.0)).sin()
                + hook
                + 0.03 * (time * 5.0 + phase).sin() * a;
            sway + curl + (held - sway - curl) * grip
        }
        PartKind::Frond => 0.07 * (time * 0.8 + phase + a * 2.0).sin() * a * a,
        PartKind::Fin => 0.25 * (time * (2.5 + 7.0 * activity) + phase).sin() * a,
        PartKind::Fluke => 0.25 * (time * (2.0 + 6.0 * activity) + phase).sin() * a,
        PartKind::Stalk => 0.06 * (time * 0.7 + phase).sin() * a * a,
        PartKind::Antenna => (0.12 * (time * 2.2 + phase).sin() + 0.18) * a * a,
        PartKind::Lure => (0.15 * (time * 0.9 + phase).sin() + 0.1) * a * a,
        _ => 0.0,
    }
}

/// A part as drawn this frame (world space).
#[derive(Clone, Copy, Default)]
struct Placed {
    base: glam::Vec2,
    angle: f32,
    /// Base-to-tip distance (shorter than the length while a tentacle bends to what it holds).
    chord: f32,
    bend: f32,
    grip: f32,
    /// Where its swaying tip is, and which way the tip points.
    tip: glam::Vec2,
    tip_angle: f32,
}

/// Push the quads of `instances` that are behind (`front == false`) or in front of the body.
/// `time` is the shader's clock: parts on another part's tip ride on its sway.
fn push_parts(
    b: &mut QuadBuffers,
    instances: &[Instance],
    owner: &PartOwner,
    front: bool,
    px: f32,
    time: f32,
) {
    let rot = glam::Vec2::from_angle(owner.heading);
    let seed = (owner.seed * 255.0) as u8;
    // The shader's inputs, as the shader sees them (quantized to bytes).
    let dead = owner.quad.state[2] & FLAG_DEAD != 0;
    let time = if dead { 0.0 } else { time };
    let activity = if dead {
        0.0
    } else {
        owner.quad.motion[0] as f32 / 255.0
    };
    let mut placed: Vec<Placed> = Vec::with_capacity(instances.len());
    if owner.grow <= 0.0 {
        return;
    }
    // Parts are rooted a little under the wall, so that none comes off it where it ripples or
    // (starved) has sunk in.
    let thin = 1.0 - smooth((owner.quad.state[3] as f32 / 255.0 - 0.4) / 0.5);
    let root = (0.05 + 0.08 * thin) * owner.radius;
    for (index, inst) in instances.iter().enumerate() {
        let length = inst.length * owner.radius * owner.grow;
        let rooted = inst.attached_to.is_none()
            && !matches!(inst.main_kind(), PartKind::Eye | PartKind::Shell);
        let root = if rooted { root.min(length) } else { 0.0 };
        let length = length + root;
        // On another part's tip: carried by that tip's sway and turn.
        let (base, mut angle) = match inst.attached_to.filter(|&p| p < placed.len()) {
            Some(p) => {
                let parent = &placed[p];
                let turn = parent.tip_angle - (owner.heading + instances[p].dir);
                let offset = (inst.base - instances[p].tip()) * owner.radius;
                (
                    parent.tip + glam::Vec2::from_angle(owner.heading + turn).rotate(offset),
                    owner.heading + inst.dir + turn,
                )
            }
            None => {
                let angle = owner.heading + inst.dir;
                let base = owner.pos + rot.rotate(inst.base * owner.radius);
                (base - glam::Vec2::from_angle(angle) * root, angle)
            }
        };
        // A tentacle holding something swings to touch it, bowing out to keep its length.
        let mut chord = length;
        let mut bend = 0.0;
        let mut grip = 0.0;
        if inst.share(PartKind::Tentacle) > 0.0
            && let Some(&(_, target, target_r, g)) = owner.holds.iter().find(|h| h.0 == index)
        {
            let to = target - base;
            let dist = to.length();
            if dist > 1e-3 {
                let turn = wrap_angle(to.to_angle() - angle);
                let tip = (dist - 0.6 * target_r).clamp(0.25 * length, length);
                angle += turn * g;
                chord = length + (tip - length) * g;
                let side = if turn.abs() > 0.05 {
                    -turn.signum()
                } else {
                    inst.mirror.signum()
                };
                let height = (2.0 / std::f32::consts::PI) * (length / chord - 1.0).max(0.0).sqrt();
                bend = side * height.min(0.75);
                grip = g;
            }
        }
        // The swaying tip: the midline's end, and its slope there.
        let m = if inst.mirror < 0.0 { -1.0 } else { 1.0 };
        let part_seed = seed.wrapping_add((inst.slot as u8).wrapping_mul(37)) as f32 / 255.0;
        let phase = part_seed * 40.0 + inst.index.min(100) as f32 * 1.9;
        let arch = unorm(0.5 + 0.5 * bend * m / 0.75) as f32 / 255.0 * 1.5 - 0.75;
        let grip_q = unorm(grip) as f32 / 255.0;
        let y = |a: f32| part_midline(inst, a, time, phase, activity, grip_q, arch);
        let (end, slope) = (y(1.0), (y(1.0) - y(0.98)) / 0.02);
        let axis = glam::Vec2::from_angle(angle);
        let side = glam::Vec2::new(-axis.y, axis.x);
        placed.push(Placed {
            base,
            angle,
            chord,
            bend,
            grip,
            tip: base + axis * chord + side * (end * m * chord),
            tip_angle: angle + (slope * m).atan(),
        });
    }

    for (inst, p) in instances.iter().zip(&placed) {
        if inst.main_kind().in_front() != front {
            continue;
        }
        let length = inst.length * owner.radius * owner.grow;
        if length < 1.2 * px {
            continue;
        }
        let (chord, bend) = (p.chord, p.bend);
        let axis = glam::Vec2::from_angle(p.angle);
        let center = p.base + axis * (chord * 0.5);
        let half_width = inst.width * owner.radius * owner.grow / chord * 0.5;
        let margin = part_margin(inst) + 2.0 * px / chord;
        // A shell plate bends back around the body.
        let sag = if inst.share(PartKind::Shell) <= 0.0 {
            0.0
        } else if inst.attached_to.is_some() {
            0.15 * half_width
        } else {
            let across = 0.5 * inst.width;
            owner.shape.sag(inst.base, inst.dir, across) * half_width / across.max(1e-6)
        };
        let sag = sag.min(4.0);
        let hx = 0.5 + margin.min(0.3) + sag;
        let hy = half_width + margin + bend.abs();
        let mut quad = owner.quad;
        quad.tint = owner.part_tint;
        quad.shape = [hx, hy, half_width, chord / px];
        if inst.share(PartKind::Tentacle) > 0.0 {
            // In the part's mirrored frame, as the shader draws it.
            quad.chem[2] = unorm(p.grip);
            quad.chem[3] = unorm(0.5 + 0.5 * bend * inst.mirror.signum() / 0.75);
        }
        let mirror = if inst.mirror < 0.0 { 1u8 } else { 0 };
        // Partway to another kind: that kind in the high nibble, how far in the wound slot
        // (which parts don't otherwise use).
        let (toward, amount) = inst.toward.map_or((0, 0.0), |(k, t)| (k.code(), t));
        quad.wound = [unorm(amount), unorm(sag / 4.0), 0, 0];
        quad.body = [
            inst.kind.code() | toward << 4,
            unorm(inst.size),
            mirror | inst.index.min(100) << 1,
            seed.wrapping_add((inst.slot as u8).wrapping_mul(37)),
        ];
        quad.state[2] |= FLAG_PART;
        b.push_oriented(center, glam::Vec2::new(hx, hy) * chord, axis, quad);
    }
}

#[allow(clippy::too_many_arguments)]
fn update_organisms(
    state: Res<SimState>,
    selection: Res<Selection>,
    cam: Res<CameraState>,
    time: Res<Time<Real>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    handles: Res<RenderHandles>,
    pours: Res<Pours>,
    mut cache: Local<LayoutCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<OrganismMaterial>>,
) {
    let Ok(window) = windows.single() else { return };
    let world = &state.world;
    let alpha = state.alpha;
    let px = cam.zoom; // world units per pixel
    // The organism shader's clock (its `params.x`), for parts riding on swaying tips.
    let now = time.elapsed_secs_wrapped();
    let half_view = Vec2::new(window.width(), window.height()) * 0.5 * px;
    let (view_min, view_max) = (cam.center - half_view, cam.center + half_view);
    let min_half = 1.6 * px; // never smaller than ~3 px across
    // Parts are drawn once a body is at least this many pixels in radius.
    let parts_from = 2.5 * px;

    let mut b = QuadBuffers::default();
    let capacity = world.organisms.len() + world.carcasses.len() + world.fx.len();
    b.positions.reserve(capacity * 4);
    let dt = world.config.time.dt;
    // Brightness of a flash that started at `tick` and lasts `secs`.
    let flash = |tick: u64, secs: f32| {
        if tick == 0 {
            return 0u8;
        }
        let age = world.tick.saturating_sub(tick) as f32 * dt;
        unorm(1.0 - age / secs)
    };
    let visible = |p: glam::Vec2, half: f32| {
        !(p.x + half < view_min.x
            || p.x - half > view_max.x
            || p.y + half < view_min.y
            || p.y - half > view_max.y)
    };
    // Half extents of a body quad (radius units): the ellipse plus room for rings and halos.
    let body_extent = |shape: &BodyShape| {
        glam::Vec2::new(
            shape.half_length * 1.55 + 0.1,
            shape.half_width * 1.4 + 0.25,
        )
    };
    // How far parts can reach from the center (radius units), for culling.
    let reach = |instances: &[Instance], shape: &BodyShape| {
        instances
            .iter()
            .map(|i| i.tip().length() + i.width)
            .fold(shape.half_length * 1.4, f32::max)
    };
    let body_attr = |shape: &BodyShape, jaws: f32, pattern: u8| {
        [
            unorm(shape.elongation),
            unorm(shape.segments as f32 / 6.0),
            unorm(jaws),
            pattern,
        ]
    };

    // Bodies this small are drawn as dots of the smallest size. Zoomed out, thousands can be on
    // the same few pixels: only the topmost at each pixel is drawn.
    let dot_below = 0.8 * px;
    let mut carcass_dots = DotMap::new(view_min, view_max, px);
    for c in &world.carcasses {
        let at = c.prev_pos.lerp(c.pos, alpha);
        // (Before looking up its parts, which is slow.)
        let shape = BodyShape::from_genome(&c.genome);
        if !visible(at, c.radius * farthest(shape.half_length, parts::SLOTS)) {
            continue;
        }
        if c.radius < dot_below
            && selection.carcass.is_none()
            && !carcass_dots.claim(at)
        {
            continue;
        }
        let instances = cache.get(&c.genome, c.part_sizes);
        let extent = reach(&instances, &shape);
        if !visible(at, c.radius * extent) {
            continue;
        }
        let ext = (body_extent(&shape) * c.radius).max(glam::Vec2::splat(min_half));
        let quad = Quad {
            shape: [ext.x / c.radius, ext.y / c.radius, c.radius / px, c.seed],
            tint: linear_tint(c.color),
            body: body_attr(&shape, 0.0, c.genome.get(evo_core::genome::gene::PATTERN)),
            diet: [unorm(c.consumed()), 0, 0, 0],
            state: [
                0,
                0,
                FLAG_DEAD | if selection.carcass == Some(crate::sim::CarcassMark::of(c)) { FLAG_SELECTED } else { 0 },
                255,
            ],
            // Fading away as the last of it goes; the colours drain to grey just after death.
            motion: [
                unorm(smooth((c.consumed() - CARCASS_FADE) / (Carcass::GONE - CARCASS_FADE))),
                flash(c.died_tick, DEATH_FADE),
                0,
                flash(c.hurt_tick, 0.5),
            ],
            chem: [0; 4],
            // Where it's bitten, then where and how it burst open, and how far.
            wound: {
                let burst = burst_side(&instances, &shape, c.seed);
                let kind = (c.seed * 1000.0).round() as u8 % CORPSE_KINDS;
                let open = match c.died_tick {
                    0 => 1.0,
                    tick => smooth(world.tick.saturating_sub(tick) as f32 * dt / CORPSE_BURST),
                };
                [wound(c.hurt_dir, &shape)[0], unorm(burst / std::f32::consts::TAU), kind, unorm(open)]
            },
        };
        let owner = PartOwner {
            pos: at,
            shape,
            radius: c.radius,
            heading: c.heading,
            seed: c.seed,
            quad,
            part_tint: part_tint(evo_core::traits::part_color(&c.genome)),
            grow: 1.0,
            holds: Vec::new(),
        };
        // Carcasses lose their parts as they are eaten.
        let draw_parts = c.radius >= parts_from && c.consumed() < 0.6;
        if draw_parts {
            push_parts(&mut b, &instances, &owner, false, px, now);
        }
        b.push_oriented(at, ext, glam::Vec2::from_angle(c.heading), quad);
        if draw_parts {
            push_parts(&mut b, &instances, &owner, true, px, now);
        }
    }

    // Species currently struck by plague (and their unnamed offshoots).
    let plagued: Vec<u32> = world
        .happenings
        .active
        .iter()
        .filter_map(|e| match e {
            evo_core::events::WorldEvent::Plague { species, .. } => Some(*species),
            _ => None,
        })
        .collect();
    let mut sick_cache: std::collections::HashMap<u32, bool> = std::collections::HashMap::new();

    // Dividing: for a moment after a birth, parent and newborn are drawn as one cell pinching
    // in two. The parent shrinks back to its new size while the newborn moves out of it to
    // where it was born; the newborn is drawn on top, cut off where the two cells meet, and
    // new walls form across the waist before they come apart. Its parts then grow out.
    let since = |tick: u64| world.tick.saturating_sub(tick) as f32 * dt;
    let dividing = |o: &evo_core::Organism| {
        o.bud_offset != glam::Vec2::ZERO && o.born > 0 && since(o.born) < BUD_TIME
    };
    // How far the parent has shrunk back (0..1), and its drawn radius.
    let shrunk = |o: &evo_core::Organism| smooth(since(o.budded_tick) / SHRINK_TIME);
    let parent_radius = |o: &evo_core::Organism| {
        if o.budded_tick > 0 && since(o.budded_tick) < BUD_TIME {
            o.radius * (o.bud_scale + (1.0 - o.bud_scale) * shrunk(o))
        } else {
            o.radius
        }
    };
    // Bursting out: for a moment after its birth, a newborn that burst out of a host is drawn
    // still inside, pushing the host's wall out until it tears, then slipping out to where it
    // was born while the wall heals.
    let mut bursting: std::collections::HashMap<u64, &evo_core::world::Fx> = Default::default();
    // Hosts being burst out of: when, and where on the body.
    let mut torn: std::collections::HashMap<u64, (u64, evo_core::world::FxBurst, f32)> =
        Default::default();
    for f in &world.fx {
        let Some(burst) = f.burst else { continue };
        let t = since(f.tick);
        if t < BURST_OUT + SPROUT_TIME {
            bursting.insert(burst.child, f);
        }
        if burst.first && t < BURST_HEAL {
            torn.insert(burst.host, (f.tick, burst, 0.0));
        }
    }
    // Only those that could be in view get any further: most of the world usually isn't, and
    // looking up what parts each has is slow. (Newborns bursting out are drawn at their hosts.)
    let mut nearby: Vec<usize> = (0..world.organisms.len())
        .filter(|&i| {
            let o = &world.organisms[i];
            let mut half = o.radius * o.bud_scale.max(1.0);
            if o.budded_tick > 0 && since(o.budded_tick) < BUD_TIME {
                // Its newborn is drawn beside it, and needs it to be found.
                half *= farthest(MAX_HALF_LENGTH, parts::SLOTS);
            } else {
                let shape = BodyShape::new(o.traits.elongation, o.traits.segments);
                half *= farthest(shape.half_length, o.traits.part_count as usize);
            }
            if dividing(o) {
                half += 2.0 * o.bud_offset.length();
            }
            visible(o.pos, half.max(min_half) + o.pos.distance(o.prev_pos))
                || !bursting.is_empty() && bursting.contains_key(&o.id)
        })
        .collect();
    // (From the last drawn to the first, to keep the ones on top.)
    let mut dots = DotMap::new(view_min, view_max, px);
    let mut kept = nearby.len();
    for k in (0..nearby.len()).rev() {
        let o = &world.organisms[nearby[k]];
        let shown = o.radius >= dot_below
            || selection.organism == Some(o.id)
            || selection.species == Some(o.species)
            || dots.claim(o.prev_pos.lerp(o.pos, alpha));
        if shown {
            kept -= 1;
            nearby[kept] = nearby[k];
        }
    }
    nearby.drain(..kept);
    let wanted: std::collections::HashSet<u64> = nearby
        .iter()
        .map(|&i| &world.organisms[i])
        .filter(|o| dividing(o))
        .map(|o| o.parent)
        .collect();
    // The parents of those: where they're drawn, their radius after dividing and how much
    // bigger they were before, heading and shape.
    let parents: std::collections::HashMap<u64, (glam::Vec2, f32, f32, f32, BodyShape)> =
        if wanted.is_empty() {
            Default::default()
        } else {
            nearby
                .iter()
                .map(|&i| &world.organisms[i])
                .filter(|o| wanted.contains(&o.id))
                .map(|o| {
                    let shape = BodyShape::new(o.traits.elongation, o.traits.segments);
                    let pos = o.prev_pos.lerp(o.pos, alpha);
                    (o.id, (pos, o.radius, o.bud_scale, o.heading, shape))
                })
                .collect()
        };
    let mut burst_hosts: std::collections::HashMap<u64, &evo_core::Organism> = Default::default();
    if !bursting.is_empty() {
        let hosts: std::collections::HashSet<u64> = bursting
            .values()
            .filter_map(|f| f.burst.map(|b| b.host))
            .collect();
        for o in &world.organisms {
            if hosts.contains(&o.id) {
                burst_hosts.insert(o.id, o);
            }
            // The tear is as wide as what comes through it.
            if let Some(b) = bursting.get(&o.id).and_then(|f| f.burst)
                && let Some(t) = torn.get_mut(&b.host)
            {
                t.2 += o.radius;
            }
        }
    }
    // Newborns go last, so each is drawn over its parent (or the host it bursts out of).
    // So do those latched onto a bigger organism's outside.
    let latched = nearby.iter().any(|&i| world.organisms[i].latch.is_some());
    let order: Vec<usize> = if wanted.is_empty() && bursting.is_empty() && !latched {
        nearby
    } else {
        let (born, rest): (Vec<usize>, Vec<usize>) =
            nearby.into_iter().partition(|&i| {
                let o = &world.organisms[i];
                dividing(o) || o.latch.is_some() || bursting.contains_key(&o.id)
            });
        rest.into_iter().chain(born).collect()
    };

    // A little fluid from fresh bites, drawn over the bodies.
    let mut spurts: Vec<(glam::Vec2, f32, f32, Quad)> = Vec::new();
    for o in order.into_iter().map(|i| &world.organisms[i]) {
        let t = &o.traits;
        let mut pos = o.prev_pos.lerp(o.pos, alpha);
        let shape = BodyShape::new(t.elongation, t.segments);
        let mut radius = parent_radius(o);
        let mut grow = 1.0;
        let mut division = None;
        if dividing(o) {
            let age = since(o.born) / BUD_TIME;
            let offset = o.bud_offset.length();
            let dir = o.bud_offset / offset;
            // The parent (or, if it's gone, as it would have been).
            let (parent_pos, parent_r, scale, parent_heading, parent_shape) =
                parents.get(&o.parent).copied().unwrap_or_else(|| {
                    let r = (offset - o.radius - 0.5).max(o.radius * 0.5);
                    let scale = (1.0 + (o.radius / r).powi(2)).sqrt();
                    (pos - o.bud_offset, r, scale, o.heading, shape)
                });
            // Each body's reach toward the other (an ellipse's radius in that direction).
            let toward = |shape: &BodyShape, heading: f32, dir: glam::Vec2| {
                let local = glam::Vec2::from_angle(-heading).rotate(dir);
                let (a, b) = (shape.half_length, shape.half_width);
                1.0 / ((local.x / a).powi(2) + (local.y / b).powi(2)).sqrt()
            };
            let reach_p = parent_r * toward(&parent_shape, parent_heading, dir);
            let small = o.radius * toward(&shape, o.heading, -dir);
            // The parent shrinks back as the newborn moves out of it: from just inside (hidden)
            // to touching as they part, then on to where it was born.
            let split = smooth(age / SPLIT);
            let big = reach_p * (scale + (1.0 - scale) * split);
            let start = (reach_p * scale - small).max(0.0);
            let touching = reach_p + small;
            let gap = if age < SPLIT {
                start + (touching - start) * split
            } else {
                touching + (offset - touching) * smooth((age - SPLIT) / (1.0 - SPLIT))
            };
            let center = parent_pos + dir * gap;
            pos = center.lerp(pos, smooth((age - SPLIT) / (1.0 - SPLIT)));
            // Where the cells meet: the line through the two outlines' crossings, measured from
            // the newborn's center toward the parent (in its radius units).
            let d = gap.max(1e-3);
            let meet = (d * d - big * big + small * small) / (2.0 * d) / o.radius.max(1e-6);
            let side = (-dir).to_angle() - o.heading;
            // The new walls show from the start: a clear line between the two from the first bulge.
            let walls = smooth(age / 0.2);
            division = Some([
                unorm(side.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU),
                unorm(meet / 4.0 + 0.5),
                unorm(walls),
            ]);
        }
        if o.bud_offset != glam::Vec2::ZERO && o.born > 0 {
            grow = smooth((since(o.born) - SPLIT * BUD_TIME) / SPROUT_TIME);
        }
        // Bursting out of a host: the pocket it's still in (its heading and size, the host's
        // radius and colour).
        let mut pocket = None;
        if let Some(f) = bursting.get(&o.id)
            && let Some(burst) = f.burst
        {
            let age = since(f.tick);
            // The host now (or, if it's gone, as it was).
            let host = burst_hosts.get(&burst.host).copied();
            let (at, heading, host_r, host_shape) = match host {
                Some(h) => (
                    h.prev_pos.lerp(h.pos, alpha),
                    h.heading,
                    parent_radius(h),
                    BodyShape::new(h.traits.elongation, h.traits.segments),
                ),
                None => (f.pos, burst.heading, f.radius, BodyShape::new(0.0, 1)),
            };
            let out = glam::Vec2::from_angle(burst.exit);
            let wall = host_r
                / ((out.x / host_shape.half_length).powi(2)
                    + (out.y / host_shape.half_width).powi(2))
                .sqrt();
            let dir = glam::Vec2::from_angle(heading + burst.exit);
            // From beside its parent, to pressing against the wall, to outside.
            // (One that outgrew its host leaves as it was: only a newborn has yet to fill out.)
            let newborn = o.born == f.tick;
            let start = host
                .filter(|_| newborn)
                .and_then(|h| h.inclusions.iter().position(|i| i.id == o.parent))
                .map_or(dir * (0.42 * wall), |k| {
                    evo_core::symbiosis::guest_place(k, heading, host_r, &host_shape, o.radius, &shape).0
                });
            let pressed = dir * (wall - 0.55 * o.radius);
            let push = smooth(age / BURST_PUSH);
            let through = ((age - BURST_PUSH) / (BURST_OUT - BURST_PUSH)).clamp(0.0, 1.0);
            // It springs out, slowing as it goes.
            let through = 1.0 - (1.0 - through).powi(2);
            pos = (at + start.lerp(pressed, push)).lerp(pos, through);
            if newborn {
                radius = o.radius * (0.6 + 0.4 * push);
                grow = smooth((age - BURST_OUT) / SPROUT_TIME);
            } else {
                // (Drawn inside no bigger than there's room for: `guest_place`.)
                let inside = o.radius.min(0.4 * host_r);
                radius = inside + (o.radius - inside) * through;
            }
            if age < BURST_PUSH {
                let tint = linear_tint(f.color);
                pocket = Some((host_r, tint, 1.0 - smooth(age / BURST_PUSH)));
            }
        }
        let with_parts = t.part_count > 0 && radius >= parts_from;
        let instances = if with_parts {
            Some(cache.get(&o.genome, o.part_sizes))
        } else {
            None
        };
        let extent = match &instances {
            Some(i) => reach(i, &shape),
            None => shape.half_length * 1.4,
        };
        if !visible(pos, (radius * extent).max(min_half)) {
            continue;
        }
        let mut flags = 0u8;
        if selection.organism == Some(o.id) {
            flags |= FLAG_SELECTED;
        }
        if selection.species == Some(o.species) {
            flags |= FLAG_HIGHLIGHT;
        }
        if t.is_motile() {
            flags |= FLAG_MOTILE;
        }
        if division.is_some() {
            flags |= FLAG_DIVIDING;
        }
        if !plagued.is_empty() {
            let sick = *sick_cache.entry(o.species).or_insert_with(|| {
                let root = world
                    .species
                    .established_ancestor(o.species)
                    .unwrap_or(o.species);
                plagued.contains(&root)
            });
            if sick {
                flags |= FLAG_SICK;
            }
        }
        let seed = ((o.id.wrapping_mul(2_654_435_761) >> 8) % 1000) as f32 / 1000.0;
        let mut ext = body_extent(&shape);
        if t.scavenge > 0.35 && t.hunt < 0.3 {
            // Room for the proboscis and its cilia (see `mouth` in the shader).
            ext.x = ext.x.max(shape.nose() + shape.head_width());
        }
        let ext = (ext * radius).max(glam::Vec2::splat(min_half));
        let energy = o.energy / o.max_energy().max(1e-6);
        let health = o.hp / o.max_hp().max(1e-6);
        let max_speed = t.max_speed(o.radius).max(t.crawl_coeff * o.radius.sqrt());
        let moving = if max_speed > 0.0 {
            o.vel.length() / max_speed
        } else {
            0.0
        };
        let walking = o.touching && t.crawl_coeff > 0.0 && !o.anchored;
        // Something bursting out of it: where its wall bulges and tears (an angle on the body as
        // the shader measures it, stretched to a circle), how far along, and how wide.
        let tear = torn.get(&o.id).map(|&(tick, burst, brood)| {
            let age = since(tick);
            let out = glam::Vec2::from_angle(burst.exit);
            let on_body = glam::Vec2::new(out.x / shape.half_length, out.y / shape.half_width);
            let angle = on_body.to_angle().rem_euclid(std::f32::consts::TAU);
            let width = brood * on_body.length() / radius.max(1e-6);
            [
                unorm(angle / std::f32::consts::TAU),
                unorm(age / BURST_HEAL),
                unorm(width.clamp(0.1, 1.0)),
            ]
        });
        let quad = Quad {
            shape: [ext.x / radius, ext.y / radius, radius / px, seed],
            tint: linear_tint(t.color),
            body: body_attr(&shape, t.jaws, t.pattern),
            diet: [
                unorm(t.photo),
                unorm(t.chemo),
                unorm(t.scavenge),
                unorm(t.hunt),
            ],
            state: [
                unorm(energy),
                unorm(health),
                flags,
                unorm(o.condition()),
            ],
            motion: [
                unorm(moving),
                if walking { 255 } else { 0 },
                flash(o.ate_tick, 0.6),
                unorm(smooth(o.tear)),
            ],
            chem: [
                unorm(t.oxygenic),
                unorm(t.toxin),
                unorm(t.fixation),
                unorm(t.lure),
            ],
            // (Dividing, or torn: the flag tells the shader which.)
            wound: match division.or(tear) {
                Some([a, b, c]) => [wound(o.hurt_dir, &shape)[0], a, b, c],
                None => wound(o.hurt_dir, &shape),
            },
        };
        let age = since(o.torn_tick) / BITE_SPURT;
        let size = 0.3 * radius;
        if o.torn_tick > 0 && age < 1.0 && size > 2.0 * px {
            let out = glam::Vec2::from_angle(o.hurt_dir);
            let wall = radius
                / ((out.x / shape.half_length).powi(2) + (out.y / shape.half_width).powi(2)).sqrt();
            let dir = o.heading + o.hurt_dir;
            spurts.push((
                pos + glam::Vec2::from_angle(dir) * wall,
                dir,
                size,
                Quad {
                    shape: [1.6, size / px, 5.0, age],
                    tint: quad.tint,
                    body: [unorm(seed), 0, 0, 0],
                    state: [0, 0, FLAG_FX, 255],
                    ..Default::default()
                },
            ));
        }
        let holds = if with_parts {
            o.grasps
                .iter()
                .zip(&t.grasps[..t.grasp_count as usize])
                .filter(|(g, _)| g.tick > 0)
                .filter_map(|(g, zone)| {
                    let closed = smooth(since(g.since) / GRASP_TIME);
                    let open = smooth((since(g.tick) - dt).max(0.0) / RELEASE_TIME);
                    let amount = closed * (1.0 - open);
                    (amount > 0.01).then_some((zone.part as usize, g.pos, g.radius, amount))
                })
                .collect()
        } else {
            Vec::new()
        };
        let owner = PartOwner {
            pos,
            shape,
            radius,
            heading: o.heading,
            seed,
            quad,
            part_tint: part_tint((t.part_color, t.parts_apart)),
            grow,
            holds,
        };
        if let Some((host_r, tint, size)) = pocket {
            push_pocket(&mut b, pos, o.heading, radius, host_r, &shape, tint, size, px);
            // Seen dimly through the host, like its parent, and clearer the nearer the wall.
            b.push_oriented(
                pos,
                ext,
                glam::Vec2::from_angle(o.heading),
                Quad {
                    shape: quad.shape,
                    tint: through_host(quad.tint, tint, size),
                    body: body_attr(&shape, 0.0, t.pattern),
                    state: [0, 0, flags | FLAG_DEAD, 255],
                    motion: [unorm(GUEST_FADE * size), 255, 0, 0],
                    ..Default::default()
                },
            );
            continue;
        }
        if let Some(i) = &instances {
            push_parts(&mut b, i, &owner, false, px, now);
        }
        b.push_oriented(pos, ext, glam::Vec2::from_angle(o.heading), quad);
        if let Some(i) = &instances {
            push_parts(&mut b, i, &owner, true, px, now);
        }
        // What lives inside it, each in a clear pocket in its body, drifting slowly where it
        // rests (where a swallowing leaves it). Its parts are tucked in. All the pockets go
        // under all the guests, so neighbours' pockets run together instead of covering them.
        let sim_time = world.tick as f32 * dt;
        let place = |k: usize, inc: &evo_core::Organism| {
            let iseed = evo_core::symbiosis::seed(inc.id);
            let ishape = BodyShape::new(inc.traits.elongation, inc.traits.segments);
            let own = parent_radius(inc);
            let (mut at, mut ir) = evo_core::symbiosis::guest_place(k, o.heading, radius, &shape, own, &ishape);
            // Just born in here: it moves out from its parent, growing to its size.
            let age = since(inc.born) / BUD_TIME;
            if inc.born > 0
                && inc.inside_since == 0
                && age < 1.0
                && let Some(p) = o.inclusions.iter().position(|i| i.id == inc.parent)
            {
                let from = evo_core::symbiosis::guest_place(p, o.heading, radius, &shape, own, &ishape).0;
                at = from.lerp(at, smooth(age));
                ir *= 0.6 + 0.4 * smooth(age);
            }
            let drift = glam::Vec2::from_angle(sim_time * 0.35 + iseed * std::f32::consts::TAU)
                * (0.05 * radius * shape.half_width);
            let heading = o.heading + std::f32::consts::PI * (iseed - 0.5) + 0.15 * sim_time.sin();
            (pos + at + drift, ir, heading, ishape, iseed)
        };
        // (One still being swallowed is drawn by the effect.)
        let settled = |inc: &evo_core::Organism| match inc.inside_since {
            0 => 1.0,
            tick => smooth((since(tick) - SWALLOW_ENTER) / 0.3),
        };
        for (k, inc) in o.inclusions.iter().enumerate() {
            let size = settled(inc);
            if size > 0.0 {
                let (at, ir, heading, ishape, _) = place(k, inc);
                push_pocket(&mut b, at, heading, ir, radius, &ishape, quad.tint, size, px);
            }
        }
        for (k, inc) in o.inclusions.iter().enumerate() {
            if inc.inside_since > 0 && since(inc.inside_since) < SWALLOW_ENTER {
                continue;
            }
            let (at, ir, heading, ishape, iseed) = place(k, inc);
            // How it's treating its host, drawn around it (room for that in the quad).
            let effect = evo_core::symbiosis::effect(o, inc, &world.config);
            let room = if effect.abs() > 0.02 { 1.35 } else { 1.0 };
            let iext = (body_extent(&ishape) * ir * room).max(glam::Vec2::splat(min_half));
            let mut iflags = FLAG_DEAD;
            if selection.organism == Some(inc.id) {
                iflags |= FLAG_SELECTED;
            }
            if selection.species == Some(inc.species) {
                iflags |= FLAG_HIGHLIGHT;
            }
            // A tiny one is only a faint speck in the host.
            let speck = 1.0 - smooth((ir / px - 1.0) / 2.0);
            b.push_oriented(
                at,
                iext,
                glam::Vec2::from_angle(heading),
                Quad {
                    shape: [iext.x / ir, iext.y / ir, ir / px, iseed],
                    tint: through_host(linear_tint(inc.traits.color), quad.tint, settled(inc)),
                    body: body_attr(&ishape, 0.0, inc.traits.pattern),
                    diet: [0; 4],
                    state: [0, 0, iflags, 255],
                    motion: [unorm(GUEST_FADE + 0.15 * speck), 255, 0, 0],
                    chem: [255, unorm(0.5 + 0.5 * effect), 0, 0],
                    wound: [0; 4],
                },
            );
        }
    }

    // Swallowed prey follow the hunter that ate them: find those hunters once per frame.
    let wanted: std::collections::HashSet<u64> = world
        .fx
        .iter()
        .filter_map(|f| f.body.and_then(|b| b.hunter))
        .collect();
    let hunters: std::collections::HashMap<u64, &evo_core::Organism> = if wanted.is_empty() {
        Default::default()
    } else {
        world
            .organisms
            .iter()
            .filter(|o| wanted.contains(&o.id))
            .map(|o| (o.id, o))
            .collect()
    };

    // Effects (bites, gulps, shockwaves) on top.
    for (at, dir, size, spurt) in spurts {
        b.push_oriented(
            at,
            glam::Vec2::splat(1.6 * size),
            glam::Vec2::from_angle(dir),
            spurt,
        );
    }
    for pour in &pours.0 {
        let t = (time.elapsed_secs_f64() - pour.started) as f32 / Pours::TIME;
        if !(0.0..1.0).contains(&t) {
            continue;
        }
        // Puffs around the middle: they billow out over the area poured on, then drift on
        // outward, thinning. None over rock or above the water.
        const PUFFS: usize = 22;
        let radius = pour.radius.max(16.0 * px);
        let spread = radius * (0.35 + 0.65 * smooth(t * 5.0) + 0.45 * t);
        let strength = smooth(t * 20.0) * (1.0 - t).powf(1.5);
        for k in 0..PUFFS {
            // (Every cloud is a little different.)
            let salt = (k as f32 * 12.99 + (pour.started * 7.31).fract() as f32 * 78.2).sin() * 437.58;
            let (r1, r2) = (salt.rem_euclid(1.0), (salt * 17.3).rem_euclid(1.0));
            let out = ((k as f32 + r1) / PUFFS as f32).sqrt() * 0.85;
            let way = glam::Vec2::from_angle(k as f32 * 2.4 + r2);
            let at = pour.at + way * out * spread;
            let size = radius * (0.45 + 0.4 * r2 + 0.3 * t);
            if !visible(at, size) {
                continue;
            }
            let room = world.terrain.distance(at).min(world.sea_level() - at.y);
            let clear = ((room + 0.1 * size) / (0.4 * size)).clamp(0.0, 1.0);
            b.push(
                at,
                size,
                Quad {
                    shape: [1.0, size / px, 6.0, t],
                    tint: linear_tint(pour.color),
                    body: [unorm(r1), unorm(strength * clear), 0, 0],
                    state: [0, 0, FLAG_FX, 255],
                    ..Default::default()
                },
            );
        }
    }
    for f in &world.fx {
        use evo_core::world::FxKind;
        if let (FxKind::Engulf, Some(body)) = (f.kind, f.body) {
            let t = world.tick.saturating_sub(f.tick) as f32 * dt;
            let hunter = body.hunter.and_then(|id| hunters.get(&id));
            let Some(pose) = swallow_pose(f, &body, hunter.copied(), t, alpha) else {
                continue;
            };
            let shape = BodyShape::from_genome(&body.genome);
            if !visible(pose.pos, pose.radius * shape.half_length * 1.6) {
                continue;
            }
            let ext = (body_extent(&shape) * pose.radius).max(glam::Vec2::splat(min_half));
            let quad = Quad {
                shape: [
                    ext.x / pose.radius,
                    ext.y / pose.radius,
                    pose.radius / px,
                    body.seed,
                ],
                tint: linear_tint(f.color),
                body: body_attr(
                    &shape,
                    0.0,
                    body.genome.get(evo_core::genome::gene::PATTERN),
                ),
                diet: [0; 4],
                state: [0, 0, FLAG_DEAD, 255],
                motion: [unorm(pose.fade), unorm(pose.fresh), 0, 0],
                chem: [0; 4],
                wound: [0; 4],
            };
            // Parts are drawn only until they're pulled into the mouth.
            let mut part_quad = quad;
            part_quad.motion[0] = unorm(pose.parts_fade);
            let owner = PartOwner {
                pos: pose.pos,
                shape,
                radius: pose.radius,
                heading: pose.heading,
                seed: body.seed,
                quad: part_quad,
                part_tint: part_tint(evo_core::traits::part_color(&body.genome)),
                grow: 1.0,
                holds: Vec::new(),
            };
            let instances = if pose.parts_fade < 0.99 && pose.radius >= parts_from {
                Some(cache.get(&body.genome, body.part_sizes))
            } else {
                None
            };
            if let Some(i) = &instances {
                push_parts(&mut b, i, &owner, false, px, now);
            }
            b.push_oriented(pose.pos, ext, glam::Vec2::from_angle(pose.heading), quad);
            if let Some(i) = &instances {
                push_parts(&mut b, i, &owner, true, px, now);
            }
            continue;
        }
        if let Some(burst) = f.burst {
            // The host's fluid spurting out where its wall tears.
            let age = (world.tick.saturating_sub(f.tick) as f32 * dt - BURST_PUSH) / 0.9;
            if !burst.first || !(0.0..1.0).contains(&age) {
                continue;
            }
            let (at, heading, r, shape) = match burst_hosts.get(&burst.host) {
                Some(h) => (
                    h.prev_pos.lerp(h.pos, alpha),
                    h.heading,
                    h.radius,
                    BodyShape::new(h.traits.elongation, h.traits.segments),
                ),
                None => (f.pos, burst.heading, f.radius, BodyShape::new(0.0, 1)),
            };
            let out = glam::Vec2::from_angle(burst.exit);
            let wall = r
                / ((out.x / shape.half_length).powi(2) + (out.y / shape.half_width).powi(2)).sqrt();
            let dir = heading + burst.exit;
            let center = at + glam::Vec2::from_angle(dir) * wall;
            let size = 0.45 * r;
            let half = 1.6 * size;
            if size < 2.0 * px || !visible(center, half) {
                continue;
            }
            b.push_oriented(
                center,
                glam::Vec2::splat(half),
                glam::Vec2::from_angle(dir),
                Quad {
                    shape: [1.6, size / px, 5.0, age],
                    tint: linear_tint(f.color),
                    body: [unorm(evo_core::symbiosis::seed(burst.child)), 0, 0, 0],
                    state: [0, 0, FLAG_FX, 255],
                    ..Default::default()
                },
            );
            continue;
        }
        let (kind, scale) = match f.kind {
            FxKind::Engulf => (1.0, 2.0),
            FxKind::Scavenge => (3.0, 2.2),
            FxKind::Impact => (4.0, 1.4),
            FxKind::Burst => continue, // drawn above
        };
        let half = (f.radius * scale).max(6.0 * px);
        if !visible(f.pos, half) {
            continue;
        }
        let age =
            (world.tick.saturating_sub(f.tick) as f32 * dt / f.kind.duration()).clamp(0.0, 1.0);
        let seed = ((f.tick.wrapping_mul(2_654_435_761) ^ f.pos.x.to_bits() as u64) % 1000) as f32
            / 1000.0;
        b.push(
            f.pos,
            half,
            Quad {
                shape: [half / f.radius.max(0.01), f.radius / px, kind, age],
                tint: linear_tint(f.color),
                body: [(seed * 255.0) as u8, 0, 0, 0],
                state: [0, 0, FLAG_FX, 255],
                ..Default::default()
            },
        );
    }

    // An empty mesh upsets Bevy's buffer allocator; keep one invisible zero-size quad.
    if b.positions.is_empty() {
        b.push(cam.center, 0.0, Quad::default());
    }
    let quads = b.positions.len() / 4;
    let mut indices = Vec::with_capacity(quads * 6);
    for q in 0..quads as u32 {
        let v = q * 4;
        indices.extend_from_slice(&[v, v + 1, v + 2, v, v + 2, v + 3]);
    }
    if let Some(mut mesh) = meshes.get_mut(&handles.organism_mesh) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, b.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, b.uvs);
        mesh.insert_attribute(ATTRIBUTE_SHAPE, b.shape);
        mesh.insert_attribute(ATTRIBUTE_TINT, VertexAttributeValues::Unorm8x4(b.tint));
        mesh.insert_attribute(ATTRIBUTE_BODY, VertexAttributeValues::Unorm8x4(b.body));
        mesh.insert_attribute(ATTRIBUTE_DIET, VertexAttributeValues::Unorm8x4(b.diet));
        mesh.insert_attribute(ATTRIBUTE_STATE, VertexAttributeValues::Unorm8x4(b.state));
        mesh.insert_attribute(ATTRIBUTE_MOTION, VertexAttributeValues::Unorm8x4(b.motion));
        mesh.insert_attribute(ATTRIBUTE_CHEM, VertexAttributeValues::Unorm8x4(b.chem));
        mesh.insert_attribute(ATTRIBUTE_WOUND, VertexAttributeValues::Unorm8x4(b.wound));
        mesh.insert_indices(Indices::U32(indices));
    }
    if let Some(mut m) = materials.get_mut(&handles.organism_material) {
        m.params = Vec4::new(time.elapsed_secs_wrapped(), px, 0.0, 0.0);
    }
}

/// Sense ranges of the selected organism and the inspected water tile, drawn with gizmos.
fn draw_overlays(
    mut gizmos: Gizmos,
    state: Res<SimState>,
    selection: Res<Selection>,
    ui: Res<crate::ui::UiState>,
    cam: Res<CameraState>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    // Every member of the highlighted species gets a ring, big enough to spot when zoomed out.
    if let Some(species) = selection.species
        && let Ok(window) = windows.single()
    {
        let px = cam.zoom;
        let half = Vec2::new(window.width(), window.height()) * 0.5 * px;
        let (lo, hi) = (cam.center - half, cam.center + half);
        let color = Color::srgba(1.0, 0.95, 0.55, 0.75);
        for o in state
            .world
            .organisms
            .iter()
            .filter(|o| o.species == species)
        {
            let p = o.prev_pos.lerp(o.pos, state.alpha);
            let p = Vec2::new(p.x, p.y);
            let r = (o.radius * 1.8).max(7.0 * px);
            if p.x + r < lo.x || p.x - r > hi.x || p.y + r < lo.y || p.y - r > hi.y {
                continue;
            }
            // All of them, however many: small rings are drawn with fewer segments.
            let segments = (r / px * 0.8).clamp(8.0, 32.0) as u32;
            gizmos
                .circle_2d(Isometry2d::from_translation(p), r, color)
                .resolution(segments);
        }
    }
    // The tile whose water is being inspected: its outline and the exact spot.
    if let Some(p) = selection.probe {
        let cell = state.world.env.oxygen.cell;
        let corner = (p / cell).floor() * cell;
        let color = Color::srgba(1.0, 1.0, 0.6, 0.8);
        gizmos.rect_2d(
            Isometry2d::from_translation(Vec2::new(corner.x, corner.y) + Vec2::splat(cell * 0.5)),
            Vec2::splat(cell),
            color,
        );
        let c = Vec2::new(p.x, p.y);
        let arm = cell * 0.15;
        gizmos.line_2d(c - Vec2::X * arm, c + Vec2::X * arm, color);
        gizmos.line_2d(c - Vec2::Y * arm, c + Vec2::Y * arm, color);
    }
    if !ui.show_senses {
        return;
    }
    let Some(o) = selection.organism.and_then(|id| state.world.find(id)) else {
        return;
    };
    let t = &o.traits;
    let cap = state.world.config.genes.sense_cap;
    let p = o.prev_pos.lerp(o.pos, state.alpha);
    let center = Vec2::new(p.x, p.y);
    // Sight (eyes): a blue ring. Smell (antennae): a dashed orange one, so both show when they
    // reach equally far.
    let sight = (t.sight_radii * o.radius).min(cap);
    let smell = (t.smell_radii * o.radius).min(cap);
    gizmos
        .circle_2d(
            Isometry2d::from_translation(center),
            sight,
            Color::srgba(0.6, 0.9, 1.0, 0.45),
        )
        .resolution(128);
    const DASHES: u32 = 36;
    let step = std::f32::consts::TAU / DASHES as f32;
    for i in 0..DASHES {
        gizmos
            .arc_2d(
                Isometry2d::new(center, Rot2::radians(i as f32 * step)),
                step * 0.5,
                smell,
                Color::srgba(1.0, 0.6, 0.2, 0.7),
            )
            .resolution(4);
    }
    // What each tentacle can grasp (around its base).
    let rot = Vec2::from_angle(o.heading);
    let place = |x: f32, y: f32| center + rot.rotate(Vec2::new(x, y)) * o.radius;
    for z in &t.grasps[..t.grasp_count as usize] {
        gizmos.circle_2d(
            Isometry2d::from_translation(place(z.x, z.y)),
            z.radius * o.radius,
            Color::srgba(1.0, 0.5, 0.6, 0.3),
        );
    }
}

#[cfg(test)]
mod season_tests {
    use super::*;

    #[test]
    fn snow_and_ice_only_in_winter() {
        let cfg = evo_core::Config::default();
        let at = |phase: f32| {
            let clock = evo_core::environment::Clock {
                year_phase: phase,
                ..Default::default()
            };
            (winter(&clock), surface_ice(&clock, &cfg))
        };
        // Spring (a new world starts at its very beginning), summer and autumn: none.
        for phase in [0.0, 0.01, 0.1, 0.25, 0.4, 0.5, 0.6, 0.7, 0.749] {
            assert_eq!(at(phase), (0.0, 0.0), "phase {phase}");
        }
        // Midwinter: snow and ice.
        let (snow, ice) = at(0.875);
        assert!(snow > 0.99 && ice > 0.99);
    }
}

#[cfg(test)]
mod dot_tests {
    use super::*;

    #[test]
    fn one_dot_per_pixel() {
        let at = glam::Vec2::new;
        let mut dots = DotMap::new(at(100.0, 50.0), at(500.0, 250.0), 4.0);
        assert!(dots.claim(at(201.0, 101.0)));
        assert!(!dots.claim(at(203.0, 103.0)), "the same pixel");
        assert!(dots.claim(at(205.0, 101.0)), "the next one");
        // The view's corners, and dots just outside that reach into it.
        for p in [at(100.0, 50.0), at(500.0, 250.0), at(95.0, 45.0), at(505.0, 255.0)] {
            assert!(dots.claim(p), "{p}");
        }
        assert!(!dots.claim(at(0.0, 0.0)), "out of view");
    }
}
