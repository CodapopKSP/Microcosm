//! The rules editor: every tuning number of `configs/default.toml`, editable from the New world
//! page (for the next world) and in game (for the running one), saved as rulesets and shared as
//! text or files (see `evo_core::rules`).
//!
//! What it lists, in what order and with what explanations comes from the built-in
//! `default.toml` itself: its sections, keys and comments. A rule added there shows up here.

use std::sync::OnceLock;
use std::time::Instant;

use bevy::prelude::*;
use bevy::window::FileDragAndDrop;
use bevy_egui::{EguiClipboard, EguiContexts, egui};
use evo_core::Config;
use evo_core::rules::{self, ParseReport, Ruleset};
use toml::Value;

use crate::menu::{ACCENT, ERROR, MUTED, TEXT};
use crate::sim::SimState;
use crate::ui::UiState;

pub struct RulesPlugin;

impl Plugin for RulesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DroppedRules>()
            .init_resource::<GameRules>()
            .add_systems(
                Update,
                receive_drops.run_if(
                    in_state(crate::AppState::Menu).or_else(in_state(crate::AppState::Running)),
                ),
            )
            // A new world (or another save) has rules of its own.
            .add_systems(OnEnter(crate::AppState::Running), |mut game: ResMut<GameRules>| {
                game.editor = None;
            });
    }
}

/// A ruleset file dropped on the window, for the menu or the game to take.
#[derive(Resource, Default)]
pub struct DroppedRules(pub Option<Result<(Ruleset, ParseReport), String>>);

fn receive_drops(mut drops: MessageReader<FileDragAndDrop>, mut inbox: ResMut<DroppedRules>) {
    for drop in drops.read() {
        let FileDragAndDrop::DroppedFile { path_buf, .. } = drop else {
            continue;
        };
        if path_buf.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let read = std::fs::read_to_string(path_buf)
            .map_err(|e| e.to_string())
            .and_then(|text| Ruleset::parse(&text));
        inbox.0 = Some(read.map(|(mut r, report)| {
            if r.name.is_empty() {
                r.name = path_buf
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
            }
            (r, report)
        }));
    }
}

/// One section of the rules (`[chemistry]`), as `default.toml` lays it out.
pub struct Section {
    pub title: String,
    /// The comment above the section, if any.
    pub note: String,
    pub rules: Vec<Rule>,
}

pub struct Rule {
    /// `section.key`
    pub path: String,
    pub label: String,
    /// What the rule does: the comment after it in `default.toml` (one line, every rule has one).
    pub note: String,
}

/// The rules, section by section, from the built-in `default.toml`.
pub fn schema() -> &'static [Section] {
    static SCHEMA: OnceLock<Vec<Section>> = OnceLock::new();
    SCHEMA.get_or_init(|| parse_schema(crate::paths::DEFAULT_CONFIG))
}

fn parse_schema(text: &str) -> Vec<Section> {
    let mut sections: Vec<(String, Section)> = Vec::new();
    // Comment lines since the last blank line, key or header: a section's note, if a header
    // comes next. (Comment lines among the keys are notes on the file, not on one rule.)
    let mut pending: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            pending.clear();
        } else if let Some(comment) = line.strip_prefix('#') {
            pending.push(comment.trim().to_string());
        } else if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            sections.push((
                name.to_string(),
                Section {
                    title: section_title(name),
                    note: std::mem::take(&mut pending).join(" "),
                    rules: Vec::new(),
                },
            ));
        } else if let Some((key, rest)) = line.split_once('=')
            && let Some((name, section)) = sections.last_mut().map(|(n, s)| (n.clone(), s))
        {
            let key = key.trim();
            let path = format!("{name}.{key}");
            // The comment after the value (not a # inside a quoted string).
            let trailing = match rest.trim_start().starts_with('"') {
                true => rest.rsplit_once('"').map_or("", |(_, after)| after),
                false => rest,
            };
            let note = trailing.split_once('#').map_or("", |(_, c)| c.trim());
            pending.clear();
            if rules::is_rule(&path) {
                section.rules.push(Rule {
                    label: key_label(key),
                    path,
                    note: note.to_string(),
                });
            }
        }
    }
    sections
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| !s.rules.is_empty())
        .collect()
}

