# Design

The rules of the simulation: the world, the genome, how organisms live, eat, reproduce and die, and how species are tracked. Numbers here are **defaults** — every constant lives in [`configs/default.toml`](../configs/default.toml) and is expected to be tuned.

Guiding principles (see [VISION.md](VISION.md)):

- **Energy is (mostly) conserved.** Energy enters the world only as sunlight and vent minerals, and leaves as metabolic heat. Organisms compete for it; population limits emerge from that competition, not from caps. Nutrients cycle between water, bodies and the dead in the same way.
- **Every capability costs something**, and most genes matter in more than one situation (pleiotropy). That is what makes trade-offs, niches, and exaptation possible.
- **Readable over realistic.** A viewer should be able to click an organism, read its chromosomes, and roughly understand it.

---

## 1. The world

A **side-on cross-section of an ocean**. `y` grows upward; the water surface is at the top of the world, the seafloor is procedurally generated terrain at the bottom. Default size 20,400 × 6,000 units: 16,000 of open ocean, then a mountain and a cut-off basin (below). Explored with pan/zoom.

The world's size and terrain come from a **map**: a file in `configs/maps/`. The game ships with **Deep Ocean**, painted in the map editor; painted maps hold their rock and cave cells, water level, permanent vents and the spots where temporary vents may open. A map is the same for every run whatever the world seed, which drives life, events, the vents' timing and the currents. Maps can also be `.toml` files naming a generator (only `ocean`, the built-in default described here, so far).

| Region | What makes it distinct |
|--------|------------------------|
| Sunlit surface | Most light; warm; phototrophs bloom and shade each other |
| Twilight / open water | Light fades exponentially with depth; hunters and drifters |
| Deep / seafloor | Dark and cold; detritus ("marine snow") settles into sediment |
| Vents | Point sources on the seafloor: hot, mineral-rich, oxygen-free. Two are permanent parts of the terrain (below); three more open and die on the deep floor over hours. 50% of each vent's minerals seep out over 240 u around its base; the rest rise in a plume. Plumes rise at 4 u/s all the way up; the shallow shelf vent's (about 850 deep) still reaches the surface with roughly 40% of its minerals, while deep vents' plumes mostly fade on the way. |
| Shelf | A shallow region where the seafloor itself is sunlit |
| Mountain and basin | Past the shelf a rugged mountain (ridges, shoulders and crags) rises above sea level, and beyond it lies a basin of water (about 1,100 deep) that it cuts off from the ocean. Nothing lives there at the start: ancestors, random vents and events stay in the ocean. Reaching it is for later (see `docs/IDEAS.md`) |
| Permanent vents | One inside a cave on the shelf near the cliff's edge (the cave nearest a fixed spot; made if there isn't one), opening upward in a wide V to the water above, with a short passage joining the little cave to its left. Beside the vent, out of its plume and a little above it, a flat **warm ledge** (about 43 °C at its near end, mid-20s at its far end, rich in minerals seeping out) where chemotrophs can live without being cooked at the vent itself (55 °C); a short passage joins it to the vent. One on a small ledge partway down the cliff (about 2,250 deep), with the cliff bulging out below the ledge rather than falling in one even slope. Winding tunnels branch up from the cliff vent through the rock into both caves |
| Rocks & crevices | Block movement and cast shade; narrow gaps shelter small organisms |
| Caves | Hollow rock chambers with a narrow entrance, on the shelf and the deep floor. Dark inside; only small bodies fit through the entrance |
| Currents | Slow gyres everywhere and faster eddies in the upper ~450 units stir plankton through the sunlit water |

### Environmental fields

Fields live on coarse grids and are what organisms sense and consume.

| Field | Grid | Source | Sink |
|-------|------|--------|------|
| **Light** | 16 u | Sun at the surface (day/night × season) | Water attenuation (halves every ~400 u), absorption by bodies, rock |
| **Temperature** | 64 u | Surface temperature (season × climate), cold depths, hot vents | — (recomputed) |
| **Minerals** | 32 u | Vents; decaying detritus (more without oxygen) | Chemotroph and sulfur-photosynthesis uptake; slow precipitation; diffusion |
| **Detritus** | 16 u | Small corpses, uneaten meal leftovers, decaying large corpses, fermentation waste | Scavenger uptake; decay (using oxygen); sinks and settles on the floor |
| **Oxygen, CO₂** | 32 u | Photosynthesis (O₂), breathing, fermentation and rot (CO₂), the air, vents (CO₂) | Breathing and rot (O₂), photosynthesis (CO₂), vents (O₂), the air |
| **Nutrients** | 32 u | Deep water, marine snow rotting (wherever it has sunk to), excretion, vents, upwelling | Uptake by organisms |
| **Snow nutrients** | 16 u | Dead bodies' nutrients, bound in the marine snow | Sink with the detritus and are released into the water as it rots (the biological pump) |
| **Toxin** | 32 u | Toxic organisms | Breaks down (half-life ~14 s) |

All the chemistry is described in §4.

**Light competition.** Light is computed column by column from the surface down. Each body in a cell intercepts light in proportion to its width and absorptance (`α = 0.1 body + 0.8 × photo capability`); what is absorbed by pigment becomes energy for that organism, what is absorbed by the body is lost, and what passes through continues downward. A dense bloom at the surface therefore shades everything beneath it — visibly, because the renderer draws the light field.

### Time

- 1 tick = 1/20 s of sim time (`time.dt`). "1×" speed = 20 ticks per real second. Worlds started in v0.7.4 or earlier keep their 1/30 s ticks.
- **Day/night**: 10 minutes per day. Nights are dim, not black.
- **Seasons**: 6 days per year (1 hour at 1×). Modulate sunlight (±30%) and surface temperature (±6 °C).
- **Climate**: a slow random walk of global temperature (±8 °C) over many years — ice ages and warm eras.

---

## 2. The genome

A genome is **84 bytes** in eleven lettered chromosomes. **Every byte is one gene** and means one thing. Genes are written in hex, e.g. `B:20A050200000`.

