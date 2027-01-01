//! The pause menu: Escape pauses the game and opens it over the dimmed world, with the
//! settings menu's choices (hud.rs) and the main menu's that make sense from inside a world.

use bevy::prelude::*;
use bevy_egui::input::EguiWantsInput;
use bevy_egui::{EguiContexts, egui};

use super::UiState;
use super::hud::{self, ACCENT, MUTED, TEXT};
use crate::camera::CameraMove;
use crate::menu::Page;
use crate::settings::Settings;
use crate::sim::SimState;

#[derive(Resource, Default)]
pub struct PauseMenu {
    pub open: bool,
    /// The game was paused for the menu, so it runs again once that's done with. (Not if it
    /// was already paused, or has been started or paused by hand since.)
    held: bool,
}

/// Run condition: the pause menu isn't open, so keys and clicks are the game's.
pub fn closed(menu: Res<PauseMenu>) -> bool {
    !menu.open
}

/// Escape opens the pause menu, and closes it again. With an act or a tool in hand, or a camera
/// move under way, it lets go of that instead (see `acts_keys`, `god_keys` and `play_move`).
/// Also holds the game paused while the menu, or what was opened from it, is open.
pub(super) fn pause_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut menu: ResMut<PauseMenu>,
    mut sim: ResMut<SimState>,
    ui_state: Res<UiState>,
    acts: Res<super::acts::ActsOfGod>,
    god: Res<super::god::GodMode>,
    shot: Res<CameraMove>,
    egui_input: Res<EguiWantsInput>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        let busy = acts.tool.is_some()
            || god.tool != super::god::Tool::Select
            || shot.ready
            || shot.playing.is_some()
            // (Escape leaves a text field.)
            || egui_input.wants_any_keyboard_input();
        if menu.open {
            menu.open = false;
        } else if !busy {
            menu.open = true;
            if !sim.paused() {
                sim.toggle_pause();
                menu.held = true;
            }
        }
    }
    if menu.held && !menu.open {
        if !sim.paused() {
            menu.held = false;
        } else if !ui_state.show_help && !ui_state.show_rules {
            sim.toggle_pause();
            menu.held = false;
        }
    }
}

/// Leaving the world: the next one starts without the menu.
pub(super) fn reset(mut menu: ResMut<PauseMenu>) {
    *menu = PauseMenu::default();
}

pub(super) fn draw(
    mut contexts: EguiContexts,
    mut menu: ResMut<PauseMenu>,
    mut ui_state: ResMut<UiState>,
    mut sim: ResMut<SimState>,
    mut settings: ResMut<Settings>,
    mut exit: MessageWriter<AppExit>,
) -> Result {
    if !menu.open {
        return Ok(());
    }
    let ctx = contexts.ctx_mut()?;
    let mut open = true;
    let modal = egui::Modal::new(egui::Id::new("pause_menu"))
        .frame(hud::card().inner_margin(16))
        .backdrop_color(egui::Color32::from_rgba_unmultiplied(0, 4, 10, 150))
        .show(ctx, |ui| {
            ui.set_width(260.0);
            ui.style_mut().visuals.override_text_color = Some(TEXT);
            ui.spacing_mut().item_spacing.y = 5.0;
            let w = ui.available_width();
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("Paused").size(22.0).color(ACCENT));
            });
            ui.add_space(6.0);
            if hud::menu_item(ui, w, "Resume", hud::icon_play)
                .on_hover_text("Back to the game (Esc)")
                .clicked()
            {
                open = false;
            }
            ui.add_space(8.0);
            if hud::menu_item(ui, w, "Save", |p, c, s, col| icon_tray(p, c, s, col, true))
                .on_hover_text("Save this world as the quicksave (F5)")
                .clicked()
            {
                sim.save("quicksave.bin");
            }
            if let Some((msg, at)) = &sim.last_save_message
                && at.elapsed().as_secs_f32() < 4.0
            {
                let msg = if msg.starts_with("Saved") { "Saved" } else { msg };
                ui.label(egui::RichText::new(msg).size(12.5).color(ACCENT));
            }
            if hud::menu_item(ui, w, "Load", |p, c, s, col| icon_tray(p, c, s, col, false))
                .on_hover_text("Save this world as the autosave, and pick another to load")
                .clicked()
            {
                ui_state.leave_to = Some(Page::Load);
            }
            if hud::menu_item(ui, w, "New world", icon_plus)
                .on_hover_text("Save this world as the autosave, and set up a new one")
                .clicked()
            {
                ui_state.leave_to = Some(Page::NewWorld);
            }
            ui.add_space(8.0);
            if hud::menu_item(ui, w, "Rules", hud::icon_sliders)
                .on_hover_text("Change this world's rules, and save or share them")
                .clicked()
            {
                ui_state.show_ui = true;
                ui_state.show_rules = true;
                open = false;
            }
            if hud::menu_item(ui, w, "Help", |p, c, s, col| hud::icon_text(p, c, s, col, "?"))
                .on_hover_text("Controls and keys (H)")
                .clicked()
            {
                ui_state.show_ui = true;
                ui_state.show_help = true;
                open = false;
            }
            ui.add_space(8.0);
            if hud::menu_item(ui, w, "Main menu", hud::icon_door)
                .on_hover_text("Save, and go back to the main menu")
                .clicked()
            {
                ui_state.leave_to = Some(Page::Splash);
            }
            if hud::menu_item(ui, w, "Quit", hud::icon_close)
                .on_hover_text("Save (unless autosaving is off), and close the game")
                .clicked()
            {
                exit.write(AppExit::Success);
            }
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(4.0);
            hud::volume(ui, &mut settings);
            ui.add_space(2.0);
            hud::ui_scale(ui, &mut settings);
            ui.label(egui::RichText::new("Esc to resume").size(12.0).color(MUTED));
        });
    // Clicking outside it closes it.
    if !open || modal.backdrop_response.clicked() {
        menu.open = false;
    }
    Ok(())
}

