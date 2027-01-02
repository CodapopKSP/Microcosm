//! Alerts: cards in the middle of the screen that tell the player something worth stopping for.
//! They come one at a time, and each stays until it's closed.

use std::collections::{HashSet, VecDeque};

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use evo_core::World;
use evo_core::species::Species;

use super::hud::{self, ACCENT, MUTED, TEXT};
use super::{UiState, species};
use crate::sim::SimState;

struct Alert {
    title: String,
    /// The species it's about: pictured and named under the title.
    species: Option<(u32, String)>,
    /// What it came from, in small print.
    origin: Option<String>,
    lines: Vec<String>,
}

const WELCOME: &str = "Your world has just begun, but it may be a while before evolution has had a \
    chance to create new and diverse species. In the meantime, you may want to turn on timewarp at \
    the top left and brew some tea.";

/// Things worth telling the first time a species evolves them.
#[derive(Clone, Copy, PartialEq, Debug)]
enum First {
    Photosynthesizer,
    Chemotroph,
    Scavenger,
    Predator,
    Moving,
    Parasite,
}

impl First {
    /// What a species' founder makes it: its main diet, and whether it can move.
    fn of(founder: &evo_core::Genome, config: &evo_core::Config) -> Vec<First> {
        let t = evo_core::Traits::decode(founder, config);
        let diets = [First::Photosynthesizer, First::Chemotroph, First::Scavenger, First::Predator];
        let mut is = vec![diets[t.main_diet()]];
        if t.is_motile() {
            is.push(First::Moving);
        }
        is
    }

    /// "The first ... has evolved!"
    fn name(self) -> &'static str {
        match self {
            First::Photosynthesizer => "photosynthesizing species",
            First::Chemotroph => "chemotroph species",
            First::Scavenger => "scavenger species",
            First::Predator => "predator species",
            First::Moving => "moving species",
            First::Parasite => "parasite",
        }
    }
}

#[derive(Resource, Default)]
pub struct Alerts {
    waiting: VecDeque<Alert>,
    /// The world has had a species evolve (so the next isn't the first).
    evolved: bool,
    /// What the world has had already.
    had: Vec<First>,
    /// The named species looked at already.
    known: HashSet<u32>,
}

impl Alerts {
    /// For a world that has just been made or loaded.
    fn start(&mut self, world: &World) {
        // Whatever it has already is no news.
        *self = Self::default();
        self.watch(world);
        self.waiting.clear();
        if world.tick == 0 {
            self.waiting.push_back(Alert {
                title: "Welcome to Microcosm.".into(),
                species: None,
                origin: None,
                lines: vec![WELCOME.into()],
            });
        }
    }

    /// See whether there's something new to tell.
    fn watch(&mut self, world: &World) {
        let mut new: Vec<&Species> = world
            .species
            .species
            .values()
            .filter(|s| s.established && !self.known.contains(&s.id))
            .collect();
        // Those put there come first: they aren't news, and nor is what they can do after them.
        new.sort_by_key(|s| (s.parent.is_some(), s.established_at, s.id));
        for s in new {
            self.known.insert(s.id);
            let mut firsts = First::of(&s.founder, &world.config);
            firsts.retain(|f| !self.had.contains(f));
            self.had.extend(&firsts);
            if s.parent.is_none() {
                continue;
            }
            let first_species = !std::mem::replace(&mut self.evolved, true);
            if first_species || !firsts.is_empty() {
                self.waiting.push_back(evolved(world, s, first_species, &firsts));
            }
        }
        if !self.had.contains(&First::Parasite)
            && let Some(s) = world.species.species.values().find(|s| s.parasite)
        {
            self.had.push(First::Parasite);
            self.waiting.push_back(Alert {
                title: format!("The first {} has evolved!", First::Parasite.name()),
                species: Some((s.id, world.species.called(s.id).to_string())),
                origin: None,
                lines: vec!["It lives inside other organisms and feeds on them.".into()],
            });
        }
    }
}