| Chr | Byte | Gene | Decoding (g = byte, f = g/255) | Upkeep* |
|-----|------|------|---------------------------|---------|
| **B** Body | B0 | Size | Full-term radius (§5) = 2^(g/32) (every `+0x20` doubles size: `20`=2, `40`=4, `80`=16, `C0`=64, `FF`≈250) | — |
| | B1 | Buoyancy | `00` sinks, `80` neutral, `FF` floats (heavy parts pull it down) | 0.3 f |
| | B2 | Reserves | Energy storage = (0.3 + 2.7 f) × mass (at most the adult mass, §5) | 0.3 f |
| | B3 | Longevity | Lifespan = 300 s × √radius × (1 + 3 f) | 0.4 f |
| | B4 | Elongation | Round → 4:1 long (same area), tapering toward the tail. Less drag, slower turns | — |
| | B5 | Segments | 1–6 body segments. Each extra segment makes the body 50% longer; parts can repeat on every segment | 0.05 per extra segment |
| **C** Color | C0 | Hue | 0–360° | none |
| | C1 | Saturation | 20–100% | none |
| | C2 | Pattern | High 2 bits = style (plain/spots/stripes/rings), rest = scale | none |
| | C3 | Part hue | A tint over the body's color on its parts, mixed in at 40%: how far round the color wheel it is from the body's (`00` = the same, `80` = opposite). Mutations wrap round. Fronds, colored by their pigment, take on only part of it | none |
| **D** Diet | D0 | Photosynthesis | Pigment absorptance | 0.3 c |
| | D1 | Chemosynthesis | Mineral uptake | 0.3 c |
| | D2 | Scavenging | Detritus / carcass uptake | 0.3 c |
| | D3 | Hunting | Attacking, engulfing and digesting live prey | 0.3 c |
| **G** Chemistry | G0 | Respiration | Share of needs met by breathing oxygen (the rest is fermented) | — |
| | G1 | Oxygenic | Share of photosynthesis that uses CO₂ and releases O₂ (the rest uses minerals) | — |
| | G2 | Nutrient uptake | Nutrient uptake from the water | 0.2 f |
| | G3 | N-fixation | Makes nutrients from energy | 0.2 f |
| | G4 | Toxin | Leaks poison into the water; poisonous to eat (below `06`: none) | 0.3 f |
| | G5 | Resistance | Ignores up to 90% of toxins | 0.2 f |
| **H** Health | H0 | Regeneration | 0.2–5% of max HP per second (1.5 energy per HP) | 0.2 f |
| | H1 | Toughness | Max HP = (0.3 + 1.7 f) × mass | 0.3 f |
| **N** Nature | N0–N8 | Drives | Signed: `80` = 0, full strength (±1) from `C0` toward / `40` away. See §6 | — |
| | N9 | Restlessness | Cruising throttle and random wandering when nothing is sensed | — |
| **P** Parts | P1.0–P8.3 | Eight body parts, 4 bytes each | See §3 | per part |
| **R** Reproduction | R0 | Offspring size | Newborn mass = 0.5 × 2^(−(255−g)/32) × full-term mass (`FF` = 50%, fission-like; `00` ≈ 0.2%), and at least radius 0.5 (`reproduction.min_newborn_radius`), so a parent of radius 1 has at most two young | — |
| | R1 | Brood size | 1 + (g >> 5) offspring per event (1–8) | — |
| | R2 | Patience | Reproduce when reserves ≥ (30 + 70 f)% full | — |
| | R3 | Newborn energy | Newborns start with their energy store at least f full, paid by the parent (`00` = empty) | — |
| | R4 | Sex | Chance, each time it's ready to breed, that it looks for a partner first (`00` = always buds alone). See §5 | — |
| **T** Temperature | T0 | Preferred temp | 0–40 °C | — |
| | T1 | Tolerance | ±1–15 °C | 0.4 f |
| **S** Symbiosis | S0 | Resist digestion | Chance of surviving being swallowed whole, to live inside the hunter: 15% × f × (1 − the hunter's S3), or none if the hunter is its own species. See §5 | 0.15 f |
| | S1 | Share | Living inside a host: the share of what it makes, and of the nitrogen it fixes, that it gives the host | — |
| | S2 | Take | Living inside a host: draws up to 2 f × its own basal upkeep per second from the host's reserves | — |
| | S3 | Digest | As a host: digests what lives inside it, a 5% × f × (1 − its S0) chance per second | 0.15 f |
| **M** Modifiers | M1.0, M2.0, M3.0 | Trigger | Low 4 bits: the state that sets it off (0 = empty slot). High 4 bits: its threshold. See §6 | — |
| | M1.1, M2.1, M3.1 | Target | The gene it changes: 0–8 a drive (N0–N8), 9 restlessness (N9), 10–17 the size of a part slot (P1–P8), 18 how often it mates (R4) | — |
| | M1.2, M2.2, M3.2 | Value | What that gene reads as while the trigger is on, written as the gene itself is | — |

\* **Upkeep** terms add to a multiplier on basal metabolism: `U = 1 + Σ upkeep`. A do-nothing blob is cheap; every capability has a running cost.

There are no "animal" or "plant" genes. What an organism takes from and gives to the water is the sum of the processes its genes run (§4), so "oxygen producer" or "CO₂ producer" is an outcome, not a category.

### Diet capability (generalist penalty)

With `x_i` the four diet genes as fractions, each diet is weakened by the investment in the others:

```
c_i = x_i × (1 − 0.5 × Σ_{j≠i} x_j)
```

With the default penalty of 0.5, a specialist (one gene only) gets `c = x`. Taking up a second diet is gradual: a small second gene works linearly and costs the main diet a little. But true generalists lose overall: two full diets give 0.5 each (1 total, where two specialists would have 2). **Each pair of diets can also have a penalty of its own** (`photo_chemo_penalty`, `photo_scavenge_penalty`, `photo_hunt_penalty`, `chemo_scavenge_penalty`, `chemo_hunt_penalty`, `scavenge_hunt_penalty`): each of the two is multiplied by a further 1 − penalty × the other's gene. By default only photosynthesis with scavenging has one, 0.1 (chloroplasts and feeding surfaces compete for the cell's surface), so the easy, passive 50/50 mix of the two (0.75 total) drops to about 0.71. The other five are 0. Upkeep is charged on **capability**, not on the raw gene, so a weak unused diet gene is cheap. It drifts as cryptic variation until the environment makes it useful — one of the main routes to **exaptation**.

### Example: the ancestor

A tiny, floating, green photosynthesizer with no body parts, so it can't move, and it senses only what's within 4 body radii of it. Every other ability has to evolve.

```
B: 20 A0 50 20 00 00   radius 2, floats gently, modest reserves, lives ~10 min, round
C: 55 C0 00            green, plain
D: FF 00 00 00         pure photosynthesis
G: E0 FF 80 00 00 00   breathes oxygen for 88% of its needs, releases oxygen, takes up nutrients
H: 20 30               slow regeneration, fragile
N: 80 80 80 80 80 80 80 80 80 00   no drives, never wanders
P: 000000 000000 000000 000000 000000 000000 000000 000000   no parts
R: FF 00 B0 80         fission-like: one half-size offspring when ~78% full, born with half its store
T: 80 A0               prefers ~20 °C, ±10 °C
S: 00 00 00 00         digested whenever it's swallowed; nothing lives inside it
M: 000000 000000 000000   no modifiers
```

