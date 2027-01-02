# Introduction

Microcosm is a side-on slice of an ocean in which life evolves without help. A new world starts with one kind of organism: a tiny green cell that floats near the surface, photosynthesizes, and has no body parts, so it cannot move. Every other way of living has to evolve from it: swimming, sensing, hunting, scavenging, living off vent minerals, breathing or doing without oxygen, armor, poison, large bodies.

Nothing in the simulation decides what should evolve. Each organism carries a genome. The genome sets its body, its chemistry and its behavior. Offspring inherit the genome with occasional random changes. Organisms whose genomes suit the conditions around them gather more energy, reproduce more, and their genes spread. Those that don't, die out. Species, food webs and extinctions are the result.

This guide explains the rules: the world, its chemistry, the genome, how bodies are built from it, how organisms feed, move, reproduce and die, and how species are recognized and named.

**About the numbers.** Every number in this guide is a default from `configs/default.toml` or a constant in the simulation code. Most of them are rules that can be changed, for a new world or a running one (see *Changing the rules*).

**Units.** Distances are in world *units*. Times are in simulation seconds; at 1× speed a simulation second is a real second. One *tick* is 1/20 of a second, and the simulation runs 20 ticks per second at 1×.

![Organisms near the surface of a world in its seventh game year. The big blue one is a hunter with its last meals still inside it. Every one of them descends from the single green ancestor.](figures/shot-surface.jpg)

# The World

## The ocean

The world is a vertical cross-section of an ocean, seen from the side. The water surface is at the top, the seafloor at the bottom. Rock blocks movement and light. A world's size and terrain come from its *map*. The game ships with one map, **Deep Ocean**: 20,400 units wide, with the water surface 6,000 units above the bottom of the map. The open ocean fills the left 12,000 units. Its floor lies about 4,400 to 4,700 units down, with a trench reaching 5,850. On the right, a cliff rises to a shallow shelf, and beyond it the rock rises above the water as land. Caves and tunnels run through the rock.

![The Deep Ocean map. Grey is rock, blue is open water, dark blue is cave water. Red triangles are the two permanent vents; orange dots are the places where temporary vents can open. The boxes are the four named start areas offered when creating a world.](figures/map-deep-ocean.svg)

The same map can be used with any world seed. The seed decides everything else: where the first organisms start, the currents, which vents open when, and when events strike.

| Region | Depth | What sets it apart |
|---|---|---|
| Sunlit surface | 0–500 | Most light, warmest water, strongest currents. Photosynthesizers crowd here and shade each other. |
| Twilight water | 500–2,500 | Light fades to about 1% of the surface level by 2,660 units. The water is near 6 °C by 1,500. |
| Deep water | 2,500 to the floor | Dark and about 4 °C. Rich in nutrients, poorer in oxygen. Marine snow falls through it and piles up on the floor. |
| Deep floor | 4,200–5,850 | Six fixed points where temporary vents open |
| Cliff | 500–4,600 | The steep wall at the right of the open ocean (x ≈ 11,000–12,500), from the deep floor up to the shelf. A permanent vent sits on it about 2,240 units down. |
| Shelf | 480–910 | A rock shelf from x ≈ 12,500 to 16,500 under 480 to 910 units of water, which gets about 20–45% of the surface light. A permanent vent sits in a hollow in its floor, about 850 units down. |
| Caves | in the rock | Hollow chambers and tunnels. Their water is dark and keeps filling with detritus: a home for scavengers that do without oxygen. Narrow entrances keep large bodies out. |

![The ocean from the side. Each dot is an organism; most live in the sunlit water at the top. The glows on the deep floor are vents.](figures/shot-world.jpg)

## Time

| Period | Length at 1× | Effect |
|---|---|---|
| Tick | 1/20 s | One step of the simulation |
| Day | 10 min (600 s) | Sunlight rises and falls. Night keeps 20% of noon light. A world starts at 07:00. |
| Season | 1.5 days | Spring, summer, autumn, winter |
| Year | 6 days (1 hour) | Sunlight varies ±30% and surface temperature ±6 °C over the year |
| Climate | many years | A slow random walk of global temperature, up to ±8 °C, plus warming from CO₂ in the air |

![Sunlight at the surface over one day. The sun rises and sets quickly; most of the day is either full daylight or night.](figures/chart-day.svg)

## Light

Sunlight enters at the surface and is traced straight down each 16-unit column of water. Water absorbs it steadily: light halves every 400 units of depth. Rock stops it completely.

Bodies absorb light too. Each body intercepts light in proportion to its width and its *absorptance*: 0.1 for any body, plus 0.8 × its photosynthesis capability (see *Diet*). Light absorbed by photosynthetic pigment becomes energy for that organism. Light absorbed by the rest of the body is lost. What passes through continues down. A dense bloom at the surface therefore shades everything below it, and the shadow is visible in the game.

Lures (a body part) glow, but only to look at: their light feeds nothing and draws nothing.

## Temperature

Surface water is 20 °C on average, plus the season (±6 °C), the climate drift (up to ±8 °C) and greenhouse warming. Below the surface the temperature falls toward 4 °C, closing about two thirds of the gap by 700 units down. Vents heat the water around them by up to 45 °C, fading over about 300 units.

![The usual conditions at each depth. Organisms change the water constantly; these are the profiles the water returns to when left alone.](figures/chart-depth.svg)

## Currents

Water moves in slow gyres everywhere (about 3,000 units across, up to 3 units per second) and in faster eddies in the top 450 units (about 450 units across, up to 8 units per second, strongest at the surface). The flow pattern shifts over minutes. It neither piles water up nor empties it out, and it never flows out through the surface. Everything that isn't anchored drifts with it, including dead bodies.

## Vents

Hydrothermal vents pour hot, mineral-rich, oxygen-free water into the deep.

- A vent at full strength releases 30 units of mineral energy per second. Half pours out at the vent and rises in a plume at 4 units per second. The other half seeps out over 240 units around its base.
- Vents also release CO₂ and nutrients, and remove oxygen from the water around them.
- The two **permanent vents** on Deep Ocean never fade.
- Up to three **temporary vents** are open at a time. Each opens at one of the six vent points on the deep floor, lasts 2 to 8 hours, flares up over the first tenth of its life and fades out over the last 30%, and has its own peak strength (60–140%).

![The permanent vent on the shelf (the orange glow) and the crowd of organisms living off its minerals and warmth. Its plume rises as dark smoke.](figures/shot-vent.jpg)

# Water Chemistry

The water carries eight substances, each stored on a grid of cells. Organisms sense them, use them, and release them.

| Substance | Grid cell | Comes from | Is removed by |
|---|---|---|---|
| Light | 16 units | The sun | Water, bodies, rock |
| Temperature | 64 units | Surface, depth, vents | — (recomputed every second) |
| Minerals | 32 units | Vents, rotting detritus, meteor impacts, upwellings | Chemosynthesis, sulfur photosynthesis, slow precipitation |
| Detritus | 16 units | Corpses, uneaten scraps, fermentation waste, caves | Scavengers, rotting |
| Oxygen | 32 units | Photosynthesis, the air | Breathing, rotting, vents |
| CO₂ | 32 units | Breathing, fermenting, rotting, vents | Photosynthesis, the air |
| Nutrients | 32 units | Deep water, rotting marine snow, excretion, vents, upwellings | Uptake by organisms |
| Toxin | 32 units | Toxic organisms | Breaks down (half-life about 14 s) |

All of them spread (diffuse) through the water. Rock cells hold nothing.

![The chemistry map (key M) showing oxygen, in the same view. Purple water holds little or no oxygen, blue is normal, pale cyan is richer than normal. The vents on the deep floor leave oxygen-free water around them, and the tunnels in the rock are oxygen-poor.](figures/shot-oxygen.jpg)

## Oxygen, CO₂ and the air

Oxygen and CO₂ are measured so that 1.0 is water in balance with today's air. Photosynthesis makes oxygen and uses CO₂. Breathing and rotting use oxygen and make CO₂.

