//! Species list: a card down the left of the view with every living named species, most
//! numerous first. Click one to highlight it on the map, see all of where it lives and open its
//! card; double-click to find a member.

use bevy::prelude::Vec2;
use bevy_egui::egui::{self, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, vec2};
use evo_core::World;
use evo_core::traits::format_game_duration;

use super::hud::{self, ACCENT, MUTED, TEXT, round_button};
use super::{DIET_NAMES, color32, diet_color};
use super::notebook::PAPER;
use super::sketch::{self, Subject};
use crate::camera::CameraState;
use crate::sim::Selection;

/// Width of the species card (the same as the clock card above it).
pub const WIDTH: f32 = hud::COLUMN_WIDTH;
const ROW: f32 = 26.0;

fn icon_close(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let stroke = Stroke::new(1.8, color);
    let d = s * 0.6;
    p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
    p.line_segment([c + vec2(d, -d), c + vec2(-d, d)], stroke);
}

/// Show the species card inside `rect`. Returns false when it was closed.
pub fn show(
    ctx: &egui::Context,
    rect: Rect,
    world: &World,
    selection: &mut Selection,
    cam: &mut CameraState,
) -> bool {
    let mut open = true;
    let mut pointed = None;
    egui::Area::new(egui::Id::new("species_card"))
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            // An area's room is last frame's size; give it the whole card's space.
            ui.set_max_size(rect.size());
            hud::panel().show(ui, |ui| {
                ui.style_mut().visuals.override_text_color = Some(TEXT);
                let inner_w = hud::inside(rect.width());
                ui.set_width(inner_w);
                let mut living: Vec<_> = world.species.living().collect();
                living.sort_by_key(|s| std::cmp::Reverse(s.population));
                let named = world
                    .species
                    .species
                    .values()
                    .filter(|s| s.established)
                    .count();

                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                    hud::icon_cells(ui.painter(), r.center(), 10.0, ACCENT);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new("Species").size(17.0).strong());
                        ui.label(
                            RichText::new(format!(
                                "{} living  ·  {} ever named",
                                living.len(),
                                named
                            ))
                            .size(12.0)
                            .color(MUTED),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if round_button(ui, false, 14.0, icon_close)
                            .on_hover_text("Hide the species list (L)")
                            .clicked()
                        {
                            open = false;
                        }
                    });
                });
                ui.add_space(6.0);
                // Column labels.
                let (head, _) = ui.allocate_exact_size(vec2(inner_w, 16.0), Sense::hover());
                let p = ui.painter();
                let font = FontId::proportional(11.0);
                p.text(
                    head.left_center() + vec2(4.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    "NAME",
                    font.clone(),
                    MUTED,
                );
                p.text(
                    head.right_center() - vec2(4.0, 0.0),
                    egui::Align2::RIGHT_CENTER,
                    "POPULATION",
                    font,
                    MUTED,
                );
                let (rule, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
                ui.painter().rect_filled(
                    rule,
                    0.0,
                    Color32::from_rgba_unmultiplied(150, 240, 210, 30),
                );
                ui.add_space(4.0);

                let total: u32 = living.iter().map(|s| s.population).sum::<u32>().max(1);
                hud::scroll_to_edge(ui, rect.bottom(), hud::PAD, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, s) in living.iter().enumerate() {
                        // The most numerous, and the highlighted one however rare.
                        if i >= 200 && selection.species != Some(s.id) {
                            continue;
                        }
                        if let Some(top) = row(ui, world, s, inner_w, total, selection, cam)
                            && open_card(selection) != Some(s.id)
                        {
                            pointed = Some((*s, top));
                        }
                    }
                });
            });
        });
    // More about the one pointed at, beside the list, as soon as it is. (A tooltip would wait for
    // the pointer to rest, and fade in.)
    if let Some((s, top)) = pointed {
        egui::Area::new(egui::Id::new("species_hover"))
            .fixed_pos(Pos2::new(rect.right() + hud::GAP, top))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                hud::panel().show(ui, |ui| {
                    ui.set_width(PHOTO.x + 14.0 + FACTS);
                    facts_card(ui, world, s, false);
                });
            });
    }
    open
}

/// The species whose card is open: it closes when another is highlighted, or none.
fn open_card(selection: &Selection) -> Option<u32> {
    selection.species_card.filter(|_| selection.species == selection.species_card)
}

/// The card of the species clicked in the list, with its top left at `at`, until it's closed.
pub fn show_card(ctx: &egui::Context, at: Pos2, world: &World, selection: &mut Selection) {
    selection.species_card = open_card(selection);
    let Some(s) = selection.species_card.and_then(|id| world.species.get(id)) else {
        selection.species_card = None;
        return;
    };
    egui::Area::new(egui::Id::new("species_open"))
        .fixed_pos(at)
        .show(ctx, |ui| {
            hud::panel().show(ui, |ui| {
                ui.set_width(PHOTO.x + 14.0 + FACTS);
                if facts_card(ui, world, s, true) {
                    selection.species_card = None;
                    selection.species = None;
                }
            });
        });
}

