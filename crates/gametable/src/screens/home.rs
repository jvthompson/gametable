//! The Home screen. Port of `src/ui/screens/home.lua` (from `home_screen.dart`).
//!
//! GameTable change: Host Game / Join Game / Practice Offline buttons on the left, and on the
//! right one card whose content follows the button pressed: the active game (the default, with
//! its Deck Editor and Game Definition Editor), the Join fields, or the player count and then
//! Host Setup or the practice game. The active game is remembered between launches, so hosting
//! and practising don't ask for a game. The player's avatar sits in the lower-right corner above
//! the tool icons.

use gametable_core::models::GameDefinition;
use gametable_core::protocol::DEFAULT_GAME_PORT;

use std::collections::HashMap;
use std::path::Path;

use crate::app::{Frame, Screen, ScreenCommand};
use crate::data::active_game::{active_game_id, resolve_active_game, save_active_game_id};
use crate::data::game_files::is_packaged_game_folder;
use crate::data::game_install::{GameInstallJob, InstallPlan, plan_install};
use crate::data::game_library_cache::request_game_library;
use crate::data::game_loader::STANDARD_DECK_ID;
use crate::data::gamedef_ops::{find_game_definition_file, load_game_definition_file};
use crate::data::image_resolver::clear_existence_cache;
use crate::data::profile::{self, RecentServer};
use crate::platform::updater::{self, AvailableRelease, UpdateJob, UpdateProgress};
use crate::screens::active_game_select::ActiveGameSelect;
use crate::screens::deck_editor::DeckEditor;
use crate::screens::edit_player_settings::EditPlayerSettings;
use crate::screens::game_picker::GameTile;
use crate::screens::gamedef::{GameDefinitionEditor, GameDefinitionEntry};
use crate::screens::info_dialogs::{
    GITHUB_MARK_IMAGE, GITHUB_REPOSITORY_URL, show_controls_dialog, show_support_dialog,
};
use crate::screens::load_saved_game::{LoadSavedGame, OnLoaded};
use crate::screens::multiplayer::{HostSetup, HostSetupResponse, Join};
use crate::screens::practice_game::{PracticeGame, build_practice_players};
use crate::screens::settings_dialog::SettingsDialog;
use crate::ui::components::{AvatarSource, BannerKind};
use crate::ui::context::{Rect, RegionOptions};
use crate::ui::draw::TextOptions;
use crate::ui::overlays::{DialogAction, DialogResponse, DialogSpec};
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::{Weight, with_alpha};
use crate::ui::widgets::{ButtonOptions, ButtonVariant, IconButtonOptions, ScrollbarStyle};
use crate::version;
use gametable_core::util::trim_lua_whitespace;

/// Below this content width there isn't room for both columns side by side.
const WIDE_BREAKPOINT: f32 = 760.0;
/// The logo's width when the window is too short for more (the original's fixed size).
const LOGO_MINIMUM_WIDTH: f32 = 220.0;
/// One recently joined server in the Join panel's list.
const RECENT_ROW_HEIGHT: f32 = 44.0;
/// The most recent servers listed (the profile keeps five).
const RECENT_LISTED: usize = 5;

/// The left column's Host Game / Join Game / Practice Offline buttons.
const ACTION_BUTTON_HEIGHT: f32 = 48.0;
const ACTION_BUTTON_GAP: f32 = 16.0;
/// The line under each action button saying what it is for.
const ACTION_NOTE_HEIGHT: f32 = 20.0;
const ACTION_COLUMN_HEIGHT: f32 = 3.0 * (ACTION_BUTTON_HEIGHT + ACTION_NOTE_HEIGHT) + 2.0 * ACTION_BUTTON_GAP;

/// The right-hand card: padding, then the title row (icon, title, Back), then the panel.
const CARD_PADDING: f32 = 24.0;
const CARD_HEADER_HEIGHT: f32 = 36.0;
const CARD_HEADER_GAP: f32 = 16.0;
/// The active game card's height, the shortest the card gets (so the shorter panels don't move
/// anything); taller panels (Host Setup) shrink the logo to make room.
const NOMINAL_CARD_HEIGHT: f32 = 2.0 * CARD_PADDING + CARD_HEADER_HEIGHT + CARD_HEADER_GAP + ACTIVE_GAME_BODY_HEIGHT;

/// The active game's tile, as in the game picker but smaller.
const ACTIVE_GAME_TILE_WIDTH: f32 = 168.0;
const ACTIVE_GAME_TILE_HEIGHT: f32 = ACTIVE_GAME_TILE_WIDTH + 64.0;
const ACTIVE_GAME_BODY_HEIGHT: f32 = ACTIVE_GAME_TILE_HEIGHT + 20.0 + 48.0 + 12.0 + 48.0;

/// The profile in the lower-right corner, above the tool icons.
const CORNER_AVATAR_SIZE: f32 = 56.0;
const CORNER_BLOCK_WIDTH: f32 = 128.0;

/// The Join panel's height: the list of recent servers (with its heading and the "or join another"
/// line) when there are any, then the address and port fields and the Connect button.
fn join_fields_height(recent_count: usize) -> f32 {
    let recent_height = match recent_count.min(RECENT_LISTED) {
        0 => 0.0,
        count => 22.0 + count as f32 * RECENT_ROW_HEIGHT + 16.0 + 16.0 + 16.0,
    };
    recent_height + 60.0 + 72.0 + 48.0
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The left column's buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HomeAction {
    Host,
    Join,
    Practice,
}

/// What the right-hand card shows.
enum HomePanel {
    ActiveGame,
    Join,
    HostPlayerCount,
    /// Waiting for players, then Start Game.
    Hosting(Box<HostSetup>),
    PracticePlayerCount,
}