fn section_title(name: &str) -> String {
    match name {
        "parts" => "Body parts".into(),
        "events" => "Random events".into(),
        "stats" => "Statistics".into(),
        _ => capitalize(name),
    }
}

/// `oxygen_half` → "Oxygen half".
fn key_label(key: &str) -> String {
    let words: Vec<String> = key
        .split('_')
        .map(|w| match w {
            "co2" => "CO₂".to_string(),
            "hp" => "HP".to_string(),
            w => w.to_string(),
        })
        .collect();
    capitalize(&words.join(" "))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The editor's state: the rules being edited and the controls around them.
pub struct RulesEditor {
    pub rules: Ruleset,
    /// What the rules were last loaded or saved as (in game: the running world's rules), so the
    /// editor can tell they've been changed since.
    pub origin: Ruleset,
    /// In a running world: the start-only rules can't be changed.
    live: bool,
    search: String,
    section: usize,
    changed_only: bool,
    /// What's wrong with the rules, if anything (they can't be used until it's fixed).
    pub error: Option<String>,
    /// The last thing done (saved, copied, a file read) and whether it went wrong.
    message: Option<(String, bool)>,
    /// A warning about the value just changed, shown briefly, and since when.
    warning: Option<(String, Instant)>,
    /// The saved rulesets.
    pub presets: Vec<Ruleset>,
    confirm_delete: bool,
}

impl RulesEditor {
    /// An editor for the next world's rules.
    pub fn new(rules: Ruleset) -> Self {
        let mut ed = Self {
            origin: rules.clone(),
            rules,
            live: false,
            search: String::new(),
            section: 0,
            changed_only: false,
            error: None,
            message: None,
            warning: None,
            presets: Vec::new(),
            confirm_delete: false,
        };
        ed.refresh_presets();
        ed.check();
        ed
    }

    /// An editor for a running world's rules.
    pub fn for_world(config: &Config) -> Self {
        let mut ed = Self::new(Ruleset::from_config(config));
        ed.live = true;
        ed
    }

    pub fn refresh_presets(&mut self) {
        self.presets = crate::paths::list_rulesets();
    }

    /// The rules differ from what they were last loaded or saved as (or, in game, the world's).
    pub fn edited(&self) -> bool {
        self.rules != self.origin
    }

    fn check(&mut self) {
        self.error = self.rules.check().err();
    }

    fn say(&mut self, text: impl Into<String>, bad: bool) {
        self.message = Some((text.into(), bad));
    }

    /// Switch to other rules (a preset, the standard ones). In game they're only staged, and the
    /// world's start-only rules stay.
    pub fn load(&mut self, mut rules: Ruleset, world: Option<&Config>) -> usize {
        let kept = world.map_or(0, |c| rules.keep_start_only(c));
        if !self.live {
            self.origin = rules.clone();
        }
        self.rules = rules;
        self.confirm_delete = false;
        self.check();
        kept
    }

    /// Take in rules from outside (pasted, or a dropped file), saying what came of it.
    pub fn import(
        &mut self,
        read: Result<(Ruleset, ParseReport), String>,
        world: Option<&Config>,
    ) {
        match read {
            Err(e) => self.say(format!("Those aren't rules Microcosm can read: {e}"), true),
            Ok((rules, report)) => {
                let what = match rules.name.as_str() {
                    "" => "the rules".to_string(),
                    name => format!("\u{201c}{name}\u{201d}"),
                };
                let count = rules.change_count();
                let kept = self.load(rules, world);
                let mut text = format!(
                    "Loaded {what}: {count} change{} from the standard rules.",
                    plural(count)
                );
                if kept > 0 {
                    text += &format!(
                        " {kept} that only work in a new world were left as this world has them."
                    );
                }
                if !report.skipped.is_empty() {
                    text += &format!(
                        " Skipped (from another version?): {}.",
                        report.skipped.join(", ")
                    );
                }
                if self.live {
                    text += " Apply them to use them.";
                } else if self.presets.iter().all(|p| p != &self.rules) {
                    text += " Save them to keep them in your list.";
                }
                self.say(text, false);
            }
        }
    }
}

/// How long a warning stays up, and how much of that it spends fading out (seconds).
const WARNING_TIME: f32 = 6.0;
const WARNING_FADE: f32 = 1.5;

/// How opaque a warning is `age` seconds after it came up; `None` once it's gone.
fn warning_opacity(age: f32) -> Option<f32> {
    (age < WARNING_TIME).then(|| ((WARNING_TIME - age) / WARNING_FADE).min(1.0))
}

/// What to warn about after `path` was changed, if its value now risks something that's hard to
/// see coming: more mutation or a tighter species threshold than standard splits lineages into
/// new species before they can grow.
fn warning_for(rules: &Ruleset, path: &str) -> Option<String> {
    let value = rules.get(path)?.as_float()?;
    let standard = rules::default_value(path)?.as_float()?;
    let what = match path {
        "mutation.rate" if value > standard => "A higher mutation rate",
        "species.threshold" if value < standard => "A lower species threshold",
        _ => return None,
    };
    let members = rules.get("species.established").and_then(Value::as_integer)?;
    Some(format!(
        "{what} splits life into many small species. Too far, and almost none reach the \
         {members} members a species needs to be named and listed."
    ))
}

/// The warning, over the bottom of `area`, until it has faded away.
fn show_warning(ctx: &egui::Context, ed: &mut RulesEditor, area: egui::Rect) {
    let Some((text, since)) = &ed.warning else {
        return;
    };
    let Some(opacity) = warning_opacity(since.elapsed().as_secs_f32()) else {
        ed.warning = None;
        return;
    };
    egui::Area::new(egui::Id::new("rules_warning"))
        .order(egui::Order::Tooltip)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(area.center_bottom() - egui::vec2(0.0, 12.0))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_opacity(opacity);
            egui::Frame::new()
                .fill(egui::Color32::from_rgb(58, 42, 18))
                .stroke(egui::Stroke::new(1.0, WARNING))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(16, 10))
                .show(ui, |ui| {
                    ui.set_width(460.0);
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).size(14.0).color(WARNING))
                            .wrap(),
                    );
                });
        });
    ctx.request_repaint();
}