/// Move the camera to where every member of a species can be seen, clear of the panels.
fn show_range(ctx: &egui::Context, world: &World, species: u32, selection: &mut Selection, cam: &mut CameraState) {
    let members = world
        .organisms
        .iter()
        .filter(|o| o.species == species || o.inclusions.iter().any(|i| i.species == species))
        .map(|o| Vec2::new(o.pos.x, o.pos.y))
        .collect();
    let view = ctx.content_rect();
    let list = ctx.memory(|m| m.area_rect(egui::Id::new("species_card")));
    let right = match selection.organism {
        Some(_) => view.right() - super::RIGHT_PANEL,
        None => view.right() - hud::TOOLBAR_WIDTH,
    };
    let corner = list.map_or(view.min, |r| r.right_top()) + vec2(hud::GAP, 0.0);
    let card = vec2(PHOTO.x + 14.0 + FACTS, PHOTO.y) + egui::Vec2::splat(2.0 * hud::PAD);
    // Beside its card, or under it.
    let scale = ctx.zoom_factor();
    let free = [corner + vec2(card.x, 0.0), corner + vec2(0.0, card.y)]
        .map(|from| bevy::math::Rect::new(from.x * scale, from.y * scale, right * scale, view.bottom() * scale));
    cam.show_all(members, free.to_vec());
    selection.follow = false;
}

/// A sketch of one of the species: its oldest living adult, so that it stays the same one while
/// that lives, or any of them, or else its founder.
pub(super) fn portrait(ui: &mut egui::Ui, world: &World, s: &evo_core::species::Species, founder: &evo_core::Traits) {
    let (paper, _) = ui.allocate_exact_size(PHOTO, Sense::hover());
    let member = world
        .organisms
        .iter()
        .filter(|o| o.species == s.id)
        .min_by_key(|o| (!o.grown, o.id));
    let (genome, traits, seed) =
        member.map_or((&s.founder, founder, s.id as u64), |o| (&o.genome, &o.traits, o.id));
    ui.painter().rect_filled(paper, 8.0, PAPER);
    sketch::draw_specimen(
        &ui.painter().with_clip_rect(paper),
        paper.shrink(10.0),
        &Subject { genome, traits, inside: &[] },
        seed,
        1.0,
    );
}