/// The alert for a species that has evolved: the first to (`first_species`), or the first of some
/// kind.
fn evolved(world: &World, s: &Species, first_species: bool, firsts: &[First]) -> Alert {
    let from = s
        .parent
        .and_then(|p| world.species.established_ancestor(p))
        .and_then(|p| world.species.get(p));
    // The title says one thing, and a line under it the rest.
    let (title, rest) = match firsts.split_first() {
        Some((f, rest)) if !first_species => (format!("The first {} has evolved!", f.name()), rest),
        _ => ("A new species has evolved!".into(), firsts),
    };
    let mut lines = Vec::new();
    if !rest.is_empty() {
        let names: Vec<String> = rest.iter().map(|f| format!("the first {}", f.name())).collect();
        let also = if first_species { "" } else { "also " };
        lines.push(format!("It is {also}{}.", names.join(" and ")));
    }
    if let Some(from) = from {
        let new = evo_core::species::whats_new(&from.founder, &s.founder, &world.config);
        // (Not twice that it can move.)
        let told = firsts.contains(&First::Moving);
        lines.extend(new.into_iter().filter(|l| !(told && l == evo_core::species::MOVES)));
    }
    Alert {
        title,
        species: Some((s.id, world.species.called(s.id).to_string())),
        origin: from.map(|p| format!("It evolved from {}.", world.species.called(p.id))),
        lines,
    }
}

pub(super) fn start(mut alerts: ResMut<Alerts>, mut sim: ResMut<SimState>) {
    // (In case it was saved before this was kept track of.)
    sim.world.note_parasites();
    alerts.start(&sim.world);
}

/// Run condition: someone is there to close them (not a stream, or a picture being taken).
pub(super) fn wanted(options: Res<crate::ViewerOptions>, launch: Res<crate::Launch>) -> bool {
    !options.stream && options.screenshot.is_none() && !launch.0.gallery
}

pub(super) fn draw(
    mut contexts: EguiContexts,
    mut alerts: ResMut<Alerts>,
    sim: Res<SimState>,
    ui_state: Res<UiState>,
) -> Result {
    alerts.watch(&sim.world);
    if let Some(alert) = alerts.waiting.front()
        && ui_state.show_ui
        && !show(contexts.ctx_mut()?, &sim.world, alert)
    {
        alerts.waiting.pop_front();
    }
    Ok(())
}

/// Show an alert. Returns false when it was closed.
fn show(ctx: &egui::Context, world: &World, alert: &Alert) -> bool {
    const WIDTH: f32 = 500.0;
    let mut open = true;
    egui::Area::new(egui::Id::new("alert"))
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            hud::panel().inner_margin(18.0).show(ui, |ui| {
                ui.set_width(WIDTH);
                ui.style_mut().visuals.override_text_color = Some(TEXT);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&alert.title).size(21.0).strong().color(ACCENT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        open = !hud::round_button(ui, false, 14.0, hud::icon_close)
                            .on_hover_text("Close")
                            .clicked();
                    });
                });
                if let Some((id, name)) = &alert.species {
                    ui.add_space(8.0);
                    ui.vertical_centered(|ui| {
                        if let Some(s) = world.species.get(*id) {
                            let founder = evo_core::Traits::decode(&s.founder, &world.config);
                            species::portrait(ui, world, s, &founder);
                            ui.add_space(4.0);
                        }
                        ui.label(egui::RichText::new(name).size(19.0).strong());
                    });
                }
                ui.add_space(4.0);
                // Centered under a picture, else a paragraph under the title.
                let align = if alert.species.is_some() { egui::Align::Center } else { egui::Align::Min };
                ui.with_layout(egui::Layout::top_down(align), |ui| {
                    if let Some(origin) = &alert.origin {
                        ui.label(egui::RichText::new(origin).size(14.0).color(MUTED));
                    }
                    for line in &alert.lines {
                        ui.label(egui::RichText::new(line).size(14.0));
                    }
                });
            });
        });
    open
}

#[cfg(test)]
mod tests {
    use evo_core::genome::gene;

    use super::*;