const WARNING: egui::Color32 = egui::Color32::from_rgb(255, 205, 120);

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// What the rules are called in a picker: their name, else "Standard" or "Custom".
pub fn rules_title(rules: &Ruleset) -> String {
    match (rules.name.trim(), rules.change_count()) {
        ("", 0) => "Standard".into(),
        ("", _) => "Custom".into(),
        (name, _) => name.into(),
    }
}

/// A one-line summary: how far the rules are from the standard ones.
pub fn summary(rules: &Ruleset) -> String {
    match rules.change_count() {
        0 => "The standard rules".into(),
        n => format!("{n} change{} from the standard rules", plural(n)),
    }
}

/// The saved rulesets to pick from (and the standard rules). In game, picking one stages it.
pub fn preset_picker(ui: &mut egui::Ui, ed: &mut RulesEditor, width: f32, world: Option<&Config>) {
    let mut title = rules_title(&ed.rules);
    if ed.edited() && !ed.live {
        title += " (edited)";
    }
    let mut picked = None;
    egui::ComboBox::from_id_salt(("rules_preset", ed.live))
        .width(width)
        .height(300.0)
        .selected_text(egui::RichText::new(title).size(15.0))
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(false, "Standard")
                .on_hover_text("The rules the game comes with")
                .clicked()
            {
                picked = Some(Ruleset::standard());
            }
            for p in &ed.presets {
                let mut r = ui.selectable_label(p == &ed.rules, &p.name);
                if !p.description.is_empty() {
                    r = r.on_hover_text(&p.description);
                }
                if r.clicked() {
                    picked = Some(p.clone());
                }
            }
            if ed.presets.is_empty() {
                ui.label(
                    egui::RichText::new("Rules you save or are sent show up here.")
                        .size(12.5)
                        .color(MUTED),
                );
            }
        });
    if let Some(rules) = picked {
        let name = rules_title(&rules);
        let kept = ed.load(rules, world);
        let text = match (ed.live, kept) {
            (true, 0) => format!("{name}: apply them to use them in this world."),
            (true, k) => format!(
                "{name}: apply them to use them. {k} that only work in a new world stay as \
                 this world has them."
            ),
            _ => format!("{name}: {}.", summary(&ed.rules).to_lowercase()),
        };
        ed.say(text, false);
    }
}

