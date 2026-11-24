//! Choosing the active game (GameTable addition): the game library grid; the picked game is
//! remembered as the active game and Home shows it.

use crate::app::{Frame, Screen, ScreenCommand};
use crate::data::active_game::save_active_game_id;
use crate::screens::game_picker::GamePicker;

pub struct ActiveGameSelect {
    picker: GamePicker,
}

impl ActiveGameSelect {
    pub fn new(frame: &Frame) -> ActiveGameSelect {
        ActiveGameSelect { picker: GamePicker::new(frame, false) }
    }
}

impl Screen for ActiveGameSelect {
    fn title(&self) -> String {
        "Choose a Game".to_string()
    }

    fn update(&mut self, _frame: &mut Frame, _dt: f32) {
        self.picker.update();
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        if let Some(game) = self.picker.draw(frame, x, y, width, height) {
            save_active_game_id(frame.settings, &game.id);
            frame.commands.push(ScreenCommand::Pop);
        }
    }
}
