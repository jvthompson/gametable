//! Custom dice on the table (a GameTable addition): drawing each die showing its face, the dice a
//! card comes with (Spawn Dice), and rolling.
//!
//! A custom die is a `customDie` widget: its face is the widget's `value` (1-based), its
//! `roll_count` rises with every roll so every player can show the throw.

use std::collections::HashMap;
use std::rc::Rc;

use gametable_core::models::{
    BoardWidgetInstance, BoardWidgetKind, CardInstance, CustomDie, CustomDieColor, CustomGlyph,
};
use gametable_core::util::SystemRandom;
use gametable_core::uuid::new_v4_uuid;

use crate::app::Frame;
use crate::graphics::draw_list::Color;
use crate::table::actions::TableAction;
use crate::table::card_render::CARD_HEIGHT;
use crate::table::dice::face_art::{CustomDieArt, FaceArt};
use crate::table::dice::math::{Rotation, Vector3};
use crate::table::dice::render::{draw_die, draw_shadow};
use crate::table::dice::shapes::DieShape;
use crate::table::dice::tray::{
    DiePlaces, DiePose, SECONDS_UNTIL_GATHERED, ThrowEdge, ThrownDie, die_radius_for_count, rotation_showing_face,
    scatter_landings, throw_one_die,
};
use crate::table::input::{DragSource, DragSourceKind};
use crate::table::screen::TableScreen;
use crate::table::view::CUSTOM_DIE_SIZE;
use crate::ui::components::argb_color;
use crate::ui::context::RegionOptions;
use crate::ui::draw::TextOptions;

/// A die whose player colour can't be found (a spectator's) is ivory.
pub const UNSEATED_DIE_COLOR: Color = Color::rgba(0.95, 0.93, 0.86, 1.0);

/// The most one frame moves a throw on, so a slow frame slows it rather than skipping it.
const MAXIMUM_THROW_SECONDS_PER_FRAME: f32 = 1.0 / 30.0;

/// A rolled custom die being thrown across the screen before it returns to its place.
#[derive(Debug, Clone)]
pub struct CustomDieThrow {
    pub instance_id: String,
    die: ThrownDie,
    /// Its size in the air: the distance from its middle to its furthest corner.
    flight_radius: f32,
    started_at: f32,
}

/// How one of the game's dice is drawn, worked out once per die.
#[derive(Debug, Clone)]
pub struct CustomDieLook {
    /// The definition this was built from, to notice when the game changes.
    pub source: CustomDie,
    pub glyphs: Vec<CustomGlyph>,
    pub shape: DieShape,
    pub art: CustomDieArt,
}

impl CustomDieLook {
    pub fn fixed_color(&self) -> Option<Color> {
        match self.source.color {
            CustomDieColor::Fixed(color) => Some(argb_color(color)),
            CustomDieColor::PlayerColor => None,
        }
    }
}

impl TableScreen {
    /// How the game's die `custom_die_id` is drawn; `None` for an unknown die or one whose faces
    /// can't be read.
    pub(super) fn custom_die_look(&self, custom_die_id: &str) -> Option<Rc<CustomDieLook>> {
        let die = self.game.custom_dice.iter().find(|die| die.id == custom_die_id)?;
        if let Some(look) = self.custom_die_looks.borrow().get(custom_die_id)
            && look.source == *die
            && look.glyphs == self.game.custom_glyphs
        {
            return Some(look.clone());
        }
        let shape = DieShape::for_sides(die.sides)?;
        let art = CustomDieArt::new(die, &self.game.custom_glyphs, self.game.folder_path.as_deref())?;
        let look = Rc::new(CustomDieLook { source: die.clone(), glyphs: self.game.custom_glyphs.clone(), shape, art });
        self.custom_die_looks.borrow_mut().insert(custom_die_id.to_string(), look.clone());
        Some(look)
    }

    /// True when the local player may roll, turn, move or give this die: it's theirs, or it has
    /// been released to everyone.
    pub(super) fn may_control_die(&self, widget: &BoardWidgetInstance) -> bool {
        widget.owner_id.as_deref().is_none_or(|owner| owner == self.acting_player_id)
    }

