//! Headless runner: simulate without a window, print progress, write metrics, save the world.
//!
//! ```text
//! cargo run --release -p evo_core --bin evo_headless -- --hours 2 --report 300
//! ```

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use clap::Parser;
use evo_core::organism::DeathCause;
use evo_core::traits::format_duration;
use evo_core::{Config, World};

#[derive(Parser)]
#[command(about = "Run the evolution simulation without rendering")]
struct Args {
    /// Config file.
    #[arg(long, default_value = "configs/default.toml")]
    config: PathBuf,
    /// Override the world seed.
    #[arg(long)]
    seed: Option<u64>,
    /// Use this map (configs/maps/NAME.toml) instead of the config's `world.map`.
    #[arg(long)]
    world_map: Option<String>,
    /// Sim hours to run (sim seconds = hours × 3600).
    #[arg(long, default_value_t = 0.5)]
    hours: f64,
    /// Sim seconds between progress lines.
    #[arg(long, default_value_t = 120.0)]
    report: f64,
    /// Write one JSON line per statistics sample.
    #[arg(long)]
    metrics: Option<PathBuf>,
    /// Save the world here when done.
    #[arg(long)]
    save: Option<PathBuf>,
    /// Resume from a saved world instead of starting fresh.
    #[arg(long)]
    load: Option<PathBuf>,
    /// With --load: replace the saved world's config with --config.
    #[arg(long)]
    apply_config: bool,
    /// Worker threads (default: all cores).
    #[arg(long)]
    threads: Option<usize>,
    /// Print the default config as TOML and exit.
    #[arg(long)]
    dump_config: bool,
    /// Print extra diagnostics (energy flow, depth, maturity) with each report.
    #[arg(long)]
    diag: bool,
    /// Trigger an event at the start (plague, upwelling, impact, barrier). Repeatable.
    #[arg(long)]
    trigger: Vec<evo_core::events::Trigger>,
}

fn main() {
    let args = Args::parse();
    if args.dump_config {
        print!("{}", toml::to_string_pretty(&Config::default()).unwrap());
        return;
    }
    if let Some(n) = args.threads {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build_global()
            .ok();
    }

    let mut world = match &args.load {
        Some(path) => {
            let mut w = World::load(path).unwrap_or_else(|e| fail(&e));
            if args.apply_config {
                let cfg = Config::load(&args.config).unwrap_or_else(|e| fail(&e));
                w.replace_config(cfg).unwrap_or_else(|e| fail(&e));
            }
            w
        }
        None => {
            let mut config = Config::load_with_map(&args.config, args.world_map.as_deref())
                .unwrap_or_else(|e| fail(&e));
            if let Some(seed) = args.seed {
                config.world.seed = seed;
            }
            let start = Instant::now();
            let w = World::new(config);
            eprintln!("world generated in {:.2}s", start.elapsed().as_secs_f64());
            w
        }
    };

    for t in &args.trigger {
        world.trigger(*t);
    }

    let mut metrics = args.metrics.as_ref().map(|p| {
        std::io::BufWriter::new(std::fs::File::create(p).unwrap_or_else(|e| fail(&e.to_string())))
    });

    let dt = world.config.time.dt as f64;
    let total_ticks = (args.hours * 3600.0 / dt).round() as u64;
    let report_ticks = ((args.report / dt).round() as u64).max(1);
    let start_tick = world.tick;
    let started = Instant::now();
    let mut last_report = Instant::now();
    let mut last_report_tick = world.tick;

    print_header();
    report(&world, 0.0);
    for _ in 0..total_ticks {
        world.step();
        if let Some(out) = metrics.as_mut() {
            // A sample taken this tick is new; write it.
            if let Some(s) = world.stats.samples.last().filter(|s| s.tick == world.tick) {
                writeln!(out, "{}", serde_json::to_string(s).unwrap()).ok();
            }
        }
        if (world.tick - start_tick) % report_ticks == 0 {
            let elapsed = last_report.elapsed().as_secs_f64();
            let tps = (world.tick - last_report_tick) as f64 / elapsed.max(1e-9);
            report(&world, tps);
            if args.diag {
                diagnostics(&world);
            }
            last_report = Instant::now();
            last_report_tick = world.tick;
        }
    }
    let elapsed = started.elapsed().as_secs_f64();
    let ticks = world.tick - start_tick;
    eprintln!(
        "\n{} ticks in {:.1}s ({:.0} ticks/s, {:.1}x real time)",
        ticks,
        elapsed,
        ticks as f64 / elapsed,
        ticks as f64 * dt / elapsed
    );
    summary(&world);
    symbiosis(&world);
    if args.diag {
        mean_genome(&world);
        ecology(&world);
        diet_budgets(&world);
    }
    println!("\nms per tick by phase:");
    for (name, ms) in world.timings.per_tick_ms() {
        println!("  {name:<12} {ms:>7.3}");
    }

    if let Some(path) = &args.save {
        match world.save(path) {
            Ok(()) => eprintln!("saved to {}", path.display()),
            Err(e) => eprintln!("save failed: {e}"),
        }
    }
}

fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1);
}

fn print_header() {
    println!(
        "{:>9} {:>7} {:>6} {:>4} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>7} {:>6} {:>6}",
        "time",
        "season",
        "pop",
        "spp",
        "photo",
        "chemo",
        "scav",
        "hunt",
        "motile",
        "maxR",
        "carcass",
        "sun",
        "tps"
    );
}

fn report(world: &World, tps: f64) {
    let mut diets = [0u32; 4];
    let mut motile = 0;
    let mut max_r: f32 = 0.0;
    for o in &world.organisms {
        diets[o.traits.main_diet()] += 1;
        if o.traits.is_motile() {
            motile += 1;
        }
        max_r = max_r.max(o.radius);
    }
    let species = world.species.living().count();
    println!(
        "{:>9} {:>7} {:>6} {:>4} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6.1} {:>7} {:>6.2} {:>6.0}",
        format_duration(world.time() as f32),
        world.env.clock.season_name(),
        world.organisms.len(),
        species,
        diets[0],
        diets[1],
        diets[2],
        diets[3],
        motile,
        max_r,
        world.carcasses.len(),
        world.env.clock.sun,
        tps
    );
}

fn summary(world: &World) {
    let s = &world.stats;
    println!("\nbirths {}  deaths {}", s.total_births, s.total_deaths);
    for (i, cause) in DeathCause::ALL.iter().enumerate() {
        println!("  {:<12} {}", cause.label(), s.deaths_by_cause[i]);
    }
    let mut living: Vec<_> = world.species.living().collect();
    living.sort_by_key(|s| std::cmp::Reverse(s.population));
    println!(
        "\nliving species: {}  (ever established: {})",
        living.len(),
        world
            .species
            .species
            .values()
            .filter(|s| s.established)
            .count()
    );
    for sp in living.iter().take(15) {
        println!(
            "  {:>6}  {:<32} founded {:>8}  {}",
            sp.population,
            sp.name,
            format_duration((sp.founded as f64 * world.config.time.dt as f64) as f32),
            sp.founder
        );
    }
    println!("\nvents:");
    for v in &world.env.vents {
        println!(
            "  x={:.0} y={:.0} strength {:.2} ({} of {} h)",
            v.pos.x,
            v.pos.y,
            v.strength,
            format_duration(v.age),
            v.lifetime / 3600.0
        );
    }
    println!("\nrecent events:");
    for e in world.events.entries.iter().rev().take(15).rev() {
        println!("  [{:>8}] {}", format_duration(e.time as f32), e.text);
    }
}