/// Name and description, and the buttons that keep and share the rules: save, delete, copy,
/// paste, the rules folder, and back to the standard rules.
pub fn file_bar(
    ui: &mut egui::Ui,
    ed: &mut RulesEditor,
    clipboard: &mut EguiClipboard,
    world: Option<&Config>,
) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Load").color(MUTED));
        preset_picker(ui, ed, 220.0, world);
        ui.add_space(14.0);
        ui.label(egui::RichText::new("Name").color(MUTED));
        ui.add(
            egui::TextEdit::singleline(&mut ed.rules.name)
                .desired_width(200.0)
                .hint_text("name these rules"),
        );
        if button(ui, "Save")
            .on_hover_text("Keep these rules in your list (in the rules folder)")
            .clicked()
        {
            if ed.rules.name.trim().is_empty() {
                ed.say("Give the rules a name first.", true);
            } else if let Some(e) = &ed.error {
                ed.say(format!("These rules can't be used yet: {e}"), true);
            } else {
                ed.rules.name = ed.rules.name.trim().to_string();
                match crate::paths::save_ruleset(&ed.rules) {
                    Ok(path) => {
                        if !ed.live {
                            ed.origin = ed.rules.clone();
                        }
                        ed.refresh_presets();
                        ed.say(format!("Saved to {}", path.display()), false);
                    }
                    Err(e) => ed.say(format!("Couldn't save: {e}"), true),
                }
            }
        }
        let saved = ed.presets.iter().any(|p| p.name == ed.rules.name.trim());
        if saved {
            let text = if ed.confirm_delete { "Really delete?" } else { "Delete" };
            if button(ui, text)
                .on_hover_text("Remove this ruleset from your list")
                .clicked()
            {
                if ed.confirm_delete {
                    let name = ed.rules.name.trim().to_string();
                    match crate::paths::delete_ruleset(&name) {
                        Ok(()) => ed.say(format!("Deleted \u{201c}{name}\u{201d}."), false),
                        Err(e) => ed.say(format!("Couldn't delete: {e}"), true),
                    }
                    ed.refresh_presets();
                    ed.confirm_delete = false;
                } else {
                    ed.confirm_delete = true;
                }
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("About").color(MUTED));
        ui.add(
            egui::TextEdit::singleline(&mut ed.rules.description)
                .desired_width(ui.available_width() - 330.0)
                .hint_text("what these rules are for, what to look for"),
        );
        if button(ui, "Copy")
            .on_hover_text("Copy these rules as text, to paste to someone (only the changes)")
            .clicked()
        {
            clipboard.set_text(&ed.rules.to_toml());
            ed.say(
                "Copied. Anyone can paste them on their Rules page to try them.",
                false,
            );
        }
        if button(ui, "Paste")
            .on_hover_text("Use rules someone copied for you")
            .clicked()
        {
            match clipboard.get_text() {
                Some(text) if !text.trim().is_empty() => ed.import(Ruleset::parse(&text), world),
                _ => ed.say("There's nothing to paste.", true),
            }
        }
        if button(ui, "Folder")
            .on_hover_text(
                "Open the rules folder: saved rules are files there, to send and receive. \
                 (You can also drop a rules file on the window.)",
            )
            .clicked()
        {
            let dir = crate::paths::rules_dir();
            let opened = std::fs::create_dir_all(&dir)
                .map_err(|e| e.to_string())
                .and_then(|_| crate::paths::open_path(&dir));
            if let Err(e) = opened {
                ed.say(format!("Couldn't open {}: {e}", dir.display()), true);
            }
        }
        if button(ui, "Reset all")
            .on_hover_text("Every rule back to the standard value")
            .clicked()
        {
            let named = Ruleset::standard()
                .named(ed.rules.name.clone(), ed.rules.description.clone());
            let origin = ed.origin.clone();
            ed.load(named, world);
            // (Resetting is an edit: the rules were loaded from somewhere else.)
            if !ed.live {
                ed.origin = origin;
            }
            ed.say("Every rule is back to its standard value.", false);
        }
    });
    if let Some(e) = &ed.error {
        ui.colored_label(ERROR, format!("These rules can't be used: {e}"));
    } else if let Some((text, bad)) = &ed.message {
        let color = if *bad { ERROR } else { ACCENT };
        ui.add(egui::Label::new(egui::RichText::new(text).size(13.0).color(color)).wrap());
    }
}

