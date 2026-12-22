//! Rulesets: the tuning numbers of `configs/default.toml` (photosynthesis, oxygen, mutation...)
//! that players change, save and share. A ruleset is everything but the map, the seed and the
//! starting life, which are picked for each world on its own.
//!
//! A ruleset file holds only the rules that differ from the built-in defaults, under a
//! `[ruleset]` table that names it, so a file made in one version still loads in the next: rules
//! added since take their defaults, and rules that no longer exist are skipped (and reported).
//! It's an ordinary config file too, so `evo_headless --config <file>` runs it.

use std::sync::OnceLock;

use toml::{Table, Value};

use crate::config::Config;

/// Keys that aren't rules: chosen for each world (map, seed, starting life) or set by its map.
/// A whole section (`"world"`) or one key (`"population.initial"`).
const PER_WORLD: &[&str] = &[
    "world",
    "terrain",
    "population.initial",
    "population.spawn_min_depth",
    "population.spawn_depth",
    "population.spawn_x",
    "population.ancestor",
    "population.vent_ancestor",
];

/// Rules read only when a world is made, so they can't change in a running one: the grids'
/// cell sizes, the clock (the date is ticks x `dt`), the vents' number and the starting air.
pub const START_ONLY: &[&str] = &[
    "time.dt",
    "time.day_length",
    "time.year_length",
    "light.cell",
    "temperature.cell",
    "minerals.cell",
    "detritus.cell",
    "vents.count",
    "atmosphere.initial_oxygen",
    "atmosphere.initial_co2",
    "population.vent_initial",
];

/// The table naming a ruleset in its file.
const META: &str = "ruleset";

/// Whether `section.key` is a rule (one of the default config's keys, not chosen per world).
pub fn is_rule(path: &str) -> bool {
    let Some((section, key)) = path.split_once('.') else {
        return false;
    };
    !PER_WORLD.iter().any(|p| *p == section || *p == path)
        && defaults()
            .get(section)
            .and_then(Value::as_table)
            .is_some_and(|t| t.contains_key(key))
}

/// Whether a rule can only be set when a world is made.
pub fn is_start_only(path: &str) -> bool {
    START_ONLY.contains(&path)
}

/// Every rule, as `section.key`.
pub fn rule_paths() -> impl Iterator<Item = String> {
    defaults().iter().flat_map(|(section, t)| {
        t.as_table()
            .into_iter()
            .flat_map(move |t| t.keys().map(move |k| format!("{section}.{k}")))
            .filter(|p| is_rule(p))
    })
}

/// The default config as a TOML table (numbers as they're written: `0.1`, not `0.100000001`).
pub fn defaults() -> &'static Table {
    static DEFAULTS: OnceLock<Table> = OnceLock::new();
    DEFAULTS.get_or_init(|| to_table(&Config::default()))
}

/// The default value of rule `path`.
pub fn default_value(path: &str) -> Option<&'static Value> {
    lookup(defaults(), path)
}

fn to_table(config: &Config) -> Table {
    let table = Table::try_from(config).expect("a config always serializes");
    match normalize(Value::Table(table)) {
        Value::Table(t) => t,
        _ => unreachable!(),
    }
}

/// Config numbers are `f32`, so floats are kept at that precision and written in its shortest
/// form: 0.1 is saved as `0.1`, and a value read back compares equal to the one written.
fn normalize(value: Value) -> Value {
    match value {
        Value::Float(f) => Value::Float(round_f32(f)),
        Value::Table(t) => Value::Table(t.into_iter().map(|(k, v)| (k, normalize(v))).collect()),
        Value::Array(a) => Value::Array(a.into_iter().map(normalize).collect()),
        v => v,
    }
}

fn round_f32(f: f64) -> f64 {
    let f = f as f32;
    if f.is_finite() {
        f.to_string().parse().unwrap_or(f as f64)
    } else {
        f as f64
    }
}

fn lookup<'a>(table: &'a Table, path: &str) -> Option<&'a Value> {
    let (section, key) = path.split_once('.')?;
    table.get(section)?.as_table()?.get(key)
}