/// Who lives inside whom, how they spread, and how much they help or harm their hosts.
fn symbiosis(world: &World) {
    let t = &world.stats.symbiosis;
    let hosts = world.organisms.iter().filter(|o| !o.inclusions.is_empty()).count();
    let inside: Vec<&evo_core::Organism> =
        world.organisms.iter().flat_map(|o| &o.inclusions).collect();
    println!(
        "\nsymbiosis: {hosts} hosts carrying {}  (so far: {} survived a swallowing, {} handed down, \
         {} born inside, {} burst out, {} digested, {} escaped a dying host)",
        inside.len(),
        t.survived,
        t.handed_down,
        t.born_inside,
        t.burst_out,
        t.digested,
        t.escaped
    );
    let mean = |f: &dyn Fn(&evo_core::Organism) -> f32, of: &[&evo_core::Organism]| {
        of.iter().map(|o| f(o)).sum::<f32>() / of.len().max(1) as f32
    };
    let free: Vec<&evo_core::Organism> = world.organisms.iter().collect();
    println!(
        "  resist digestion: free {:.3}, inside {:.3}   share: inside {:.3}   take: inside {:.3}   digest: free {:.3}",
        mean(&|o| o.traits.resist_digestion, &free),
        mean(&|o| o.traits.resist_digestion, &inside),
        mean(&|o| o.traits.share, &inside),
        mean(&|o| o.traits.take, &inside),
        mean(&|o| o.traits.digest, &free),
    );
    if inside.is_empty() {
        return;
    }
    let flow = mean(&|o| o.host_flow, &inside);
    let nutrients = mean(&|o| o.host_nutrient_flow, &inside);
    let fixers = inside.iter().filter(|o| o.traits.fixation > 0.05).count();
    println!(
        "  nutrients to host per inclusion: {nutrients:+.5}/s   ({fixers} of them fix nitrogen)"
    );
    let most = world.organisms.iter().max_by_key(|o| o.inclusions.len());
    if let Some(h) = most {
        println!(
            "  energy to host per inclusion: {flow:+.4}/s   (fullest host: #{} at {:.0}, {:.0})",
            h.id, h.pos.x, h.pos.y
        );
    }
    // The commonest pairs: (inside, host).
    let mut pairs: std::collections::BTreeMap<(u32, u32), (u32, f32)> = Default::default();
    for h in &world.organisms {
        for i in &h.inclusions {
            let e = pairs.entry((i.species, h.species)).or_default();
            e.0 += 1;
            e.1 += i.host_flow;
        }
    }
    let mut pairs: Vec<_> = pairs.into_iter().collect();
    pairs.sort_by_key(|(_, (c, _))| std::cmp::Reverse(*c));
    for ((a, b), (c, flow)) in pairs.iter().take(6) {
        println!(
            "  {c:>5}  {} inside {}  ({:+.4}/s each)",
            world.species.name(*a),
            world.species.name(*b),
            flow / *c as f32
        );
    }
}

