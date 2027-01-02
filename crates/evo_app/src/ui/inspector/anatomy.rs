//! An organism's parts as small picture tiles: what kind each is (`sketch/icons.rs`), how many there are and where on the body, how big they are, and what they're turning into.

use bevy_egui::egui::{self, Color32, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke, vec2};
use evo_core::Organism;
use evo_core::parts::{self, BodyShape, Instance, Part, PartKind};

use super::*;
use crate::ui::notebook::PAPER;
use crate::ui::sketch::{self, Subject};

const TILE: f32 = 66.0;
/// A tile is at least this wide.
const NARROWEST: f32 = 150.0;
/// What a part is turning into.
pub(super) const CHANGE: Color32 = Color32::from_rgb(190, 165, 245);

/// A part's name, in the plural if there are several: "Fins".
fn title(part: &Part) -> String {
    let name = if part.count > 1 { part.kind.plural() } else { part.kind.name() };
    let mut c = name.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// What a part is turning into and how far it is (0 = its genes point there, but it hasn't begun).
fn becoming(part: &Part, o: &Organism) -> Option<(PartKind, f32)> {
    let form = o.genome.get(parts::slot_offset(part.slot) + parts::SLOT_BYTES - 1);
    part.toward.or_else(|| part.kind.path(form >> 6).map(|kind| (kind, 0.0)))
}

/// A picture of a part's kind on a slip of paper, in the organism's colours.
pub(super) fn slip(p: &Painter, r: Rect, part: &Part, o: &Organism) {
    let corner = (0.2 * r.width()).min(6.0);
    // (Its strokes overlap, which would show if they were see-through, so a faint one is drawn
    // whole and veiled.)
    let mut solid = p.clone();
    solid.set_opacity(1.0);
    solid.rect_filled(r, corner, PAPER);
    sketch::draw_part_icon(&solid, r.shrink(r.width() * 0.12), part.kind, &o.traits);
    if p.opacity() < 1.0 {
        solid.rect_filled(r.expand(0.5), corner, CARD_FILL.gamma_multiply(1.0 - p.opacity()));
    }
}

/// The whole organism on a slip of paper.
pub(super) fn portrait(ui: &egui::Ui, o: &Organism, paper: Rect) {
    ui.painter().rect_filled(paper, 8.0, PAPER);
    sketch::draw_specimen(
        &ui.painter().with_clip_rect(paper.intersect(ui.clip_rect())),
        paper.shrink(8.0),
        &Subject { genome: &o.genome, traits: &o.traits, inside: &[] },
        o.id,
        1.0,
    );
}

/// The body in miniature, facing right like its sketch, with a dot wherever this part grows.
fn places(p: &Painter, c: Pos2, shape: &BodyShape, all: &[Instance], slot: usize) {
    let k = 8.0 / shape.half_length.max(shape.half_width).max(1e-3);
    let half = vec2(shape.half_length * k, (shape.half_width * k).max(3.0));
    p.add(egui::Shape::ellipse_stroke(c, half, Stroke::new(1.0, MUTED.gamma_multiply(0.7))));
    for i in all.iter().filter(|i| i.slot == slot) {
        let mut at = vec2(i.base.x, -i.base.y) * k;
        // (One on the end of a long part would be far outside.)
        if at.length() > 11.0 {
            at = at.normalized() * 11.0;
        }
        p.circle_filled(c + at, 2.0, ACCENT);
    }
}

fn tile(ui: &egui::Ui, r: Rect, part: &Part, o: &Organism, shape: &BodyShape, all: &[Instance]) {
    let shed = part.presence <= 0.0;
    let mut p = ui.painter().clone();
    p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(255, 255, 255, 8));
    if shed {
        p.set_opacity(0.45);
    }
    let paper = Rect::from_min_size(r.min + vec2(5.0, 5.0), vec2(TILE - 10.0, TILE - 10.0));
    slip(&p, paper, part, o);
    if part.count > 1 {
        let badge = Rect::from_min_max(paper.max - vec2(20.0, 14.0), paper.max);
        p.rect_filled(badge, 5.0, CARD_FILL);
        let text = format!("×{}", part.count);
        p.text(badge.center(), egui::Align2::CENTER_CENTER, text, FontId::proportional(11.0), TEXT);
    }

    let (left, right) = (paper.right() + 7.0, r.right() - 7.0);
    let row = |y: f32| r.top() + y;
    places(&p, Pos2::new(right - 9.0, row(15.0)), shape, all, part.slot);
    let name = dashboard::fitted(ui, &[(title(part), 13.0, TEXT)], right - 24.0 - left);
    p.galley(Pos2::new(left, row(15.0) - name.size().y * 0.5), name, TEXT);

    // How big it is, and how far along it is to another kind.
    let gauge = |y: f32, to: f32, share: f32, color: Color32| {
        let track = Rect::from_x_y_ranges(left..=to, row(y) - 2.5..=row(y) + 2.5);
        p.rect_filled(track, 2.5, TRACK);
        if share > 0.0 {
            let mut fill = track;
            fill.set_width((track.width() * share).max(5.0));
            p.rect_filled(fill, 2.5, color);
        }
    };
    let percent = |x: f32, y: f32, text: String, color: Color32| {
        p.text(Pos2::new(x, row(y)), egui::Align2::RIGHT_CENTER, text, FontId::proportional(11.0), color);
    };
    gauge(33.0, right - 32.0, part.size, ACCENT);
    percent(right, 33.0, if shed { "shed".into() } else { format!("{:.0}%", part.size * 100.0) }, TEXT);
    if let Some((kind, far)) = becoming(part, o) {
        let small = Rect::from_center_size(Pos2::new(right - 10.0, row(51.0)), vec2(20.0, 20.0));
        let mut faint = p.clone();
        if far <= 0.0 {
            faint.multiply_opacity(0.6);
        }
        let other = Part { kind, toward: None, size: 1.0, presence: 1.0, ..*part };
        slip(&faint, small, &other, o);
        gauge(51.0, small.left() - 34.0, far, CHANGE);
        let color = if far > 0.0 { CHANGE } else { MUTED.gamma_multiply(0.7) };
        percent(small.left() - 4.0, 51.0, format!("{:.0}%", far * 100.0), color);
    }
}