fn insert(table: &mut Table, path: &str, value: Value) {
    let Some((section, key)) = path.split_once('.') else {
        return;
    };
    if let Value::Table(t) = table
        .entry(section)
        .or_insert_with(|| Value::Table(Table::new()))
    {
        t.insert(key.to_string(), value);
    }
}

fn remove(table: &mut Table, path: &str) {
    let Some((section, key)) = path.split_once('.') else {
        return;
    };
    if let Some(Value::Table(t)) = table.get_mut(section) {
        t.remove(key);
        if t.is_empty() {
            table.remove(section);
        }
    }
}

/// A value as written in a ruleset file (for messages).
pub fn show(value: &Value) -> String {
    match value {
        Value::Float(f) => {
            let s = (*f as f32).to_string();
            s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
        }
        Value::String(s) => format!("\"{s}\""),
        v => v.to_string(),
    }
}

/// A set of rules: a name, a note on what it's for, and the rules that differ from the defaults.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ruleset {
    pub name: String,
    pub description: String,
    /// The rules that differ from the defaults, as `[section]` tables of `key = value`.
    changes: Table,
}

/// What [`Ruleset::parse`] made of a file, besides the rules.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParseReport {
    /// Keys that were skipped and why (not a rule in this version, or the wrong kind of value).
    pub skipped: Vec<String>,
    /// Per-world keys in the file (map, seed, starting life): left out of a ruleset, quietly.
    pub per_world: usize,
}

impl Ruleset {
    /// The default rules, unnamed.
    pub fn standard() -> Self {
        Self::default()
    }

    /// These rules under another name and description.
    pub fn named(mut self, name: String, description: String) -> Self {
        self.name = name;
        self.description = description;
        self
    }

    /// The rules of a config (a running world's, or one read from a file).
    pub fn from_config(config: &Config) -> Self {
        let table = to_table(config);
        let mut rules = Self::default();
        for path in rule_paths() {
            if let Some(v) = lookup(&table, &path) {
                rules.set(&path, v.clone());
            }
        }
        rules
    }

    /// Read a ruleset file. Also takes a whole config file (its per-world keys are left out).
    /// Keys this version doesn't know are skipped, and listed in the report.
    pub fn parse(text: &str) -> Result<(Self, ParseReport), String> {
        let mut table: Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let mut rules = Self::default();
        let mut report = ParseReport::default();
        if let Some(meta) = table.remove(META) {
            let field = |k: &str| {
                meta.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string()
            };
            rules.name = field("name");
            rules.description = field("description");
        }
        for (section, value) in table {
            let Value::Table(keys) = value else {
                report.skipped.push(format!("{section} (not a section)"));
                continue;
            };
            for (key, value) in keys {
                let path = format!("{section}.{key}");
                if PER_WORLD.iter().any(|p| *p == section || *p == path) {
                    report.per_world += 1;
                    continue;
                }
                let Some(default) = default_value(&path).filter(|_| is_rule(&path)) else {
                    report.skipped.push(format!("{path} (not a rule in this version)"));
                    continue;
                };
                // A whole number is fine where a decimal one goes (`size = 40`).
                let value = match (default, value) {
                    (Value::Float(_), Value::Integer(i)) => Value::Float(i as f64),
                    (_, v) => v,
                };
                if std::mem::discriminant(default) != std::mem::discriminant(&value) {
                    report.skipped.push(format!(
                        "{path} (should be a {}, not {})",
                        default.type_str(),
                        value.type_str()
                    ));
                    continue;
                }
                rules.set(&path, value);
            }
        }
        rules.check()?;
        Ok((rules, report))
    }

    /// The ruleset file: its name and description, then the rules that differ from the defaults.
    pub fn to_toml(&self) -> String {
        let mut out = String::from(
            "# A Microcosm ruleset: the rules that differ from the standard ones.\n\
             # To try it, paste it on the Rules page, or drop this file on the game window.\n\n",
        );
        // (Written by hand, to keep the name first: a table would sort its keys.)
        let quoted = |s: &str| Value::String(s.to_string()).to_string();
        out += &format!("[{META}]\nname = {}\n", quoted(&self.name));
        if !self.description.is_empty() {
            out += &format!("description = {}\n", quoted(&self.description));
        }
        out += &format!("game_version = {}\n", quoted(env!("CARGO_PKG_VERSION")));
        if !self.changes.is_empty() {
            out.push('\n');
            out += &toml::to_string(&self.changes).unwrap_or_default();
        }
        out
    }