impl HomePanel {
    /// The left-column button that opened this panel.
    fn action(&self) -> Option<HomeAction> {
        match self {
            HomePanel::ActiveGame => None,
            HomePanel::Join => Some(HomeAction::Join),
            HomePanel::HostPlayerCount | HomePanel::Hosting(_) => Some(HomeAction::Host),
            HomePanel::PracticePlayerCount => Some(HomeAction::Practice),
        }
    }

    /// The card's title and its icon.
    fn title(&self) -> (&'static str, String) {
        match self {
            HomePanel::ActiveGame => ("style", "Active Game".to_string()),
            HomePanel::Join => ("sports_esports", "Join a Game".to_string()),
            HomePanel::HostPlayerCount => ("group", "Host Game".to_string()),
            HomePanel::Hosting(_) => ("group", "Host Game".to_string()),
            HomePanel::PracticePlayerCount => ("person", "Practice Offline".to_string()),
        }
    }
}

/// A dialog Home has open.
enum HomeDialog {
    EditPlayer(EditPlayerSettings),
    Settings(SettingsDialog),
    Support,
    /// Only through the development hook: in the app the Controls dialog opens from the in-game
    /// Game Menu.
    Controls,
    /// `Home.confirmUpdate`.
    ConfirmUpdate(AvailableRelease),
    /// `Home.runUpdate`: the progress dialog, then quitting so the helper can install.
    Updating {
        job: UpdateJob,
        quit_at: Option<f64>,
    },
    UpdateFailed(String),
    /// A dropped `.gamedef`, waiting for "Install".
    ConfirmInstall(InstallPlan),
    /// Copying it into the game library.
    Installing(GameInstallJob),
}

/// `PHASE_LABELS`, with the download line.
fn update_phase_label(progress: &UpdateProgress) -> String {
    match progress {
        UpdateProgress::Downloading(fraction) => {
            let percent = fraction.map(|fraction| format!(" ({}%)", (fraction * 100.0 + 0.5).floor() as i32));
            format!("Downloading update{}...", percent.unwrap_or_default())
        }
        UpdateProgress::Extracting => "Extracting update...".to_string(),
        UpdateProgress::Verifying => "Verifying update...".to_string(),
        UpdateProgress::LaunchingInstaller | UpdateProgress::ReadyToQuit | UpdateProgress::Failed(_) => {
            "Installing \u{2014} GameTable will restart shortly...".to_string()
        }
    }
}

pub struct Home {
    /// The orange banner (`App.popToHome(message)`).
    message: Option<String>,
    panel: HomePanel,
    /// The panel's content height last frame, which sizes the card this frame.
    panel_content_height: f32,
    /// The active game, once the library has loaded.
    active_game: Option<GameDefinition>,
    /// Whether the library has loaded at least once (before that the card shows a progress bar
    /// rather than "No game selected").
    library_loaded: bool,
    /// Waiting for the game library to (re)load, to pick up the active game.
    library_requested: bool,
    /// Host Game or Practice Offline pressed with no active game: opened once one is chosen.
    action_after_game_pick: Option<HomeAction>,
    join_host: String,
    join_port: String,
    dialog: Option<HomeDialog>,
    /// A newer release found by the launch check (`updater.state`).
    update_available: Option<AvailableRelease>,
    /// Development hook (`GAMETABLE_HOME_OPEN=settings|support|editplayer|controls|recent|join|
    /// host|host:<players>|practice|choosegame|activegame:<id>`, or `drop:<file>` to act as if
    /// that file were dropped on Home; several separated by commas): opened once the game library
    /// has loaded.
    development_open: Option<String>,
}

impl Home {
    pub fn new(message: Option<String>) -> Home {
        Home {
            message,
            panel: HomePanel::ActiveGame,
            panel_content_height: ACTIVE_GAME_BODY_HEIGHT,
            active_game: None,
            library_loaded: false,
            library_requested: true,
            action_after_game_pick: None,
            join_host: String::new(),
            join_port: DEFAULT_GAME_PORT.to_string(),
            dialog: None,
            update_available: None,
            development_open: std::env::var("GAMETABLE_HOME_OPEN").ok(),
        }
    }

    /// A file dropped on Home: a `.gamedef` is checked and offered for install.
    fn install_dropped_file(&mut self, frame: &mut Frame, path: &str) {
        let library = frame.paths.games_folder(frame.settings).to_string_lossy().into_owned();
        match plan_install(path, &library) {
            Ok(plan) if plan.already_installed => {
                frame.ui.toast(&format!("\"{}\" is already installed.", plan.game_name), None);
            }
            Ok(plan) => self.dialog = Some(HomeDialog::ConfirmInstall(plan)),
            Err(error) => frame.ui.alert("Can't Install Game", &error),
        }
    }

    /// Opens each comma-separated item of the development hook in turn.
    fn open_development_items(&mut self, frame: &mut Frame) {
        let Some(items) = self.development_open.take() else { return };
        for item in items.split(',') {
            self.open_development_item(frame, item.trim());
        }
    }

    fn open_development_item(&mut self, frame: &mut Frame, item: &str) {
        match Some(item) {
            Some(game) if game.starts_with("activegame:") => {
                save_active_game_id(frame.settings, &game[11..]);
                self.library_requested = true;
                self.poll_game_library(frame);
            }
            Some("settings") => self.dialog = Some(HomeDialog::Settings(SettingsDialog::new())),
            Some("support") => self.dialog = Some(HomeDialog::Support),
            Some("controls") => self.dialog = Some(HomeDialog::Controls),
            Some("editplayer") => self.dialog = Some(HomeDialog::EditPlayer(EditPlayerSettings::new(frame))),
            Some("recent") => self.switch_panel(HomePanel::Join),
            Some("join") => self.switch_panel(HomePanel::Join),
            Some("host") => self.switch_panel(HomePanel::HostPlayerCount),
            Some(host) if host.starts_with("host:") => {
                let player_count = host[5..].parse().unwrap_or(2);
                self.switch_panel(HomePanel::Hosting(Box::new(HostSetup::new(frame, player_count))));
            }
            Some("practice") => self.switch_panel(HomePanel::PracticePlayerCount),
            Some("choosegame") => Self::push_active_game_select(frame),
            Some(dropped) if dropped.starts_with("drop:") => self.install_dropped_file(frame, &dropped[5..]),
            // With `GAMETABLE_UPDATE_TEST_URL`: the confirmation, or the update straight away.
            Some("update") => self.dialog = updater::available_release().map(HomeDialog::ConfirmUpdate),
            Some("update_now") => {
                if let Some(release) = updater::available_release() {
                    let keep = vec![frame.paths.games_folder(frame.settings), frame.paths.decks_folder(frame.settings)];
                    self.dialog = Some(HomeDialog::Updating { job: UpdateJob::start(release, keep), quit_at: None });
                }
            }
            _ => {}
        }
    }