fn diagnostics(world: &World) {
    let n = world.organisms.len().max(1) as f32;
    let h = world.config.world.height;
    let (mut gain, mut cost, mut efrac, mut adult, mut depth, mut agefrac, mut light) =
        (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for o in &world.organisms {
        gain += o.gain_rate;
        cost += o.cost_rate;
        efrac += o.energy / o.max_energy().max(1e-6);
        adult += o.is_full_term() as u32 as f32;
        depth += h - o.pos.y;
        agefrac += o.age / o.traits.lifespan;
        light += world.env.light.level_at(o.pos);
    }
    let (m, d) = world.env.field_totals();
    let (mut nutrients, mut aerobic, mut shortfall, mut parts, mut photo_o2) =
        (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for o in &world.organisms {
        nutrients += o.nutrients / o.max_nutrients(&world.config).max(1e-6);
        aerobic += o.chem.aerobic_share;
        shortfall += o.chem.shortfall;
        parts += o.traits.part_count as f32;
        photo_o2 += o.chem.oxygen.max(0.0);
    }
    let dt = world.config.time.dt;
    let chemistry = |f: &evo_core::field::Field, rows: std::ops::Range<usize>| {
        let (mut sum, mut n) = (0.0f64, 0u32);
        // (The rows are the chemistry grid's; the detritus grid can be finer.)
        let scale = |y: usize| (y * f.ny) / world.env.oxygen.ny;
        for y in scale(rows.start)..scale(rows.end) {
            for x in 0..f.nx {
                let i = f.index(x, y);
                if !f.solid[i] {
                    sum += f.data[i] as f64;
                    n += 1;
                }
            }
        }
        sum / n.max(1) as f64
    };
    let env = &world.env;
    let ny = env.oxygen.ny;
    let top = ny - (400.0 / env.oxygen.cell) as usize..ny;
    let mid = ny / 2 - 5..ny / 2 + 5;
    let deep = 0..ny / 4;
    println!(
        "          stores {:.0}% aerobic {:.0}% short {:.1}% parts {:.2} | O2 top {:.2} mid {:.2} deep {:.2} | CO2 top {:.2} deep {:.2} | nutr top {:.3} deep {:.3} | detr top {:.3} deep {:.3} | toxin {:.4} | air O2 {:.3} CO2 {:.3} | O2 out {:.3}/s",
        nutrients / n * 100.0,
        aerobic / n * 100.0,
        shortfall / n * 100.0,
        parts / n,
        chemistry(&env.oxygen, top.clone()),
        chemistry(&env.oxygen, mid.clone()),
        chemistry(&env.oxygen, deep.clone()),
        chemistry(&env.co2, top.clone()),
        chemistry(&env.co2, deep.clone()),
        chemistry(&env.nutrients, top.clone()),
        chemistry(&env.nutrients, deep.clone()),
        chemistry(&env.detritus, top.clone()),
        chemistry(&env.detritus, deep.clone()),
        chemistry(&env.toxin, 0..ny),
        env.atmosphere.oxygen,
        env.atmosphere.co2,
        photo_o2 / dt,
    );
    println!(
        "          gain {:.4}/s cost {:.4}/s reserves {:.0}% adult {:.0}% depth {:.0} age {:.0}% light {:.4} (sun {:.4}) minerals {:.0} detritus {:.0}",
        gain / n,
        cost / n,
        efrac / n * 100.0,
        adult / n * 100.0,
        depth / n,
        agefrac / n * 100.0,
        light / n,
        world.env.clock.sun,
        m,
        d
    );
    // Where chemosynthesis can pay: water with minerals worth eating (by richness), how much of
    // it also has oxygen to breathe, how deep it is, and how many organisms live in it.
    let minerals = &env.minerals;
    let h = world.config.world.height;
    let mut line = String::from("          minerals");
    for threshold in [0.01f32, 0.05, 0.2] {
        let (mut rich, mut breathable, mut depth) = (0u32, 0u32, 0.0f32);
        for y in 0..minerals.ny {
            for x in 0..minerals.nx {
                let i = minerals.index(x, y);
                if minerals.solid[i] || minerals.data[i] < threshold {
                    continue;
                }
                rich += 1;
                let at = glam::Vec2::new(
                    (x as f32 + 0.5) * minerals.cell,
                    (y as f32 + 0.5) * minerals.cell,
                );
                depth += h - at.y;
                if env.oxygen.sample(at) >= 0.4 {
                    breathable += 1;
                }
            }
        }
        let living = world
            .organisms
            .iter()
            .filter(|o| minerals.sample(o.pos) >= threshold)
            .count();
        let area = minerals.cell_area() / 1e4;
        line += &format!(
            " | >={threshold}: {:.0} (100u)^2, {:.0}% with O2, mean depth {:.0}, {living} living there",
            rich as f32 * area,
            breathable as f32 / rich.max(1) as f32 * 100.0,
            depth / rich.max(1) as f32,
        );
    }
    let (peak_i, peak) = minerals
        .data
        .iter()
        .enumerate()
        .filter(|(i, _)| !minerals.solid[*i])
        .fold(
            (0, 0.0f32),
            |best, (i, &c)| if c > best.1 { (i, c) } else { best },
        );
    line += &format!(
        " | peak {peak:.3} at x {:.0} depth {:.0}",
        ((peak_i % minerals.nx) as f32 + 0.5) * minerals.cell,
        h - ((peak_i / minerals.nx) as f32 + 0.5) * minerals.cell
    );
    println!("{line}");
}

/// Population mean of every gene, next to the ancestor's value.
fn mean_genome(world: &World) {
    use evo_core::genome::{CHROMOSOMES, GENOME_LEN};
    let n = world.organisms.len().max(1) as f64;
    let mut sums = [0f64; GENOME_LEN];
    for o in &world.organisms {
        for (i, s) in sums.iter_mut().enumerate() {
            *s += o.genome.0[i] as f64;
        }
    }
    println!("\nmean genome vs ancestor:");
    for c in &CHROMOSOMES {
        let mut line = format!("  {} {:<13}", c.letter, c.name);
        for (k, i) in c.range().enumerate() {
            let mean = sums[i] / n;
            let anc = world.ancestor.0[i] as f64;
            let mark = if (mean - anc).abs() >= 8.0 { "*" } else { " " };
            line += &format!(
                " {}:{:02X}{}",
                c.genes[k].name.chars().take(5).collect::<String>(),
                mean.round() as u8,
                mark
            );
        }
        println!("{line}");
    }
}

/// Energy budget by main diet: how well each way of life is paying right now. Gains are the
/// last tick's, so a hunter's meals show up as the share of hunters eating at that moment.
fn diet_budgets(world: &World) {
    const NAMES: [&str; 4] = ["photo", "chemo", "scav", "hunt"];
    #[derive(Default)]
    struct Sum {
        n: u32,
        radius: f32,
        gain: f32,
        cost: f32,
        reserves: f32,
        hungry: u32,
        kills: u32,
        hosts: u32,
    }
    let mut sums: [Sum; 4] = Default::default();
    for o in &world.organisms {
        let s = &mut sums[o.traits.main_diet()];
        s.n += 1;
        s.radius += o.radius;
        s.gain += o.gain_rate;
        s.cost += o.cost_rate;
        let fill = o.energy / o.max_energy().max(1e-6);
        s.reserves += fill;
        s.hungry += (fill < 0.2) as u32;
        s.kills += o.kills;
        s.hosts += !o.inclusions.is_empty() as u32;
    }
    println!("\nenergy by main diet (per organism, energy/s):");
    println!(
        "  {:<6} {:>6} {:>6} {:>8} {:>8} {:>8} {:>8} {:>7} {:>7} {:>6}",
        "diet", "pop", "meanR", "gain", "cost", "net", "net/R²", "stores", "<20%", "kills"
    );
    for (name, s) in NAMES.iter().zip(&sums) {
        if s.n == 0 {
            println!("  {name:<6} {:>6}", 0);
            continue;
        }
        let n = s.n as f32;
        let r = s.radius / n;
        let net = (s.gain - s.cost) / n;
        println!(
            "  {:<6} {:>6} {:>6.1} {:>8.4} {:>8.4} {:>+8.4} {:>+8.4} {:>6.0}% {:>6.0}% {:>6.1}{}",
            name,
            s.n,
            r,
            s.gain / n,
            s.cost / n,
            net,
            net / (r * r).max(1e-6),
            100.0 * s.reserves / n,
            100.0 * s.hungry as f32 / n,
            s.kills as f32 / n,
            if s.hosts > 0 { format!("  ({} hosts)", s.hosts) } else { String::new() }
        );
    }
}

/// Who lives where: per depth band, diets, sizes, movement, senses, chasing and fleeing.
fn ecology(world: &World) {
    use evo_core::genome::drive;
    use evo_core::parts::PartKind;
    let h = world.config.world.height;
    let bands: [(&str, f32, f32); 4] = [
        ("surface <300", 0.0, 300.0),
        ("sunlit 300-900", 300.0, 900.0),
        ("twilight 900-2500", 900.0, 2500.0),
        ("deep >2500", 2500.0, f32::MAX),
    ];
    println!("\necology by depth:");
    println!(
        "  {:<18} {:>6} {:>18} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6}",
        "band",
        "pop",
        "photo/chem/scav/hunt",
        "meanR",
        "maxR",
        "motile",
        "senses",
        "chase",
        "flee",
        "anchor"
    );
    for (name, lo, hi) in bands {
        let mut n = 0u32;
        let mut diets = [0u32; 4];
        let (mut r_sum, mut r_max) = (0.0f32, 0.0f32);
        let (mut motile, mut senses, mut chase, mut flee, mut anchor) = (0, 0, 0, 0, 0);
        for o in &world.organisms {
            let depth = h - o.pos.y;
            if depth < lo || depth >= hi {
                continue;
            }
            let t = &o.traits;
            n += 1;
            diets[t.main_diet()] += 1;
            r_sum += o.radius;
            r_max = r_max.max(o.radius);
            motile += t.is_motile() as u32;
            senses += (t.eye_count > 0 || t.antenna_count > 0) as u32;
            chase += (t.is_motile() && t.hunt > 0.2 && t.drives[drive::SMALLER] > 0.15) as u32;
            flee += (t.is_motile() && t.drives[drive::LARGER] < -0.15) as u32;
            anchor += o.anchored as u32;
        }
        let pct = |x: u32| format!("{:.0}%", x as f32 * 100.0 / n.max(1) as f32);
        println!(
            "  {:<18} {:>6} {:>18} {:>6.1} {:>6.1} {:>6} {:>6} {:>6} {:>6} {:>6}",
            name,
            n,
            format!("{}/{}/{}/{}", diets[0], diets[1], diets[2], diets[3]),
            r_sum / n.max(1) as f32,
            r_max,
            pct(motile),
            pct(senses),
            pct(chase),
            pct(flee),
            pct(anchor)
        );
    }
    // How common each part kind is.
    let mut has = [0u32; 15];
    for o in &world.organisms {
        let mut seen = [false; 15];
        for p in evo_core::parts::decode_parts(&o.genome) {
            seen[p.main_kind() as usize - 1] = true;
        }
        for (k, s) in seen.iter().enumerate() {
            has[k] += *s as u32;
        }
    }
    let n = world.organisms.len().max(1) as f32;
    let list: Vec<String> = PartKind::ALL
        .iter()
        .zip(has)
        .filter(|(_, c)| *c > 0)
        .map(|(k, c)| format!("{} {:.0}%", k.plural(), c as f32 * 100.0 / n))
        .collect();
    println!("  parts carried: {}", list.join(", "));
    // Parts partway to another kind, by where they're heading.
    let mut changing: std::collections::BTreeMap<(&str, &str), u32> = Default::default();
    for o in &world.organisms {
        for p in evo_core::parts::decode_parts(&o.genome) {
            if let Some((other, _)) = p.toward {
                *changing.entry((p.kind.name(), other.name())).or_default() += 1;
            }
        }
    }
    let mut changing: Vec<_> = changing.into_iter().collect();
    changing.sort_by_key(|&(_, c)| std::cmp::Reverse(c));
    let list: Vec<String> = changing
        .iter()
        .take(8)
        .map(|((from, to), c)| format!("{from}→{to} {c}"))
        .collect();
    println!("  parts changing kind: {}", list.join(", "));
    let d = |k: usize| {
        world
            .organisms
            .iter()
            .map(|o| o.traits.drives[k])
            .sum::<f32>()
            / n
    };
    println!(
        "  mean drives: light {:+.2} warmth {:+.2} minerals {:+.2} carrion {:+.2} smaller {:+.2} larger {:+.2} kin {:+.2} crowding {:+.2} oxygen {:+.2}",
        d(0),
        d(1),
        d(2),
        d(3),
        d(4),
        d(5),
        d(6),
        d(7),
        d(8)
    );
}