    #[test]
    fn every_title_fits_on_one_line() {
        let mut config = evo_core::Config::default();
        config.population.initial = 1;
        let world = World::new(config);
        let size = |title: String| {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0));
            let alert = Alert { title, species: None, origin: None, lines: Vec::new() };
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let _ = ctx.run_ui(input, |ui| {
                    show(&ui.ctx().clone(), &world, &alert);
                });
            }
            ctx.memory(|m| m.area_rect(egui::Id::new("alert"))).unwrap().size()
        };
        let short = size("Hi".into());
        for f in [
            First::Photosynthesizer,
            First::Chemotroph,
            First::Scavenger,
            First::Predator,
            First::Moving,
            First::Parasite,
        ] {
            let title = format!("The first {} has evolved!", f.name());
            assert!((size(title) - short).length() < 1.0, "{f:?}");
        }
        assert!((size("A much longer title ".repeat(5)) - short).length() > 1.0);
    }

    #[test]
    fn alerts_come_at_the_start_and_with_the_first_new_species() {
        let mut config = evo_core::Config::default();
        config.population.initial = 1;
        config.species.established = 1;
        let mut world = World::new(config.clone());
        let mut alerts = Alerts::default();
        alerts.start(&world);
        assert_eq!(alerts.waiting.len(), 1);
        assert_eq!(alerts.waiting[0].title, "Welcome to Microcosm.");

        // It stays until its button is clicked.
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0));
        let frame = |events: Vec<egui::Event>, world: &World, alert: &Alert| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut open = true;
            let _ = ctx.run_ui(input, |ui| open &= show(&ui.ctx().clone(), world, alert));
            open
        };
        for _ in 0..3 {
            assert!(frame(vec![], &world, &alerts.waiting[0]));
        }
        let card = ctx.memory(|m| m.area_rect(egui::Id::new("alert"))).unwrap();
        assert!(card.center().distance(screen.center()) < 1.0, "{card:?}");
        let click = |at: egui::Pos2, pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let try_click = |at: egui::Pos2| {
            [vec![egui::Event::PointerMoved(at)], vec![click(at, true)], vec![click(at, false)]]
                .into_iter()
                .all(|events| frame(events, &world, &alerts.waiting[0]))
        };
        assert!(try_click(egui::pos2(20.0, 20.0)) && try_click(card.left_center() + egui::vec2(30.0, 0.0)));
        assert!(!try_click(card.right_top() + egui::vec2(-33.0, 33.0)));
        alerts.waiting.clear();

        // Species put there aren't new ones, and nor is what they can do. What evolves is, once.
        alerts.watch(&world);
        let slot = evo_core::parts::slot_offset(0);
        let plant = world.ancestor;
        let mut scavenger = plant;
        scavenger.0[gene::PHOTO] = 0;
        scavenger.0[gene::SCAVENGE] = 0xFF;
        world.species.add_root(&scavenger, &config, 5);
        alerts.watch(&world);
        assert!(alerts.waiting.is_empty());
        let root = world.organisms[0].species;
        let mut evolve = |genome: &evo_core::Genome, world: &mut World| {
            let id = world.species.classify(root, genome, 9, &config);
            assert_ne!(id, root);
            world.species.on_birth(id, &config, 9);
            alerts.watch(world);
            alerts.watch(world);
            let told: Vec<_> = alerts.waiting.drain(..).map(|a| (a.title, a.lines)).collect();
            assert!(told.len() <= 1, "{told:?}");
            told.into_iter().next()
        };
        let swimmer = |mut g: evo_core::Genome| {
            g.0[slot] = 0x15;
            g.0[slot + 1] = 0xFF;
            g
        };
        // The first species, and the first that can move: one card for both.
        let (title, lines) = evolve(&swimmer(plant), &mut world).unwrap();
        assert_eq!(title, "A new species has evolved!");
        assert_eq!(lines[0], "It is the first moving species.");
        assert!(lines[1].contains("grown") && lines.iter().all(|l| l != evo_core::species::MOVES));
        let eater = |diet: usize| {
            let mut g = plant;
            g.0[gene::PHOTO] = 0;
            g.0[diet] = 0xFF;
            g
        };
        assert_eq!(evolve(&eater(gene::SCAVENGE), &mut world), None);
        let (title, lines) = evolve(&eater(gene::HUNT), &mut world).unwrap();
        assert_eq!(title, "The first predator species has evolved!");
        assert_eq!(lines[0], "It lives mostly on prey instead of sunlight.");
        let (title, _) = evolve(&eater(gene::CHEMO), &mut world).unwrap();
        assert_eq!(title, "The first chemotroph species has evolved!");
        assert_eq!(evolve(&swimmer(eater(gene::HUNT)), &mut world), None);

        world.species.species.get_mut(&root).unwrap().parasite = true;
        alerts.watch(&world);
        alerts.watch(&world);
        assert_eq!(alerts.waiting.len(), 1);
        assert_eq!(alerts.waiting[0].title, "The first parasite has evolved!");

        // Loaded later, it says none of it again.
        world.tick = 100;
        alerts.start(&world);
        alerts.watch(&world);
        assert!(alerts.waiting.is_empty());
    }
}