/// An arrow going down into a tray (save), or up out of it (load).
fn icon_tray(p: &egui::Painter, c: egui::Pos2, s: f32, color: egui::Color32, into: bool) {
    let stroke = egui::Stroke::new(1.5, color);
    let at = |x: f32, y: f32| c + egui::vec2(x, y) * s;
    for (a, b) in [((-1.0, 0.3), (-1.0, 1.0)), ((-1.0, 1.0), (1.0, 1.0)), ((1.0, 1.0), (1.0, 0.3))] {
        p.line_segment([at(a.0, a.1), at(b.0, b.1)], stroke);
    }
    let (tip, back) = if into { (0.45, 0.0) } else { (-1.0, -0.55) };
    p.line_segment([at(0.0, -1.0), at(0.0, 0.45)], stroke);
    p.line_segment([at(0.0, tip), at(-0.45, back)], stroke);
    p.line_segment([at(0.0, tip), at(0.45, back)], stroke);
}

fn icon_plus(p: &egui::Painter, c: egui::Pos2, s: f32, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.8, color);
    p.line_segment([c - egui::vec2(s, 0.0), c + egui::vec2(s, 0.0)], stroke);
    p.line_segment([c - egui::vec2(0.0, s), c + egui::vec2(0.0, s)], stroke);
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::ui::acts::{Act, ActsOfGod};

    fn app() -> App {
        let args = crate::Args::parse_from(["microcosm", "--autosave-minutes", "0"]);
        let mut config = evo_core::Config::default();
        config.population.initial = 1;
        let mut app = App::new();
        app.insert_resource(SimState::new(evo_core::World::new(config), &args))
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<PauseMenu>()
            .init_resource::<UiState>()
            .init_resource::<ActsOfGod>()
            .init_resource::<crate::ui::god::GodMode>()
            .init_resource::<CameraMove>()
            .init_resource::<EguiWantsInput>()
            .add_systems(Update, pause_keys);
        app
    }

    /// Press Escape for a frame; returns whether the menu is open and the game paused.
    fn escape(app: &mut App) -> (bool, bool) {
        app.world_mut().resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::Escape);
        app.update();
        app.world_mut().resource_mut::<ButtonInput<KeyCode>>().reset_all();
        state(app)
    }

    fn state(app: &App) -> (bool, bool) {
        let w = app.world();
        (w.resource::<PauseMenu>().open, w.resource::<SimState>().paused())
    }

    #[test]
    fn escape_pauses_and_resumes_at_the_same_speed() {
        let mut app = app();
        app.world_mut().resource_mut::<SimState>().speed_index = 4;
        assert_eq!(escape(&mut app), (true, true));
        assert_eq!(escape(&mut app), (false, false));
        assert_eq!(app.world().resource::<SimState>().speed_index, 4);
        // Already paused: it stays paused.
        app.world_mut().resource_mut::<SimState>().toggle_pause();
        assert_eq!(escape(&mut app), (true, true));
        assert_eq!(escape(&mut app), (false, true));
    }

    #[test]
    fn help_opened_from_the_menu_keeps_the_game_paused() {
        let mut app = app();
        escape(&mut app);
        app.world_mut().resource_mut::<PauseMenu>().open = false;
        app.world_mut().resource_mut::<UiState>().show_help = true;
        app.update();
        assert_eq!(state(&app), (false, true));
        app.world_mut().resource_mut::<UiState>().show_help = false;
        app.update();
        assert_eq!(state(&app), (false, false));
    }

    #[test]
    fn escape_puts_a_tool_down_first() {
        let mut app = app();
        app.world_mut().resource_mut::<ActsOfGod>().tool = Some(Act::Storm);
        assert_eq!(escape(&mut app), (false, false));
        app.world_mut().resource_mut::<ActsOfGod>().tool = None;
        assert_eq!(escape(&mut app), (true, true));
    }
}
