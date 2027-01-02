# Architecture

Two crates in one Cargo workspace:

| Crate | What it is | Depends on |
|-------|-----------|------------|
| `crates/evo_core` | The simulation: world, genome, ecology, species, stats, save/load. Also the `evo_headless` binary. | glam, rayon, serde, rmp-serde, lz4_flex, toml |
| `crates/evo_app` | The viewer (`evo_app` binary): rendering, camera, UI. Reads the core's state; never changes the rules. | evo_core, Bevy 0.19, bevy_egui |

The core has **no rendering dependencies**. Headless runs (tuning, benchmarks, long runs) build in seconds and run as fast as the CPU allows.

## Core layout (`crates/evo_core/src`)

| Module | Responsibility |
|--------|----------------|
| `config.rs` | Every tunable number, with defaults that must match `configs/default.toml` (a test enforces this) |
| `genome.rs` | 84-byte genome, chromosome table, parsing/formatting (`B:20A050200000 C:55C000 …`, and the older 60-, 68-, 72- and 82-byte genomes), mixing two parents' genomes, mutation (including part duplication, deletion, and parts walking toward related kinds), genetic distance |
| `parts.rs` | The body-part catalog and the paths between related kinds, decoding the P chromosome (including parts partway between two kinds), and laying parts out on the body (shared by the simulation and the renderer) |
| `pick.rs` | What's under the pointer: organisms and carcasses by the shapes they're drawn with |
| `modifiers.rs` | Behaviour modifiers (M chromosome): decoding them, what sets each off, applying them to the drives, and putting them in words |
| `remodel.rs` | Parts that grow and shrink as modifiers call for: the sizes a body has just now, what growing them costs |
| `traits.rs` | Decodes a genome into `Traits` (phenotype) once at birth, summing the parts into plain numbers (thrust, grip, sense ranges, …); plain-English gene descriptions for the inspector |
| `organism.rs` | `Organism` (position, mass, energy, HP, traits, RNG, …) and `Carcass` |
| `world.rs` | `World` and the tick pipeline (below); feeding, reproduction, death; save/load |
| `symbiosis.rs` | Organisms living inside others: surviving a swallowing, life inside a host (`Organism::inclusions`), sharing and taking, digestion, being handed down at budding, bursting out, escaping a dying host; the Implant act |
| `environment.rs` | Clock (day, season, climate), light (column propagation with shading), temperature, minerals, detritus, vents; water chemistry (oxygen, CO₂, nutrients, toxin), the air, lure glow |
| `currents.rs` | Curl-noise ocean currents |
| `events.rs` | Random world events (plague, upwelling, meteor impact + impact winter, rising rock walls) as Poisson processes |
| `terrain.rs` | Procedural seafloor and rocks → solid mask + signed distance field (collisions, light blocking) |
| `field.rs` | Generic scalar grid with diffusion, vertical advection, decay |
| `grid.rs` | Multi-level spatial hash for neighbor queries across a wide range of body sizes |
| `species.rs` | Species and genera: founding by genetic distance, new part kinds and diet switches; names, populations, extinctions |
| `stats.rs` | Time series samples, event log |
| `map.rs` | Painted maps from the map editor (`configs/maps/<name>.map`): a rock mask, cave mask (dark water that sheds detritus), water level, permanent vents and vent spawn points |
| `notebook.rs` | The field notebook: species the viewer recorded, their specimens' genomes and the viewer's notes (nicknames are in `species.rs`; saved with the world, no effect on the simulation) |
| `rng.rs` | Small deterministic PRNG (wyrand) |
| `rules.rs` | Rulesets: the config's tuning keys minus the per-world ones (map, seed, starting life), stored as the differences from the defaults; the shareable file format (a `[ruleset]` name table, which `Config` ignores, so it's also a config file), tolerant parsing (unknown keys skipped and reported), applying to a new or running world (`START_ONLY` keys stay in a running one) |

## The tick

`World::step()` advances one tick (1/20 sim-second by default):