    /// The die's colour: its fixed colour, else the seat colour of its owner (or, for a released
    /// die, of whoever put it on the table).
    pub(super) fn custom_die_color(&self, look: &CustomDieLook, widget: &BoardWidgetInstance) -> Color {
        look.fixed_color().unwrap_or_else(|| {
            widget
                .owner_id
                .as_deref()
                .or(widget.creator_id.as_deref())
                .and_then(|creator| self.player_by_id(creator))
                .map_or(UNSEATED_DIE_COLOR, |player| argb_color(player.color))
        })
    }

    /// A custom die resting on the table at `center`, `size` pixels corner to corner, showing its
    /// current face.
    pub(super) fn draw_custom_die_at_rest(
        &self,
        frame: &mut Frame,
        widget: &BoardWidgetInstance,
        center: (f32, f32),
        size: f32,
        alpha: f32,
    ) {
        let Some(look) = widget.custom_die_id.as_deref().and_then(|die_id| self.custom_die_look(die_id)) else {
            // An unknown die (the game changed under a saved table): a plain marker.
            frame.circle(
                crate::graphics::tessellation::DrawMode::Fill,
                center.0,
                center.1,
                size / 2.0,
                UNSEATED_DIE_COLOR,
            );
            return;
        };
        let color = self.custom_die_color(&look, widget);
        let face = (widget.value.round() as u32).clamp(1, look.shape.sides);
        let pose = DiePose {
            ground_x: center.0,
            ground_y: center.1,
            height: 0.0,
            rotation: rotation_showing_face(&look.shape, face, 0.0),
        };
        let radius = size / 2.0;
        draw_shadow(frame, &pose, radius, alpha);
        draw_die(frame, &look.shape, &pose, radius, color, alpha, FaceArt::Custom(&look.art));
    }

    /// The Dice Library: every die in the game, dragged onto the table to place one.
    pub(super) fn draw_dice_library(&mut self, frame: &mut Frame) {
        let (screen_width, screen_height) = frame.ui.screen_size();
        let panel_width = 900f32.min(screen_width - 40.0);
        let panel_height = 600f32.min(screen_height - frame.ui.content_top - 40.0);
        frame.theme.force_dark = true;
        let dice: Vec<CustomDie> = self.game.custom_dice.clone();
        let trailing = format!("{} {}", dice.len(), if dice.len() == 1 { "die" } else { "dice" });
        let (content, close) =
            self.table_panel(frame, "diceLibrary", panel_width, panel_height, "Dice Library", Some(&trailing));
        if close {
            self.dice_library_open = false;
        }
        let (x, y, width, height) = (content.x, content.y, content.width, content.height);
        let tile = 110.0;
        let gap = 12.0;
        let columns = (((width - 24.0 + gap) / (tile + gap)).floor() as usize).max(1);
        let tile_width = (width - 24.0 - (columns as f32 - 1.0) * gap) / columns as f32;
        let name_height = 32.0;
        let offset = frame.begin_scroll("diceLibrary:grid", x, y, width, height);
        let local_color =
            self.player_by_id(&self.acting_player_id).map_or(UNSEATED_DIE_COLOR, |player| argb_color(player.color));
        for (index, die) in dice.iter().enumerate() {
            let (column, row) = (index % columns, index / columns);
            let tile_x = x + 12.0 + column as f32 * (tile_width + gap);
            let tile_y = y + 12.0 + row as f32 * (tile + name_height + gap) - offset;
            if tile_y + tile + name_height <= y || tile_y >= y + height {
                continue;
            }
            let (center_x, center_y) = (tile_x + tile_width / 2.0, tile_y + tile / 2.0);
            let region = frame.ui.region(
                &format!("diceLibrary:{}", die.id),
                tile_x,
                tile_y,
                tile_width,
                tile,
                RegionOptions::hand(),
            );
            if let Some(look) = self.custom_die_look(&die.id) {
                let color = look.fixed_color().unwrap_or(local_color);
                let pose = DiePose {
                    ground_x: center_x,
                    ground_y: center_y,
                    height: 0.0,
                    rotation: rotation_showing_face(&look.shape, 1, 0.0),
                };
                draw_die(frame, &look.shape, &pose, tile * 0.36, color, 1.0, FaceArt::Custom(&look.art));
            } else {
                let options =
                    TextOptions::new().width(tile_width).centered().middle_of(tile).size(11.0).color(Color::WHITE);
                frame.text("Faces need fixing in the editor", tile_x, tile_y, options);
            }
            let label = format!("{} (d{})", if die.name.is_empty() { "Die" } else { die.name.as_str() }, die.sides);
            let options = TextOptions::new().width(tile_width).centered().size(11.0).max_lines(2).color(Color::WHITE);
            frame.text(&label, tile_x, tile_y + tile + 2.0, options);
            if region.hovered {
                self.dice_library_hover = Some(die.id.clone());
            }
            if region.pressed {
                let (mouse_x, mouse_y) = frame.ui.mouse();
                let kind = DragSourceKind::NewCustomDie { custom_die_id: die.id.clone() };
                self.press_source(DragSource::new(kind, (center_x, center_y), 1.0), mouse_x, mouse_y);
            }
        }
        let rows = dice.len().div_ceil(columns) as f32;
        frame.end_scroll(
            "diceLibrary:grid",
            24.0 + rows * (tile + name_height + gap) - gap,
            &crate::ui::widgets::ScrollbarStyle::default(),
        );
        frame.theme.force_dark = false;
    }