/// The rules themselves: the sections down the left, the chosen section's rules on the right
/// (or everything that matches the search, or everything changed).
pub fn body(ui: &mut egui::Ui, ed: &mut RulesEditor, height: f32) {
    let sections = schema();
    ed.section = ed.section.min(sections.len().saturating_sub(1));
    let shown = ui.horizontal_top(|ui| {
        // (Fixed: the separator between the columns would otherwise take all the height there is.)
        ui.set_height(height);
        // The sections.
        ui.vertical(|ui| {
            ui.set_width(190.0);
            ui.add(
                egui::TextEdit::singleline(&mut ed.search)
                    .desired_width(190.0)
                    .hint_text("Search the rules"),
            );
            ui.add_space(4.0);
            let changed = ed.rules.change_count();
            ui.checkbox(
                &mut ed.changed_only,
                egui::RichText::new(format!("Only the changed ({changed})")).color(MUTED),
            );
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .id_salt("rules_sections")
                .max_height(height - 70.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(180.0);
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                    for (i, s) in sections.iter().enumerate() {
                        let n = s.rules.iter().filter(|r| ed.rules.is_changed(&r.path)).count();
                        let on = i == ed.section && ed.search.is_empty() && !ed.changed_only;
                        let text = if n > 0 {
                            egui::RichText::new(format!("{}  ·  {n}", s.title)).color(ACCENT)
                        } else {
                            egui::RichText::new(&s.title).color(TEXT)
                        };
                        let r = ui.add(
                            egui::Button::selectable(on, text.size(14.5))
                                .min_size(egui::vec2(180.0, 24.0)),
                        );
                        crate::ui_sfx::hover_sound(&r);
                        if r.clicked() {
                            ed.section = i;
                            ed.search.clear();
                            ed.changed_only = false;
                        }
                    }
                    });
                });
        });
        ui.separator();
        // The rules.
        ui.vertical(|ui| {
            egui::ScrollArea::vertical()
                .id_salt("rules_values")
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let query = ed.search.trim().to_lowercase();
                    if query.is_empty() && !ed.changed_only {
                        let s = &sections[ed.section];
                        section_rules(ui, ed, s, s.rules.iter().collect(), false);
                        return;
                    }
                    let mut any = false;
                    for s in sections {
                        let shown: Vec<&Rule> = s
                            .rules
                            .iter()
                            .filter(|r| !ed.changed_only || ed.rules.is_changed(&r.path))
                            .filter(|r| {
                                query.is_empty()
                                    || r.label.to_lowercase().contains(&query)
                                    || r.path.to_lowercase().contains(&query)
                                    || r.note.to_lowercase().contains(&query)
                            })
                            .collect();
                        if !shown.is_empty() {
                            any = true;
                            section_rules(ui, ed, s, shown, true);
                            ui.add_space(10.0);
                        }
                    }
                    if !any {
                        let text = if ed.changed_only && query.is_empty() {
                            "Every rule has its standard value."
                        } else {
                            "No rule matches."
                        };
                        ui.label(egui::RichText::new(text).color(MUTED));
                    }
                });
        });
    });
    show_warning(ui.ctx(), ed, shown.response.rect);
}