Genomes written before the S chromosome existed (68 bytes, or text without `S:`) load with it all zero, and so do those from before the M chromosome (72 bytes, or text without `M:`). Those also get R3 = `80`, the half-full store every newborn had before the gene existed. Genomes from before C3 and R4 (82 bytes, or text with shorter C and R) load with both zero, which changes nothing.

Optionally (`population.vent_ancestor`), a second lineage can start at the vents; by default life has to find its way down on its own, via marine snow, shallow vents and mixed diets.

### Mutation

Applied independently to each gene of each offspring:

- Probability **3%** per gene (9% for the four color genes, a fast-ticking "molecular clock" so lineages visibly diverge in color; 0.45% for part types; 6% for part forms). About a quarter of offspring are exact copies.
- 5% of mutations **re-roll** the gene to a random value. The rest step by ±2 (50%), ±4 (25%), ±8 (12.5%) or ±16 (12.5%).
- Values clamp at `00` and `FF`.
- A part's **type** byte doesn't step: it gains or loses symmetry (single → pair → ring). Its kind never jumps.
- A part's **form** byte walks it toward a related kind (see §3): each mutation moves it about an eighth of the way, forward or back (4, 8 or 16 of 64 steps). Only a part that hasn't started changing picks a new path, so it never jumps from one half-made form to another. Past the end of its path it becomes the other kind, and its path leads back.
- Whole parts: **duplication** (0.25% per offspring: a part is copied into an empty slot, often to a new place), **deletion** (0.5%), and **new parts** (0.5%: a random kind grows in an empty slot from its leftover bytes; a slot that has never held a part starts at a random place and angle, since its all-zero bytes would put every new part at the very front).
- **Diet shifts** (0.5% per offspring): 30–60% of one diet gene's investment jumps to another diet in one step. Mixed diets are worse than both of their neighbours, so walking from one way of living to another (photosynthesis plus scavenging to photosynthesis plus hunting) means crossing a dip; a shift jumps it.
- **Modifiers**: thresholds mutate at the normal rate and values at 3× it; a trigger or target switches to another at 0.15× it. Whole modifiers are copied (0.25% per offspring, half the time with a new trigger), lost (0.5%) or started anew (0.5%). A new one's value is a copy of the gene it targets, so it changes nothing until one of them drifts.

Low mutation rates keep lineages coherent, so species persist and drift is visible. Deleted parts leave their size and placement bytes behind as cryptic variation that a later part can reuse.

---

## 3. Body plans

Bodies are ellipses: the Elongation gene stretches them from round to 4:1 (keeping their area) and tapers them toward the tail. The Segments gene gives 1–6 segments, each extra one making the body 50% longer; segments are drawn as beads with a waist between them, the head bead a little larger and holding the nucleus. Extra segments cost upkeep (5% each), make building the body 10% dearer each, and slow turning. Every body has a front: its **mouth** is at the front of the head. On the body sit up to **eight parts** from a fixed catalog of fifteen kinds. Every kind has its own look and job. How many, where, how big, mirrored or not, and what they attach to all evolve.

Each part is four bytes in chromosome P:

| Byte | Meaning |
|------|---------|
| Type | Low 4 bits: kind (0 = empty slot). High 4 bits: symmetry: 0 single, 1 mirrored pair, 2–5 a ring of 3–6 |
| Size | Strength, length, and how elaborate it looks (a small eye is a pigment spot, a big one a camera eye; looks only, for eyes) |
| Place | High 3 bits: segment 1–6, 6 = every segment, 7 = on the tip of the previous part. Low 5 bits: angle around the body (0 = forward, 16 = back) |
| Form | High 2 bits: a path to a related kind (below). Low 6 bits: how far along it the part has changed (0 = not at all, 63 = almost all the way) |

Symmetry and repetition multiply a part: a pair of legs on every segment of a 4-segment body is 8 legs. Parts attached "on the previous part" make trees: an eye on a stalk, fronds on stems, claws on legs.

| Kind | Job | Notes |
|------|-----|-------|
| Flagellum | Pushes the body away from the side it's on (a trailing flagellum pushes it forward) | Best for small bodies |
| Cilia band | A little thrust across its axis, turning, filter feeding | Best for small bodies |
| Tentacle | Grabs one thing (prey or a carcass) within its own length of its base and drags it to the mouth; it doesn't eat itself | Also filters and grips; a tentacle on a frond or stalk grabs from out there |
| Frond | Catches light over a wider span, takes up nutrients | Makes large photosynthesizers viable. Heavy drag (as much as a round body at full size): frond-bearers swim slowly and pay more to move, so a light-catcher can't also be a quick escaper |
| Fin | Swimming across its axis (fins on the sides row forward) and turning | Best for larger bodies |
| Tail fluke | Powerful swimming away from where it points | Best for larger bodies; points back to push forward |
| Leg | Rowing through open water and walking on rock, both across its axis (legs pointing down move forward), like a copepod's; grip against currents | Walks faster than it rows; turns best while walking |
| Holdfast | Anchors to rock on contact (drawing extra nutrients there), or latches onto the outside of a much bigger organism | Anchored organisms can't be moved by currents, and are 3× harder to swallow whole (so are latched ones, by a rule of their own) |
| Stalk | Raises whatever is attached to its tip | Eyes, antennae and fronds on a stalk work 30% better. Almost free: next to no upkeep, drag or mass |
| Eye | Widens sight all round: light, other organisms, carcasses | Bigger = farther; costs the same as an antenna |
| Antenna | Widens smell all round: minerals, oxygen, marine snow, temperature | Bigger = farther, by as much as an eye does for sight |
| Lure | Passes for a creature the size of its bulb; anything drawn to smaller ones swims toward it (its glow is only drawn) | The anglerfish trick |
| Spine | Hurts attackers | |
| Jaw | Bite strength | Works best facing forward |
| Shell plate | Armor; also insulates: each full-size plate widens the tolerated temperatures by ±1 °C (smaller plates less) | Heavy: slows and sinks the body |

**Parts change gradually (exaptation).** A part can slowly turn into a related kind, and every step on the way works a little: a whip thickens into an arm, a leaf stiffens into a paddle, a light-sensing spot starts to glow. The paths:

| Kind | Can become |
|------|------------|
| Flagellum | tentacle, cilia band |
| Cilia band | flagellum, fin |
| Tentacle | flagellum, antenna, holdfast |
| Antenna | tentacle, stalk, eye |
| Stalk | antenna, spine |
| Fin | frond, leg, cilia band, tail fluke |
| Tail fluke | fin, frond |
| Frond | fin, tail fluke |
| Leg | fin, holdfast |
| Holdfast | leg, tentacle, spine |
| Eye | lure, antenna |
| Lure | eye |
| Spine | jaw, shell plate, holdfast, stalk |
| Jaw | spine |
| Shell plate | spine |

Each kind has four path settings; each link is one setting at both of its ends, and the rest lead nowhere. So a kind with few relatives is as hard to leave as it is to reach, and by drift alone every kind would end up equally common, however many ways lead to it (a fin isn't favoured just because four kinds can become one).

A part partway along does both kinds' jobs, by its share of each (a part 40% of the way from flagellum to tentacle gives 60% of the whip's thrust and 40% of the arm's grip), less a penalty for being in between: `form_penalty` (15%) halfway, less nearer either end, none at the ends. Its length, width, mass, upkeep and drag blend the same way. Each pair of related kinds has its own in-between art, in the game and in the notebook, drawn continuously in how far along the part is: features grow, shrink, split, fuse and bend from one kind's into the other's rather than fading (a whip's hairs draw in as it thickens, rings and suckers grow; hairs fan out and web over into a fin; a leaf's veins swing round into rays; an eye rises on a stalk and light spreads from its pupil into a lure; an arm's tip splits into roots; a holdfast's roots fuse into a point). It counts as the kind it's closer to (for eyes and antennae counted, drawing in front of the body, and species, §7).

**What parts add up to.** At birth the parts are laid out on the body and summed into plain numbers, so the per-tick simulation never looks at parts again:

- **Swimming is directional.** A movement organ doesn't push the body one fixed way; it *enables* movement along certain directions relative to the body. A flagellum or tail fluke pushes the body away from the side it's on, tentacles allow a little movement along their own axis (either way), and fins, cilia and legs row or step across their axis. So a flagellum trailing behind drives the body forward, one at the front drives it tail-first, a pair pointing up and down lets it rise and sink, and fins on the sides row it forward. Each organ's thrust also depends on its size and how well it suits the body's size. Swimming in each of eight body-relative directions = 1 − e^(−thrust / drag); every part adds drag, and long bodies have little drag lengthwise but a lot sideways. Max speed = swimming × 20 × √radius.
- **Moving and facing.** Each tick an organism moves in whichever direction its organs allow that gets it closest to where it wants to go, and turns so that its best direction points there. Forward swimmers face their target; a body that swims best sideways travels sideways. With nowhere to go it doesn't turn.
- **Turning** needs an organ to turn with: fins, cilia, flagella, flukes and tentacles, or legs while walking on rock. A body without one keeps its orientation forever. Long and segmented bodies turn more slowly.
- **Walking** speed from legs, **grip** from legs, tentacles and holdfasts, **anchoring** from holdfasts. Only organisms with such parts check whether they touch rock.
- **Senses**: two radii, each the same in every direction. Eyes add to sight, antennae to smell.
- **Grasps**: one circle around each tentacle's base (up to 8), each with its own pull strength; **light span** and nutrient-uptake surface from fronds; **filtering** from cilia and tentacles; **decoys**, the place and size of each lure's bulb (up to 6).
- **Armor** from shell plates and **spikes** from spines, **per side** (front, left, back, right): a plate or spine mostly guards the side it faces, so a shell on the back protects against chasers but not a head-on attack. **Jaws** from jaws, strongest facing forward. All with diminishing returns (1 − e^(−x)).
- Every part costs **upkeep** and has **mass**: building a body with parts costs more, and heavy parts sink it.

---

## 4. Chemistry

The water carries oxygen, CO₂, nutrients and toxin, alongside minerals and detritus. Oxygen and CO₂ are measured so that 1.0 is water in equilibrium with today's air. Everything an organism exchanges with the water comes from processes its genes run:

| Process | Takes | Gives | Run by |
|---------|-------|-------|--------|
| Oxygen-producing photosynthesis | light, CO₂ | energy, O₂ | Photosynthesis × Oxygenic share. Slows when CO₂ runs low |
| Sulfur photosynthesis | light, minerals | energy | Photosynthesis × (1 − Oxygenic). Needs minerals; no oxygen released |
| Chemosynthesis | minerals | energy | Chemosynthesis |
| Breathing (aerobic) | O₂ | CO₂ | Respiration gene, if there's oxygen |
| Fermentation | — | CO₂, organic waste | Whatever breathing doesn't cover |
| Building body mass | nutrients | — | Growth and reproduction |
| Uptake / fixation | nutrients from water / energy | nutrients (stored) | Uptake and N-fixation genes |
| Excretion | — | nutrients | Anything eaten beyond the store |
| Toxin | — | toxin | Toxin gene |

**Breathing and fermenting.** Each second an organism needs energy for basal metabolism and movement. It breathes oxygen for up to its Respiration share, if the water has enough (below 25% saturation, breathing falters). Everything else must be fermented, which costs 60% more and leaks half the extra as organic waste into the marine snow (food for scavengers). Fermentation capacity is at least 25%, plus whatever breathing capacity it lacks. Needs that neither can meet **suffocate** the organism (HP loss). Strict fermenters (Respiration below 50%) are **poisoned by oxygen**.

So aerobes are cheap to run but die in dead zones; fermenters live anywhere oxygen is scarce but pay more; a mix pays a little more everywhere.

**Nutrients.** Building a unit of body mass takes one unit of nutrients. Organisms store up to their body mass in nutrients, take them up from the water (Uptake × radius × frond surface × concentration; ×16 while anchored to rock by a holdfast), fix them at an energy cost (N-fixation, hampered by oxygen), or eat them in other bodies. A parent pays for each child's body and a starting store. When an organism is eaten, its nutrients go to the eater. When it dies, they go into its carcass, and as carcasses and small bodies rot, into the **marine snow**, which sinks and releases them deep down as it rots: the **biological pump**. So blooms strip the sunlit water of nutrients and the deep fills up, until upwellings, vents and slow mixing bring them back; upwellings cause blooms. What a living body excretes stays where it is, so animals that eat and excrete near photosynthesizers fertilize them.

**Toxins.** Toxic organisms leak toxin that spreads and breaks down within a minute or so. It damages organisms in proportion to its concentration (small bodies suffer more), so it only matters in blooms of producers: red tides. The toxin carries the producers' hue, and organisms of that hue are immune: producers, their kin, and look-alikes. Resistance ignores up to 90%. Eating toxic prey poisons the hunter.

**The water.** Gases, nutrients and toxin diffuse. Rotting detritus uses oxygen and releases CO₂ and minerals; without oxygen it rots more slowly and releases more minerals (sulfides). Vents release oxygen-free water, CO₂ and some nutrients. Deep water slowly relaxes toward its usual make-up (older water: less oxygen, more CO₂ and nutrients), standing in for ocean circulation. The result: oxygen-rich sunlit water, oxygen-poor sediment and vents where fermenters can thrive, and dead zones under heavy snowfall.

**The air.** Two global levels, oxygen and CO₂ (1.0 = today). The top layer of water trades gases with the air, and the air changes by what it gains or loses. It is large, so it changes over days, not minutes. CO₂ warms the climate (+3 °C per doubling). A world started with `initial_oxygen = 0.05` begins with anoxic air, and oxygen-producing life has to oxygenate it.

---

## 5. Life of an organism

### Size, mass, growth

- `mass = radius²` for a healthy body. Organisms **grow** by investing surplus energy, at up to 5% of their mass per second, costing **1.25 energy per unit mass** (more with heavy parts) and one unit of nutrients. They keep half their reserves as a buffer and invest the rest.
- **Stages** go by body size:
  - **Juvenile**: until it first reaches its *adult* mass. Being grown up is for good.
  - **Adult**: at its adult mass, the full-term mass (gene B0) less the brood it can carry (R0 × R1, at most half of the full-term mass).
  - **Reproductive**: what it grows beyond its adult mass is its young, up to *full term*. Giving birth takes it back to its adult size.
- A cell that splits into equal halves makes two adults, with no juvenile stage. The smaller the offspring, the longer it stays a juvenile; juveniles eat different things and are vulnerable to different predators — **ontogenetic niche shifts** come for free.
- **Losing mass** (being bitten, starving) doesn't make the body smaller, just lighter: what it had grown for its young goes first, taking the extra size with it, then its own weight. Under 75% of the healthy weight for its size it's **emaciated**: drawn wrinkled, slightly sunken and a little faded. Upkeep, HP and its nutrient store go by its weight; reach, drag and what can swallow it go by its size.
- The **energy store** goes by the size of the adult body (or the juvenile's, while it's growing), not counting what's grown for the young. So giving birth and wasting away leave the store as big as it was, and a mother is as much emptier as what she gave her young. Fed again, it fills out before it grows.

### Energy budget (per second)

```
basal     = 0.003 × mass^0.75 × U × temperature_stress
movement  = 0.003 × mass^0.75 × 3 × swimming × drag × throttle²   (walking is cheaper)
needs     = (basal + movement) × breathing/fermentation cost (§4)
+ photosynthesis, chemosynthesis, scavenging, hunting (below)
```

- Metabolism scales with `mass^0.75` (Kleiber; `metabolism.size_scaling` sets the power): large organisms are cheaper per unit mass but need more in total.
- If reserves hit zero, the body is burned for energy (1 per unit of mass, its nutrients going back into store) down to 40% of its healthy weight (`metabolism.wasting_floor`). Only then does the deficit come out of HP (starvation).

### Food sources

| Diet | Mechanic | Scales with |
|------|----------|-------------|
| Photosynthesis | Share of light absorbed in the organism's light cell(s) (§1), limited by CO₂ or minerals (§4) | Width × frond span (big photosynthesizers need fronds) |
| Chemosynthesis | Uptake from the mineral field: `20 × c × radius × concentration`, depleting it | Perimeter (favors small) |
| Scavenging | Uptake from the detritus field, `12 × c × radius × (1 + filter) × concentration` (intercepting falling marine snow), plus a filter-feeding bonus when swimming; eating large carcasses in front of the mouth (tentacles drag them there) | Width; width × speed when swimming |
| Hunting | See below | Size, jaws |

**Hunting.** A hunter eats non-kin organisms it touches in front of its **mouth**: food whose center lies within an arc of 90° (`feeding.mouth_arc`), centred on its heading and measured from the middle of the head's rounded front (the center of a round cell, near the nose of a long body). Nothing is eaten beside or behind it, so it has to face its food (`feeding.body_contact`, 0 by default, lets the rest of the body eat at a share of the rate):

- **Tentacles** each grab one prey or carcass within reach of their base (their own length) and drag it toward the mouth, round the side of the body if need be, at `10 × pull × √radius` units/s (pull grows with the tentacle's size), shared by mass: small prey is reeled in, while big prey mostly pulls the hunter to it (an anchored hunter doesn't budge). What's held swims and turns along with its holder (`Grasp::spot`; the first holder's, if several have hold of it), but for its own swimming, so fast prey can still pull free. It's reeled in along the outside of a long body and held in the middle of the bite zone. A predator with eight tentacles can hold eight prey. Nothing is eaten until it's in front of the mouth.