    /// Space over a custom die (on the table or in the Dice Library): a big copy of it, in the half
    /// of the screen away from the pointer, with its name and the face it shows in words.
    pub(super) fn draw_hovered_custom_die_preview(&self, frame: &mut Frame) {
        let (mouse_x, mouse_y) = frame.ui.mouse();
        let hovered_on_table = self.top_item_at(mouse_x, mouse_y).and_then(|item| match item.kind {
            crate::table::view::ItemKind::Token { widget } if widget.kind == BoardWidgetKind::CustomDie => Some(widget),
            _ => None,
        });
        let first_die =
            || self.state.widgets().iter().find(|widget| widget.kind == BoardWidgetKind::CustomDie).cloned();
        let hovered_on_table =
            if self.development_preview_die { hovered_on_table.or_else(first_die) } else { hovered_on_table };
        let widget = match (hovered_on_table, self.dice_library_hover.as_deref()) {
            (Some(widget), _) => widget,
            (None, Some(die_id)) => BoardWidgetInstance {
                custom_die_id: Some(die_id.to_string()),
                value: 1.0,
                creator_id: Some(self.acting_player_id.clone()),
                ..BoardWidgetInstance::new("preview", BoardWidgetKind::CustomDie, 0.0, 0.0, 0)
            },
            (None, None) => return,
        };
        let Some(look) = widget.custom_die_id.as_deref().and_then(|die_id| self.custom_die_look(die_id)) else {
            return;
        };
        let face = (widget.value.round() as u32).clamp(1, look.shape.sides);
        let (screen_width, screen_height) = frame.ui.screen_size();
        let radius = (screen_height * 0.22).min(screen_width * 0.15);
        let center_x = if mouse_x < screen_width / 2.0 { screen_width * 0.75 } else { screen_width * 0.25 };
        let center_y = screen_height / 2.0 - 40.0;
        let pose = DiePose {
            ground_x: center_x,
            ground_y: center_y,
            height: 0.0,
            // Turned a little to the side so it reads as a die, not a flat tile.
            rotation: Rotation::about_axis(Vector3::new(0.0, 1.0, 0.0), 0.45).after(rotation_showing_face(
                &look.shape,
                face,
                0.0,
            )),
        };
        let color = self.custom_die_color(&look, &widget);
        draw_shadow(frame, &pose, radius, 1.0);
        draw_die(frame, &look.shape, &pose, radius, color, 1.0, FaceArt::Custom(&look.art));

        let name = if look.source.name.is_empty() { "Die" } else { look.source.name.as_str() };
        let face_words =
            look.art.faces.get(face as usize - 1).map_or_else(String::new, |content| content.describe(&look.glyphs));
        let label_width = (radius * 2.6).min(screen_width * 0.45);
        let (label_x, label_y) = (center_x - label_width / 2.0, center_y + radius * 1.05 + 12.0);
        let label_height = 64.0;
        frame.fill_rect(label_x, label_y, label_width, label_height, 12.0, crate::ui::theme::fixed::OVERLAY_PANEL);
        let name_options =
            TextOptions::new().size(20.0).bold().width(label_width - 24.0).centered().ellipsis().color(Color::WHITE);
        frame.text(&format!("{name} (d{})", look.shape.sides), label_x + 12.0, label_y + 8.0, name_options);
        let face_options = TextOptions::new()
            .size(15.0)
            .width(label_width - 24.0)
            .centered()
            .ellipsis()
            .color(Color::rgba(1.0, 1.0, 1.0, 0.75));
        frame.text(&format!("Showing {face}: {face_words}"), label_x + 12.0, label_y + 36.0, face_options);
    }