    // -----------------------------------------------------------------------
    // The active game
    // -----------------------------------------------------------------------

    /// Picks up the active game once the (shared, background-loaded) game library is ready.
    fn poll_game_library(&mut self, frame: &mut Frame) {
        if !self.library_requested {
            return;
        }
        let folder = frame.paths.games_folder(frame.settings).to_string_lossy().into_owned();
        if let Some(library) = request_game_library(&folder) {
            self.active_game = resolve_active_game(frame.settings, &library);
            self.library_loaded = true;
            self.library_requested = false;
        }
    }

    fn push_active_game_select(frame: &mut Frame) {
        let screen = ActiveGameSelect::new(frame);
        frame.commands.push(ScreenCommand::Push(Box::new(screen)));
    }

    /// The active game for Host Game or Practice Offline. With none, opens the game selection
    /// screen and remembers `action` to continue with once a game is chosen.
    fn active_game_or_choose(&mut self, frame: &mut Frame, action: HomeAction) -> Option<GameDefinition> {
        if self.active_game.is_none() && (self.library_loaded || active_game_id(frame.settings).is_none()) {
            self.action_after_game_pick = Some(action);
            Self::push_active_game_select(frame);
        }
        self.active_game.clone()
    }

    fn open_deck_editor(frame: &mut Frame, game: &GameDefinition) {
        frame.commands.push(ScreenCommand::Push(Box::new(DeckEditor::new(game.clone(), None, None))));
    }

    /// The Game Definition Editor on the active game: straight in for a game folder; a packaged
    /// `.gamedef` is offered for extracting first. Reads the definition fresh from disk, as the
    /// editor's own game list does.
    fn open_game_definition_editor(frame: &mut Frame, game: &GameDefinition) {
        let Some(folder) = game.folder_path.clone() else { return };
        if is_packaged_game_folder(&folder) {
            let screen = GameDefinitionEntry::extract_first(frame, game.clone());
            frame.commands.push(ScreenCommand::Push(Box::new(screen)));
            return;
        }
        let loaded = find_game_definition_file(&folder)
            .ok_or_else(|| format!("No gamedef.json found in {folder}."))
            .and_then(|path| load_game_definition_file(&path, &folder));
        match loaded {
            Ok(game) => frame.commands.push(ScreenCommand::Push(Box::new(GameDefinitionEditor::new(game)))),
            Err(error) => frame.ui.alert("Couldn't Open Game", &error),
        }
    }

    // -----------------------------------------------------------------------
    // Panels
    // -----------------------------------------------------------------------

    /// Shows `panel` in the card; leaving Host Setup stops hosting.
    fn switch_panel(&mut self, panel: HomePanel) {
        if let HomePanel::Hosting(host) = &mut self.panel {
            host.stop();
        }
        self.panel = panel;
    }

    /// A left-column button (or the continuation after choosing a game).
    fn open_action(&mut self, frame: &mut Frame, action: HomeAction) {
        if self.panel.action() == Some(action) {
            return;
        }
        match action {
            HomeAction::Join => self.switch_panel(HomePanel::Join),
            HomeAction::Host | HomeAction::Practice => {
                if self.active_game_or_choose(frame, action).is_none() && self.library_loaded {
                    return;
                }
                let panel = if action == HomeAction::Host {
                    HomePanel::HostPlayerCount
                } else {
                    HomePanel::PracticePlayerCount
                };
                self.switch_panel(panel);
            }
        }
    }

    /// Back: Host Setup returns to its player count, everything else to the active game.
    fn go_back(&mut self) {
        let previous = if matches!(self.panel, HomePanel::Hosting(_)) {
            HomePanel::HostPlayerCount
        } else {
            HomePanel::ActiveGame
        };
        self.switch_panel(previous);
    }

    /// Opens the Join screen for this address, which connects straight away (an unparsable port
    /// means the default port).
    fn connect(frame: &mut Frame, host: &str, port: &str) {
        let port = trim_lua_whitespace(port).parse().ok();
        let join = Join::new(Some(trim_lua_whitespace(host)), port, true);
        frame.commands.push(ScreenCommand::Push(Box::new(join)));
    }

    /// The left column: Host Game, Join Game, Practice Offline.
    fn draw_action_buttons(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32) {
        let actions = [
            (HomeAction::Host, "Host Game", "home:host", "Let friends join you over the network"),
            (HomeAction::Join, "Join Game", "home:join", "Connect to a game someone is hosting"),
            (HomeAction::Practice, "Practice Offline", "home:practice", "Play on this computer, no network needed"),
        ];
        let palette = frame.palette();
        let mut button_y = y;
        for (action, label, id, note) in actions {
            // The button for the panel that is open shows as chosen.
            let is_open = self.panel.action() == Some(action);
            let variant = if is_open { ButtonVariant::Filled } else { ButtonVariant::Outlined };
            let options = ButtonOptions::variant(variant).id(id);
            if frame.button(label, x, button_y, Some(width), Some(ACTION_BUTTON_HEIGHT), &options) {
                self.open_action(frame, action);
            }
            let note_options =
                TextOptions::new().size(12.0).width(width).centered().ellipsis().color(palette.on_surface_variant);
            frame.text(note, x, button_y + ACTION_BUTTON_HEIGHT + 4.0, note_options);
            button_y += ACTION_BUTTON_HEIGHT + ACTION_NOTE_HEIGHT + ACTION_BUTTON_GAP;
        }
    }