/// One section's rules, as a table: name, value, and a way back to the standard value.
fn section_rules(
    ui: &mut egui::Ui,
    ed: &mut RulesEditor,
    section: &Section,
    shown: Vec<&Rule>,
    with_title: bool,
) {
    if with_title {
        ui.label(egui::RichText::new(&section.title).size(16.0).strong().color(TEXT));
    } else {
        ui.label(egui::RichText::new(&section.title).size(20.0).color(TEXT));
        if !section.note.is_empty() {
            ui.label(egui::RichText::new(&section.note).size(13.0).color(MUTED));
        }
    }
    ui.add_space(6.0);
    let mut changed = false;
    // What's left beside the name, value and reset columns shows what each rule does, in full.
    let note_width = (ui.available_width() - 190.0 - 110.0 - 90.0 - 3.0 * 16.0 - 16.0).max(0.0);
    egui::Grid::new(("rules_grid", &section.title))
        .num_columns(4)
        .spacing([16.0, 6.0])
        .min_col_width(80.0)
        .striped(true)
        .show(ui, |ui| {
            for rule in shown {
                let locked = ed.live && rules::is_start_only(&rule.path);
                let is_changed = ed.rules.is_changed(&rule.path);
                let color = match (locked, is_changed) {
                    (true, _) => MUTED,
                    (_, true) => ACCENT,
                    _ => TEXT,
                };
                let standard = rules::default_value(&rule.path)
                    .map(rules::show)
                    .unwrap_or_default();
                // (The description is beside it, unless the window is too narrow for it.)
                let mut tip = if note_width > 60.0 { String::new() } else { rule.note.clone() };
                if locked {
                    tip += "\n\nOnly set when a world is made: start a new world to change it.";
                }
                tip += &format!("\n\n{}   ·   standard: {standard}", rule.path);
                let tip = tip.trim().to_string();
                ui.allocate_ui_with_layout(
                    egui::vec2(190.0, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(190.0);
                        ui.add(
                            egui::Label::new(egui::RichText::new(&rule.label).color(color))
                                .truncate(),
                        )
                        .on_hover_text(&tip);
                    },
                );
                ui.add_enabled_ui(!locked, |ui| {
                    if value_widget(ui, &mut ed.rules, &rule.path) {
                        changed = true;
                        ed.warning = warning_for(&ed.rules, &rule.path).map(|w| (w, Instant::now()));
                    }
                });
                // (A fixed width, so the notes line up from one section to the next.)
                ui.allocate_ui_with_layout(
                    egui::vec2(90.0, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(90.0);
                        if locked {
                            ui.label(
                                egui::RichText::new("new worlds only").size(12.0).color(MUTED),
                            );
                        } else if is_changed {
                            let r = ui
                                .small_button("reset")
                                .on_hover_text(format!("Back to the standard value, {standard}"));
                            crate::ui_sfx::hover_sound(&r);
                            if r.clicked() {
                                ed.rules.reset(&rule.path);
                                ed.warning = None;
                                changed = true;
                            }
                        }
                    },
                );
                if note_width > 60.0 {
                    ui.allocate_ui_with_layout(
                        egui::vec2(note_width, 20.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(note_width);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&rule.note).size(12.5).color(MUTED),
                                )
                                .wrap(),
                            )
                            .on_hover_text(&tip);
                        },
                    );
                }
                ui.end_row();
            }
        });
    if changed {
        ed.confirm_delete = false;
        ed.check();
    }
}

/// The control for one rule's value. Returns whether it changed.
fn value_widget(ui: &mut egui::Ui, rules: &mut Ruleset, path: &str) -> bool {
    let Some(value) = rules.get(path).cloned() else {
        return false;
    };
    let standard = rules::default_value(path);
    let new = match value {
        Value::Float(f) => {
            let mut v = f;
            let reference = standard.and_then(Value::as_float).unwrap_or(f);
            // (A rule that's normally 0 has no scale of its own: drag it as if it were around 1.)
            let scale = if reference == 0.0 { 1.0 } else { reference.abs() };
            let speed = (v.abs().max(scale) * 0.005).max(1e-4);
            // Temperatures can go below zero; nothing else should.
            let low = if path.starts_with("temperature.") { -100.0 } else { 0.0 };
            let r = ui.add_sized(
                [110.0, 20.0],
                egui::DragValue::new(&mut v)
                    .speed(speed)
                    .range(low..=1e9)
                    .custom_formatter(|n, _| rules::show(&Value::Float(n))),
            );
            r.changed().then_some(Value::Float(v))
        }
        Value::Integer(i) => {
            let mut v = i;
            let speed = (i.abs() as f64 * 0.01).max(0.05);
            let r = ui.add_sized(
                [110.0, 20.0],
                egui::DragValue::new(&mut v).speed(speed).range(0..=u32::MAX as i64),
            );
            r.changed().then_some(Value::Integer(v))
        }
        Value::Boolean(b) => {
            let mut v = b;
            let r = ui.checkbox(&mut v, if b { "on" } else { "off" });
            r.changed().then_some(Value::Boolean(v))
        }
        Value::String(s) => {
            let mut v = s;
            let r = ui.add(egui::TextEdit::singleline(&mut v).desired_width(110.0));
            r.changed().then_some(Value::String(v))
        }
        other => {
            ui.label(rules::show(&other));
            None
        }
    };
    match new {
        Some(v) => {
            rules.set(path, v);
            true
        }
        None => false,
    }
}

