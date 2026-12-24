# Next steps (balancing notes, 2026-12-05)

## Next step: check the saves

Load the saves from the latest run (run e, heavy fronds) in the app. They were taken every 4 sim-years (4 sim-hours):

```
cargo run --release -- --load saves/run16y_e_4y.bin
cargo run --release -- --load saves/run16y_e_8y.bin
cargo run --release -- --load saves/run16y_e_12y.bin
cargo run --release -- --load saves/run16y_e_16y.bin
```

Saves from the earlier runs are also in `saves/`: `run16y_*`, `run16y_b_*`, `run16y_c_*` and `run16y_d_*`, each at 4y, 8y, 12y and 16y. A new world with the same settings: `cargo run --release -- --seed 1`.

## What we tried and changed (not yet committed)

Every run uses seed 1 on the Deep Ocean map and runs 16 sim-years, saving every 4. Each run keeps all the changes before it. Run names match the save names.

| Run | Change | Result (years 4 / 8 / 12 / 16) |
|---|---|---|
| `run16y` | Starting settings | Hunters 201 / 5 / 573 / 507, but most of the later "hunters" were big hosts living off nitrogen-fixing algae inside them. Hosts 119 / 83 / 575 / 447. Population 13–20k. |
| `run16y_b` | Resist-digestion survival chance 0.6 → 0.3. Largest inclusion radius 0.3 → 0.15 of the host's. | Hosts 9 / 85 / 28 / 49. Population fell to 4.4k and 46 species by year 16. |
| `run16y_c` | Survival 0.3 → 0.15. Parasite drain (`take_rate`) 4 → 2. Bursting-out damage 1.5 → 0.75. | Hosts 2 / 0 / 9 / 35, and no disease deaths. Hunters 275 / 87 / 7 / 16. Population 6–8k. |
| `run16y_d` | A new kind of part founds a species only if it's at least 30% of the organism's part bulk (the bare body counts as one full-size part). | Hunters 395 / 30 / 4 / 1, and no hosts after year 8. Species 68 / 97 / 68 / 57. By year 8, 99% carried fronds and 92% carried flagella. Prey fled more over time and nearly nothing chased. |
| `run16y_e` | Frond drag 0.2 → 1.0, so frond-bearers swim slower and pay more to swim. | Hunters 405 / 80 / 54 / 28, but they grew big (radius 1.8 → 14.7) and averaged over 200 kills each. Species 76 / 89 / 100 / 81. Fronds on 60–66% of organisms. Most prey still flee (up to 92% at the surface). Chemosynthesisers filled the deep ocean. |

Other changes this round:
- **Headless diagnostics.** `--diag` now prints an energy budget per diet: gain, cost, net per R², reserves, kills and hosts. Run it on a short load, e.g. `--load <save> --hours 0.02 --report 60 --diag`.
- **Docs.** `docs/DESIGN.md` and `docs/manual/manual.md` were updated for all of the above.

Tried in the past and rejected: **filter feeding of live prey.** It made giant whales that wiped out populations and was boring to watch.

## Loose ends

- The PDF manual (`docs/manual/Microcosm-Manual.pdf`) hasn't been regenerated with these changes.
- `docs/DESIGN.md` genome table: the S2 row still says "up to 4 f" (it should be 2 f), and the D3 row lists hunting upkeep as 0.4 c (config has `hunt = 0.3`).
- Organisms living inside a host collect light but aren't added to the light grid, so they never shade anything.