    /// The right-hand card at (x, y), at most `max_height` tall: the title row, then the panel
    /// (scrolling if it doesn't fit).
    fn draw_panel_card(
        &mut self,
        frame: &mut Frame,
        x: f32,
        y: f32,
        width: f32,
        max_height: f32,
        recent: &[RecentServer],
    ) {
        let palette = frame.palette();
        let chrome_height = 2.0 * CARD_PADDING + CARD_HEADER_HEIGHT + CARD_HEADER_GAP;
        let card_height = (chrome_height + self.panel_content_height).min(max_height.max(chrome_height + 120.0));
        frame.card(x, y, width, card_height, Some(20.0), None, true);

        let inner_x = x + CARD_PADDING;
        let inner_width = width - 2.0 * CARD_PADDING;
        let header_y = y + CARD_PADDING;
        let (icon, title) = self.panel.title();
        frame.icon(icon, inner_x, header_y + (CARD_HEADER_HEIGHT - 22.0) / 2.0, 22.0, palette.primary);
        let header_button_width = 140.0;
        let title_options = TextOptions::new()
            .size(18.0)
            .color(palette.on_surface)
            .width(inner_width - 30.0 - header_button_width)
            .middle_of(CARD_HEADER_HEIGHT)
            .ellipsis();
        frame.text(&title, inner_x + 30.0, header_y, title_options);
        // Back on every panel but the active game, which offers Change Game there instead.
        let (header_label, header_icon, header_id) = match self.panel {
            HomePanel::ActiveGame => ("Change Game", "swap_horiz", "home:changegame"),
            _ => ("Back", "arrow_back", "home:back"),
        };
        let header_options = ButtonOptions::text().icon(header_icon).id(header_id);
        let show_header_button = !matches!(self.panel, HomePanel::ActiveGame) || self.active_game.is_some();
        if show_header_button {
            let button_width = frame.button_width(header_label, &header_options);
            let button_x = inner_x + inner_width - button_width + 12.0;
            let clicked = frame.button(
                header_label,
                button_x,
                header_y,
                Some(button_width),
                Some(CARD_HEADER_HEIGHT),
                &header_options,
            );
            if clicked {
                match self.panel {
                    HomePanel::ActiveGame => Self::push_active_game_select(frame),
                    _ => self.go_back(),
                }
            }
        }

        // The panel scrolls inside the card when the window is too short for it.
        let body_y = header_y + CARD_HEADER_HEIGHT + CARD_HEADER_GAP;
        let body_height = y + card_height - CARD_PADDING - body_y;
        let scroll_offset = frame.begin_scroll("home:panel", x, body_y, width, body_height);
        let content_height = self.draw_panel_body(frame, inner_x, body_y - scroll_offset, inner_width, recent);
        frame.end_scroll("home:panel", content_height, &ScrollbarStyle::default());
        self.panel_content_height = content_height;
    }

    /// The current panel's content; returns its height.
    fn draw_panel_body(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, recent: &[RecentServer]) -> f32 {
        match self.panel {
            HomePanel::ActiveGame => self.draw_active_game(frame, x, y, width),
            HomePanel::Join => {
                self.draw_join_fields(frame, x, y, width, recent);
                join_fields_height(recent.len())
            }
            HomePanel::HostPlayerCount => self.draw_player_count(frame, x, y, width, HomeAction::Host),
            HomePanel::PracticePlayerCount => self.draw_player_count(frame, x, y, width, HomeAction::Practice),
            HomePanel::Hosting(_) => self.draw_hosting(frame, x, y, width),
        }
    }

    /// The active game's tile with its Deck Editor and Game Definition Editor, or the way to
    /// choose one.
    fn draw_active_game(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32) -> f32 {
        let palette = frame.palette();
        if !self.library_loaded {
            frame.progress_bar(x, y + 4.0, width, 2.0, None, None);
            let options = TextOptions::new().width(width).centered().color(palette.on_surface_variant);
            frame.text("Loading games...", x, y + 20.0, options);
            return ACTIVE_GAME_BODY_HEIGHT;
        }
        let Some(game) = self.active_game.clone() else {
            let mut row_y = y + 48.0;
            frame.icon("style", x + (width - 48.0) / 2.0, row_y, 48.0, palette.on_surface_variant);
            row_y += 48.0 + 16.0;
            let options = TextOptions::new().width(width).centered().color(palette.on_surface_variant);
            frame.text("No game selected.", x, row_y, options);
            row_y += 20.0 + 24.0;
            let choose_options = ButtonOptions::variant(ButtonVariant::Filled).id("home:choosegame");
            if frame.button("Choose a Game", x, row_y, Some(width), Some(48.0), &choose_options) {
                Self::push_active_game_select(frame);
            }
            return ACTIVE_GAME_BODY_HEIGHT;
        };
        let mut row_y = y;
        let tile_x = x + (width - ACTIVE_GAME_TILE_WIDTH) / 2.0;
        let tile = GameTile { tooltip: Some("Change game"), ..GameTile::for_game(&game) };
        if frame.game_tile(&tile, tile_x, row_y, ACTIVE_GAME_TILE_WIDTH, ACTIVE_GAME_TILE_HEIGHT) {
            Self::push_active_game_select(frame);
        }
        row_y += ACTIVE_GAME_TILE_HEIGHT + 20.0;
        // The built-in Standard 52-Card Deck can't be edited or have decks built for it.
        let is_standard_deck = game.id == STANDARD_DECK_ID;
        let deck_options = ButtonOptions::variant(ButtonVariant::Outlined)
            .icon("layers")
            .id("home:deckeditor")
            .disabled(is_standard_deck);
        if frame.button("Deck Editor", x, row_y, Some(width), Some(48.0), &deck_options) {
            Self::open_deck_editor(frame, &game);
        }
        row_y += 48.0 + 12.0;
        let editor_options = ButtonOptions::variant(ButtonVariant::Outlined)
            .icon("build")
            .id("home:gamedefeditor")
            .disabled(is_standard_deck);
        if frame.button("Game Definition Editor", x, row_y, Some(width), Some(48.0), &editor_options) {
            Self::open_game_definition_editor(frame, &game);
        }
        row_y += 48.0;
        if is_standard_deck {
            row_y += 12.0;
            let message = "The built-in Standard 52-Card Deck can't be edited.";
            let options = TextOptions::new().size(12.0).width(width).centered().color(palette.on_surface_variant);
            frame.text(message, x, row_y, options);
            row_y += frame.text_height(message, width, 12.0, Weight::Regular);
        }
        row_y - y
    }