The top layer of water exchanges gases with the **air**, which holds two global levels: oxygen and CO₂ (1.0 = today's). The air is large, so it changes over days. CO₂ in the air warms the climate by 3 °C for every doubling. A world can be started with almost no oxygen in the air (`initial_oxygen = 0.05`); its life then has to oxygenate the planet.

Deep water slowly returns toward its usual make-up: less oxygen (0.7) and more CO₂ (1.3) than surface water. This stands in for ocean circulation the simulation doesn't model.

## Minerals, detritus and marine snow

**Minerals** are chemical energy dissolved in the water. Chemosynthesizers live on them. They come from vents and from rotting detritus, and slowly precipitate out (0.4% per second).

**Detritus** is dead organic matter: bodies, scraps and waste. It sinks at 3 units per second as **marine snow** and piles up on the seafloor. It rots at 0.15% per second. Rotting uses oxygen and releases CO₂ and minerals. Where oxygen is scarce, it rots at half the speed and releases nearly twice the minerals (sulfides). Scavengers eat detritus.

## Nutrients and the biological pump

Building body mass takes nutrients: one unit of nutrients per unit of mass. Organisms take nutrients from the water, make them, or eat them in other bodies.

When an organism dies, the nutrients in its body go into its carcass. As the carcass rots they are bound into marine snow, sink with it, and are released into the water wherever the snow rots, mostly deep down. Life near the surface therefore keeps carrying nutrients into the deep. Blooms empty the sunlit water of nutrients while the deep fills up, until upwellings, vents and slow mixing bring them back. What a living organism excretes stays where it is, so animals that feed near photosynthesizers fertilize them.

![The nutrient cycle.](figures/diagram-nutrients.svg)

## Toxin

Organisms with the Toxin gene leak poison into the water: 0.05 × Toxin × radius per second. It spreads and breaks down by 5% per second. Toxin damages organisms in proportion to its concentration, and small bodies suffer more (damage is divided by 1 + radius ÷ 8). It matters mostly in dense blooms of a toxic producer, the equivalent of a red tide.

Toxin carries the color of the organisms that made it. Organisms whose hue matches it closely are immune: the producers themselves, their relatives, and look-alikes of the same color. The Resistance gene blocks up to 90% of the damage from any toxin.

# The Genome

## Structure

A genome is 84 bytes. **Each byte is one gene**, and each gene means one thing. The bytes are grouped into eleven chromosomes, each named by a letter. Genomes are written in hexadecimal, two digits per byte (`00` to `FF`, or 0 to 255):

```
B:20A050200000 C:55C00000 D:FF000000 G:E0FF80000000 H:2030 N:80808080808080808000
P:00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
R:FF00B08000 T:80A0 S:00000000 M:000000 000000 000000
```

![The ancestor's genome: 84 bytes in eleven chromosomes. Genes are numbered within their chromosome: B0 is the first byte of B, N9 the last byte of N.](figures/diagram-genome.svg)

| Chromosome | Genes | Controls |
|---|---|---|
| **B** Body | 6 | Size, buoyancy, energy storage, lifespan, shape, segments |
| **C** Color | 4 | Hue, saturation, pattern, tint of the parts |
| **D** Diet | 4 | Photosynthesis, chemosynthesis, scavenging, hunting |
| **G** Chemistry | 6 | Breathing, oxygen release, nutrients, toxin |
| **H** Health | 2 | Healing and toughness |
| **N** Nature | 10 | Behavior: nine drives and restlessness |
| **P** Parts | 32 | Up to eight body parts, four bytes each |
| **R** Reproduction | 5 | Offspring size, brood size, when to breed, energy given to the young, mating |
| **T** Temperature | 2 | Preferred temperature and tolerance |
| **S** Symbiosis | 4 | Surviving being swallowed, living inside a host, digesting what lives inside |
| **M** Modifiers | 9 | Up to three rules that change a drive or a body part with the organism's state, three bytes each |

Most genes are read as a fraction from 0 (`00`) to 1 (`FF`). The nine drive genes are *signed*: `80` means zero, lower values mean "away" and higher values mean "toward".

There are no animal or plant genes. An organism's way of life is the sum of what its genes do, so "predator", "plant" or "oxygen producer" are outcomes, not categories.

## Upkeep: every ability costs energy

An organism burns energy all the time just to stay alive (its *basal metabolism*, see *Life*). Most genes add to it. Each such gene adds its *upkeep* times its strength to a multiplier, **U = 1 + the sum of all upkeep**, and basal metabolism is multiplied by U. A bare body with nothing switched on has U = 1. The ancestor has U ≈ 2.07. Upkeep for diet genes is charged on the effective capability rather than the raw byte (see *Diet*). Body parts have their own upkeep.

## Gene reference

In the tables, *g* is the byte (0–255) and *f* = g ÷ 255.

### B — Body

| Gene | Name | Meaning | Upkeep |
|---|---|---|---|
| B0 | Size | The radius it grows to at full term, just before it gives birth (see *Life*) = 2^(g ÷ 32). Every `20` more doubles the radius: `00` = 1, `20` = 2, `40` = 4, `60` = 8, `80` = 16, `A0` = 32, `C0` = 64, `E0` = 128, `FF` ≈ 250. Mass = radius². | — |
| B1 | Buoyancy | Signed. `00` sinks, `80` neutral, `FF` floats. Heavy body parts pull it down. Drift speed = buoyancy × 3 × √radius units per second. | 0.3 f |
| B2 | Reserves | Energy storage = (0.3 + 2.7 f) × mass, not counting what it has grown for its young | 0.3 f |
| B3 | Longevity | Lifespan = 300 s × √radius × (1 + 3 f) | 0.4 f |
| B4 | Elongation | From round (`00`) to 4 times as long as wide (`FF`), keeping the same area, tapering toward the tail | — |
| B5 | Segments | 1 + (g × 6 ÷ 256): 1 to 6 segments | 0.05 per extra segment |

### C — Color

| Gene | Name | Meaning |
|---|---|---|
| C0 | Hue | 0–360° around the color wheel |
| C1 | Saturation | 20–100% |
| C2 | Pattern | Top 2 bits: plain, spots, stripes or rings. The rest: the pattern's scale. |
| C3 | Part hue | Lays a tint over the body's color on the parts, mixed in at 40%. The value is how far around the color wheel the tint is from the body: `00` the same, `40` a quarter of the way, `80` opposite, `FF` almost back again. Fronds take on only part of it, over the color of their pigment. |

Color has no upkeep and no effect except through toxin immunity (see *Toxin*) and recognition by name. The color genes mutate three times as often as other genes, so lineages that split drift apart in color, which makes them easy to tell apart on screen.

### D — Diet

| Gene | Name | Food | Upkeep |
|---|---|---|---|
| D0 | Photosynthesis | Light | 0.3 × capability |
| D1 | Chemosynthesis | Dissolved minerals | 0.3 × capability |
| D2 | Scavenging | Detritus and carcasses | 0.3 × capability |
| D3 | Hunting | Live organisms | 0.3 × capability |

The diet genes are explained in *Feeding*.

### G — Chemistry

| Gene | Name | Meaning | Upkeep |
|---|---|---|---|
| G0 | Respiration | Share of energy needs met by breathing oxygen. The rest is fermented. | — |
| G1 | Oxygenic | Share of photosynthesis that uses CO₂ and releases oxygen. The rest uses minerals instead and releases none. | — |
| G2 | Nutrient uptake | Rate of taking nutrients from the water | 0.2 f |
| G3 | N-fixation | Makes nutrients from energy | 0.2 f |
| G4 | Toxin | Leaks poison; makes the body poisonous to eat. Values below `06` do nothing. | 0.3 f |
| G5 | Resistance | Ignores up to 90% (0.9 f) of toxin damage | 0.2 f |

### H — Health

| Gene | Name | Meaning | Upkeep |
|---|---|---|---|
| H0 | Regeneration | Heals 0.2–5% of max HP per second, at 1.5 energy per HP | 0.2 f |
| H1 | Toughness | Max HP = (0.3 + 1.7 f) × mass | 0.3 f |

### N — Nature

| Gene | Drive | Responds to |
|---|---|---|
| N0 | Light | Brightness |
| N1 | Warmth | Temperature |
| N2 | Minerals | Mineral concentration |
| N3 | Carrion | Detritus and carcasses |
| N4 | Smaller | Organisms of other species under 80% of its own radius, and lures that look like them |
| N5 | Larger | Organisms of other species over 125% of its own radius |
| N6 | Kin | Members of its own species |
| N7 | Crowding | Bodies packed within 3 body radii, felt by touch |
| N8 | Oxygen | Oxygen concentration |
| N9 | Restlessness | Cruising speed and random wandering when nothing is sensed (not signed) |

Drives are signed: `80` is indifferent, and they reach full strength at `C0` (toward) and `40` (away). Their effect is described in *Behavior*.

### P — Parts

Eight slots of four bytes each. See *Body Plans*.

### R — Reproduction

| Gene | Name | Meaning |
|---|---|---|
| R0 | Offspring size | Newborn mass = 0.5 × 2^(−(255 − g) ÷ 32) × full-term mass. `FF` = 50% (splitting in two), `E0` ≈ 26%, `C0` ≈ 13%, `80` ≈ 3%, `00` ≈ 0.2%. Never smaller than radius 0.5, so the smallest organisms have at most two young at a time |
| R1 | Brood size | 1 + (g ÷ 32, rounded down): 1 to 8 offspring at a time |
| R2 | Patience | Breeds once reserves are at least (30 + 70 f)% full |
| R3 | Newborn energy | How full a newborn's energy store is at least, paid by the parent. `00`: born with none, `80`: half full |
| R4 | Sex | Chance, each time it is ready to breed, that it looks for a partner before budding. `00`: always buds alone. See *Mating* |

### T — Temperature

| Gene | Name | Meaning | Upkeep |
|---|---|---|---|
| T0 | Preferred | 0–40 °C | — |
| T1 | Tolerance | ±1 to ±15 °C, plus up to ±1 °C for each shell plate | 0.4 f |

### S — Symbiosis

See *Living inside a host*.

| Gene | Name | Meaning | Upkeep |
|---|---|---|---|
| S0 | Resist digestion | Chance of surviving being swallowed whole, to live inside the hunter: 15% × f, less the hunter's digestion. None inside its own species | 0.15 f |
| S1 | Share | Living inside a host: the share of what it makes, and of the nitrogen it fixes, that it gives the host | — |
| S2 | Take | Living inside a host: draws up to 2 × f × its own basal metabolism per second from the host's reserves | — |
| S3 | Digest | As a host: a 5% × f chance per second of digesting each thing inside it, less that thing's resistance | 0.15 f |

### M — Modifiers

Three slots of three bytes each. See *Modifiers* under *Behavior*.

| Byte | Name | Meaning |
|---|---|---|
| M1.0, M2.0, M3.0 | Trigger | Low four bits: the state that turns it on (0 = empty slot). High four bits: how much of it that takes, 0 to 15 |
| M1.1, M2.1, M3.1 | Target | The gene it changes: 0–8 a drive (N0–N8), 9 restlessness (N9), 10–17 the size of a part (slots P1–P8), 18 how often it mates (R4) |
| M1.2, M2.2, M3.2 | Value | What that gene counts as while the modifier is on, written as the gene itself is |

Modifiers have no upkeep of their own. Genomes from older versions of the game still load: chromosomes S and M and the newer genes start at `00`, except Newborn energy (R3), which starts at `80`.

## The ancestor, decoded

Every new world begins with 2,000 copies of this genome, placed in the chosen start area.

| Genes | Bytes | Meaning |
|---|---|---|
| B | `20 A0 50 20 00 00` | Radius 2. Floats gently. Stores 1.15× its mass in energy. Lives about 580 s (just under a game day). Round, one segment. |
| C | `55 C0 00 00` | Green (120°), 80% saturated, plain, parts in the body's own color |
| D | `FF 00 00 00` | Pure photosynthesis |
| G | `E0 FF 80 00 00 00` | Breathes oxygen for 88% of its needs. All its photosynthesis releases oxygen. Takes up nutrients at half rate. No fixation, no toxin, no resistance. |
| H | `20 30` | Heals 0.8% of max HP per second. 0.62 HP per unit of mass (fragile). |
| N | `80 80 80 80 80 80 80 80 80 00` | No drives. Never wanders. |
| P | all `00` | No parts: it cannot swim, turn or grip, and sees and smells only 4 body radii around it. |
| R | `FF 00 B0 80 00` | Splits in two (one half-size offspring) once it has doubled its size and its reserves are 78% full. The young start with at least half their energy. Never looks for a partner. |
| T | `80 A0` | Prefers 20 °C, tolerates ±9.8 °C |
| S | `00 00 00 00` | Always digested when swallowed. Never digests anything. |
| M | all `00` | No modifiers: it behaves the same whatever its state. |

The optional *vent ancestor* (`population.vent_ancestor`) starts a second lineage at the vents. It is off by default: life has to reach the vents on its own.

# Body Plans

## Body shape

Every body is an ellipse with a front. Its **mouth** is at the front of the head.

- **Elongation** (B4) stretches the body from round to four times as long as wide, keeping its area. Long bodies taper toward the tail. They slip through the water lengthwise with up to 45% less drag but have more drag sideways, and they turn more slowly.
- **Segments** (B5) divide the body into 1 to 6 beads. Each extra segment makes the body 50% longer, costs 5% upkeep, makes building the body 10% more expensive, and slows turning. The head segment is slightly wider and holds the nucleus.

![Elongation 00, 3F, 7F, BF and FF (top); 1, 2, 4 and 6 segments (bottom).](figures/strip-shape.png)

## Part slots

Chromosome P holds eight part slots of four bytes each: **type**, **size**, **place** and **form**. A slot whose type has kind 0 is empty.

![The four bytes of a part slot.](figures/diagram-part-bytes.svg)

**Type.** The low four bits pick the kind of part (1 to 15, listed in the catalog below). The high four bits set its symmetry: 0 is a single part, 1 a mirrored pair, 2 to 5 a ring of 3 to 6 copies spaced evenly around the body.

**Size.** From `00` to `FF`. Size sets the part's strength and length, and how elaborate it looks: a small eye is a pigment spot, a large one a camera eye.

![A pair of eyes from size 00 to FF.](figures/strip-eye-sizes.png)

**Place.** The top three bits say where the part grows: 0 to 5 on segment 1 to 6 (counting from the head; a body with fewer segments uses its last one), 6 on every segment, 7 on the tip of the part before it (the nearest earlier slot that has one; with none, on segment 1). The low five bits are the angle, 0 to 31, around the attachment point.

![Placement angles around a body facing right. 0 is straight ahead, 16 straight back. A mirrored pair at angle a also has a copy at −a; a ring spreads its copies evenly starting from a.](figures/diagram-placement.svg)

**Form.** The top two bits pick a path to a related kind of part, and the low six bits say how far along it the part has changed, from 0 (not at all) to 63 (almost all the way). See *Parts that change kind* below.

Symmetry and repetition multiply a part. A mirrored pair of legs on every segment of a four-segment body is eight legs. Parts placed on the previous part build trees: an eye on a stalk, fronds on tentacles, a tentacle on every copy of a ring of stalks. An organism can carry at most 48 part instances.

## Parts that change kind

A part can slowly turn into a related kind, and every step on the way works a little. A whip thickens into a grasping arm, a leaf stiffens into a paddle, a light-sensing eye starts to glow. Biologists call this *exaptation*: a structure that evolved for one job taken up for another.

![Parts changing kind, from not at all (left) to almost all the way (right): a flagellum into a tentacle, a cilia band into a fin, an eye into a lure, spines into shell plates.](figures/strip-forms.png)

Each kind is related to one to four others:

![The paths between part kinds. A part can change along any line, in either direction.](figures/diagram-part-paths.svg)

The form byte's path bits pick one of four paths. Each line in the diagram is one path setting at both of its ends, and a kind's unused settings lead nowhere. So a kind with few relatives is as hard to leave as it is to reach. Left to chance alone, every kind would end up equally common, however many kinds can turn into it.

A part partway along does both kinds' jobs, by its share of each, a little worse than that: 15% worse halfway, less nearer either end, and not at all at the ends (`form_penalty`). A part 40% of the way from flagellum to tentacle pushes with 60% of a flagellum's strength and grips with 40% of a tentacle's, each a little weaker. Its length, width, mass, upkeep and drag are in between too. Every pair of related kinds has its own in-between look: a flagellum's hairs draw in as it thickens and grows rings and suckers, cilia fan out and grow a web into a fin, a leaf's veins swing round into a fin's rays, an eye rises on a stalk as light spreads from its pupil, a spine flattens and curves into a shell plate, an arm's tip splits into a holdfast's roots, and those roots fuse into a spine.

A part counts as the kind it's closer to: for drawing it in front of or behind the body, counting eyes and antennae, and species (see *Species*).

## The part catalog

Fifteen kinds of part. *Length* is in body radii, from size `00` to size `FF`. *Mass*, *upkeep* and *drag* are for one part at full size (`FF`). A smaller part has less, but never less than a fifth: it has 0.2 + 0.8 × (size ÷ 255) of each, so 20% at `00`, 60% at `80` and 100% at `FF`. Each copy (in a pair, a ring, or on every segment) counts separately.

| Kind | Job | Length | Mass | Upkeep | Drag |
|---|---|---|---|---|---|
| 1 Flagellum | Swims by pushing the body away from the side it is on. Best on small bodies. | 0.6–2.4 | 0.02 | 0.12 | 0.02 |
| 2 Cilia band | A little thrust across its axis, turning, filter feeding. Best on small bodies. | 0.15–0.4 | 0.02 | 0.10 | 0.05 |
| 3 Tentacle | Grabs one thing within its own length of its base and drags it to the mouth. Also grips and filters. | 0.7–3.2 | 0.05 | 0.12 | 0.12 |
| 4 Frond | Catches light over a wider span and takes up nutrients. Heavy drag: frond-bearers swim slowly. | 0.5–2.7 | 0.06 | 0.05 | 1.00 |
| 5 Fin | Swims across its axis and steers. Best on large bodies. | 0.35–1.25 | 0.06 | 0.10 | 0.04 |
| 6 Tail fluke | Powerful swimming away from where it points. Best on large bodies. | 0.35–1.15 | 0.10 | 0.15 | 0.03 |
| 7 Leg | Walks on rock and rows through water, both across its axis; grips against currents | 0.5–1.8 | 0.08 | 0.12 | 0.10 |
| 8 Holdfast | Anchors to rock (16 × the nutrient uptake there) or to a much bigger organism; makes it hard to swallow while attached | 0.3–1.3 | 0.06 | 0.05 | 0.15 |
| 9 Stalk | Raises what grows on its tip: eyes, antennae and fronds there work 30% better. Almost free. | 0.4–2.0 | 0.01 | 0.002 | 0.005 |
| A Eye | Widens sight all round: light, organisms, carcasses | 0.16–0.6 | 0.02 | 0.08 | 0.01 |
| B Antenna | Widens smell all round: chemicals, temperature | 0.5–2.7 | 0.02 | 0.08 | 0.03 |
| C Lure | Passes for a small creature the size of its bulb. Organisms drawn to smaller ones swim toward it. | 0.5–2.1 | 0.03 | 0.12 | 0.05 |
| D Spine | Hurts attackers on the side it faces | 0.2–1.0 | 0.04 | 0.06 | 0.08 |
| E Jaw | Bite strength. Works best facing forward. | 0.25–0.85 | 0.06 | 0.10 | 0.04 |
| F Shell plate | Armor on the side it faces; insulation. Heavy. | 0.08–0.33 | 0.12 | 0.12 | 0.10 |

Part upkeep is multiplied by 1.5 before it is added to U. For example, a pair of eyes at size `80` adds 2 × 0.08 × 0.6 × 1.5 ≈ 0.14 to U. Part mass is a fraction of body mass: it makes the body more expensive to build and makes it sink (buoyancy drops by 1.5 × total part mass).

![Each part kind at full size (FF) on a radius-4 body facing right. Tentacles are a ring of 3, spines a ring of 6, shell plates a ring of 5; most others are mirrored pairs.](figures/strip-parts.png)

## What parts add up to

When an organism is born, its parts are laid out on its body and summed into a few numbers. These stay the same for life, unless a modifier changes a part's size (see *Modifiers*). Most of them (armor, spikes, jaws, grip and the two sense bonuses) grow with diminishing returns, 1 − e^(−x): the first part helps most.

### Swimming

A movement organ does not push the body one fixed way. It allows movement along certain directions relative to the body, depending on which way it points.

![How each kind of movement organ moves the body.](figures/diagram-thrust.svg)

- **Pushing** (flagellum, tail fluke): away from the side the organ is on. A flagellum trailing behind drives the body forward; one at the front drives it tail-first.
- **Across** (fin, cilia band, leg): perpendicular to the organ. Fins on the sides row the body forward and back. Legs pointing down move it forward.
- **Along** (tentacle): a little movement along the tentacle's own axis, either way.

Thrust is summed in eight directions around the body. In each direction, swimming strength = 1 − e^(−thrust ÷ drag). Drag comes from the body's shape and from every part. Top speed = swimming strength × 20 × √radius units per second, reduced by up to 15% by shell armor.

Organ efficiency depends on body size. Flagella and cilia work well on microbes and fade above a radius of about 8. Fins and flukes work at 30% on the smallest bodies and approach full strength on large ones.

| Organ | Thrust per unit of size | Turning per unit of size |
|---|---|---|
| Flagellum | 1.0 × small-body efficiency, pushing | 0.3 |
| Cilia band | 0.35 × small-body efficiency, across | 0.4 |
| Tentacle | 0.1, along | 0.1 |
| Fin | 0.5 × large-body efficiency, across | 0.6 |
| Tail fluke | 1.4 × large-body efficiency, pushing | 0.2 |
| Leg | 0.3 swimming and 0.8 walking, across | 0.15 (0.5 while walking) |

![Efficiency of the two families of swimming organs by adult body radius.](figures/chart-swimmers.svg)

### Moving and turning

Each tick, an organism moves in whichever direction its organs allow that gets it closest to where it wants to go, and turns so that its best direction points there. Forward swimmers face their target. A body that swims best sideways travels sideways.

Turning needs an organ to turn with: flagella, cilia, tentacles, fins, flukes, or legs while walking. A body without any keeps its orientation forever. Turn rate is 0.1 to 6 radians per second depending on the summed turning, and is lower for long and segmented bodies.

### Walking, gripping and anchoring

Only organisms with legs, tentacles or holdfasts check whether they touch rock (within 1.5 radii plus 2 units).

- **Legs** walk on rock and the seafloor at up to 20 × √radius units per second, when that is faster than swimming. Walking costs less energy than swimming.
- **Grip** (legs, tentacles, holdfasts) resists the current and buoyancy while touching rock.
- **Holdfasts** anchor the organism when it touches rock and isn't swimming off (throttle under 30%). An anchored organism does not move at all. Its offspring settle beside it, which builds reefs and kelp-like forests.
- **Latching on.** A holdfast also holds on to a much bigger organism: one the holder touches whose radius is at least 6.7 times its own (`latch_max_radius`, 15% of its radius). It sits on the outside of that body, holdfast inward, and is carried wherever it goes. It lets go when it swims off, when it outgrows the limit, or when the bigger organism dies. It draws no extra nutrients there: only rock gives those.
- **Room to hold on.** Those holding on to the same body can overlap by at most 20% of the smaller one's width (`latch_overlap`). Beyond that, the smaller lets go.
- **Being pulled off.** A tentacle pulls off what holds on to its own body or to its prey, after about a second of steady pulling (`latch_pull_time`; longer for a weak tentacle, shorter for a weak holdfast). A hunter then eats it. Anything else pushes it away. It can't hold on to a body again for 3 seconds. A hunter without tentacles doesn't go after what holds on to its own body, unless it's in reach of its mouth.
- **Hard to swallow.** While attached, to rock or to an organism, it is 3 times harder to swallow whole. Bites hurt it as usual.

### Sensing

An organism has two senses. Each reaches the same distance in every direction.

| Sense | Detects | Widened by |
|---|---|---|
| Sight | Light, other organisms (and lures that pass for them), carcasses | Eyes |
| Smell | Minerals, oxygen, marine snow, temperature | Antennae |

Without any organs, both reach 4 body radii. Each eye adds to sight only, and each antenna to smell only, up to +16 body radii; a pair of full-size ones gives most of it. Parts on a stalk count 30% more. Each radius is capped at 1,200 units.

Selecting an organism draws both around it: sight as a blue ring, smell as a dashed orange one. Bodies packed right around an organism are felt by touch, within 3 body radii, whatever its organs (see *Drives*).

### Armor, spines and jaws

Shell plates and spines protect the side they face: front, left, back or right. A plate mostly guards its own side and adds a little (15%) to all sides. A shell on the back protects against chasers but not against a head-on attack. Each plate also widens the tolerated temperature range by up to ±1 °C.

Jaws add bite strength. A jaw facing forward counts fully; one facing sideways or back counts at 15%.

# Life

## Size, mass and growth

A healthy body's mass is its radius squared. Organisms grow by investing surplus energy, at up to 5% of their mass per second. Each unit of new mass costs 1.25 energy (more with heavy parts or extra segments) and one unit of nutrients. They keep half of their energy reserves as a buffer and invest the rest.

An organism goes through up to three stages:

- **Juvenile**: until it first reaches its adult mass. Once grown up, it stays an adult.
- **Adult**: at its adult mass. That is its full-term mass (set by the Size gene) less the young it can carry, which take up at most half of it.
- **Reproductive**: whatever it grows beyond its adult mass is its young. At *full term* it is as big as it gets, and ready to give birth. That takes it back to its adult size, and it starts on the next brood.

A cell that splits into two equal halves makes two adults, so it has no juveniles. The smaller the young are born, the longer they stay juveniles. A juvenile is smaller than its parents, so it can eat different food and be eaten by different hunters.

**Losing weight.** An organism that starves or is bitten gets lighter, not smaller. What it had grown for its young goes first, then its own weight. Under 75% of a healthy weight for its size it is **emaciated**, and looks wrinkled and slightly sunken. Once it has energy to spare again, it fills out before it grows.

## Energy

Energy is stored in reserves, up to (0.3 + 2.7 × Reserves) × mass. What it has grown for its young doesn't add to this. Each second an organism needs:

```
basal     = 0.003 × mass^0.75 × U × (1 + 0.5 × temperature stress)
movement  = 0.003 × mass^0.75 × 3 × effort × throttle²
```

*Effort* is swimming strength × drag (walking is cheaper). *Throttle* is how hard it is swimming, 0 to 1. Because metabolism grows with mass^0.75, large organisms are cheaper per unit of mass but need more in total. (Rule: `size_scaling` sets the 0.75. Lower makes big bodies cheaper to run and barely changes the smallest.)

Gains come from feeding (see *Feeding*). When reserves run out, the organism burns its own body for energy, down to 40% of its healthy weight (`wasting_floor`). After that the shortfall comes out of its HP, and it starves.

Energy enters the world only as sunlight and vent minerals and leaves as metabolic heat. Population limits are not set anywhere; they come from competition for that energy.

![Where energy goes. Every organism also loses energy as heat through its metabolism.](figures/diagram-energy.svg)

## Breathing and fermenting

Energy needs are met by breathing oxygen or by fermenting.

- An organism breathes oxygen for up to its Respiration share (G0) of its needs, if the water has enough. Below 25% of normal oxygen, breathing falters.
- Everything else is fermented. Every organism can ferment at least 25% of its needs, plus whatever share it doesn't breathe. Fermenting costs 60% more, and half of that extra leaks into the water as organic waste (detritus).
- Needs that neither can meet **suffocate** the organism: up to 20% of max HP per second.
- **Strict fermenters** (Respiration below `80`) are poisoned by oxygen above half the normal level.

Breathing uses oxygen and gives off CO₂. Fermenting gives off CO₂ and waste. Aerobes are cheap to run but die in dead zones. Fermenters live where oxygen is scarce but pay more for everything. Mixes pay a little more everywhere.

## Temperature

Temperature stress *s* = ((water temperature − preferred) ÷ tolerance)². It raises basal metabolism by 50% × *s* (at most ×3). Beyond the tolerance (*s* > 1), it also costs 5% of max HP per second for each unit of *s* above 1.

![Effect of water temperature away from the preferred temperature, in units of the organism's tolerance.](figures/chart-temperature.svg)

## Health and death

Max HP = (0.3 + 1.7 × Toughness) × mass. HP is lost to starvation, suffocation, temperature, poison, bites and spikes, and healed by Regeneration at 1.5 energy per HP.

| Cause | How |
|---|---|
| Starvation | Out of energy, with no more body weight to burn |
| Old age | Past its lifespan, a 20% chance of dying each second |
| Eaten whole | Engulfed by a hunter, or digested by its host. Leaves no carcass. |
| Predation | Killed by bites |
| Temperature | Water too far outside its tolerance |
| Spikes | Hurt by the spines of prey it attacked |
| Suffocation | Not enough oxygen for its breathing, not enough fermentation to make up for it |
| Poison | Toxin in the water, oxygen (for strict fermenters), or toxic prey |
| Disease | A plague (see *Events*), or offspring bursting out of it (see *Living inside a host*) |
| Catastrophe | A meteor impact |

## Carcasses

Every death except being eaten whole leaves a **carcass**: a grey, emptied copy of the organism, parts included, that has burst open. Some have a side blown out, some are split, some have half crumbled away, and some have run out through a small hole and left their skin. It sinks at 2 × √radius units per second and drifts with the current. It holds the body's energy (1 per unit of mass, plus whatever reserves were left) and its nutrients.

Carcasses rot into detritus and marine snow. Small ones rot fast, within about a minute; large ones last much longer, so the carcass of a giant feeds a seafloor community for a long time. Scavengers and hunters can eat carcasses on contact, and the bites show.

Click a carcass to see what species it was and how much energy and nutrients are left in it.

![A body bursting open as it dies (first three), the four ways a carcass can look, and two that have been partly eaten.](figures/strip-dying.png)

# Feeding

## Diet genes and mixed diets

The four diet genes (D0–D3) set how well an organism uses each food source. Mixing diets has a cost. With *x* the four genes as fractions, each diet's effective **capability** is

```
capability_i = x_i × (1 − 0.5 × the sum of the other three diet genes)
```

A specialist with one gene gets its full value. A small second diet works almost linearly and costs the main diet little. Full generalists lose overall: two full diets give 0.5 each, 1 in total, where two specialists would have 2.

Each pair of diets can also have an extra penalty of its own, set in the rules (`photo_hunt_penalty` and so on): each of the two loses a further penalty × the other's gene. Normally only photosynthesis with scavenging has one, 0.1, because they get in each other's way. The other five pairs are at 0.

Upkeep is charged on capability, not on the raw gene, so a weak unused diet gene is cheap. Such genes drift at random, unnoticed, until conditions make them useful.

Hunting capability below 0.05 does nothing.

![What a second diet gene does to a full specialist.](figures/chart-diets.svg)

## Photosynthesis

A photosynthesizer gains the light absorbed by its pigment in its light cells: pigment absorptance = 0.8 × photosynthesis capability. Light is caught over the body's width, widened by fronds (each unit of frond length adds 45% of the body's width). Without fronds, large photosynthesizers catch little light for their mass.

The Oxygenic gene (G1) splits photosynthesis in two:

- **Oxygenic** (share G1): uses CO₂ and releases oxygen. It slows when CO₂ runs low.
- **Sulfur-based** (the rest): uses minerals instead and releases no oxygen. It needs minerals in the water, so it works near vents and in rotting zones.

## Chemosynthesis

Chemosynthesizers absorb dissolved minerals: 20 × capability × radius × mineral concentration per second, which depletes the water. Uptake grows with the radius, not the mass, so small bodies do best per unit of mass. Each organism feeds from the 32-unit grid cell it is in. When the organisms in a cell want more than the cell holds, each gets the same fraction of what it asked for, so the cell is emptied and bigger feeders still get more. Nutrient uptake and filtering marine snow are shared the same way.

## Scavenging

Scavengers eat in two ways.

- **Eating marine snow**: filtering detritus from the water and the sediment, at 12 × capability × radius × (1 + filter) × concentration per second. Cilia bands and tentacles raise *filter*. Swimming sweeps more water.
- **Eating carcasses**: in front of the mouth, at 0.5 × capability × radius² × (0.3 + 1.7 × jaws) per second. Hunters can also eat carcasses, at 70% of their hunting capability. 80% of what is eaten is digested; the rest becomes detritus.

## Hunting

A hunter attacks organisms of other species that touch it in front of its **mouth**: within an arc of 90° in front of its head, 45° to either side of straight ahead. Food beside or behind it can't be eaten, so it has to face its food, or have tentacles bring it round. (Rules: `mouth_arc` sets the arc, and `body_contact` lets the rest of the body eat too, at a share of the rate.)

![The mouth, the body, and a tentacle's grasp.](figures/diagram-reach.svg)

- **Engulfing.** Prey with a radius up to 60% of the hunter's is swallowed whole. The chance per second is 1 × hunting capability for the largest prey it can swallow, and rises with the square of how much smaller the prey is (4 × at half that radius, 25 × at a fifth), so small prey pours in, up to one each tick. (Rule: `engulf_size_power`; 0 makes every size take as long.) It is reduced by the prey's armor on the side it is attacked from, and to a third if the prey is holding on with a holdfast. Holding onto rock (`anchor_engulf_resist`) and onto a bigger organism (`latch_engulf_resist`) have a rule each, both 3 by default.
- **Biting.** Larger prey is bitten. The hunter tears off 0.3 × hunting × (0.2 + 1.8 × jaws) × radius² of the prey's mass per second, reduced by the prey's armor on that side. Bitten prey loses mass and HP and has to regrow. A small tear shows where it's bitten, bigger the worse it's hurt, and closes when it's left alone.
- **Spines.** The prey's spines on the attacked side hurt the hunter in proportion to what it eats.
- **Digestion.** The hunter gains 80% × (0.4 + 0.6 × hunting) of the prey's energy (1 per unit of mass, plus its reserves) and all of its nutrients. What it can't store becomes detritus and excreted nutrients.
- **Poison.** Toxic prey poisons the hunter: damage = 0.6 × prey toxin × mass eaten × (1 − resistance).
- **Kin.** Hunters spare their own species unless their reserves fall below 40%. Look-alikes of another species are prey.

Shell armor blocks up to 99% of an attack at full strength.

![A hunter swallowing prey whole: the prey slides into the mouth and is digested over 3 seconds.](figures/strip-swallow.png)

## Tentacles

Tentacles don't eat. Each tentacle grabs one thing (prey or a carcass) within its own length of its base and drags it toward the mouth at 10 × pull × √radius units per second. If the target is beside or behind the body, it is dragged around to the front, where it can be eaten. If the target is heavier than the hunter, the hunter is pulled to it instead; an anchored hunter never moves. A tentacle keeps hold of its catch while it stays in reach: the catch is carried along as the hunter swims and turns, though strong swimmers can pull free. The hunter doesn't chase small food it already holds, and goes after other food meanwhile. A hunter with eight tentacles can hold eight things at once.

## Living inside a host

Something swallowed whole can survive inside its hunter and live on in there, helping it, harming it, or anything between. All four symbiosis genes start at `00`, which means none of this happens: it has to evolve.

- **Getting in.** A swallowed prey survives with a chance of 15% × Resist digestion (S0) × (1 − the hunter's Digest gene, S3), but only if its body is at most 60% as long as the hunter's is wide (`max_radius`) and the hunter has room for it. Only the bodies count, not their parts. So a long or segmented organism has to be smaller to live inside another, and a thin host can only hold smaller ones. A host holds at most 4 organisms, weighing at most 35% of its own mass in all, so a single one can be up to 59% of its radius, if its shape allows. Anything there's no room for is always digested, and so is anything swallowed by its own species. A hunter gains nothing from prey that survives.
- **Inside.** It is still an organism of its own species (it counts in the species list and the family tree), drawn faintly inside its host, tinted by the host's colour, as if seen through its body. Around it you can see how it's treating its host right now: one that helps glows warm gold, with specks drifting out of it into the host; one that harms leaves a dark bruise around itself, with crimson threads reaching into the host and specks drawn in. The bigger the effect for the host, the stronger the sign (a sharing alga dims at night, when it makes little). It photosynthesizes by the light where its host is, dimmed by the host's body: a pale host with no pigment of its own lets most of the light through, a green one very little. It takes minerals for chemosynthesis from the water around the host. It can't hunt, scavenge or move. It fixes nitrogen as it would living free (if it has N-fixation), takes whatever nutrients it still lacks from its host's store, and pays its own upkeep, heals, grows and ages as usual. It can't grow longer than 60% of its host's width or past the room left inside, though: one whose adult size is bigger bursts out to grow up (below), so it can't breed there.
- **Share and take.** It gives its host Share (S1) of everything it makes and of the nitrogen it fixes, and draws up to 2 × Take (S2) × its own basal metabolism per second from its host's reserves. A sharing nitrogen fixer feeds its host nutrients, as cyanobacteria living inside some diatoms do. The inspector shows the energy and nutrients going each way.
- **Digestion.** A host digests each organism inside it with a chance of 5% × Digest (S3) × (1 − its Resist digestion) per second, and gains its energy and nutrients. One that dies inside of anything else is absorbed the same way.
- **Handed down.** When a host buds, each organism inside it goes with one of the offspring or stays, at random. It only goes with an offspring big enough to hold it.
- **Bursting out.** An organism ready to breed inside its host buds there while there's room. When there isn't, its offspring burst out into the water, wounding the host by 0.75 × their mass ÷ the host's mass of its HP. One that has had no room to grow for 10 seconds (`burst_delay`) bursts out itself in the same way, and grows on outside. A host can die of it (*disease*). You can see it happen: the newborn pushes the host's wall out from inside until it tears, slips out in a spurt of the host's fluid, and the wall heals behind it.
- **Escaping.** When its host dies, it gets out into the water and lives free again. If the host was swallowed whole, it gets a chance to survive inside the new hunter instead (unless that is its own species).

![Pale hosts carrying others inside: one alga helping a little, four algae helping more (gold), a parasite harming its host (dark bruise and crimson threads), and algae with a parasite. A green host's own pigment shades what it carries.](figures/strip-symbiosis.png)

![An offspring bursting out of its parent's host: it pushes the wall out, tears it and slips out, and the wall heals.](figures/strip-burst.png)

What evolves depends on how they spread. Lineages handed down from parent to offspring do well only when their hosts do, so they should come to share. Lineages that burst out and spread from host to host do best by taking, and should come to harm their hosts. The first time a named species breeds inside a host, the event log says so.

## Nutrients

Every body needs nutrients to grow and reproduce. An organism stores up to its own mass in nutrients and gets them in three ways:

- **Uptake** (G2): from the water, 1.0 × uptake × radius × frond surface × concentration per second, 16 times as much while anchored to rock by a holdfast. Each unit of frond length adds 30% to the surface.
- **Fixation** (G3): makes 0.01 × fixation × mass nutrients per second at 0.5 energy each. Oxygen hampers it (by up to 60%).
- **Eating**: prey and carcasses hand over all their nutrients.

Anything beyond the store is excreted into the water.

# Behavior

## Drives

Organisms that can swim or walk steer by their **drives**, the signed genes N0–N8. Every 2 ticks, each drive turns what the organism senses into a pull toward or away from something. The pulls add up to a heading and a throttle.

- **Fields** (light, warmth, minerals, carrion, oxygen): the organism compares the field across its sight radius (light) or smell radius (the others) and pulls toward the better side, or away from it if the drive is negative.
- **Organisms** (smaller, larger, kin): smaller organisms of other species pull toward the one its mouth can get to soonest; larger organisms of other species and members of its own species pull by how close they are. Organisms and carcasses are noticed within its sight radius. An organism picks out individuals only if they are at least 1/8 of its own size, so a giant ignores single microbes and follows dense food fields instead.
- **Giving up**: an organism swims on as it turns, so what lies inside its turning circle, or beside a long body, may never reach its mouth. It prefers food it can reach. If it stays right by its target without a bite for about the time it takes to turn right round (3 to 20 seconds), it gives up and swims straight on for 2 to 12 seconds, going only for food that lies ahead. The front of a long hunter is solid to smaller prey of other species: they slide off its sides or stay in front of its mouth. Food that still ends up against its neck would only be carried along, so it veers off to shake it loose. All this applies to carcasses and lures too.
- **Crowding**: bodies within 3 body radii, felt by touch, pull toward them (clumping) or push away (spacing out).
- **Hunger**: the food drives (light, minerals, carrion, smaller) are scaled by hunger, from 0.3× when reserves are full to 1.7× when empty.
- **Restlessness**: when no pull is strong enough, an organism with Restlessness (N9) cruises at up to 60% throttle and turns at random now and then.

**Lures** fool others, as an anglerfish's does. To other species, a lure is a creature the size of its bulb, seen where the bulb is. To anything more than 1.25 times as big as the bulb it is something smaller, so those that hunt swim up to it, and to the mouth behind it. Anything over 8 times as big doesn't notice it, so a bigger lure draws bigger prey. To those the bulb dwarfs, it is something larger. The body behind it can still be seen, so prey that flees larger creatures is harder to fool. So is prey that stops at a long lure, out of reach of the mouth. An organism's own species is never fooled.

| Drives | Result |
|---|---|
| +Light | Swimming toward the sun (phototaxis) |
| +Minerals, +Warmth | Seeking vents |
| +Smaller | Hunting |
| −Larger | Fleeing |
| +Kin | Schooling |
| −Kin | Spreading out from relatives |
| +Crowding | Mats and clumps |
| +Carrion | Following marine snow and carcasses |
| −Oxygen | Seeking oxygen-poor water (useful for fermenters) |

There is no drive to swim up or down. Bodies rise or sink by buoyancy, and the light drive finds the light.

## Modifiers

A modifier makes an organism act or look different depending on its state. Each of the three slots on chromosome M can hold one. It reads "When *this*, do *that*": "When juvenile, seek its own kind (80%)", or "When adult, shed its flagellum".

While its trigger is on, the modifier's value **replaces** the value of the gene it changes. Most triggers fade in around their threshold instead of switching at once. If two modifiers change the same gene, the later slot has the last word.

| Code | Trigger | On when |
|---|---|---|
| 1 | Hungry | Energy is below a threshold, from 95% down to 5% |
| 2 | Sated | Energy is above a threshold, from 5% to 95% |
| 3 | Juvenile | It hasn't grown up yet |
| 4 | Adult | It has grown up, whether or not it is growing young |
| 5 | Reproductive | Its young are grown past a threshold, from 5% to 95% |
| 6 | Bitten | It was bitten in the last 2 to 32 seconds |
| 7 | Crowded | Several others are right up against it |
| 8 | Dark | Light is below a threshold, from 100% down to about 0.6% of noon light at the surface |
| 9 | Bright | Light is above such a threshold |
| 10 | Emaciated | It is under 75% of a healthy weight |

A modifier can change three kinds of things:

- **A drive, or restlessness.** An organism can hunt only when hungry, or flee only after being bitten.
- **The size of a part.** The part grows, shrinks or is shed, and comes back when the trigger goes off. Going from nothing to full size takes 15 seconds (`remodel_time`). Growing costs the energy that building the part would, and shedding is free but gives nothing back. Everything the part does and costs goes by its size at the moment. So a swimmer can lose its tail and settle down as an adult, as barnacles do.
- **How often it mates** (see *Mating*).

The ancestor has no modifiers, so they have to evolve.

## Movement and physics

- **Throttle** scales speed: top speed × throttle in the chosen direction.
- **Small bodies stop instantly**; large ones coast.
- **Buoyancy** gives a vertical drift of buoyancy × 3 × √radius units per second.
- **Brownian jitter** shakes only tiny organisms (8 ÷ radius, but no stronger below radius 2). In a crowd, with more than 6 others right by it, there is none.
- **Currents** carry every organism that isn't anchored, reduced by its grip while touching rock.
- **Collisions**: overlapping organisms push each other apart, the lighter one more, and organisms in a crowd don't press into each other, so it spreads out instead of piling up and drifts with the water like a raft. Rock is solid.

## Activity labels

The inspector shows what an organism is doing:

| Label | Meaning |
|---|---|
| Drifting | Not steering |
| Wandering | Cruising at random (restlessness) |
| Foraging | Following light, minerals or carrion |
| Hunting | Chasing a smaller organism |
| Fleeing | Moving away from a larger organism |
| Schooling | Moving with its species, or clumping |
| Feeding | Eating prey |
| Eating a carcass | Feeding on a carcass |
| Eating marine snow | Filtering detritus as a large share of its needs |
| Absorbing minerals | Chemosynthesis as a large share of its needs |
| Courting | Going to a partner to mate |
| Living inside a host | Carried inside another organism (see *Living inside a host*) |

Beside it are its main diet, its stage of life, and *Seeking a mate*, *Emaciated* or *Plague* while that's so. If there's no room for them all on one line, its diet shrinks to a colored dot. An organism that keeps switching between two states shows the one it has been in the most.

# Reproduction and Mutation

## Budding

An organism reproduces when it is at full term (see *Size, mass and growth*) and its reserves reach its Patience threshold (R2). It buds: up to Brood size (R1) offspring of the Offspring size (R0) grow out of its body and pinch off.

- The offspring's body comes **out of the parent's**. The parent loses the offspring's mass, which takes it back to its adult size. Then it grows the next brood, at the normal building cost. A fission-sized offspring leaves two halves; a small bud barely changes the parent.
- Each offspring gets energy reserves (the share of its capacity set by Newborn energy, R3) and a nutrient store (a quarter of its capacity) from the parent. Reserves and nutrients the smaller parent can no longer hold go to the offspring.
- A parent keeps at least half of its full-term mass, so a fission-sized brood is always one offspring. The brood is also limited by the parent's energy and nutrients.
- After budding, a parent waits at least 2 seconds before budding again.
- Each offspring is placed beside the parent and mutates independently.

![Budding with a small offspring size (top) and splitting in two (bottom), from start to finish.](figures/strip-budding.png)

## Mating

An organism with a Sex gene (R4) above zero sometimes looks for a partner when it is ready to breed. The gene is the chance that it does, each time, and a modifier can raise or lower it: one that mates only when hungry, for example.

- A partner must be right beside it, of its own species or very close to it, and also be ready and looking. Those that swim go to the nearest partner they can see; the rest depend on being in a crowd.
- Both partners bear their own offspring. Each offspring gets every chromosome from one parent or the other, and now and then part of one from each. Body parts and modifiers are passed on whole. Mutations follow as usual.
- One that finds no partner within 10 seconds buds alone.

Mating brings good mutations from different lineages together in one body. What it costs is time. The ancestor always buds alone, so mating has to evolve.

Lineages with many tiny offspring (most of which die young) and lineages with few large ones both evolve, depending on conditions.

## Mutation

Each offspring's genome is copied from its parent's, then changed at random:

| Change | Chance | What happens |
|---|---|---|
| Point mutation | 3% per gene (9% for the four color genes) | 5% of these re-roll the gene to a random value. The rest step it by ±2 (50%), ±4 (25%), ±8 (12.5%) or ±16 (12.5%). Values stop at `00` and `FF`, except Part hue (C3), which goes round. |
| Part type | 0.45% per occupied slot | Its symmetry goes up or down by one step. The kind never jumps. |
| Part form | 6% per occupied slot | The part moves about an eighth of the way along its path, toward the other kind or back (4, 8 or 16 of the 64 steps). Past the end, it becomes the other kind, and its path then leads back. A part that hasn't started changing may pick a new path instead (half of these mutations). |
| Part duplication | 0.25% per offspring | A part is copied into an empty slot. Half the time the copy gets a new random placement. |
| Part deletion | 0.5% per offspring | A part is lost. Only its type byte is cleared; its size and place bytes stay behind. |
| New part | 0.5% per offspring | A random kind grows in an empty slot (half the time as a pair), at size `20`–`60`, using the slot's leftover bytes |
| Diet shift | 0.5% per offspring | 30–60% of one diet gene's value moves to another diet gene in one step |
| Modifier threshold and value | 3% and 9% per modifier | Its trigger comes on a little sooner or later, or what it sets the gene to changes a little |
| Modifier trigger and target | 0.45% each per modifier | It switches to another trigger, or to another gene |
| Modifier duplication | 0.25% per offspring | A modifier is copied into an empty slot, half the time with a new trigger |
| Modifier loss | 0.5% per offspring | A modifier is lost |
| New modifier | 0.5% per offspring | A random modifier starts in an empty slot. Its value is a copy of the gene it targets, so it does nothing until one of the two changes |

About a fifth of the ancestor's offspring are exact copies of it.

Low mutation rates keep lineages coherent long enough to be recognized as species. Deleted parts and unused genes keep changing quietly; a later mutation can bring them back into use.

**Diet shifts** exist because mixed diets are worse than both pure ones (see *Feeding*). A lineage moving from one way of feeding to another would otherwise have to pass through a worse mix. A shift jumps across it.

# Species

## Founding a species

Every organism carries a species, inherited from its parent. When an offspring is born with a mutation, its genome is compared with the **founder genome** of its parent's species. The offspring founds a new species, which records its parent species and the time, if any of these is true:

- The difference between the genomes exceeds the species threshold (below).
- It has a kind of part the founder didn't have, and that kind makes up at least 30% of its parts. Parts are weighed by bulk: 0.2 + 0.8 × size for every copy, with the bare body counting as one full-size part. So a full-size flagellum on a bare body founds a new species, but a tiny eye on it doesn't, and nor does a full-size eye on a body that already has three big parts of other kinds. Losing a part doesn't count, and a part that's changing counts as the kind it's closer to (and by its share of each kind toward the 30%).
- Its main diet is different from the founder's, and leads the founder's main diet by at least 0.1 (so a near-tie doesn't count). A diet switch also founds a new genus.

The difference between two genomes is a weighted average of the differences of each gene, each measured from 0 to 1:

- Each gene counts at most 0.3, so one large jump in a single gene can't make a new species. Size (B0) counts up to 0.5.
- Color genes weigh 0.25, and each counts at most 0.15 after its weight. Part size and place bytes weigh 0.3, and count only when both genomes have a part in that slot.
- A part type counts 0.5 if the kind differs, or a fraction of that if only the symmetry differs. A part partway to another kind counts that share of the 0.5, so the difference grows a little at a time as the part changes.
- Every other gene weighs 1.
- The four symbiosis genes, Newborn energy, Sex, Part hue and the modifiers add their differences (each up to 0.3, Part hue up to 0.15) without adding to the weights. A modifier that changes nothing yet doesn't count.

The weights add up to 46.55. The species threshold is 0.035, so a new species needs a total weighted difference of about 1.6: for example six genes each changed by `4D` or more, or about twenty genes each changed by `14`.

A new **genus** is founded the same way, at a threshold of 0.07 from the genus's founder, or when the main diet switches away from the genus founder's.

## Established species and extinction

A new species is **established** once it reaches 200 living members. Only then is it named, listed and charted. Species that die out before that are forgotten. When the last member of an established species dies, it goes **extinct**. The species list, the charts and the family tree record founding times, parent species, peak populations and extinctions.

![The family tree (key G, Family tree tab). Each row is a species, from its founding to its extinction or the present, branching from the species it split from. Living species are drawn bright.](figures/shot-tree.png)

## Names

Species get two-part Latin-style names, built from what the organism is like.

**Genus** = prefix + diet root + size ending.

- The **prefix** is the body's most striking feature: *Acantho-* (spines), *Cirro-* (tentacles), *Ommato-* (eyes), *Pyro-* (heat-loving), *Macro-* (large), *Arthro-* (segmented), *Phyllo-* (fronds), and so on. If nothing stands out, the prefix is the color: *Chloro-* (green), *Rubro-* (red), *Cyano-* (blue) and others.
- The **diet root** comes from the main diet: *-phyta*, *-coccus*, *-thallus* for photosynthesizers; *-thermus*, *-lithus*, *-bacter* for chemosynthesizers; *-sapros*, *-phagus*, *-lysis* for scavengers; *-vorax*, *-odon*, *-raptor* for hunters. A new genus keeps its parent genus's root while it eats the same way, so related genera sound related.
- The **ending** depends on adult size: small (*-ella*, *-ula*, *-idium*), medium (*-ops*, *-ia*, *-ides*), or large (*-us*, *-on*, *-otherium*).

**Epithet.** A starting species (the ancestor, and the vent ancestor if there is one) gets *primigenius*, *primordialis*, *pristinus* or *archaeus*. Any other species is named for what sets it apart from the named species it split from: gaining eyes gives *oculatus*, losing them *caecus*; growing spines *spinosus*; becoming toxic *toxicus*. What it is outright counts a little too. Words that repeat the genus prefix are avoided, and each feature has several synonyms so sister species differ. When nothing stands out, color and pattern words are used (*viridis*, *maculatus*), then about 100 neutral words (*vulgaris*, *placidus*), then roman numerals.

A genus name describes the genus's founding genome, and an epithet describes the species' founding genome. Lineages keep evolving after they are named, so a name records where a lineage started. *Phylloplasmidium calidus* was founded by a small (*-idium*) photosynthesizer (*-plasma*) whose fronds stood out (*Phyllo-*) and which preferred warmer water than the species it split from (*calidus*). In the world it comes from, its members at the shelf vent later came to live mostly on minerals and marine snow.

# Events

| Event | How often | What happens |
|---|---|---|
| Day and night, seasons | A day is 10 min; each season is 15 min (1.5 days), so a year of four is 1 hour | Light and temperature rise and fall. Reserves and strategies that last the night pay off. |
| Climate drift | Days | Global temperature wanders up to ±8 °C |
| Vent lifecycle | Hours | Temporary vents open, flare, fade and die |
| Upwelling | About every 30 minutes | For 30 minutes, minerals and nutrients well up into the top 600 units over a band 1,500 units wide. Blooms follow. |
| Plague | When there are more than 60,000 organisms (`plague_above`; also in Acts of God) | Strikes the most common species, whatever its share of all life. Every 10,000 organisms more (`plague_step`), the most common species that isn't sick yet gets one too: a second at 70,000, a third at 80,000. If it's still that crowded when one ends, another begins. Plagues can also come at random (`plague_every`, off by default), but those only strike a species that makes up at least 35% of all organisms. For 10 minutes each member has a 0.2% chance per second of dying (about 70% die in total). No single species can take over the world for long. |
| Rock wall | About every 30 hours | A wall 200 units wide rises from the seafloor to the surface over 6 minutes, splits the ocean in two for 20 hours, then sinks. Populations on either side evolve apart, then meet again. |
| Meteor impact | About every 48 hours | Kills everything within 700 units of the impact near the surface, releases minerals, and dims the sun by up to 70% for 4 days, clearing slowly |

Events are random; the times above are averages. Acts of God (see *Observing the World*) lets you aim them where you click.

**Extinction is final.** If every organism dies, nothing is reseeded. The world goes on empty and the log records: "The last species has gone extinct. Life has ceased in this world."

# Observing the World

## Alerts

Now and then a card in the middle of the screen tells you something. It stays until you close it with its X, and the world keeps running meanwhile. One welcomes you to a new world, and one introduces the first new species to evolve in it, with what sets it apart from the species it came from. Others tell you of the first photosynthesizing, chemotroph, scavenger, predator and moving species, and of the first parasite, unless the world started with one (or you put one there). A species counts as a parasite once at least 5 of its members, and at least half of those living inside hosts, are taking more than they give and clearly harming their hosts. There are none in stream mode.

## The species list

The list on the left (L) has every living named species, most numerous first. Point at one for a sketch and its history. Click it to highlight its members and move the camera to where all of them can be seen; its card stays open until you close it or click empty water, which also ends the highlight. Double-click to find one member.

## The inspector

Clicking an organism opens the inspector and follows it. Clicking a carcass shows what's left in it. From the top, it shows:

- **Dials**: energy (a bolt), health (a heart), growth (a sprout: its mass, of its adult mass), age (an hourglass: of its lifespan, in hours, days or years) and nutrients (a molecule). Under each is how much it has, of the most it can have. Hover one for its name and percentage. On the growth dial, blue is growing from juvenile to adult and pink is building toward reproduction; if an adult loses too much mass, the blue drops and it becomes emaciated.
- **How it is faring**: a bar for the energy it gains less what it spends, filling to the right when it is thriving and to the left when it is stressed, and beside it how many offspring it has had. The rate is given in energy per second and as a percentage of a full store per hour of the world's day, which is how far the energy dial will move. Hover the bar for how long its energy will last, or take to fill up.
- **Diet**: how well it lives off each kind of food, from sunlight to prey. Hover it for any parts that help it feed.
- **Desires**: a wheel of its nine drives (see *Drives*). A mint bar is something it is drawn to, a coral one something it keeps away from, and the longer the bar, the stronger the drive. Drives under 10% are drawn but not named. One that can't move has no wheel, since its desires do nothing. In the corner is how restless it is.
- **Modifiers** (if it has any): a card for each, saying when it is on and what it does then ("When 59% reproductive, ignore smaller organisms."), with ON or off at the end (*unused* if this body can't act on it). Gold marks whatever they change: a card lights up gold while it is on; on the wheel a gold diamond marks a drive that a modifier changes (filled while it is on), and a gold line across the bar where the drive would be without it; under *Body*, a part that one changes has a gold edge.
- **Body, Abilities, Environment, Relations, Genome**: five rows that each say the gist; click one to unfold it into small cards, and again to fold it. Folded, *Abilities* shows its speed (arrows), how far it sees (an eye) and smells (wafts), how poisonous it is (a drop, dim if it isn't), and any shell (a shield) and spines. *Relations* shows it beside one of its young, to scale, how many it has at a time, and whoever it lives with, with the energy it gains or loses by it. Hover either for the same in words. *Environment* turns red (or gets a red dot, unfolded) when the organism is suffocating, being poisoned, or in water too warm or too cold for it.
- **The small cards** (in those rows): each is a drawing with its numbers. *Abilities* has Moves, Senses, Defences and Toughness; *Environment* has Climate and Water; *Relations* has Breeds and Company. The drawings show the body facing up: how fast it goes each way; how far it sees (blue) and smells (orange, dashed); the shell and spines on each side, and any poison; and its brood, with the young drawn to scale. *Chemistry* (under *Environment*) has a gauge for each gene of chromosome G but toxin and resistance (those are in *Abilities*), and *Symbiosis* (under *Relations*) for each of chromosome S, even those at nothing. Hover a card or a gauge for more.
- **Parts** (under *Body*): a tile for each part, with a sketch of its kind in the organism's colors, how many there are (×2), a small body with dots where they grow, and a mint bar for its size. The violet bar is how far it has evolved toward another kind of part, pictured at its end; that picture is faint if it could become that but hasn't begun. Hover for the details in words.
- **Genome**: folded, it shows how many of its genes mutated (an orange arrow) and, as a violet bar, how far it has drifted from the founder of its species toward being a new one. Young that pass 100% are a new species; a big new kind of part or a change of diet makes one at once, whatever the bar says. Unfolded, it pictures the genome (below), and *Copy* copies it as text.

Under *Relations*, a host and its guests are listed with the energy they give or take, and clicking one selects it.

*Genome* draws the chromosomes as they look under a microscope: each is a pair of banded rods (two identical copies), marked with its letter, and each band is a gene, in order from the top. Bands run from violet (low) to yellow (high). For the drives on chromosome N, low is away and high is toward. An orange arrow marks a gene that mutated. Each part and each modifier has a chromosome of its own, P1 to P8 and M1 to M3, with its genes numbered within it, as P1.0 to P1.3; a part's stands over a picture of what it grows. Empty slots are left out, as their genes do nothing, and so is chromosome S if it is all `00`. Point at a band for its gene, value and meaning.

"Record" sketches the organism under its species in the field notebook (key N), up to four to a species.

"Nickname" gives its species a name of your own (a variant's goes to the named species it came from). The nickname then shows wherever the species does, beside its scientific name where there is room. Clear it to go back to the scientific name.

In the notebook, click a species' name to nickname it there. Point at its entry and click *add a note* to write a note under its name, of up to 240 characters; click the note to change it. Enter, Escape or clicking elsewhere finishes. Nicknames and notes are saved with the world. Tearing out an entry loses its note, but the species keeps its nickname.

![The inspector on a hunter carrying parasites: dials for its vitals, its diet, the wheel of its desires, a modifier that is on, and its body unfolded.](figures/shot-inspector.png)

Right-clicking the water opens the water inspector for that spot: light, temperature and the amount of every substance.

## The automatic camera

The camera button in the toolbar (or C) lets the camera find its own way, for watching without steering. It settles on a lively spot, holding still or panning slowly for 14 seconds, then visits up to four organisms there for 30 seconds each, of different species if it can. Then it pulls back and travels to another spot.

It also goes to events, each framed to fit: a rock wall is shown from the seafloor to the surface, a meteor with the water around its blast, a new vent from close by. Meteors, walls, vents, upwellings, plagues, storms and a falling sea interrupt what it's showing; new species wait until it has finished with the spot it's at. Clicking an organism makes it stay with that one for 30 seconds. Panning or zooming takes the camera back.

## Acts of God

The lightning-bolt button at the bottom of the right-hand toolbar opens Acts of God: tools that change the world where you point. Pick a tool (or press Ctrl+1–8 for the disasters, in the panel's order), then click in the world. The cursor becomes a crosshair and a label beside it says what a click will do. Tools that act on one place outline the area they will reach; Sea level draws the waterline the sea will fall to. Heat waves, cold snaps and storms cover the whole sea, so they outline nothing. Escape, or clicking the tool again, puts it down.

| Tool | What it does |
|---|---|
| Move | Drag an organism to move it. To move several, drag a box around them (hold Shift to start the box on an organism), then drag any of them. Click empty water to let go. |
| Kill | Click an organism to kill it, or drag a box to kill everything in it. They leave carcasses as usual. |
| Implant | Click an organism, then a bigger one to put it inside. It lives on inside, as if it had survived being swallowed (see *Living inside a host*). Its radius must be at most 60% of the host's, and the host needs room for it. |
| Create | Opens a card for making an organism: *Load* sets the genes to those of an organism you saved in the genome editor or a built-in one, and *Paste* to a genome you copied. To change them, unfold a group of genes: there is a slider for each. *How many* sets how many each click adds, from 1 to 100. Then click in the water: they appear there fully grown and with half their energy, spread around the click if there are several. All have exactly those genes. Their young can mutate, like any others. They join the living species closest to them, if one is close enough, or found a new one. |
| Plague | Click an organism: the named species it belongs to falls sick for 10 minutes, whatever its share of all life. |
| Upwelling | Minerals and nutrients well up to the surface around where you click, for 30 minutes. |
| Meteor | Strikes where you click: everything within 700 units dies, minerals are released, and the sun dims for 4 days. |
| Rock wall | A wall rises from the seafloor where you click, stands for 20 hours, then sinks. |
| Heat wave | Click anywhere: the whole sea warms by up to 6 °C for 30 minutes, fully at the surface and less with depth (about a third as much 700 units down). It builds up and dies away gradually, and the surface temperature in the weather bar shows it. Several at once add up. |
| Cold snap | The same, but the water cools by up to 6 °C. |
| Storm | Click anywhere: for 20 minutes, dark clouds roll in, rain falls, and fast eddies churn the top 500 units of water across the whole sea, tossing organisms and carcasses about. The storm also stirs the upper water, evening it out with the water below it, which brings nutrients up to the surface. It builds up over its first 3 minutes and dies away over its last 3. |
| Sea level | The sea falls by the *Drop* amount (50 to 3,000 units) over 5 minutes, stays low for 2 hours, then rises back over 5 minutes. Swimmers are carried down with the surface. Anything left out of the water drops until it reaches water or rock, and can't breathe there: it suffocates like an aerobe in a dead zone. Drained water loses what it held, and the returning sea refills it with ordinary seawater. Vents left above the water still smoke but release nothing: no minerals, CO₂, nutrients or heat. |
| Pour into the water | Pick a substance (nutrients, minerals, oxygen, CO₂, toxin or marine snow), then click to pour a dose of it into the water around the click. A dose is about what five small organisms need to grow up and breed: 30 energy of minerals or marine snow, 10 nutrients, or 60 oxygen or CO₂. A cloud of its colour shows where it went, and thins out over a few seconds. *Radius* sets how far it spreads, from 20 to 800 units, without changing the amount; click again to pour more. Poured toxin carries no species' colour, so it harms every organism. |

Heat waves, cold snaps, storms and sea-level changes only happen as Acts of God. Events started this way otherwise behave like random ones. Every event going on is listed in the *Now* bar under the weather; hovering one shows an X that ends it at once.

## Changing the rules

Almost every number the world runs on is a *rule*: how much light there is and how deep it reaches, how much energy photosynthesis gives, how much oxygen breathing needs, the air a world starts with, what each ability costs, how often genes mutate, how far a lineage must drift to become a species, how often disasters strike. There are about 250 of them. Only the map, the seed and the starting life are chosen separately, on the New world screen.

**Before a world starts**, the *Rules* row on the New world screen picks a set of rules: the standard ones, or any you have saved. *Edit rules* opens every rule, grouped as in this guide (light, temperature, chemistry, feeding, mutation and so on), each with a note on what it does. Changed rules are highlighted, with a *reset* beside them, and the list can be searched or narrowed to the changed rules.

**In a running world**, *Rules* in the settings menu (the round button at the top of the toolbar) or the pause menu (Esc) opens the same editor for that world. Changes take effect when *Apply to this world* is pressed, and the event log notes what changed. A few rules can only be set when a world is made, and are shown greyed out: the sizes of the grids the water is measured in, the length of a tick, day and year, the number of vents, and the air at the start.

**Sharing rules.** A set of rules can be given a name and a note and saved. It is kept as a small text file in the game's `rules` folder (*Folder* opens it) that holds only the rules that differ from the standard ones. To share rules, send the file, or press *Copy* and paste the text anywhere. To try someone else's, drop their file on the game window, or copy their text and press *Paste*. Rules from an older or newer version of the game still load: rules added since take their standard values, and rules that no longer exist are skipped, with a note saying which. A rules file is also a configuration file, so it works with `--config` too.

## The pause menu

Esc pauses the world and opens a menu: save, load another world, start a new one, change the rules, help, volume, UI size, the main menu, and quit. Esc again, *Resume*, or a click outside the menu goes back, at the speed the world was running. If the world was already paused, it stays paused.

*Save* writes the quicksave, as F5 does. *Load*, *New world* and *Main menu* first save the world as the autosave. There is one quicksave and one autosave, each with the copy before it kept, so another world's saves replace them.

## Controls

| Input | Action |
|---|---|
| Drag, WASD, arrow keys | Pan |
| Scroll | Zoom toward the cursor |
| Home | Show the whole world |
| Click | Inspect a carcass, or inspect and follow an organism (F toggles following). Clicking empty water lets go of it and of any highlighted species |
| Right-click | Inspect the water |
| Space | Pause and resume |
| Esc | Pause and open the pause menu, or close it (see above) |
| 1–7, + and − | Speed, from ½× to 64× |
| Tab | Hide the interface |
| Ctrl with + or − | Interface size, from 50% to 200% (Ctrl+0 for 100%). Also a slider, *UI size*, in the settings menu and the pause menu. It stops at the largest size the window has room for |
| C | Automatic camera (see above) |
| L | Species list |
| G | Charts and family tree |
| E | Event history |
| T | Event ticker |
| H | Help |
| N | Field notebook |
| M | Chemistry map: oxygen, CO₂, nutrients, minerals, toxin |
| F5 | Quicksave |
| Bolt button | Acts of God (see above); Esc puts a tool down |
| Ctrl+1–8 | Pick up an Acts of God disaster to aim: plague, upwelling, meteor, rock wall, heat wave, cold snap, storm, sea level |