- **Engulf** if the prey's radius is ≤ 60% of the hunter's: the prey dies instantly, with a chance per second that rises as the prey gets smaller (× (largest it can engulf ÷ prey radius)^`feeding.engulf_size_power`, 2 by default, so about the same mass per second at any size; at most one a tick), reduced by the prey's armor on the side it's attacked from, and lower for prey holding on by a holdfast: 3× on rock (`feeding.anchor_engulf_resist`) and 3× on a bigger organism (`feeding.latch_engulf_resist`). The hunter's spikes don't matter, but the **prey's** spikes hurt the hunter.
- Otherwise **bite**: the hunter tears off `0.3 × c_hunt × (0.2 + 1.8 × jaws) × radius²` of the prey's mass per second, reduced by the prey's armor on the side it's bitten. Bitten prey shrink and lose HP, and must regrow. The prey's spikes on that side reflect damage.
- Hunting capability below 5% does nothing (trace genes from drift don't bite).
- The hunter assimilates **80% × (0.4 + 0.6 c_hunt)** of the prey's body energy (1 per unit mass, plus the prey's reserves), proportionally to damage dealt, and all of its nutrients. Anything it can't store becomes detritus (energy) or is excreted (nutrients).
- Toxic prey poisons the hunter: damage = 0.6 × prey toxin × mass eaten × (1 − resistance).

Energy moves up the food chain with losses, so predators are rarer than prey, and populations can oscillate.

### Health

- Max HP scales with mass and toughness (H1). Regeneration (H0) costs energy per HP.
- **Temperature stress**: `s = ((T − T_pref) / tolerance)²`. Metabolism × (1 + 0.5 s); beyond tolerance (s > 1), HP damage. Tolerance comes from its gene (±1–15 °C) plus about ±1 °C per shell plate.