    /// "How many players?" for hosting (2-4, one column) or "How many decks?" for practice (1-8,
    /// two columns: 1-4 on the left, 5-8 on the right), with Load a Saved Game under the practice
    /// counts.
    fn draw_player_count(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, action: HomeAction) -> f32 {
        const BUTTON_HEIGHT: f32 = 48.0;
        const ROW_SPACING: f32 = 60.0;
        const COLUMN_GAP: f32 = 12.0;
        let (question, counts, column_count): (&str, &[usize], usize) = match action {
            HomeAction::Practice => ("How many decks?", &[1, 2, 3, 4, 5, 6, 7, 8], 2),
            _ => ("How many players?", &[2, 3, 4], 1),
        };
        let rows_per_column = counts.len().div_ceil(column_count);
        let column_width = (width - COLUMN_GAP * (column_count - 1) as f32) / column_count as f32;
        let mut row_y = y;
        frame.text(question, x, row_y, TextOptions::new().bold().width(width).centered());
        row_y += 20.0 + 24.0;
        let buttons_top = row_y;
        for (index, &count) in counts.iter().enumerate() {
            let column = index / rows_per_column;
            let row = index % rows_per_column;
            let button_x = x + column as f32 * (column_width + COLUMN_GAP);
            let button_y = buttons_top + row as f32 * ROW_SPACING;
            let label = if count == 1 { "1 Player".to_string() } else { format!("{count} Players") };
            let id = format!("home:count{count}");
            let options = ButtonOptions::variant(ButtonVariant::Filled).id(&id);
            if frame.button(&label, button_x, button_y, Some(column_width), Some(BUTTON_HEIGHT), &options) {
                self.choose_player_count(frame, action, count);
            }
        }
        row_y = buttons_top + rows_per_column as f32 * ROW_SPACING;
        if action == HomeAction::Practice {
            let options = ButtonOptions::text().icon("folder_open").id("home:practice:load");
            if frame.button("Load a Saved Game...", x, row_y, Some(width), Some(40.0), &options) {
                self.load_practice_save(frame);
            }
            row_y += 40.0;
        } else {
            row_y -= 12.0;
        }
        row_y - y
    }

    fn choose_player_count(&mut self, frame: &mut Frame, action: HomeAction, count: usize) {
        let Some(game) = self.active_game_or_choose(frame, action) else { return };
        match action {
            HomeAction::Host => self.switch_panel(HomePanel::Hosting(Box::new(HostSetup::new(frame, count)))),
            _ => {
                // Built-deck zones start empty: each seat loads a deck at the table.
                let players = build_practice_players(frame.profile, count);
                let screen = PracticeGame::new(frame, game, players, HashMap::new());
                frame.commands.push(ScreenCommand::Push(Box::new(screen)));
            }
        }
    }

    /// Practice's Load a Saved Game: any of the active game's saves, seated for its own count.
    fn load_practice_save(&mut self, frame: &mut Frame) {
        let Some(game) = self.active_game_or_choose(frame, HomeAction::Practice) else { return };
        let on_loaded: OnLoaded = Box::new(|frame, game, state| {
            let seats = build_practice_players(frame.profile, state.players.len());
            Box::new(PracticeGame::resume(frame, game, &seats, state)) as Box<dyn Screen>
        });
        let screen = LoadSavedGame::for_practice(frame, game, on_loaded);
        frame.commands.push(ScreenCommand::Push(Box::new(screen)));
    }

    /// Host Setup; once it opens the game, the card goes back to the active game.
    fn draw_hosting(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32) -> f32 {
        let Some(game) = self.active_game.clone() else {
            let palette = frame.palette();
            let options = TextOptions::new().width(width).centered().color(palette.on_surface_variant);
            frame.text("Waiting for the game library to load...", x, y, options);
            return 40.0;
        };
        let HomePanel::Hosting(host) = &mut self.panel else { return 0.0 };
        let (height, response) = host.draw(frame, x, y, width, &game);
        if response == HostSetupResponse::HandedOff {
            // The opened screen now owns the server: drop the panel without stopping it.
            self.panel = HomePanel::ActiveGame;
        }
        height
    }