1. **Environment and events**: advance the clock; roll for new events and expire old ones; five times a second update minerals, detritus (and its rotting), vents, climate, dissolved gases, nutrients, toxin and the air; temperature every second.
2. **Grids and light**: one parallel pass over organisms builds a compact entry array. From that: rebuild the spatial grids (counting sort), deposit bodies (with their fronds) into the light field, then propagate light column by column (in parallel). Lures are splatted into a glow field.
3. **Think** (parallel, read-only): each organism finds contacts within its tentacle reach (collision push, prey, carcass) and, if motile, sees neighbors and light within its sight radius, reads the other field gradients across its smell radius, and combines its drives (as its modifiers have them just now) into a heading and throttle. Output: one `Intent` per organism.
4. **Act** (parallel; each organism mutates only itself; then organisms latched onto bigger ones are carried along with them): touching rock, anchoring, turning, swimming or walking, currents, buoyancy, terrain collision, metabolism with breathing or fermentation, photosynthesis (limited by CO₂ or minerals), nitrogen fixation, toxins, temperature, healing, nutrient-limited growth, aging; then the lives of whatever it carries inside (their light, sharing and taking, digestion), through its own `chem`. What it exchanged with the water is recorded in `Organism::chem`, not applied yet. Then events apply (plague deaths, impacts, barrier terrain rebuilds).
5. **Feed** (sequential, because it touches shared state): apply each organism's `chem` to the fields; minerals, nutrient and detritus uptake; carcass eating; hunting (with poison and nutrients passing to the hunter; a swallowed prey that survives is marked to move inside its hunter).
6. **Life**: carcasses sink and decay (releasing nutrients); reproduction (with mutation, nutrients, and species classification), then what lives inside hosts breeds there or bursts out; the swallowed survivors move into their hunters, dying hosts let out what they carry, and deaths become detritus or carcasses; events; stats. If everything dies, the world goes on empty (no reseeding).

**Determinism.** Parallel phases write only per-organism outputs, and every organism has its own RNG. The same seed and config reproduce the same run exactly, which a test checks.

## Performance

The main techniques:

- **Multi-level spatial grid.** Cell sizes 16/64/256/1024. Each body lives in the finest level whose cells fit it, so microbes and giants are both cheap to query. Large organisms don't perceive individual microbes (queries skip levels whose bodies are too small).
- **Small organism records.** Together the organisms are bigger than the CPU's cache, so `Organism` and `Traits` hold only what's read for most organisms every tick. The rest sits behind a pointer in `Details` and `TraitDetails`, and reads as if it were still there (`o.genome`, `o.traits.color`). Put new fields in those unless every organism needs them every tick.
- **Compact staging.** Even so, organisms are big structs. Hot passes read a small entry array instead.
- **Not every tick.** Light and the lures' glow, steering, currents and the water's chemistry are each worked out every few ticks (the `*_INTERVAL` constants in `world.rs`). Drifters (`Organism::drifts`: they can't move, hunt or grab, and carry nothing inside) move every tick, but sense, live and trade with the water every other tick, for two ticks at once (`Intent::span`).
- **Nothing inside rock.** Often half of each water grid is rock. `Field` keeps the runs of water in each row (`Runs`), and everything that goes through a grid skips the rest. Call `Field::rock_changed` after changing `solid`. (Temperature is the exception: it's sensed through rock.)
- **Any tick length.** What happens a bit each tick (pushing apart, pressure, jitter) goes through `Pace` in `world.rs`, which scales it to come to the same per second whatever `time.dt` is. A running world never changes its `dt`: its clock counts ticks.
- **One pass for life events.** Who is ready to breed, dead, or carrying something that is, is found in a single pass over the organisms (`LifeEvents`).
- **No per-tick allocation** in the hot paths. Scratch buffers are reused.
- **rayon** for think/act and light propagation.
- **Counting sort** grid rebuild. `swap_remove` for deaths.

`World::timings` accumulates wall time per phase. `evo_headless` prints it at the end of a run.

## Viewer layout (`crates/evo_app/src`)

| Module | Responsibility |
|--------|----------------|
| `main.rs` | CLI, Bevy app setup, `--screenshot` for automated captures |
| `sim.rs` | Runs ticks inside the frame loop at the chosen speed, within a 13 ms budget; autosave. If the next frame is more than 0.25 s late (monitor off, window hidden), a background thread runs the world until frames return |
| `camera.rs` | Pan/zoom/follow, click-to-select |
| `director.rs` | The auto camera, for streaming: picks a lively spot and holds or pans slowly, visits up to four organisms there (30 s each, different species), then travels on; world events interrupt it, each framed to fit (`event_scene`) |
| `render/` | One dynamic mesh with a quad per visible body and one oriented quad per body part, shaded procedurally in `organism.wgsl` (each part kind has its own art that grows more elaborate with its size). Parts are laid out once per genome and cached, and only drawn once a body is a few pixels across. A world-sized quad with `background.wgsl` draws water, light, shadows, rock, vents, marine snow, dead zones, red tides and oxygen bubbles from field textures, plus the chemistry map (M). HDR + bloom. |
| (effects) | `World::fx` holds short-lived visual events from the last few seconds (gulps, bites, carcass bites, impact shockwaves); the renderer draws them as extra quads. Organisms also carry `ate_tick`/`hurt_tick` for feeding and hurt flashes. |
| `menu.rs` | The main menu (a live backdrop world behind it) and the New world screen: map, start area, seed, population, rules, and the ancestor (built-in presets and the player's saved organisms) |
| `rules.rs` | The rules editor, on its own menu page and as an in-game window: sections, labels and notes parsed from the built-in `default.toml`'s comments; saved rulesets, copy/paste (bevy_egui's clipboard) and files dropped on the window |
| `editor.rs` | The map editor (`--editor`). Export shows a map's file to share (`paths::export_map`, `paths::reveal`); the Import window (a drop zone and a path field, also on the New world screen) adds a `.map` file to the player's maps (`paths::import_map`) |
| `genome_editor.rs` | The genome editor (`--genome-editor`): every gene as a slider and hex value, part-slot pickers, the organism drawn live by the renderer in a small paused world, saved as presets (`paths.rs`) |
| `paths.rs` | Where files live: the user data folder (saves, maps, organisms, rules), the built-in config and maps |
| `ui/` | egui: HUD (clock and speed, weather, life, round panel buttons), organism inspector (a card beside the toolbar: vitals as dials, a wheel of its drives, its diet in `inspector/dashboard.rs`, the rows that unfold below them in `inspector/lower.rs`, small cards with drawings in `inspector/cards.rs`, tiles picturing its parts in `inspector/anatomy.rs`, and its genome as a karyotype in `inspector/karyotype.rs`), alert cards (`alerts.rs`), species list, charts, event ticker, the pause menu (`pause.rs`, Esc), Acts of God (`acts.rs`, with the organism maker in `create.rs`, which shares the genome editor's sliders), field notebook (`notebook.rs`, with pencil-and-watercolour sketches of organisms drawn part by part in `sketch.rs`, handwritten in the Kalam font from `assets/fonts`), stream overlay |

The viewer interpolates organism positions between ticks, so motion stays smooth at any speed.

## Saves

`World::save`/`load` write lz4-compressed MessagePack **with field names**, so saves survive code changes: removed fields are ignored, and new fields marked `#[serde(default)]` take their defaults. The file starts with a magic marker (`EVOSAVE2`); it was bumped when the genome grew to 60 bytes, since older saves can't be converted. When it grew to 68 (a form byte per part slot), old saves were converted instead: a 60-byte genome loads with every form byte zero, and the per-organism mutation masks are renumbered (`Genome::from_bytes`, `gene_mask_serde`). At 72 the new symbiosis chromosome went at the end, so a 68-byte genome just loads with it zero. Decoded traits aren't saved; they're re-decoded from genomes on load, so changes to gene formulas apply to existing worlds. The viewer autosaves to `saves/autosave.bin` every 10 minutes by default (`--autosave-minutes`) and quicksaves with F5. Resume with `--load`.