    /// A custom die being dragged (from the library or the table), drawn showing `face`.
    pub(super) fn draw_dragged_custom_die(
        &self,
        frame: &mut Frame,
        custom_die_id: &str,
        face: u32,
        creator_id: Option<&str>,
        center: (f32, f32),
        size: f32,
    ) {
        let widget = BoardWidgetInstance {
            custom_die_id: Some(custom_die_id.to_string()),
            value: f64::from(face),
            creator_id: creator_id.map(str::to_string),
            ..BoardWidgetInstance::new("dragged", BoardWidgetKind::CustomDie, 0.0, 0.0, 0)
        };
        self.draw_custom_die_at_rest(frame, &widget, center, size, 0.85);
    }

    /// Moves the throws on and drops the finished ones.
    pub(super) fn advance_custom_die_throws(&mut self, seconds: f32) {
        self.custom_throw_clock += seconds.min(MAXIMUM_THROW_SECONDS_PER_FRAME);
        let now = self.custom_throw_clock;
        self.custom_die_throws.retain(|throw| now - throw.started_at < SECONDS_UNTIL_GATHERED);
    }

    /// Whether this die is in the air (its copy on the table is hidden meanwhile).
    pub(super) fn is_custom_die_thrown(&self, instance_id: &str) -> bool {
        self.custom_die_throws.iter().any(|throw| throw.instance_id == instance_id)
    }

    /// Starts a throw for every custom die whose roll count went up since the last frame, so
    /// every player sees each roll. Dice already on the table when this player arrived don't
    /// animate.
    pub(super) fn notice_new_custom_die_rolls(&mut self, frame: &Frame) {
        let counts: HashMap<String, i64> = self
            .state
            .widgets()
            .iter()
            .filter(|widget| widget.kind == BoardWidgetKind::CustomDie)
            .map(|widget| (widget.instance_id.clone(), widget.roll_count))
            .collect();
        let Some(seen) = self.seen_die_roll_counts.replace(counts.clone()) else { return };
        let rolled: Vec<BoardWidgetInstance> = self
            .state
            .widgets()
            .iter()
            .filter(|widget| {
                widget.kind == BoardWidgetKind::CustomDie
                    && seen.get(&widget.instance_id).is_some_and(|&before| widget.roll_count > before)
            })
            .cloned()
            .collect();
        if rolled.is_empty() {
            return;
        }
        let screen_size = frame.ui.screen_size();
        let flight_radius = die_radius_for_count(rolled.len());
        let random = &mut SystemRandom;
        let landings = scatter_landings(rolled.len(), flight_radius, screen_size, random);
        let edge = ThrowEdge::pick(random);
        let now = self.custom_throw_clock;
        for (widget, landing) in rolled.iter().zip(landings) {
            let Some(look) = widget.custom_die_id.as_deref().and_then(|die_id| self.custom_die_look(die_id)) else {
                continue;
            };
            let face = (widget.value.round() as u32).clamp(1, look.shape.sides);
            let places = DiePlaces { landing, gathered: (0.0, 0.0) };
            let die = throw_one_die(&look.shape, face, places, flight_radius, edge, screen_size, random);
            self.custom_die_throws.retain(|throw| throw.instance_id != widget.instance_id);
            self.custom_die_throws.push(CustomDieThrow {
                instance_id: widget.instance_id.clone(),
                die,
                flight_radius,
                started_at: now,
            });
        }
    }