    /// The recently joined servers as rows: click one to connect to it, or its x to forget it.
    /// Returns the height used.
    fn draw_recent_servers(&mut self, frame: &mut Frame, recent: &[RecentServer], x: f32, y: f32, width: f32) -> f32 {
        let palette = frame.palette();
        let heading_options = TextOptions::new().size(10.5).bold().color(palette.on_surface_variant);
        frame.text("RECENT SERVERS", x, y, heading_options);
        let mut row_y = y + 22.0;
        for (index, server) in recent.iter().take(RECENT_LISTED).enumerate() {
            let number = index + 1;
            let region = frame.ui.region(
                &format!("home:recent:{number}"),
                x,
                row_y,
                width - 40.0,
                RECENT_ROW_HEIGHT,
                RegionOptions::hand(),
            );
            frame.fill_rect(x, row_y + 2.0, width, RECENT_ROW_HEIGHT - 4.0, 10.0, palette.primary_container);
            if region.hovered {
                let tint = with_alpha(palette.on_primary_container, 0.08);
                frame.fill_rect(x, row_y + 2.0, width, RECENT_ROW_HEIGHT - 4.0, 10.0, tint);
            }
            frame.icon(
                "history",
                x + 12.0,
                row_y + (RECENT_ROW_HEIGHT - 20.0) / 2.0,
                20.0,
                palette.on_primary_container,
            );
            let label = format!("{} : {}", server.host, server.port);
            let label_options = TextOptions::new()
                .width(width - 12.0 - 20.0 - 12.0 - 44.0)
                .middle_of(RECENT_ROW_HEIGHT)
                .ellipsis()
                .color(palette.on_primary_container);
            frame.text(&label, x + 44.0, row_y, label_options);
            let remove_id = format!("home:recent:rm:{number}");
            let remove_options = IconButtonOptions::tooltip("Forget this server").id(&remove_id);
            if frame.icon_button("close", x + width - 40.0, row_y + 2.0, &remove_options) {
                profile::remove_recent_server(frame.settings, &server.host, server.port);
            } else if region.clicked {
                let (host, port) = (server.host.clone(), server.port.to_string());
                Self::connect(frame, &host, &port);
            }
            row_y += RECENT_ROW_HEIGHT;
        }
        row_y += 16.0;
        let divider_options =
            TextOptions::new().size(10.5).bold().width(width).centered().color(palette.on_surface_variant);
        frame.text("OR JOIN ANOTHER SERVER", x, row_y, divider_options);
        row_y + 16.0 + 16.0 - y
    }

    fn draw_join_fields(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, recent: &[RecentServer]) {
        let mut row_y = y;
        if !recent.is_empty() {
            row_y += self.draw_recent_servers(frame, recent, x, row_y, width);
        }
        let host_options = TextFieldOptions {
            hint: Some("e.g. 192.168.1.42 -- blank = 127.0.0.1"),
            ..TextFieldOptions::label("Host or server IP address")
        };
        let host_field = frame.text_field("home:join:ip", x, row_y, width, &mut self.join_host, &host_options);
        row_y += 60.0;
        let port_options = TextFieldOptions { filter: Some(&is_digits), ..TextFieldOptions::label("Port") };
        let port_field = frame.text_field("home:join:port", x, row_y, width, &mut self.join_port, &port_options);
        row_y += 72.0;
        let options = ButtonOptions::variant(ButtonVariant::Filled).id("home:connect");
        let connect_clicked = frame.button("Connect", x, row_y, Some(width), Some(48.0), &options);
        if connect_clicked || host_field.submitted || port_field.submitted {
            let (host, port) = (self.join_host.clone(), self.join_port.clone());
            Self::connect(frame, &host, &port);
        }
    }

    /// Two columns: the action buttons on the left, the card on the right.
    #[allow(clippy::too_many_arguments)]
    fn draw_wide(
        &mut self,
        frame: &mut Frame,
        x: f32,
        y: f32,
        width: f32,
        bottom: f32,
        left_width: f32,
        gap: f32,
        right_width: f32,
        recent: &[RecentServer],
    ) {
        let total_width = left_width + gap + right_width;
        let left_x = (x + (width - total_width) / 2.0).floor();
        let right_x = left_x + left_width + gap;
        // The buttons line up with the card's panel, below its title row.
        let buttons_y = y + CARD_PADDING + CARD_HEADER_HEIGHT + CARD_HEADER_GAP;
        self.draw_action_buttons(frame, left_x, buttons_y, left_width);
        self.draw_panel_card(frame, right_x, y, right_width, bottom - y, recent);
    }

    /// One column: the action buttons above the card.
    fn draw_narrow(&mut self, frame: &mut Frame, area: Rect, column_width: f32, recent: &[RecentServer]) {
        let Rect { x, y, width, height } = area;
        let bottom = y + height;
        let column_x = (x + (width - column_width) / 2.0).floor();
        self.draw_action_buttons(frame, column_x, y, column_width);
        let card_y = y + ACTION_COLUMN_HEIGHT + 24.0;
        self.draw_panel_card(frame, column_x, card_y, column_width, bottom - card_y, recent);
    }

    /// The player's avatar and name in the lower-right corner, above the tool icons; click to
    /// edit them.
    fn draw_profile_corner(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let palette = frame.palette();
        let name_height = 20.0;
        let block_height = 8.0 + CORNER_AVATAR_SIZE + 6.0 + name_height + 4.0;
        let block_x = x + width - 16.0 - CORNER_BLOCK_WIDTH;
        let block_y = y + height - 16.0 - 40.0 - 8.0 - block_height;
        let region = frame.ui.region(
            "home:profile",
            block_x,
            block_y,
            CORNER_BLOCK_WIDTH,
            block_height,
            RegionOptions::hand().with_tooltip(Some("Edit your profile")),
        );
        if region.hovered {
            frame.fill_rect(
                block_x,
                block_y,
                CORNER_BLOCK_WIDTH,
                block_height,
                12.0,
                with_alpha(palette.on_surface, 0.05),
            );
        }
        let avatar_x = block_x + (CORNER_BLOCK_WIDTH - CORNER_AVATAR_SIZE) / 2.0;
        let avatar_path = frame.profile.avatar_path.clone();
        let color = frame.profile.color;
        frame.avatar(
            avatar_x,
            block_y + 8.0,
            CORNER_AVATAR_SIZE,
            color,
            avatar_path.as_deref().map(AvatarSource::Path),
            true,
        );
        let name = frame.profile.display_name();
        let name_options = TextOptions::new().size(14.0).width(CORNER_BLOCK_WIDTH - 8.0).centered().ellipsis();
        frame.text(&name, block_x + 4.0, block_y + 8.0 + CORNER_AVATAR_SIZE + 6.0, name_options);
        if region.clicked {
            self.dialog = Some(HomeDialog::EditPlayer(EditPlayerSettings::new(frame)));
        }
    }