/// One species: colour, diet, name, and population, with a faint bar for its share of all
/// life behind it.
fn row(
    ui: &mut egui::Ui,
    world: &World,
    s: &evo_core::species::Species,
    width: f32,
    total: u32,
    selection: &mut Selection,
    cam: &mut CameraState,
) -> Option<f32> {
    let selected = selection.species == Some(s.id);
    let (r, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    crate::ui_sfx::silent(&response);
    if selected && selection.reveal_species {
        response.scroll_to_me(Some(egui::Align::Center));
    }
    let p = ui.painter();
    let hovered = response.hovered();
    // Background: lit when highlighted on the map.
    if selected {
        p.rect(
            r,
            8.0,
            Color32::from_rgb(28, 62, 58),
            Stroke::new(1.0, ACCENT.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
    } else if hovered {
        p.rect_filled(r, 8.0, Color32::from_rgb(24, 36, 42));
    }
    // Share of all organisms.
    let share = s.population as f32 / total as f32;
    let bar = Rect::from_min_size(
        Pos2::new(r.left() + 4.0, r.bottom() - 4.0),
        vec2((r.width() - 8.0) * share.clamp(0.0, 1.0), 2.0),
    );
    p.rect_filled(bar, 1.0, color32(s.color).gamma_multiply(0.6));
    // The body colour, as a cell, with the main diet as a dot beside it.
    let cell = Pos2::new(r.left() + 13.0, r.center().y - 1.0);
    p.circle_filled(cell, 6.5, color32(s.color));
    p.circle_stroke(cell, 8.5, Stroke::new(1.0, Color32::from_white_alpha(30)));
    let t = evo_core::Traits::decode(&s.founder, &world.config);
    let diet = t.main_diet();
    p.circle_filled(
        Pos2::new(r.left() + 29.0, r.center().y - 1.0),
        3.0,
        diet_color(diet),
    );
    // Population, right-aligned.
    let pop_font = FontId::monospace(12.0);
    let pop = s.population.to_string();
    let pop_w = p
        .layout_no_wrap(pop.clone(), pop_font.clone(), TEXT)
        .size()
        .x;
    p.text(
        Pos2::new(r.right() - 4.0, r.center().y - 1.0),
        egui::Align2::RIGHT_CENTER,
        &pop,
        pop_font,
        if selected { ACCENT } else { MUTED },
    );
    // Name, clipped to the room left.
    let name_rect = Rect::from_min_max(
        Pos2::new(r.left() + 38.0, r.top()),
        Pos2::new(r.right() - pop_w - 12.0, r.bottom()),
    );
    let p = p.with_clip_rect(name_rect);
    let written = p.text(
        Pos2::new(name_rect.left(), r.center().y - 1.0),
        egui::Align2::LEFT_CENTER,
        world.species.called(s.id),
        FontId::proportional(13.0),
        if selected { ACCENT } else { TEXT },
    );
    // After a nickname, its scientific name, as far as it fits.
    if world.species.nickname(s.id).is_some() {
        p.text(
            Pos2::new(written.right() + 6.0, r.center().y - 0.5),
            egui::Align2::LEFT_CENTER,
            &s.name,
            FontId::proportional(11.5),
            MUTED,
        );
    }

    if response.clicked() {
        selection.species = Some(s.id);
        selection.species_card = Some(s.id);
        if !response.double_clicked() {
            show_range(ui.ctx(), world, s.id, selection, cam);
        }
    }
    if response.double_clicked() {
        // Jump to a member.
        if let Some(o) = world.organisms.iter().find(|o| o.species == s.id) {
            selection.organism = Some(o.id);
            selection.follow = true;
            cam.focus(
                Vec2::new(o.pos.x, o.pos.y),
                Some((o.radius / 10.0).clamp(0.2, 3.0)),
            );
        }
    }
    hovered.then_some(r.top())
}

/// The size of the sketch on a species' card, and the width of what's written beside it.
const PHOTO: egui::Vec2 = vec2(190.0, 136.0);
const FACTS: f32 = 232.0;

/// More about a species: a sketch of one, and beside it its name and its history. If it's `open`
/// it has a button to close it; returns whether that was clicked.
fn facts_card(ui: &mut egui::Ui, world: &World, s: &evo_core::species::Species, open: bool) -> bool {
    let mut close = false;
    let t = &evo_core::Traits::decode(&s.founder, &world.config);
    ui.style_mut().visuals.override_text_color = Some(TEXT);
    let line = |ui: &mut egui::Ui, text: RichText| {
        ui.add(egui::Label::new(text).truncate());
    };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(14.0, 3.0);
        portrait(ui, world, s, t);
        ui.vertical(|ui| {
            ui.set_width(FACTS);
            if open {
                let corner = Rect::from_min_size(ui.max_rect().right_top() - vec2(26.0, 2.0), vec2(28.0, 28.0));
                close = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(corner), |ui| round_button(ui, false, 14.0, icon_close))
                    .inner
                    .on_hover_text("Close")
                    .clicked();
                ui.advance_cursor_after_rect(Rect::from_min_size(ui.max_rect().min, vec2(FACTS, 0.0)));
            }
            ui.scope(|ui| {
                ui.set_max_width(FACTS - if open { 34.0 } else { 0.0 });
                line(ui, RichText::new(world.species.called(s.id)).size(16.0).strong());
            });
            if world.species.nickname(s.id).is_some() {
                line(ui, RichText::new(&s.name).size(12.0).italics().color(MUTED));
            }
            let diet = t.main_diet();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, diet_color(diet));
                line(ui, RichText::new(DIET_NAMES[diet]).size(12.5));
            });
            ui.add_space(3.0);
            let (rule, _) = ui.allocate_exact_size(vec2(FACTS, 1.0), Sense::hover());
            ui.painter().rect_filled(rule, 0.0, Color32::from_rgba_unmultiplied(150, 240, 210, 30));
            ui.add_space(3.0);

            let age = (world.tick - s.founded) as f32 * world.config.time.dt;
            let mut facts = vec![
                ("Living", s.population.to_string()),
                ("Most ever", s.peak.to_string()),
                ("Founded", format!("{} ago", format_game_duration(age, &world.config.time))),
            ];
            // (The named species it came from, not some passing variant of it.)
            if let Some(from) = s.parent.and_then(|p| world.species.established_ancestor(p)) {
                facts.push(("From", world.species.called(from).to_string()));
            }
            for (what, value) in facts {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (r, _) = ui.allocate_exact_size(vec2(66.0, 16.0), Sense::hover());
                    let font = FontId::proportional(12.0);
                    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, what, font, MUTED);
                    line(ui, RichText::new(value).size(12.5));
                });
            }
        });
    });
    if !open {
        ui.add_space(4.0);
        let hint = "Click to see where it lives  ·  double-click to find one";
        ui.label(RichText::new(hint).size(11.0).color(MUTED.gamma_multiply(0.7)));
    }
    close
}