/// The parts on its body just now, a tile each.
pub(super) fn tiles(ui: &mut egui::Ui, o: &Organism, acting: &[dashboard::Acting], gap: f32) {
    let shape = BodyShape::from_genome(&o.genome);
    let list = parts::decode_body_parts(&o.genome, o.part_sizes.as_ref());
    if list.is_empty() {
        return;
    }
    let mut all = Vec::new();
    parts::layout(&list, &shape, &mut all);
    let w = ui.available_width();
    let columns = (((w + gap) / (NARROWEST + gap)) as usize).max(1);
    let rows = list.len().div_ceil(columns);
    let (area, _) =
        ui.allocate_exact_size(vec2(w, rows as f32 * (TILE + gap) - gap), Sense::hover());
    let size = vec2((w + gap) / columns as f32 - gap, TILE);
    for (k, part) in list.iter().enumerate() {
        let at = vec2((k % columns) as f32 * (size.x + gap), (k / columns) as f32 * (TILE + gap));
        let r = Rect::from_min_size(area.min + at, size);
        if !ui.is_rect_visible(r) {
            continue;
        }
        tile(ui, r, part, o, &shape, &all);
        // One that a modifier changes.
        let changing = || acting.iter().filter(|a| a.modifier.part_slot() == Some(part.slot as usize));
        if changing().next().is_some() {
            let on = changing().any(dashboard::Acting::is_on);
            let edge = MODIFIER.gamma_multiply(if on { 0.8 } else { 0.35 });
            ui.painter().rect_stroke(r, 8.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
            let c = r.min + vec2(12.0, 12.0);
            ui.painter().circle_filled(c, 7.5, CARD_FILL);
            dashboard::diamond(ui.painter(), c, on);
        }
        ui.interact(r, ui.id().with(("part", part.slot)), Sense::hover()).on_hover_ui(|ui| {
            ui.label(format!("P{}: {}.", part.slot + 1, parts::describe(part, &o.genome, &shape)));
            ui.label(format!("{}: {}.", title(part), part.kind.role()));
            for a in changing() {
                ui.label(RichText::new(a.says(o)).color(MODIFIER));
            }
            if let Some((kind, far)) = becoming(part, o) {
                let text = if far > 0.0 {
                    format!("Evolving into a {}: {:.0}% of the way.", kind.name(), far * 100.0)
                } else {
                    format!("Could evolve into a {}.", kind.name())
                };
                ui.label(RichText::new(text).color(CHANGE));
            }
        });
    }
}

/// Its parts in a row of little slips, as many as fit in `r`.
pub(super) fn strip(p: &Painter, r: Rect, o: &Organism) {
    let list = parts::decode_body_parts(&o.genome, o.part_sizes.as_ref());
    let side = r.height();
    for (k, part) in list.iter().filter(|p| p.presence > 0.0).enumerate() {
        let at = Rect::from_min_size(r.min + vec2(k as f32 * (side + 3.0), 0.0), vec2(side, side));
        if at.right() > r.right() {
            break;
        }
        slip(p, at, part, o);
    }
}