    /// Settings, the Game Definition Editor and Support as small corner icons, since most
    /// players never need them.
    fn draw_corner_tools(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let button_y = y + height - 16.0 - 40.0;
        let mut button_x = x + width - 16.0 - 40.0;
        if frame.icon_button(
            "settings",
            button_x,
            button_y,
            &IconButtonOptions::tooltip("Settings").id("home:settings"),
        ) {
            self.dialog = Some(HomeDialog::Settings(SettingsDialog::new()));
        }
        button_x -= 44.0;
        let editor_options = IconButtonOptions::tooltip("Game Definition Editor").id("home:gamedef");
        if frame.icon_button("build", button_x, button_y, &editor_options) {
            let screen = GameDefinitionEntry::new(frame);
            frame.commands.push(ScreenCommand::Push(Box::new(screen)));
        }
        button_x -= 44.0;
        let support_options = IconButtonOptions::tooltip("Support the Author").id("home:support");
        if frame.icon_button("local_cafe", button_x, button_y, &support_options) {
            self.dialog = Some(HomeDialog::Support);
        }
        button_x -= 44.0;
        let github_mark_path = frame.assets_folder.join(GITHUB_MARK_IMAGE).to_string_lossy().into_owned();
        if let Some(github_mark) = frame.images.get(&github_mark_path) {
            let github_options = IconButtonOptions::tooltip("GameTable on GitHub");
            if frame.image_icon_button("home:github", github_mark, button_x, button_y, &github_options) {
                let _ = sdl3::url::open_url(GITHUB_REPOSITORY_URL);
            }
        }
    }

    fn show_dialog(&mut self, frame: &mut Frame) {
        let still_open = match &mut self.dialog {
            None => return,
            Some(HomeDialog::EditPlayer(dialog)) => dialog.show(frame),
            Some(HomeDialog::Settings(dialog)) => dialog.show(frame),
            Some(HomeDialog::Support) => show_support_dialog(frame),
            Some(HomeDialog::Controls) => show_controls_dialog(frame),
            Some(HomeDialog::ConfirmUpdate(release)) => {
                let message = format!("Version {} is available. Would you like to update now?", release.tag);
                let actions = [DialogAction::text("Later"), DialogAction::filled("Update")];
                let spec = DialogSpec {
                    title: Some("Update Available"),
                    message: Some(&message),
                    actions: &actions,
                    ..DialogSpec::default()
                };
                match frame.dialog("home:update", &spec, |_, _, _, _| 0.0) {
                    DialogResponse::Open | DialogResponse::Enter => true,
                    DialogResponse::Action(1) => {
                        let keep =
                            vec![frame.paths.games_folder(frame.settings), frame.paths.decks_folder(frame.settings)];
                        let job = UpdateJob::start(release.clone(), keep);
                        self.dialog = Some(HomeDialog::Updating { job, quit_at: None });
                        return;
                    }
                    _ => false,
                }
            }
            Some(HomeDialog::Updating { job, quit_at }) => {
                let progress = job.poll();
                if let UpdateProgress::Failed(message) = &progress {
                    self.dialog = Some(HomeDialog::UpdateFailed(message.clone()));
                    return;
                }
                // Let the final frame render, then exit so the helper can proceed.
                if progress == UpdateProgress::ReadyToQuit {
                    let at = *quit_at.get_or_insert(frame.time + 0.3);
                    if frame.time >= at {
                        frame.commands.push(ScreenCommand::Quit);
                    }
                }
                let spec = DialogSpec {
                    title: Some("Updating GameTable"),
                    width: 420.0,
                    dismissible: false,
                    ..DialogSpec::default()
                };
                let label = update_phase_label(&progress);
                let fraction = match progress {
                    UpdateProgress::Downloading(fraction) => fraction,
                    _ => None,
                };
                frame.dialog("home:updating", &spec, |frame, x, y, width| {
                    frame.progress_bar(x, y + 4.0, width, 4.0, fraction, None);
                    frame.text(&label, x, y + 24.0, TextOptions::new().width(width));
                    48.0
                });
                true
            }
            Some(HomeDialog::ConfirmInstall(plan)) => {
                let message = plan.confirmation_message();
                let install_label = if plan.replaces_package { "Replace" } else { "Install" };
                let actions = [DialogAction::text("Cancel"), DialogAction::filled(install_label)];
                let spec = DialogSpec {
                    title: Some("Install Game"),
                    width: 460.0,
                    message: Some(&message),
                    actions: &actions,
                    ..DialogSpec::default()
                };
                match frame.dialog("home:installgame", &spec, |_, _, _, _| 0.0) {
                    DialogResponse::Open => true,
                    DialogResponse::Action(1) | DialogResponse::Enter => {
                        self.dialog = Some(HomeDialog::Installing(GameInstallJob::start(plan.clone())));
                        return;
                    }
                    _ => false,
                }
            }
            Some(HomeDialog::Installing(job)) => match job.poll() {
                Some(Ok(())) => {
                    clear_existence_cache();
                    frame.ui.toast(&format!("Installed \"{}\".", job.plan.game_name), None);
                    false
                }
                Some(Err(error)) => {
                    frame.ui.alert("Couldn't Install Game", &format!("{}: {error}", job.plan.game_name));
                    false
                }
                None => {
                    let title = format!("Installing {}", job.plan.game_name);
                    let spec =
                        DialogSpec { title: Some(&title), width: 420.0, dismissible: false, ..DialogSpec::default() };
                    let progress = job.progress();
                    frame.dialog("home:installing", &spec, |frame, x, y, width| {
                        frame.progress_bar(x, y + 4.0, width, 4.0, Some(progress), None);
                        28.0
                    });
                    true
                }
            },
            Some(HomeDialog::UpdateFailed(message)) => {
                let actions = [DialogAction::text("Close")];
                let spec = DialogSpec {
                    title: Some("Update Failed"),
                    width: 420.0,
                    message: Some(message.as_str()),
                    actions: &actions,
                    ..DialogSpec::default()
                };
                frame.dialog("home:updatefailed", &spec, |_, _, _, _| 0.0) == DialogResponse::Open
            }
        };
        if !still_open {
            self.dialog = None;
        }
    }
}