    /// Rule `path`'s value: the ruleset's, else the default.
    pub fn get(&self, path: &str) -> Option<&Value> {
        lookup(&self.changes, path).or_else(|| default_value(path))
    }

    /// Set rule `path` (kept only if it differs from the default).
    pub fn set(&mut self, path: &str, value: Value) {
        let value = normalize(value);
        if default_value(path) == Some(&value) {
            remove(&mut self.changes, path);
        } else if is_rule(path) {
            insert(&mut self.changes, path, value);
        }
    }

    /// Put rule `path` back to its default.
    pub fn reset(&mut self, path: &str) {
        remove(&mut self.changes, path);
    }

    pub fn is_changed(&self, path: &str) -> bool {
        lookup(&self.changes, path).is_some()
    }

    /// The rules that differ from the defaults, as `section.key`.
    pub fn changed(&self) -> Vec<String> {
        self.changes
            .iter()
            .flat_map(|(section, t)| {
                t.as_table()
                    .into_iter()
                    .flat_map(move |t| t.keys().map(move |k| format!("{section}.{k}")))
            })
            .collect()
    }

    pub fn change_count(&self) -> usize {
        self.changes
            .values()
            .filter_map(Value::as_table)
            .map(Table::len)
            .sum()
    }

    /// Whether these rules make a valid config (what's wrong, if not).
    pub fn check(&self) -> Result<(), String> {
        self.apply(&Config::default(), false).map(|_| ())
    }

    /// `base` with every rule set to this ruleset's value (or the default): the map, seed and
    /// starting life stay `base`'s. `live`: for a running world, whose start-only rules stay too.
    pub fn apply(&self, base: &Config, live: bool) -> Result<Config, String> {
        let mut table = to_table(base);
        for path in rule_paths() {
            if live && is_start_only(&path) {
                continue;
            }
            if let Some(v) = self.get(&path) {
                insert(&mut table, &path, v.clone());
            }
        }
        let mut config: Config = Value::Table(table).try_into().map_err(|e| format!("{e}"))?;
        // (Not saved in a config's text: the painted map's canvas.)
        config.terrain.painted = base.terrain.painted.clone();
        config.validate()?;
        Ok(config)
    }

    /// Set the start-only rules to `config`'s (a running world's, which can't change them).
    /// Returns how many changed.
    pub fn keep_start_only(&mut self, config: &Config) -> usize {
        let table = to_table(config);
        let mut changed = 0;
        for path in START_ONLY {
            if let Some(v) = lookup(&table, path)
                && self.get(path) != Some(v)
            {
                self.set(path, v.clone());
                changed += 1;
            }
        }
        changed
    }
}

