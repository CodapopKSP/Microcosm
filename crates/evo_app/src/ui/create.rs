//! The Create act's card, beside the Acts of God panel: pick the organism to place (a built-in
//! or saved one, or a pasted genome), unfold its genes to change them with the genome editor's
//! sliders, and say how many each click adds.

use bevy_egui::EguiClipboard;
use bevy_egui::egui::{self, vec2};
use evo_core::{Config, Genome, Traits};

use super::hud::{self, ACCENT, GAP, MUTED, TEXT, WARN};
use super::notebook::PAPER;
use super::sketch::{self, Subject};
use crate::paths::SavedOrganism;
use crate::ui_sfx::HoverSound;

/// The card's inner width.
const WIDTH: f32 = 470.0;
/// Room kept for the card with genes unfolded, so it stays put when they are.
const TALLEST: f32 = 760.0;
/// The most one click adds.
const MAX_COUNT: u32 = 100;

pub(super) struct Creation {
    pub genome: Genome,
    /// What it was started from.
    pub name: String,
    /// The genome as `name` has it, to tell when it has been changed.
    original: Genome,
    pub count: u32,
    /// The genome as text, and what's wrong with it if anything.
    text: String,
    text_error: Option<String>,
    /// What the last click did.
    pub note: Option<String>,
    /// The built-in and the saved organisms, read when the tool is picked up.
    choices: Option<(Vec<(&'static str, &'static str, Genome)>, Vec<SavedOrganism>)>,
    /// A list was open last frame: the click that closes it shouldn't also place anything.
    pub list_open: bool,
}

impl Default for Creation {
    fn default() -> Self {
        Self {
            genome: Genome::default(),
            name: String::new(),
            original: Genome::default(),
            count: 1,
            text: String::new(),
            text_error: None,
            note: None,
            choices: None,
            list_open: false,
        }
    }
}

impl Creation {
    fn start_from(&mut self, genome: Genome, name: &str) {
        self.genome = genome;
        self.original = genome;
        self.name = name.to_string();
        self.text = genome.to_string();
        self.text_error = None;
        self.note = None;
    }

    /// Take a genome from text, if it is one.
    fn paste(&mut self, text: &str) {
        match Genome::parse(text) {
            Ok(g) => self.start_from(g, "Pasted organism"),
            Err(e) => self.text_error = Some(format!("Can't read this genome: {e}")),
        }
    }

    /// Forget the lists, so organisms saved since show up the next time the tool is picked up.
    pub fn put_down(&mut self) {
        self.choices = None;
        self.note = None;
        self.list_open = false;
    }
}

/// Show the card, its top right corner at `corner`, or higher if there isn't room below for it
/// unfolded. Returns false when it was closed.
pub(super) fn show(
    ctx: &egui::Context,
    corner: egui::Pos2,
    c: &mut Creation,
    config: &Config,
    clipboard: &mut EguiClipboard,
) -> bool {
    if c.choices.is_none() {
        let builtin = crate::menu::builtin_presets(config);
        if c.name.is_empty()
            && let Some((name, _, genome)) = builtin.first()
        {
            c.start_from(*genome, name);
        }
        c.choices = Some((builtin, crate::paths::list_organisms()));
    }
    let mut open = true;
    let screen = ctx.content_rect();
    let top = corner.y.min(screen.bottom() - TALLEST).max(screen.top() + GAP);
    egui::Area::new(egui::Id::new("create_organism"))
        .fixed_pos(egui::pos2(corner.x, top))
        .pivot(egui::Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            // An area's room is last frame's size: ask for enough when the genes unfold.
            ui.set_max_size(vec2(WIDTH + 24.0, screen.height()));
            hud::card().show(ui, |ui| {
                ui.set_width(WIDTH);
                ui.style_mut().visuals.override_text_color = Some(TEXT);
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Create organism").size(17.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if hud::round_button(ui, false, 12.0, hud::icon_close).clicked() {
                            open = false;
                        }
                    });
                });
                contents(ui, c, config, clipboard);
            });
        });
    c.list_open = egui::Popup::is_any_open(ctx);
    open
}