### Reproduction

When an organism is at **full term** and its reserves are at least the patience threshold (R2), it **buds**: up to `brood` offspring (R1) of the newborn size (R0) grow out of its body and pinch off.

- The child's body comes **out of the parent's**: the parent loses the child's mass (fission-sized offspring leave two halves; a small bud barely changes the parent), which takes it back to its adult size. It then grows the next brood, paying the usual building cost (1.25 energy and 1 nutrient per unit of mass) as it grows. - Each child gets starting reserves (the share of its capacity set by R3) and a quarter-full nutrient store from the parent. Reserves and nutrients the smaller parent can no longer hold go to the children, so nothing is wasted.
- A parent keeps at least half its full-term mass, so it can't split into more than its own body (a fission-sized brood is one child).
- Offspring appear beside the parent and mutate independently.

The viewer shows the child swelling out of the parent through a neck that pinches off, while the parent shrinks by what it gave.

**Sex.** When it becomes ready, an organism decides by its sex gene (R4, or what a modifier makes of it just then) whether to look for a partner this time. If so, it puts off budding for up to `reproduction.mate_wait` (10 s).

- A partner is another that is ready and looking, right beside it, and either of its species or within the species distance (without a new kind of part or diet between them). Swimmers go to the nearest partner they can see.
- Each bears its own young, as in many protists and snails, so mating doesn't halve the birth rate. The cost is the wait, and the search.
- Each child takes every chromosome from one parent or the other, or with a chance of 15% (`reproduction.crossover`) the first part from one and the rest from the other. Parts and modifiers are never split. It then mutates as usual. It counts as its bearer's child in the family tree; the other parent is recorded too (`other_parent`).
- With nobody found in time, it buds alone. What lives inside a host always does.

- **r-strategists**: many tiny offspring, born with little or no energy, most of which die young.
- **K-strategists**: few large offspring.

### Death

| Cause | Result |
|-------|--------|
| HP reaches 0 (starvation, predation, temperature, spikes, suffocation, poison) | Corpse |
| Bitten down to under 20% of the healthy weight for its size (`metabolism.min_condition`) | Corpse |
| Old age (past lifespan: 20% chance per second) | Corpse |
| Engulfed | No lasting corpse — eaten whole. The viewer shows it slide into the hunter's mouth, pass inside and be digested there as a greying, shrinking food vacuole over 3 seconds (purely visual: it's already dead). Unless it resists digestion and survives inside (below) |

Every corpse becomes a **carcass**: its colours drain away and it bursts open in one of four ways and becomes a grey, emptied version of the organism (parts included) that sinks, can be eaten on contact (bites show), and decays into the **detritus field** (marine snow). Small carcasses decompose within about a minute; large ones last much longer, so a whale fall feeds a seafloor community. Once 92% of one is gone, what's left becomes marine snow; it fades away over the last stretch (from 75%).

Scavengers live two ways: eating carcasses on contact ("Eating a carcass"), and filtering marine snow from the water and the sediment that piles up on the seafloor ("Eating marine snow").

### Symbiosis

Something swallowed whole can survive inside its hunter, and from there help it, harm it, or anything between. Nothing switches this on: every gene of chromosome S starts at zero, which is exactly the old behaviour (everything swallowed is digested).