/// The rules that differ between two configs, as "section key old to new" (for the event log,
/// whose font has no arrow).
pub fn differences(old: &Config, new: &Config) -> Vec<String> {
    let (a, b) = (to_table(old), to_table(new));
    rule_paths()
        .filter_map(|path| {
            let (x, y) = (lookup(&a, &path)?, lookup(&b, &path)?);
            (x != y).then(|| format!("{} {} to {}", path.replace(['.', '_'], " "), show(x), show(y)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_rules_are_the_defaults() {
        let rules = Ruleset::from_config(&Config::default());
        assert_eq!(rules.change_count(), 0);
        assert_eq!(rules.apply(&Config::default(), false).unwrap(), Config::default());
    }

    #[test]
    fn rulesets_hold_only_rules() {
        assert!(is_rule("chemistry.oxygen_half"));
        assert!(is_rule("light.cell"));
        assert!(!is_rule("world.seed"));
        assert!(!is_rule("world.map"));
        assert!(!is_rule("terrain.cell"));
        assert!(!is_rule("population.ancestor"));
        assert!(is_rule("population.max_population"));
        assert!(!is_rule("chemistry.no_such_rule"));
        for path in START_ONLY {
            assert!(is_rule(path), "{path}");
        }
    }

    #[test]
    fn a_ruleset_reads_back() {
        let mut rules = Ruleset {
            name: "Thin air".into(),
            description: "Little oxygen; \"early Earth\".\nSecond line.".into(),
            ..Default::default()
        };
        rules.set("atmosphere.initial_oxygen", Value::Float(0.05));
        rules.set("light.photo_yield", Value::Float(1.5));
        rules.set("events.enabled", Value::Boolean(false));
        rules.set("vents.count", Value::Integer(5));
        let text = rules.to_toml();
        assert!(text.contains("initial_oxygen = 0.05"), "{text}");
        let (back, report) = Ruleset::parse(&text).unwrap();
        assert_eq!(back, rules);
        assert_eq!(report, ParseReport::default());
        let config = back.apply(&Config::default(), false).unwrap();
        assert_eq!(config.atmosphere.initial_oxygen, 0.05);
        assert_eq!(config.light.photo_yield, 1.5);
        assert!(!config.events.enabled);
        assert_eq!(config.vents.count, 5);
    }

    #[test]
    fn setting_a_default_value_removes_the_change() {
        let mut rules = Ruleset::standard();
        rules.set("chemistry.oxygen_half", Value::Float(0.4));
        assert_eq!(rules.changed(), ["chemistry.oxygen_half"]);
        // 0.25 as an f32 read back as f64 still counts as the default.
        rules.set("chemistry.oxygen_half", Value::Float(0.25f32 as f64));
        assert_eq!(rules.change_count(), 0);
        rules.set("world.seed", Value::Integer(9));
        assert_eq!(rules.change_count(), 0);
    }

    #[test]
    fn unknown_and_per_world_keys_are_skipped() {
        let text = r#"
            [world]
            seed = 7
            map = "Somewhere"
            [population]
            initial = 30
            max_population = 1000
            [chemistry]
            oxygen_half = 0.5
            not_a_rule = 3.0
            [atmosphere]
            size = 80
            [genes]
            min_radius = "big"
        "#;
        let (rules, report) = Ruleset::parse(text).unwrap();
        assert_eq!(report.per_world, 3);
        assert_eq!(report.skipped.len(), 2, "{:?}", report.skipped);
        assert_eq!(rules.change_count(), 3);
        let config = rules.apply(&Config::default(), false).unwrap();
        assert_eq!(config.atmosphere.size, 80.0);
        assert_eq!(config.population.max_population, 1000);
        assert_eq!(config.population.initial, Config::default().population.initial);
    }

    #[test]
    fn invalid_rules_are_refused() {
        assert!(Ruleset::parse("[light]\ncell = -4.0\n").is_err());
        assert!(Ruleset::parse("not toml [").is_err());
    }

    #[test]
    fn live_rules_keep_the_worlds_start_only_rules() {
        let mut world_config = Config::default();
        world_config.light.cell = 8.0;
        world_config.world.seed = 99;
        let mut rules = Ruleset::standard();
        rules.set("chemistry.oxygen_half", Value::Float(0.5));
        let live = rules.apply(&world_config, true).unwrap();
        assert_eq!(live.light.cell, 8.0);
        assert_eq!(live.world.seed, 99);
        assert_eq!(live.chemistry.oxygen_half, 0.5);
        let fresh = rules.apply(&world_config, false).unwrap();
        assert_eq!(fresh.light.cell, Config::default().light.cell);
        assert_eq!(fresh.world.seed, 99);
        assert_eq!(rules.keep_start_only(&world_config), 1);
        assert!(rules.is_changed("light.cell"));
        assert_eq!(
            differences(&Config::default(), &live),
            [
                "chemistry oxygen half 0.25 to 0.5",
                "light cell 16 to 8"
            ]
        );
    }

    #[test]
    fn a_ruleset_file_is_a_config_file() {
        let mut rules = Ruleset { name: "Test".into(), ..Default::default() };
        rules.set("feeding.bite_rate", Value::Float(0.6));
        let config = Config::from_text(&rules.to_toml(), "test", None, &|_| Ok(None)).unwrap();
        assert_eq!(config.feeding.bite_rate, 0.6);
    }
}