fn contents(ui: &mut egui::Ui, c: &mut Creation, config: &Config, clipboard: &mut EguiClipboard) {
    let traits = Traits::decode(&c.genome, config);

    // The organism, as the field notebook would sketch it.
    let (paper, _) = ui.allocate_exact_size(vec2(ui.available_width(), 130.0), egui::Sense::hover());
    ui.painter().rect_filled(paper, 8.0, PAPER);
    sketch::draw_specimen(
        &ui.painter().with_clip_rect(paper),
        paper.shrink(12.0),
        &Subject { genome: &c.genome, traits: &traits, inside: &[] },
        1,
        1.0,
    );
    let changed = if c.genome == c.original { "" } else { " (changed)" };
    ui.label(egui::RichText::new(format!("{}{changed}", c.name)).color(ACCENT));
    crate::genome_editor::summary(ui, &traits, 12.5);

    // Where to start from.
    ui.horizontal(|ui| {
        let mut picked = None;
        let r = ui.menu_button("Load ⏷", |ui| {
            let Some((builtin, saved)) = &c.choices else { return };
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                ui.label(egui::RichText::new("Saved").size(12.0).color(MUTED));
                if saved.is_empty() {
                    ui.label(
                        egui::RichText::new("None yet: save some in the genome editor")
                            .size(12.0)
                            .color(MUTED),
                    );
                }
                for o in saved {
                    let r = ui.button(&o.name).on_hover_sound();
                    if r.clicked() {
                        picked = Some((o.genome, o.name.clone()));
                    }
                    if !o.description.is_empty() {
                        r.on_hover_text(&o.description);
                    }
                }
                ui.separator();
                ui.label(egui::RichText::new("Built in").size(12.0).color(MUTED));
                for (name, about, genome) in builtin {
                    if ui.button(*name).on_hover_sound().on_hover_text(*about).clicked() {
                        picked = Some((*genome, name.to_string()));
                    }
                }
            });
            if picked.is_some() {
                ui.close();
            }
        });
        crate::ui_sfx::hover_sound(&r.response);
        r.response.on_hover_text("Set the genes to a saved or built-in organism's");
        if let Some((genome, name)) = picked {
            c.start_from(genome, &name);
        }
        if ui
            .button("Paste")
            .on_hover_sound()
            .on_hover_text("Set the genes to a genome you copied")
            .clicked()
        {
            match clipboard.get_text() {
                Some(text) if !text.trim().is_empty() => c.paste(&text),
                _ => c.text_error = Some("There's nothing to paste.".into()),
            }
        }
        if ui
            .button("Copy")
            .on_hover_sound()
            .on_hover_text("Copy this genome as text")
            .clicked()
        {
            clipboard.set_text(&c.genome.to_string());
        }
    });

    // The genes, folded until wanted, in what's left of the screen above the rows under them.
    let before = c.genome;
    let room = ui.ctx().content_rect().bottom() - GAP - ui.cursor().top() - 90.0;
    egui::ScrollArea::vertical()
        .max_height(room.max(140.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            crate::genome_editor::chromosomes(ui, &mut c.genome, &traits, config, "");
            let text = egui::CollapsingHeader::new(
                egui::RichText::new("Genome as text").size(15.0).color(TEXT),
            )
            .show(ui, |ui| {
                let edit = ui.add(
                    egui::TextEdit::multiline(&mut c.text)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                if edit.changed() {
                    match Genome::parse(&c.text) {
                        Ok(g) => {
                            c.genome = g;
                            c.text_error = None;
                        }
                        Err(e) => c.text_error = Some(format!("Can't read this genome: {e}")),
                    }
                }
                edit.changed()
            });
            crate::ui_sfx::silent(&text.header_response);
            // Moved a slider: keep the text in step.
            if c.genome != before && text.body_returned != Some(true) {
                c.text = c.genome.to_string();
                c.text_error = None;
            }
        });
    if let Some(e) = &c.text_error {
        ui.add(egui::Label::new(egui::RichText::new(e).size(12.0).color(WARN)).wrap());
    }

    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("How many").size(12.5).color(MUTED));
        ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(60.0);
        ui.add(egui::Slider::new(&mut c.count, 1..=MAX_COUNT).logarithmic(true))
            .on_hover_text("How many each click adds, fully grown, with half their energy");
    });
    let note = c.note.as_deref().unwrap_or("Click in the water to place it.");
    ui.label(egui::RichText::new(note).size(12.0).color(MUTED));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasting_takes_a_genome_and_keeps_the_old_one_if_it_cant() {
        let ancestor = Genome::parse(&Config::default().population.ancestor).unwrap();
        let mut c = Creation::default();
        c.paste(&format!("  {ancestor}\n"));
        assert_eq!((c.genome, c.text_error.is_none()), (ancestor, true));
        c.paste("not a genome");
        assert_eq!((c.genome, c.text_error.is_some()), (ancestor, true));
    }
}