- **Getting in.** A swallowed prey survives with chance `0.15 × S0 × (1 − hunter's S3)`, if it's small enough, the hunter has room, and the hunter isn't its own species (cannibals always digest what they swallow). Small enough means a body at most **60%** as long as the hunter's is wide (`symbiosis.max_radius`; both without parts), so that long ones don't stick out of their hosts, nor round ones out of thin hosts. (What can be swallowed at all goes by radius: for round bodies the two are the same.) Room means at most **4 inclusions**, weighing at most **35%** of the host's mass in all, so one alone can have at most 59% of the host's radius whatever its shape: prey there's no room for is always digested. The hunter gains nothing from it then. A survivor is an **inclusion**: a whole organism carried inside the host, out in the world no longer. It keeps its species, counts toward its population, and is drawn inside the host, faded as if seen through it. Around it the viewer shows how it's treating its host right now (energy, plus nutrients at their building cost, given less taken, against a tenth of the host's basal upkeep): one that helps glows warm gold, with motes drifting out of it into the host; one that harms bruises the host's tissue dark around it, reaching into it with crimson threads and drawing motes in. The stronger the effect, the stronger the sign, so a sharing alga dims at night. The field notebook sketches the same signs in pencil.
- **Living inside.** The inside is one well-mixed place at the host's position. An inclusion photosynthesizes by the light where the host is, dimmed by the host's body (`1 − absorptance`: pale hosts with no pigment of their own let most light through, green ones little), and chemosynthesizes from the minerals in the water around it. It can't hunt, scavenge or move. Its gas and mineral exchange goes through the host's. It fixes nitrogen as it would living free (G3, slowed by oxygen in the water, at the usual energy cost), and draws whatever nutrients it still lacks from the host's store (up to `0.02 × its mass` per second). It pays its own basal upkeep (with temperature stress), heals, grows, ages and starves by the usual rules, except that it can't grow longer than 60% of its host's width or past the room left in it (it bursts out instead, below). One whose adult size is bigger than that has to leave to grow up, so it never breeds there: lineages that live inside have to stay smaller than their hosts.
- **Share and take.** It gives the host `S1` of what it makes, and `S1` of the nitrogen it fixes, and draws `2 × S2 × its basal upkeep` per second from the host's reserves (as far as they go). So a sharing alga feeds its host, a sharing nitrogen fixer feeds it nutrients (as cyanobacteria inside diatoms do), and a taker drains it; the inspector shows the flows each way. It fixes only what it and its host have room to store.
- **Digestion.** A host digests each inclusion with chance `0.05 × S3 × (1 − S0)` per second, gaining its body's energy (80%) and nutrients. One that dies inside of anything else (starving, old age) is absorbed the same way.
- **Handed down.** When a host buds, each inclusion goes with one of its offspring or stays, at random (every body equally likely). It only goes with an offspring it fits inside by the same rules; otherwise it stays. A lineage passed down this way does well exactly when its hosts do, so selection favours sharing.
- **Breeding and bursting out.** An inclusion ready to divide buds inside the host while there's room. When there isn't, its offspring **burst out** into the water as free-living organisms. So does one that has had no room to grow for 10 seconds (`symbiosis.burst_delay`; the biggest first), which then grows on outside. Either way the host loses `0.75 × (mass that burst out ÷ its own mass)` of its HP; it can die of it (counted as disease). They leave side by side through the wall nearest their parent; the viewer shows the wall bulge, tear and heal over about 2 seconds (purely visual: they're already outside). Takers grow fast, fill their host and burst often; sharers grow slowly and mostly travel with their hosts. This is the virulence trade-off: lineages that spread from host to host should get nastier, lineages passed from parent to child friendlier.
- **Escaping.** When a host dies, its inclusions get out into the water. If it was swallowed whole, each instead gets its own chance of surviving inside the hunter (else it's digested along with it).
- **Costs.** Resisting digestion and digesting each cost 0.15 f upkeep, so neither is worth carrying until there's something to resist or digest. An inclusion's parts are useless inside, but still cost upkeep, so lineages that stay inside should lose them.

The first time a named species breeds inside a host, the event log says so. Acts of God has an **Implant** tool that puts one organism inside another directly.

### Movement and physics

- Swimming: the organism turns (if it has an organ to turn with, limited by its turn rate) and moves at `throttle × speed` in the best direction its organs allow (§3). Small organisms stop instantly (low Reynolds number); large ones coast.
- Walking: organisms with legs that touch rock or the seafloor move at their walking speed (if faster than swimming), and grip resists the current and buoyancy.
- Anchoring: an organism with a holdfast that touches rock and isn't swimming off stays put. Anchored offspring settle next to their parents: reefs and kelp forests.
- Latching on: a holdfast also holds onto the outside of a bigger organism it touches, if its own radius is at most 15% of that one's (`symbiosis.latch_max_radius`). It's carried along on the outline, holdfast inward, until it swims off, outgrows the limit, or the bigger one dies. The two don't push each other apart, and it gets none of rock's extra nutrients. Those on the same body can overlap by at most 20% of the smaller one's diameter (`symbiosis.latch_overlap`): beyond that the smaller lets go, and to latch on, one needs a place with half that at most. Tentacles pull off what's latched on, on their own body or another, after a steady pull of `feeding.latch_pull_time` (1 s, × the holdfast's strength ÷ the tentacle's); it can't latch on again for 3 s. A hunter brings it to its mouth; anything else that has tentacles pulls off other species latched onto its own body and pushes them away. A hunter without tentacles ignores what's latched onto its own body, unless it's in reach of its mouth.
- **Buoyancy** gives a vertical drift proportional to √radius. **Brownian jitter** affects only tiny organisms (as 1/radius, but no stronger below radius 2, the first plankton's adult size: `physics.brownian_min_radius`), and not in a crowd (more than 6 others right by it, `physics.brownian_neighbours`). **Currents** carry everything: large slow gyres, plus eddies in the upper 450 units (curl noise, so the flow neither piles up nor empties out).
- Overlapping organisms push each other apart by mass. Rocks are solid.
- Crowds don't squeeze together, but float along like a raft (`physics.crowd_blocking`): an organism carried or swimming into another goes no faster than that one moves, and pressure builds up between bodies that stay squeezed and spreads them out. So currents carry a crowd as they carry anything. Much smaller bodies and a hunter's prey are no obstacle.

---

## 6. Behavior: drives

Motile organisms (anything that can swim or walk) steer by a weighted sum of **drives** (chromosome N). Each drive is a signed weight: positive = move toward, negative = move away.

| Gene | Drive | Stimulus |
|------|-------|----------|
| N0 | Light | Light, seen |
| N1 | Warmth | Temperature, felt (smell radius) |
| N2 | Minerals | Minerals, smelled |
| N3 | Carrion | Detritus, smelled, and carcasses, seen |
| N4 | Smaller | Seen organisms of other species under 80% of own radius |
| N5 | Larger | Seen organisms of other species over 125% of own radius |
| N6 | Kin | Seen members of its own species (schooling or spacing) |
| N7 | Crowding | Bodies packed within 3 body radii, felt by touch: toward them (clumping) or away (spacing out) |
| N8 | Oxygen | Oxygen, smelled |

- Food-related drives (light, minerals, carrion, smaller) are scaled by **hunger**, so fed organisms relax.
- When nothing is sensed, restlessness (N9) sets a cruising throttle and random turning.
- There are two **senses**, and neither has a direction: what an organism detects is within that sense's radius, all round. **Sight** covers light, other organisms and carcasses, and is widened by eyes. **Smell** covers minerals, oxygen, detritus and temperature, and is widened by antennae. Everyone sees and smells 4 body radii around, without organs. Each eye or antenna widens its own radius, never the other, by its size (a stalk raises it 30%), up to +16 radii (`parts.sense_range`; a pair of full-size ones gives most of it). A part partway from eye to antenna adds to both, by its share of each. (Crowding is touch: 3 body radii, whatever the organs.) Fields (light, water chemistry, temperature) are compared across their sense's radius to find which way is better; bodies and carcasses are noticed anywhere in sight. Only individuals at least ~1/8 of the organism's own size are picked out — a whale doesn't track single bacteria; it swims toward dense food fields instead.
- **Chasing**: of the food in sight (smaller organisms, carcasses), it goes for what its mouth gets to soonest: the gap to the mouth, plus the turn, plus a long detour for anything inside the circle its mouth turns in. Right by its target with no bite for about one full turn (3–20 s), it gives up: for 2–12 s it swims straight on, after only what's ahead (`Pursuit` and `Chase`). Once in a hard turn, it counts food that needs a hard turn the other way as further off, so it doesn't dither between two. A long hunter's front is solid to smaller prey of other species (`clear_fronts`), though bodies otherwise collide as circles round their middles. Food tucked in behind a long body's mouth isn't aimed for (it would be pushed along for ever): it veers off to shake that loose. Smaller food already in a tentacle isn't chased, and while holding something at the surface it levels off to keep its head under water.
- **Lures** are seen as organisms of another species, of the bulb's radius (times its share, for an eye partway to a lure), by everyone but the bearer's own species. They count toward the smaller and larger drives by the same rules as bodies (under 0.8× or over 1.25× the viewer's radius, and at least 1/8 of it). They can't be touched or eaten, and the bearer is seen as usual. Their light is only drawn: it isn't in the light field.
- **Kin** = the same species. Hunters spare their own species unless they're hungry (below 40% reserves they turn cannibal, though not for 20 s after giving birth); a look-alike of another species is prey.

Examples of what the drives can produce: phototaxis (+Light), vent-seeking (+Minerals, +Warmth), hunting (+Smaller), fleeing (−Larger), schooling (+Kin), mats and clumps (+Crowding) or spacing out (−Crowding). There's no drive to swim up or down: bodies float or sink by buoyancy, and the light drive finds the light.

### Modifiers

Up to three **modifiers** (chromosome M) make drives and body parts depend on state. Each reads "when *trigger*, *gene* is *value*", such as "when juvenile, seeks its own kind (100%)". The value **replaces** the gene's own, fading in around the threshold; when two change the same gene, the later slot has the last word. They act on each steering decision, before hunger scales the food drives.

| Code | Trigger | Threshold (0–15) |
|------|---------|------------------|
| 1 | Hungry | Reserves below 95% … 5% |
| 2 | Sated | Reserves above 5% … 95% |
| 3 | Juvenile: hasn't reached adult size yet | — |
| 4 | Adult: has reached it (once is for good), carrying young or not | — |
| 5 | Reproductive: carrying young that are over 5% … 95% grown | |
| 6 | Bitten in the last 2 … 32 s | |
| 7 | Crowded: several others right by it | — |
| 8 | Dark: light below 0.55% … 100% of the surface's at noon (two levels to a halving) | |
| 9 | Bright: light above that | |
| 10 | Emaciated: under 75% of a healthy weight, from starving or being bitten | — |

**Body parts** are targets too: the size of any of the eight part slots, such as "when adult, sheds its flagellum". The genome stays as inherited (species go by it); the body follows.

- A part takes 15 s to go from nothing to full size, or back. Each step up costs what building the body with the bigger part would have, and is paid from whatever energy it has: unlike the body's own growth, it keeps no reserve. Shedding is free and gives nothing back.
- Upkeep, drag and everything the part does go by its size just now. For a part a modifier changes, size 0 is no part at all; other parts are never quite nothing, however small.
- Newborns start with their parts as the *juvenile* (or *adult*, if born full-grown) modifiers have them. The rest grow or shrink from there.
- A modifier belongs to a slot, so it goes on working on a part that turns into another kind. New ones only target parts the organism has.

Below 40% reserves an organism takes its own kind for strangers, so a kin drive does nothing while it's that hungry, modified or not.

---

## 7. Species

- Every organism carries a **species ID** inherited from its parent.
- Distance between genomes = weighted mean of per-gene differences. Color genes weigh 25%, part size and placement 30% (and only when both genomes have a part in that slot), everything else 100%. Each gene contributes at most 0.3 of its range (size up to 0.5; colour genes up to 0.15 after their weight), so one large jump can't make a species on its own: it takes changes in several genes. A different kind of part in a slot counts 0.5; a part partway to another kind counts that share of it, so the distance grows smoothly as the part changes. The symbiosis genes (S), newborn energy, part hue and sex add their differences without counting toward the mean's weight, so genomes that agree on them are exactly as far apart as they were before chromosome S existed. Modifiers are the same: each adds at most 0.3, by how far apart two that do the same job are, or else by how much each changes its gene (so one that does nothing yet doesn't count).
- If a newborn's distance from its species' **founder genome** exceeds the species threshold, it founds a **new species**. The new species records its parent species and founding time. So does a newborn that has grown a kind of part the founder lacked (a changing part counts as the kind it's closer to) big enough to matter: that kind makes up at least `new_part_share` (30%) of its parts by bulk (0.2 + 0.8 × size for every copy, a changing part by its share of each kind), with the bare body counted as `new_part_body` (one) full-size part. So a full-size flagellum on a bare body is a new species, but a tiny eye on it, or a full-size eye among three big parts of other kinds, isn't. The same goes for a newborn whose main diet clearly differs from the founder's (leading it by `diet_margin`); however close their genes, those are a different kind of organism.
- A species is **established** (named, listed, charted) once it reaches 200 living members. Variants that die out before that are forgotten.
- **Names** are generated pseudo-Latin binomials. The genus is inherited unless the distance from the genus founder exceeds a larger threshold or the main diet switches, so related species share a genus name (*Rubrovorax lentus*, *Rubrovorax magnus*). Names describe the organism:
  - **Genus** = prefix + diet root + size ending. The prefix is the body's most striking feature (*Acantho-* spines, *Cirro-* tentacles, *Ommato-* eyes, *Pyro-* heat-loving, *Macro-* large…), or its colour if nothing stands out. A new genus keeps its parent genus's diet root while it eats the same way, so related genera sound related (*Chlorothallus* → *Rhizothallella*).
  - **Epithet:** a founder gets *primigenius* or similar. Every other species is named for what sets it apart from the named species it split from: gaining eyes gives *oculatus*, losing them gives *caecus*. What it is outright counts a little too. Features the genus name already says are avoided, and each feature has synonyms, so siblings differ. Colour and pattern words come next, then about 100 neutral words, then roman numerals.
- The resulting records form a **phylogeny**: parent species, founding and extinction times, peak population.

---

## 8. Environment dynamics and events

| Event | Timescale | Effect |
|-------|-----------|--------|
| Day/night, seasons | Day 10 min; season 15 min (1.5 days); year 1 h | Pulses of light and temperature: reserves, and strategies that last the night, pay off |
| Climate | Days | Global temperature drifts ±8 °C: range shifts, temperature specialists rise and fall |
| Vent lifecycle | Hours | Vents flare, fade and die; new ones open elsewhere. Colonization and founder effects |
| **Upwelling** | ~every 30 min | Minerals and nutrients well up into the sunlit water for 30 min: blooms, and a surface bonanza for chemotrophs and mixotrophs |
| **Plague** | above 60,000 organisms, and one more at once for each 10,000 over that | Strikes the most common species not sick yet (random ones, off by default, only if it holds ≥35% of all life); ~70% of its members die over 10 min. Kill-the-winner keeps any one species from taking over |
| **Rock wall** | ~every 30 h | A wall rises from the seafloor to the surface over about 6 minutes and splits the ocean in two for ~20 h, then sinks. Separated populations drift apart genetically (allopatric speciation), then meet again |
| **Meteor impact** | ~every 48 h | Kills everything within 700 units, releases minerals, and dims the sun by up to 70% for ~4 days (an impact winter) |
| **Extinction is final** | Always | If everything dies, nothing is reseeded: the world goes on empty, and the log says "The last species has gone extinct. Life has ceased in this world." |

## 9. Future extensions

- **More on sex** (the basics are in §5): choosing partners, for example by color, separate sexes, and species defined by who breeds with whom.
- Part kinds that can be combined into new ones (a leg with a fin becomes a flipper), and body parts on carcasses that scavengers can eat separately.
- Viewer interaction: chat commands wired to the existing event triggers (`World::trigger`, also `--trigger` on the command line).