fn button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let r = ui.button(egui::RichText::new(text).size(14.0));
    crate::ui_sfx::hover_sound(&r);
    r
}

/// The running world's rules editor (opened from the in-game settings menu).
#[derive(Resource, Default)]
pub struct GameRules {
    editor: Option<RulesEditor>,
}

/// The in-game Rules window: change the running world's rules, and save or share them.
pub(crate) fn rules_panel(
    mut contexts: EguiContexts,
    mut ui_state: ResMut<UiState>,
    mut game: ResMut<GameRules>,
    mut sim: ResMut<SimState>,
    mut clipboard: ResMut<EguiClipboard>,
    mut dropped: ResMut<DroppedRules>,
) -> Result {
    if let Some(read) = dropped.0.take() {
        ui_state.show_rules = true;
        let config = sim.world.config.clone();
        let ed = game.editor.get_or_insert_with(|| RulesEditor::for_world(&config));
        ed.import(read, Some(&config));
    }
    if !ui_state.show_rules {
        return Ok(());
    }
    let ctx = contexts.ctx_mut()?.clone();
    let config = sim.world.config.clone();
    let ed = game.editor.get_or_insert_with(|| RulesEditor::for_world(&config));
    // The world's rules changed underneath (another save loaded): start from them, keeping
    // edits not yet applied.
    let current = Ruleset::from_config(&sim.world.config);
    if !same_rules(&current, &ed.origin) {
        let edited = ed.edited();
        ed.origin = current.clone();
        if !edited {
            let (name, description) = (ed.rules.name.clone(), ed.rules.description.clone());
            ed.rules = current.named(name, description);
        }
    }
    let mut open = true;
    let mut apply = false;
    egui::Window::new("Rules")
        .title_bar(false)
        .frame(crate::ui::hud::panel())
        .default_size([1000.0, 600.0])
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .resizable(false)
        .show(&ctx, |ui| {
            ui.set_width(1000.0);
            ui.style_mut().visuals.override_text_color = Some(TEXT);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(egui::RichText::new("Rules of this world").size(22.0));
                    ui.label(
                        egui::RichText::new(
                            "Change how the world works while it runs. Grid sizes, the clock and \
                             the starting air and vents are set when a world is made.",
                        )
                        .size(12.5)
                        .color(MUTED),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                    if button(ui, "Close").clicked() {
                        open = false;
                    }
                });
            });
            ui.add_space(8.0);
            file_bar(ui, ed, &mut clipboard, Some(&config));
            ui.separator();
            body(ui, ed, 380.0);
            ui.separator();
            ui.horizontal(|ui| {
                let pending = changed_between(&ed.origin, &ed.rules);
                let ready = pending > 0 && ed.error.is_none();
                let r = ui.add_enabled(
                    ready,
                    egui::Button::new(egui::RichText::new("Apply to this world").size(16.0))
                        .min_size([200.0, 32.0].into()),
                );
                crate::ui_sfx::hover_sound(&r);
                apply = r.clicked();
                let r = ui.add_enabled(pending > 0, egui::Button::new("Undo changes"));
                crate::ui_sfx::hover_sound(&r);
                if r.clicked() {
                    let (name, description) = (ed.rules.name.clone(), ed.rules.description.clone());
                    ed.rules = ed.origin.clone().named(name, description);
                    ed.error = None;
                }
                let text = match pending {
                    0 => "The world runs on these rules.".to_string(),
                    n => format!("{n} change{} not applied yet", plural(n)),
                };
                ui.label(egui::RichText::new(text).size(13.0).color(MUTED));
            });
        });
    if apply {
        let result = ed
            .rules
            .apply(&sim.world.config, true)
            .and_then(|c| sim.world.change_rules(c));
        match result {
            Ok(changes) => {
                ed.origin = Ruleset::from_config(&sim.world.config);
                let n = changes.len();
                ed.say(
                    format!("{n} rule{} changed (noted in the event log).", plural(n)),
                    false,
                );
            }
            Err(e) => ed.say(format!("Couldn't apply them: {e}"), true),
        }
    }
    ui_state.show_rules = open;
    Ok(())
}