    /// The dice in the air: each lands at its own spot on the screen, then flies back to wherever
    /// it now is on the table, shrinking to its table size.
    pub(super) fn draw_custom_die_throws(&self, frame: &mut Frame) {
        let (screen_width, screen_height) = frame.ui.screen_size();
        let middle = (screen_width / 2.0, screen_height / 2.0);
        let mut drawn: Vec<(DiePose, f32, Rc<CustomDieLook>, Color)> = Vec::new();
        for throw in &self.custom_die_throws {
            let Some(widget) = self.state.widget_by_id(&throw.instance_id) else { continue };
            let Some(look) = widget.custom_die_id.as_deref().and_then(|die_id| self.custom_die_look(die_id)) else {
                continue;
            };
            let elapsed = self.custom_throw_clock - throw.started_at;
            let (table_x, table_y) = self.to_screen(widget.x, widget.y);
            let table_radius = self.widget_instance_size(frame, widget).0 * self.zoom / 2.0;
            let home = (table_x - middle.0, table_y - middle.1);
            let pose = throw.die.pose_after(elapsed, home);
            let pose = DiePose { ground_x: pose.ground_x + middle.0, ground_y: pose.ground_y + middle.1, ..pose };
            let returning = ThrownDie::gathering_progress(elapsed);
            let radius = throw.flight_radius + (table_radius - throw.flight_radius) * returning;
            let color = self.custom_die_color(&look, widget);
            drawn.push((pose, radius, look, color));
        }
        // Dice higher off the table are drawn over the ones below them.
        drawn.sort_by(|a, b| a.0.height.total_cmp(&b.0.height));
        for (pose, radius, _, _) in &drawn {
            draw_shadow(frame, pose, *radius, 1.0);
        }
        for (pose, radius, look, color) in &drawn {
            draw_die(frame, &look.shape, pose, *radius, *color, 1.0, FaceArt::Custom(&look.art));
        }
    }

    /// The game's dice the card comes with, in order (a die listed twice comes twice).
    pub(super) fn dice_for_card(&self, card: &CardInstance) -> Vec<CustomDie> {
        let Some(definition) = self.game.card_by_id(&card.definition_id) else { return Vec::new() };
        definition
            .dice
            .iter()
            .filter_map(|die_id| self.game.custom_dice.iter().find(|die| die.id == *die_id).cloned())
            .collect()
    }

    /// Puts the card's dice in a row just below it, each attached to the card so they move with it.
    pub(super) fn spawn_dice_for_card(&mut self, card: &CardInstance) {
        let dice = self.dice_for_card(card);
        if dice.is_empty() {
            return;
        }
        // Laid out in world pixels (as the local player sees the table), then turned back into
        // table fractions.
        let (card_x, card_y) = self.canonical_to_world(card.x, card.y);
        let spacing = CUSTOM_DIE_SIZE * 1.15;
        let row_width = spacing * (dice.len() as f32 - 1.0);
        let row_y = card_y + CARD_HEIGHT / 2.0 + CUSTOM_DIE_SIZE * 0.75;
        for (index, die) in dice.iter().enumerate() {
            let (x, y) = self.world_to_canonical(card_x - row_width / 2.0 + spacing * index as f32, row_y);
            self.perform(TableAction::CreateCustomDie {
                instance_id: new_v4_uuid(),
                custom_die_id: die.id.clone(),
                x,
                y,
                attach_to_card_id: Some(card.instance_id.clone()),
            });
        }
    }

    /// Rolls these custom dice (ignoring anything else in the list, and other players' dice).
    pub(super) fn roll_custom_dice(&mut self, instance_ids: Vec<String>) {
        let dice: Vec<String> = instance_ids
            .into_iter()
            .filter(|instance_id| {
                self.state
                    .widget_by_id(instance_id)
                    .is_some_and(|widget| widget.kind == BoardWidgetKind::CustomDie && self.may_control_die(widget))
            })
            .collect();
        if !dice.is_empty() {
            self.perform(TableAction::RollCustomDice { instance_ids: dice });
        }
    }

    /// R: rolls the selected custom dice, or the one under the pointer when none are selected.
    pub(super) fn roll_selected_or_hovered_dice(&mut self, frame: &Frame) {
        let selected = self.selected_custom_dice();
        if !selected.is_empty() {
            self.roll_custom_dice(selected);
            return;
        }
        if let Some(hovered) = self.hovered_custom_die(frame) {
            self.roll_custom_dice(vec![hovered]);
        }
    }

    /// The custom die under the pointer, from last frame's hit items.
    fn hovered_custom_die(&self, frame: &Frame) -> Option<String> {
        let (mouse_x, mouse_y) = frame.ui.mouse();
        self.top_item_at(mouse_x, mouse_y).and_then(|item| match &item.kind {
            crate::table::view::ItemKind::Token { widget } if widget.kind == BoardWidgetKind::CustomDie => {
                Some(widget.instance_id.clone())
            }
            _ => None,
        })
    }

    /// The selected custom dice.
    pub(super) fn selected_custom_dice(&self) -> Vec<String> {
        self.state
            .widgets()
            .iter()
            .filter(|widget| widget.kind == BoardWidgetKind::CustomDie && self.is_token_selected(&widget.instance_id))
            .map(|widget| widget.instance_id.clone())
            .collect()
    }
}