impl Screen for Home {
    fn shows_back(&self) -> bool {
        false
    }

    fn set_message(&mut self, message: Option<String>) {
        self.message = message;
    }

    /// Back from another screen: the active game may have changed (or been edited), and Host
    /// Game / Practice Offline continue once a game was chosen for them.
    fn resume(&mut self, frame: &mut Frame) {
        self.library_requested = true;
        self.poll_game_library(frame);
        if let Some(action) = self.action_after_game_pick.take()
            && active_game_id(frame.settings).is_some()
        {
            self.open_action(frame, action);
        }
    }

    fn background_update(&mut self, frame: &mut Frame, _dt: f32) {
        if let HomePanel::Hosting(host) = &mut self.panel {
            host.update_server(frame);
        }
    }

    fn update(&mut self, frame: &mut Frame, _dt: f32) {
        self.poll_game_library(frame);
        if let HomePanel::Hosting(host) = &mut self.panel {
            host.update(frame);
        }
    }

    /// Dropping a `.gamedef` file on Home offers to install it.
    fn file_dropped(&mut self, frame: &mut Frame, path: &Path) {
        if self.dialog.is_some() {
            return;
        }
        self.install_dropped_file(frame, &path.to_string_lossy());
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        if self.development_open.is_some() && self.library_loaded {
            self.open_development_items(frame);
        }
        let palette = frame.palette();
        let wide = width >= WIDE_BREAKPOINT;
        let (left_width, gap, right_width) = (260.0, 56.0, 400.0);
        let narrow_column_width = (340.0_f32).min(width - 48.0);
        let banner_width = if wide { left_width + gap + right_width } else { narrow_column_width };
        let recent = profile::recent_servers(frame.settings);

        // Measure the content first so it can be centred vertically.
        if self.update_available.is_none() {
            self.update_available = updater::available_release();
        }
        let update_text = self
            .update_available
            .as_ref()
            .map(|release| format!("Update available: {} \u{2014} click to install", release.tag));
        let mut banners_height = 0.0;
        for text in update_text.iter().chain(self.message.iter()) {
            banners_height += frame.text_height(text, banner_width - 24.0, 14.0, Weight::Regular) + 24.0 + 24.0;
        }
        // A taller panel (Host Setup) makes the logo smaller rather than running off the window.
        let card_height = (2.0 * CARD_PADDING + CARD_HEADER_HEIGHT + CARD_HEADER_GAP + self.panel_content_height)
            .max(NOMINAL_CARD_HEIGHT);
        let content_height = if wide { card_height } else { ACTION_COLUMN_HEIGHT + 24.0 + card_height };

        // The logo, centred above everything else: as wide as the content below it when the
        // window is tall enough (16 above, 24 below it, 16 at the bottom), never under
        // LOGO_MINIMUM_WIDTH.
        let logo_name = if frame.theme.is_dark { "logo.png" } else { "logo_light.png" };
        let logo_path = frame.assets_folder.join(logo_name).to_string_lossy().into_owned();
        let logo = frame.images.get(&logo_path);
        let (logo_width, logo_height) = logo.map_or((0.0, 0.0), |logo| {
            let aspect = logo.width / logo.height;
            let spare_height = height - 16.0 - 24.0 - 16.0 - banners_height - content_height;
            let width = banner_width.min(spare_height * aspect).max(LOGO_MINIMUM_WIDTH.min(banner_width)).floor();
            (width, width / aspect)
        });
        let logo_block_height = if logo.is_some() { logo_height + 24.0 } else { 0.0 };
        let total = logo_block_height + banners_height + content_height;
        let banner_x = (x + (width - banner_width) / 2.0).floor();
        let mut row_y = (y + (16.0_f32).max((height - total) / 2.0)).floor();

        if let Some(logo) = logo {
            frame.draw_image(logo, x + (width - logo_width) / 2.0, row_y, logo_width / logo.width, 1.0);
            row_y += logo_height + 24.0;
        }
        if let Some(text) = &update_text {
            let (banner_height, clicked) = frame.banner(text, banner_x, row_y, banner_width, BannerKind::Info, true);
            row_y += banner_height + 24.0;
            if clicked
                && self.dialog.is_none()
                && let Some(release) = self.update_available.clone()
            {
                self.dialog = Some(HomeDialog::ConfirmUpdate(release));
            }
        }
        if let Some(message) = self.message.clone() {
            let (banner_height, _) = frame.banner(&message, banner_x, row_y, banner_width, BannerKind::Warning, false);
            row_y += banner_height + 24.0;
        }

        // With the logo at its smallest, a panel taller than the window scrolls inside the card.
        let bottom = y + height - 16.0;
        if wide {
            self.draw_wide(frame, x, row_y, width, bottom, left_width, gap, right_width, &recent);
        } else {
            self.draw_narrow(frame, Rect::new(x, row_y, width, bottom - row_y), narrow_column_width, &recent);
        }

        self.draw_profile_corner(frame, x, y, width, height);
        self.draw_corner_tools(frame, x, y, width, height);
        let build = format!("Build {}", version::BUILD);
        frame.text(&build, x + 8.0, y + height - 8.0 - 16.0, TextOptions::new().size(12.0).color(palette.disabled));
        self.show_dialog(frame);
    }
}