/// The same rules, whatever they're called.
fn same_rules(a: &Ruleset, b: &Ruleset) -> bool {
    changed_between(a, b) == 0
}

/// How many rules differ between two rulesets.
fn changed_between(a: &Ruleset, b: &Ruleset) -> usize {
    rules::rule_paths().filter(|p| a.get(p) != b.get(p)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_rules_files_are_read() {
        use bevy::state::app::StatesPlugin;
        let dir = std::env::temp_dir().join(format!("evo_rules_drop_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let named = dir.join("Thin air.toml");
        std::fs::write(&named, "[atmosphere]\ninitial_oxygen = 0.05\n").unwrap();
        let map = dir.join("a.map");
        std::fs::write(&map, b"").unwrap();
        let drop = |path: &std::path::Path| {
            let mut app = App::new();
            app.add_plugins(StatesPlugin)
                .add_message::<FileDragAndDrop>()
                .init_resource::<DroppedRules>()
                .add_systems(Update, receive_drops);
            app.world_mut().write_message(FileDragAndDrop::DroppedFile {
                window: Entity::PLACEHOLDER,
                path_buf: path.to_path_buf(),
            });
            app.update();
            app.world_mut().resource_mut::<DroppedRules>().0.take()
        };
        // An unnamed ruleset takes its file's name.
        let (rules, _) = drop(&named).unwrap().unwrap();
        assert_eq!(rules.name, "Thin air");
        assert_eq!(rules.changed(), ["atmosphere.initial_oxygen"]);
        // Not a rules file: left alone (a map is the map editor's).
        assert!(drop(&map).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn splitting_life_up_is_warned_about() {
        let warned = |path: &str, v: f64| {
            let mut rules = Ruleset::standard();
            rules.set(path, Value::Float(v));
            warning_for(&rules, path)
        };
        assert!(warned("mutation.rate", 0.3).unwrap().contains("200 members"));
        assert!(warned("species.threshold", 0.01).is_some());
        // The other way, or another rule: nothing to say.
        assert!(warned("mutation.rate", 0.01).is_none());
        assert!(warned("species.threshold", 0.1).is_none());
        assert!(warned("species.genus_threshold", 0.01).is_none());
        // It holds, fades, and goes.
        assert_eq!(warning_opacity(1.0), Some(1.0));
        assert!(warning_opacity(WARNING_TIME - 0.5).unwrap() < 0.5);
        assert_eq!(warning_opacity(WARNING_TIME), None);
    }

    #[test]
    fn every_rule_is_listed_once() {
        let listed: Vec<&str> = schema()
            .iter()
            .flat_map(|s| s.rules.iter().map(|r| r.path.as_str()))
            .collect();
        let mut all: Vec<String> = rules::rule_paths().collect();
        all.sort();
        let mut sorted: Vec<&str> = listed.clone();
        sorted.sort();
        assert_eq!(sorted, all);
    }

    #[test]
    fn notes_come_from_the_comments() {
        let rule = |path: &str| {
            schema()
                .iter()
                .flat_map(|s| &s.rules)
                .find(|r| r.path == path)
                .unwrap()
        };
        assert_eq!(rule("chemistry.oxygen_half").label, "Oxygen half");
        assert!(rule("chemistry.oxygen_half").note.contains("aerobic respiration"));
        assert_eq!(rule("chemistry.co2_half").label, "CO₂ half");
        // Only a rule's own comment describes it, not comment lines above it.
        assert!(!rule("events.temperature_shift").note.contains("never random"));
        assert!(!rule("population.vent_initial").note.contains("founding lineage"));
        let chemistry = schema().iter().find(|s| s.title == "Chemistry").unwrap();
        assert!(chemistry.note.contains("today's air"));
    }

    /// Every rule says what it does (in `default.toml`, after its value), in one line.
    #[test]
    fn every_rule_has_a_description() {
        for rule in schema().iter().flat_map(|s| &s.rules) {
            assert!(
                rule.note.len() >= 10 && !rule.note.contains('\n'),
                "{} needs a description in configs/default.toml",
                rule.path
            );
        }
    }
}
