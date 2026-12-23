//! The game definition editor. Port of `src/ui/screens/gamedef_editor.lua`
//! (`game_definition_editor_entry_screen.dart`, `game_definition_editor_screen.dart`): pick (or
//! create) a game definition, edit it across the General / Game Boards / Zones / Sets / Cards tabs
//! (plus Tokens and Scenarios while the game uses them), and save it back to its folder's
//! `gamedef.json`.
//!
//! The editor's game is loaded WITHOUT resolving image paths, so saving writes the bare file names
//! back unchanged. The game's id stays whatever its folder or file gave it. Unlike the original,
//! leaving (Back, quitting, New, Open) with unsaved changes asks first.

pub mod autosave;
pub mod board_zone_placement;
pub mod bulk_mix;
pub mod card_art_job;
pub mod card_view_tab;
pub mod common;
pub mod convert_to_webp_dialog;
pub mod custom_dice_tab;
pub mod dialogs;
pub mod extra_data_suggestion_dialogs;
pub mod fields_tab;
pub mod game_board_tab;
pub mod history;
pub mod import_rows;
pub mod import_wizard;
pub mod list_picker_dialog;
pub mod placement_inspector;
pub mod problems;
pub mod progress_tray;
pub mod renames;
pub mod save_to_zip_dialog;
pub mod scenario_tab;
pub mod sets_tab;
pub mod settings_tab;
pub mod shrink_card_art_dialog;
pub mod suggestion_review;
pub mod table_board_placement;
pub mod title_area_picker;
pub mod title_suggestion_dialogs;
pub mod tokens_tab;
pub mod usage;
pub mod widget_scale_dialog;
pub mod zones_tab;

use gametable_core::models::GameDefinition;
use gametable_core::util::trim_lua_whitespace;

use crate::app::{Frame, Screen, ScreenCommand};
use crate::data::file_system::{base_name, join_path, parent_folder};
use crate::data::game_extract::{GameExtractJob, extraction_folder};
use crate::data::game_files::is_packaged_game_folder;
use crate::data::game_folder::write_game;
use crate::data::game_package::game_package_path;
use crate::data::gamedef_ops::{
    cards_outside_sets, create_game_definition, find_game_definition_file, load_game_definition_file,
    scan_game_library, validate_game_id,
};
use crate::data::image_download::{DownloadItem, DownloadOutcome, fetch_image};
use crate::data::image_resolver::clear_existence_cache;
use crate::data::paths::set_games_folder;
use crate::screens::file_picker::{FileFilter, FilePicker, FilePickerResponse, PickerMode};
use crate::screens::game_picker::{GameTile, MoveLibraryPrompt, MovePromptResponse};
use crate::screens::rulebook_viewer::RulebookViewer;
use crate::ui::components::EDITOR_TOOLBAR_HEIGHT;
use crate::ui::draw::TextOptions;
use crate::ui::nav_rail::{RailBadge, RailEntry, RailGroup, rail_width};
use crate::ui::overlays::{
    ConfirmResponse, ContextMenu, DialogAction, DialogResponse, DialogSpec, MenuItem, MenuResponse,
};
use crate::ui::text_field::{TextFieldOptions, text_field_height};
use crate::ui::theme::{Weight, with_alpha};
use crate::ui::widgets::{ButtonOptions, ButtonVariant, IconButtonOptions};
use gametable_core::game_format::FORMAT_1_BACKUP_FILE_NAME;

use self::card_art_job::CardArtJob;
use self::card_view_tab::CardViewTab;
use self::common::StableKeys;
use self::convert_to_webp_dialog::apply_webp_conversion;
use self::custom_dice_tab::CustomDiceTab;
use self::dialogs::ToolDialog;
use self::fields_tab::FieldsTab;
use self::game_board_tab::GameBoardTab;
use self::history::UndoHistory;
use self::import_wizard::{ImportWizard, WizardResponse};
use self::list_picker_dialog::{ListPickerDialog, PickerEntry, PickerResponse};
use self::problems::{
    DownloadFailure, Problem, ProblemPage, Severity, download_failure_problems, find_missing_image_files,
    find_problems,
};
use self::progress_tray::{TraySlot, mark_file_job};
use self::renames::update_references_to_renamed_ids;
use self::save_to_zip_dialog::SaveToZipFlow;
use self::scenario_tab::ScenarioTab;
use self::sets_tab::SetsTab;
use self::settings_tab::{GeneralSection, SettingsTab};
use self::tokens_tab::TokensTab;
use self::zones_tab::ZonesTab;

const GAME_DEFINITION_FILTERS: &[FileFilter] = &[FileFilter { name: "Game Definition", extensions: &["json"] }];

/// The game being edited, shared by every tab.
pub struct EditorModel {
    pub folder_path: String,
    pub game: GameDefinition,
    /// One key per card, following it through edits on any tab.
    pub card_keys: StableKeys,
}

// ---------------------------------------------------------------------------
// New / open flows
// ---------------------------------------------------------------------------

/// `M.newGameDefinition`: asks for an id and writes a stub `gamedef.json` under
/// `<games library>/<id>/`.
pub struct NewGameDialog {
    root: String,
    id: String,
    error: Option<String>,
}

/// What the New Game Definition prompt reports.
pub enum NewGameResponse {
    Open,
    Created(Box<GameDefinition>),
    Cancelled,
}

impl NewGameDialog {
    pub fn new(frame: &Frame) -> NewGameDialog {
        let root = frame.paths.games_folder(frame.settings).to_string_lossy().into_owned();
        NewGameDialog { root, id: String::new(), error: None }
    }

    fn submit(&mut self) -> Option<GameDefinition> {
        let id = trim_lua_whitespace(&self.id).to_string();
        let mut error = validate_game_id(&id).map(str::to_string);
        if error.is_none() && std::path::Path::new(&join_path(&[&self.root, &id])).exists() {
            error = Some("A game with this ID already exists.".to_string());
        }
        if error.is_some() {
            self.error = error;
            return None;
        }
        match create_game_definition(&self.root, &id) {
            Ok(game) => Some(game),
            Err(message) => {
                self.error = Some(format!("Could not create it: {message}"));
                None
            }
        }
    }

    pub fn show(&mut self, frame: &mut Frame) -> NewGameResponse {
        let actions = [DialogAction::text("Cancel"), DialogAction::filled("Create")];
        let spec =
            DialogSpec { title: Some("New Game Definition"), width: 400.0, actions: &actions, ..DialogSpec::default() };
        let label_background = frame.palette().surface_container_high;
        let mut submitted = false;
        let response = frame.dialog("newgame", &spec, |frame, x, y, width| {
            let options = TextFieldOptions {
                autofocus: true,
                error: self.error.as_deref(),
                label_background: Some(label_background),
                ..TextFieldOptions::label("Game ID")
            };
            let field = frame.text_field("newgame:id", x, y + 8.0, width, &mut self.id, &options);
            if field.changed {
                self.error = None;
            }
            submitted = field.submitted;
            8.0 + text_field_height(None, self.error.as_deref())
        });
        if submitted || response == DialogResponse::Action(1) {
            return match self.submit() {
                Some(game) => NewGameResponse::Created(Box::new(game)),
                None => NewGameResponse::Open,
            };
        }
        match response {
            DialogResponse::Open | DialogResponse::Enter => NewGameResponse::Open,
            _ => NewGameResponse::Cancelled,
        }
    }
}

/// `M.openExistingGameDefinition`: picks a `gamedef.json` anywhere on disk.
fn open_existing_picker(frame: &Frame) -> FilePicker {
    FilePicker::new(frame, PickerMode::File, Some("Open Game Definition"), Some(GAME_DEFINITION_FILTERS), None)
}

/// Shows the Open picker; returns the loaded game once picked (a toast when it isn't valid).
fn show_open_picker(frame: &mut Frame, picker: &mut Option<FilePicker>) -> Option<GameDefinition> {
    let response = picker.as_mut()?.show(frame);
    match response {
        FilePickerResponse::Open => None,
        FilePickerResponse::Cancelled => {
            *picker = None;
            None
        }
        FilePickerResponse::Picked(mut paths) => {
            *picker = None;
            let path = paths.remove(0);
            match load_game_definition_file(&path, &parent_folder(&path)) {
                Ok(game) => Some(game),
                Err(_) => {
                    frame.ui.toast("That file is not a valid game definition.", None);
                    None
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Editor
// ---------------------------------------------------------------------------

/// Where the offer to declare a game's card fields stands.
#[derive(Debug, Clone, PartialEq)]
enum FieldsPrompt {
    NotChecked,
    /// Showing this message.
    Asking(String),
    Done,
}

/// A page of the editor, chosen from the navigation rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Colors,
    CardBacks,
    Tags,
    Boards,
    Zones,
    Sets,
    Cards,
    Fields,
    Tokens,
    CustomDice,
    Scenarios,
    Problems,
}

impl Page {
    /// The rail's id for the page.
    fn id(self) -> &'static str {
        match self {
            Page::Overview => "overview",
            Page::Colors => "colors",
            Page::CardBacks => "backs",
            Page::Tags => "tags",
            Page::Boards => "boards",
            Page::Zones => "zones",
            Page::Sets => "sets",
            Page::Cards => "cards",
            Page::Fields => "fields",
            Page::Tokens => "tokens",
            Page::CustomDice => "dice",
            Page::Scenarios => "scenarios",
            Page::Problems => "problems",
        }
    }

    fn from_id(id: &str) -> Option<Page> {
        [
            Page::Overview,
            Page::Colors,
            Page::CardBacks,
            Page::Tags,
            Page::Boards,
            Page::Zones,
            Page::Sets,
            Page::Cards,
            Page::Fields,
            Page::Tokens,
            Page::CustomDice,
            Page::Scenarios,
            Page::Problems,
        ]
        .into_iter()
        .find(|page| page.id() == id)
    }

    /// The page named by a development hook step (`GAMETABLE_GAMEDEF_TAB`): the rail id, the
    /// old tab label, or the old playmats name.
    fn from_hook_name(name: &str) -> Option<Page> {
        let lowered = name.to_ascii_lowercase();
        match lowered.as_str() {
            "game boards" | "playmats" => Some(Page::Boards),
            "custom dice" => Some(Page::CustomDice),
            "general" => Some(Page::Overview),
            "card backs" => Some(Page::CardBacks),
            other => Page::from_id(other),
        }
    }
}

/// What the user was doing when the unsaved-changes prompt appeared; carried out on "Discard".
#[derive(Debug, Clone, Copy, PartialEq)]
enum LeaveAction {
    Back,
    Quit,
    NewGame,
    OpenExisting,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tool {
    DuplicateIds,
    MergeImages,
}

/// An entry of the header's File menu.
#[derive(Debug, Clone, Copy, PartialEq)]
enum FileAction {
    New,
    Open,
    Save,
    SaveToZip,
    Import,
    Rulebook,
    Shortcuts,
    Tool(Tool),
}

/// What the header reports.
#[derive(Debug, Clone, Copy, PartialEq)]
enum HeaderAction {
    Save,
    Undo,
    Redo,
    OpenFileMenu { button_x: f32, button_bottom: f32 },
}

/// The window width below which the rail starts collapsed to icons.
const RAIL_AUTO_COLLAPSE_WIDTH: f32 = 1100.0;

/// What File > Keyboard Shortcuts shows.
const SHORTCUTS_TEXT: &str = "Ctrl+S  Save
Ctrl+Z  Undo
Ctrl+Y or Ctrl+Shift+Z  Redo
Ctrl+K  Jump to a page, an item or an action
Ctrl+R  Rulebook

On the Cards page:
Ctrl+A  Select every card shown
Tab / Shift+Tab  Next or previous card
Ctrl+click and Shift+click  Select several cards";

pub struct GameDefinitionEditor {
    model: EditorModel,
    page: Page,
    /// The user's choice for the rail; `None` follows the window width.
    rail_collapsed: Option<bool>,
    /// A draft left by an earlier session that stopped unexpectedly, while the restore prompt is up.
    recovery: Option<autosave::Draft>,
    draft_checked: bool,
    /// An edit has settled since the draft was last written.
    draft_dirty: bool,
    last_draft_write: Option<std::time::Instant>,
    /// The Ctrl+K "Jump to..." picker, while open.
    jump_palette: Option<ListPickerDialog>,
    /// Whether this game's remembered page and rail choice have been looked up yet.
    view_restored: bool,
    /// The remembered view as last written, so settings are only written when it changes.
    remembered_view: String,
    /// Steps for Undo and Redo, over everything saved in `gamedef.json`.
    history: UndoHistory<GameDefinition>,
    /// What is wrong with the game, refreshed after each finished edit.
    problems: Vec<Problem>,
    /// Missing image files, found when the Problems page's check is run (it reads the disk).
    image_problems: Option<Vec<Problem>>,
    /// Images the last import could not download, with the reasons.
    download_problems: Vec<Problem>,
    settings_tab: SettingsTab,
    game_board_tab: GameBoardTab,
    zones_tab: ZonesTab,
    sets_tab: SetsTab,
    cards_tab: CardViewTab,
    tokens_tab: Option<TokensTab>,
    fields_tab: Option<FieldsTab>,
    /// Whether to offer declaring the fields the cards use, when the game is opened.
    fields_prompt: FieldsPrompt,
    /// File > Import Data while it is open.
    import_wizard: Option<ImportWizard>,
    /// The image downloads of an import while they run.
    import_download: Option<CardArtJob<DownloadItem, DownloadOutcome>>,
    custom_dice_tab: Option<CustomDiceTab>,
    scenario_tab: Option<ScenarioTab>,
    rulebook: RulebookViewer,
    new_game: Option<NewGameDialog>,
    open_picker: Option<FilePicker>,
    file_menu: Option<ContextMenu<FileAction>>,
    tool_dialog: Option<ToolDialog>,
    /// "Cards Without a Set" warning text while it is shown.
    save_warning: Option<String>,
    /// The game as it was last loaded or saved, to tell whether there are unsaved changes.
    saved_game: GameDefinition,
    /// Set while the "Unsaved Changes" prompt is shown.
    pending_leave: Option<LeaveAction>,
    /// "Save to Zip" while it runs.
    save_to_zip: Option<SaveToZipFlow>,
    /// "Save to Zip" saved first and is waiting on the "Cards Without a Set" warning.
    save_to_zip_after_saving: bool,
    /// Whether the game differs from what was saved, as of `unsaved_checked_at`. Comparing the whole
    /// game every frame is slow for big games, so the header reads this and it is refreshed a few
    /// times a second.
    unsaved_for_display: bool,
    unsaved_checked_at: f64,
    /// How many times the game has been saved this session.
    save_count: u64,
    /// The save count the package was last written at; the "Save to Zip to update it" note shows
    /// unless it equals the current one.
    zip_current_at: Option<u64>,
}

impl GameDefinitionEditor {
    pub fn new(game: GameDefinition) -> GameDefinitionEditor {
        let folder_path = game.folder_path.clone().unwrap_or_default();
        let mut card_keys = StableKeys::default();
        card_keys.sync(game.cards().len());
        clear_existence_cache();
        GameDefinitionEditor {
            rulebook: RulebookViewer::new(&game),
            cards_tab: CardViewTab::new(&game),
            saved_game: game.clone(),
            history: UndoHistory::new(game.clone()),
            problems: find_problems(&game),
            image_problems: None,
            download_problems: Vec::new(),
            model: EditorModel { folder_path, game, card_keys },
            page: Page::Overview,
            rail_collapsed: None,
            recovery: None,
            draft_checked: false,
            draft_dirty: false,
            last_draft_write: None,
            jump_palette: None,
            view_restored: false,
            remembered_view: String::new(),
            settings_tab: SettingsTab::default(),
            game_board_tab: GameBoardTab::new(),
            zones_tab: ZonesTab::default(),
            sets_tab: SetsTab::default(),
            tokens_tab: None,
            fields_tab: None,
            fields_prompt: FieldsPrompt::NotChecked,
            import_wizard: None,
            import_download: None,
            custom_dice_tab: None,
            scenario_tab: None,
            new_game: None,
            open_picker: None,
            file_menu: None,
            tool_dialog: None,
            save_warning: None,
            pending_leave: None,
            save_to_zip: None,
            save_to_zip_after_saving: false,
            unsaved_for_display: false,
            unsaved_checked_at: f64::NEG_INFINITY,
            save_count: 0,
            zip_current_at: None,
        }
    }

    /// Whether the game differs from what was last loaded or saved.
    fn has_unsaved_changes(&self) -> bool {
        self.model.game != self.saved_game
    }

    /// Carries out `action` now, or asks first when there are unsaved changes.
    fn leave_or_confirm(&mut self, frame: &mut Frame, action: LeaveAction) {
        if self.has_unsaved_changes() {
            self.pending_leave = Some(action);
        } else {
            self.carry_out_leave(frame, action);
        }
    }

    fn carry_out_leave(&mut self, frame: &mut Frame, action: LeaveAction) {
        match action {
            LeaveAction::Back => frame.commands.push(ScreenCommand::Pop),
            LeaveAction::Quit => frame.commands.push(ScreenCommand::Quit),
            LeaveAction::NewGame => self.new_game = Some(NewGameDialog::new(frame)),
            LeaveAction::OpenExisting => self.open_picker = Some(open_existing_picker(frame)),
        }
    }

    /// The "Unsaved Changes" prompt, while one is pending.
    fn draw_unsaved_changes_prompt(&mut self, frame: &mut Frame) {
        let Some(action) = self.pending_leave else { return };
        let name = if self.model.game.name.trim().is_empty() { "this game" } else { self.model.game.name.as_str() };
        let message = format!("You have unsaved changes to {name}. If you leave now, they will be lost.");
        let actions = [DialogAction::text("Cancel"), DialogAction::new("Discard Changes", ButtonVariant::Danger)];
        let spec = DialogSpec {
            title: Some("Unsaved Changes"),
            message: Some(&message),
            width: 440.0,
            actions: &actions,
            ..DialogSpec::default()
        };
        match frame.dialog("unsavedchanges", &spec, |_, _, _, _| 0.0) {
            DialogResponse::Open | DialogResponse::Enter => {}
            DialogResponse::Action(1) => {
                self.pending_leave = None;
                self.draft_dirty = false;
                autosave::delete_draft(frame.paths.save_folder(), &self.model.folder_path);
                self.carry_out_leave(frame, action);
            }
            _ => self.pending_leave = None,
        }
    }

    /// Development hook (`GAMETABLE_GAMEDEF_TAB=<tab label>[,select][,suggest][,placement|deck]
    /// [,table]`): opens a tab (`boards`, or the old `playmats`, for Game Boards); `select` selects
    /// the first card on the Cards tab and the first board on the Game Boards tab, `suggest` opens
    /// its Suggest Title dialog, `shrinkart` opens Shrink Card Art, `towebp` Convert to WebP (`start` clicks Convert), `addset` opens the Sets tab's import options
    /// for the folder in `GAMETABLE_SET_FOLDER` (`importall` ticks both options and adds it), `savetozip`
    /// clicks Save to Zip, `placement`/`deck` pick the Scenarios tab's sub-view, and `table`
    /// switches the Game Boards tab to its Table Preview.
    pub fn apply_development_setup(&mut self, steps: &str) {
        for step in steps.split(',').map(str::trim) {
            if let Some(page) = Page::from_hook_name(step) {
                self.page = page;
            }
            match step {
                "select" => {
                    self.cards_tab.select_first(&self.model);
                    self.game_board_tab.select_first(&self.model);
                }
                "cardzone" => self.zones_tab.select_card_zone_for_development(&self.model),
                "import" => {
                    if let Ok(path) = std::env::var("GAMETABLE_IMPORT_FILE") {
                        self.import_wizard = Some(ImportWizard::for_development(&path, &self.model.folder_path));
                    }
                }
                "importreview" => {
                    if let Some(wizard) = &mut self.import_wizard {
                        wizard.go_to_review_for_development(&self.model);
                    }
                }
                "extratab" => self.cards_tab.show_extra_data_tab_for_development(),
                "suggest" => self.cards_tab.open_suggest_title_for_development(),
                "shrinkart" => self.cards_tab.open_shrink_card_art_for_development(&self.model),
                "towebp" => self.cards_tab.open_convert_to_webp_for_development(&self.model),
                "jump" => self.open_jump_palette(),
                "startshrink" => self.cards_tab.start_shrink_card_art_for_development(),
                "start" => self.cards_tab.start_convert_to_webp_for_development(),
                "addset" => {
                    if let Ok(folder) = std::env::var("GAMETABLE_SET_FOLDER") {
                        self.sets_tab.open_import_options_for_development(folder);
                    }
                }
                "findfields" => {
                    self.fields_tab.get_or_insert_with(FieldsTab::default).open_suggestion_for_development(&self.model)
                }
                "applyfields" => self
                    .fields_tab
                    .get_or_insert_with(FieldsTab::default)
                    .apply_suggestion_for_development(&mut self.model),
                "addimages" => {
                    if let Ok(folder) = std::env::var("GAMETABLE_SET_FOLDER") {
                        self.sets_tab.open_images_import_for_development(&self.model, folder);
                    }
                }
                "importall" => self.sets_tab.add_set_with_every_option_for_development(&self.model),
                "savetozip" => self.save_to_zip = Some(SaveToZipFlow::open(&self.model.folder_path)),
                "table" => self.game_board_tab.show_table_preview_for_development(),
                "dicelist" => self
                    .custom_dice_tab
                    .get_or_insert_with(CustomDiceTab::default)
                    .show_dice_for_development(&self.model),
                "placement" | "deck" => {
                    self.scenario_tab.get_or_insert_with(ScenarioTab::new).set_view_for_development(step)
                }
                _ => {}
            }
        }
    }

    /// `Editor:load`: switches to another game (keeping the tab).
    fn load(&mut self, game: GameDefinition) {
        let (page, rail_collapsed) = (self.page, self.rail_collapsed);
        *self = GameDefinitionEditor { page, rail_collapsed, ..GameDefinitionEditor::new(game) };
    }

    /// Whether the game has switched on the feature behind an optional page. Pages for features
    /// that are off stay in the rail (dimmed) so they can be found and turned on.
    fn page_is_on(&self, page: Page) -> bool {
        match page {
            Page::Tokens => self.model.game.uses_tokens,
            Page::CustomDice => self.model.game.uses_custom_dice,
            Page::Scenarios => self.model.game.has_scenarios,
            _ => true,
        }
    }

    /// Every problem known, the data ones and any missing image files.
    fn problem_count(&self) -> usize {
        self.problems.len() + self.download_problems.len() + self.image_problems.as_ref().map_or(0, Vec::len)
    }

    /// The rail's groups, each page with its item count where it has one.
    fn rail_groups(&self) -> Vec<RailGroup<'static>> {
        let game = &self.model.game;
        let entry = |page: Page, icon: &'static str, label: &'static str, count: Option<usize>| {
            let badge = if !self.page_is_on(page) { Some(RailBadge::Text("Off")) } else { count.map(RailBadge::Count) };
            RailEntry { id: page.id(), icon, label, badge, dimmed: !self.page_is_on(page) }
        };
        vec![
            RailGroup {
                title: "Game",
                entries: vec![
                    entry(Page::Overview, "settings", "Overview", None),
                    entry(Page::Colors, "palette", "Colors", Some(game.game_colors.len())),
                    entry(Page::CardBacks, "flip_to_back", "Card Backs", Some(game.card_backs.len())),
                    entry(Page::Tags, "label", "Tags", Some(game.tag_groups.len())),
                ],
            },
            RailGroup {
                title: "Table",
                entries: vec![
                    entry(Page::Boards, "dashboard", "Boards", Some(game.game_boards.len())),
                    entry(Page::Zones, "widgets", "Zones", Some(game.zones.len())),
                ],
            },
            RailGroup {
                title: "Cards",
                entries: vec![
                    entry(Page::Sets, "library_books", "Sets", Some(game.sets.len())),
                    entry(Page::Cards, "style", "Cards", Some(game.cards().len())),
                    entry(Page::Fields, "edit", "Fields", Some(game.field_schema.len())),
                ],
            },
            RailGroup {
                title: "Extras",
                entries: vec![
                    entry(Page::Tokens, "toll", "Tokens", Some(game.tokens.len())),
                    entry(Page::CustomDice, "casino", "Custom Dice", Some(game.custom_dice.len())),
                    entry(Page::Scenarios, "map", "Scenarios", Some(game.scenarios.len())),
                ],
            },
            RailGroup {
                title: "Check",
                entries: vec![RailEntry {
                    id: Page::Problems.id(),
                    icon: "warning_amber",
                    label: "Problems",
                    badge: (self.problem_count() > 0).then(|| RailBadge::Problems(self.problem_count())),
                    dimmed: false,
                }],
            },
        ]
    }

    /// `Editor:save()`: warns first when cards without a set would be dropped.
    fn save(&mut self, frame: &mut Frame) {
        let lost = cards_outside_sets(&self.model.game);
        if lost.is_empty() {
            self.write(frame);
            return;
        }
        let names: Vec<String> = lost.iter().take(5).map(|card| format!("\"{}\"", card.card_title)).collect();
        let more = if lost.len() > 5 { format!(" and {} more", lost.len() - 5) } else { String::new() };
        let plural = if lost.len() == 1 { "card isn't" } else { "cards aren't" };
        self.save_warning = Some(format!(
            "{} {plural} in any set ({}{more}). This game uses sets, so cards outside one are not saved and will be \
             lost. Assign them a set on the Cards tab to keep them.",
            lost.len(),
            names.join(", ")
        ));
    }

    /// Card View "Convert to WebP": once its files are written, points the cards (here and in the
    /// saved copy) at them, saves that change alone and deletes the originals.
    fn apply_finished_webp_conversion(&mut self, frame: &mut Frame) {
        let Some(converted) = self.cards_tab.take_webp_conversion_to_apply() else { return };
        let folder_path = self.model.folder_path.clone();
        let applied = apply_webp_conversion(&mut self.model.game, &mut self.saved_game, &folder_path, &converted);
        for original in &converted.originals {
            frame.images.invalidate(original);
        }
        // The files were rewritten and the game saved, so earlier steps no longer match the disk.
        self.history.reset(self.model.game.clone());
        self.cards_tab.finish_webp_conversion(converted, applied);
    }

    fn write(&mut self, frame: &mut Frame) {
        let result = write_game(&self.model.folder_path, &self.model.game);
        clear_existence_cache();
        match result {
            Ok(report) => {
                self.saved_game = self.model.game.clone();
                self.save_count += 1;
                self.unsaved_checked_at = f64::NEG_INFINITY;
                self.draft_dirty = false;
                autosave::delete_draft(frame.paths.save_folder(), &self.model.folder_path);
                let message = if report.converted_from_format_1 {
                    format!(
                        "Saved to {}. This game now uses the newer file layout (cards in a file per set, a file per scenario); the old gamedef.json is kept as {FORMAT_1_BACKUP_FILE_NAME}.",
                        self.model.folder_path
                    )
                } else {
                    format!("Saved to {}", self.model.folder_path)
                };
                frame.ui.toast(&message, None)
            }
            Err(error) => frame.ui.toast(&format!("Could not save: {error}"), None),
        }
    }

    /// Toolbar "Save to Zip": saves any unsaved changes first, so the package holds what is on
    /// screen, then packs the game folder.
    fn save_to_zip(&mut self, frame: &mut Frame) {
        if self.has_unsaved_changes() {
            self.save(frame);
            if self.save_warning.is_some() {
                self.save_to_zip_after_saving = true;
                return;
            }
        }
        self.start_save_to_zip_if_saved();
    }

    /// Packs the folder, unless the save before it failed or was cancelled.
    fn start_save_to_zip_if_saved(&mut self) {
        if !self.has_unsaved_changes() {
            self.save_to_zip = Some(SaveToZipFlow::open(&self.model.folder_path));
        }
    }

    fn toggle_rulebook(&mut self, frame: &mut Frame) {
        self.rulebook.toggle(frame);
    }

    fn carry_out_file_action(&mut self, frame: &mut Frame, action: FileAction) {
        match action {
            FileAction::New => self.leave_or_confirm(frame, LeaveAction::NewGame),
            FileAction::Open => self.leave_or_confirm(frame, LeaveAction::OpenExisting),
            FileAction::Save => self.save(frame),
            FileAction::SaveToZip => self.save_to_zip(frame),
            FileAction::Import => {
                if self.import_download.is_some() {
                    frame.ui.toast("Wait for the image download to finish first.", None);
                } else {
                    self.import_wizard = Some(ImportWizard::new(frame, &self.model.folder_path));
                }
            }
            FileAction::Rulebook => self.toggle_rulebook(frame),
            FileAction::Shortcuts => frame.ui.alert("Keyboard Shortcuts", SHORTCUTS_TEXT),
            FileAction::Tool(Tool::DuplicateIds) => {
                self.tool_dialog = ToolDialog::duplicate_ids(frame, &self.model.game);
            }
            FileAction::Tool(Tool::MergeImages) => {
                self.tool_dialog = ToolDialog::merge_images(frame, &self.model.game);
            }
        }
    }

    /// The File menu, opened under the header's File button at `button_x`.
    fn open_file_menu(&mut self, button_x: f32, button_bottom: f32) {
        let busy = self.sets_tab.busy;
        let can_save_to_zip = !busy && self.save_to_zip.is_none() && !self.model.folder_path.is_empty();
        let items = vec![
            MenuItem::new("New Game Definition...", FileAction::New).icon("note_add").disabled(busy),
            MenuItem::new("Open Existing...", FileAction::Open).icon("folder_open").disabled(busy),
            MenuItem::divider(),
            MenuItem::new("Save    Ctrl+S", FileAction::Save).icon("save").disabled(busy),
            MenuItem::new("Save to Zip (a .gamedef file)", FileAction::SaveToZip)
                .icon("folder_zip")
                .disabled(!can_save_to_zip),
            MenuItem::new("Import Data (JSON)...", FileAction::Import).icon("upload_file").disabled(busy),
            MenuItem::new("Rulebook    Ctrl+R", FileAction::Rulebook).icon("menu_book").disabled(busy),
            MenuItem::new("Keyboard Shortcuts...", FileAction::Shortcuts).icon("keyboard"),
            MenuItem::divider(),
            MenuItem::new("Check for Duplicate Card IDs...", FileAction::Tool(Tool::DuplicateIds))
                .icon("copy_all")
                .disabled(busy),
            MenuItem::new("Merge Duplicate Card Images...", FileAction::Tool(Tool::MergeImages))
                .icon("merge_type")
                .disabled(busy),
        ];
        let menu_width = 300.0;
        let mut menu = ContextMenu::new("gde:filemenu", button_x - menu_width + 80.0, button_bottom + 4.0, items);
        menu.width = Some(menu_width);
        self.file_menu = Some(menu);
    }

    /// Ctrl+K: a filter box over every page and a few actions.
    fn open_jump_palette(&mut self) {
        let mut entries = Vec::new();
        for group in self.rail_groups() {
            for entry in group.entries {
                let detail = if self.page_is_on_id(entry.id) {
                    group.title.to_string()
                } else {
                    format!("{} (off)", group.title)
                };
                entries.push(PickerEntry::new(format!("page:{}", entry.id), entry.label).detail(detail));
            }
        }
        self.add_item_entries(&mut entries);
        let actions = [
            ("action:import", "Import Data (JSON)..."),
            ("action:save", "Save"),
            ("action:undo", "Undo"),
            ("action:redo", "Redo"),
            ("action:rail", "Collapse or expand the menu"),
            ("action:rulebook", "Rulebook"),
        ];
        for (key, label) in actions {
            entries.push(PickerEntry::new(key, label).detail("Action"));
        }
        self.jump_palette = Some(ListPickerDialog::new("gde:jump", "Jump to...", "Nothing to jump to.", entries));
    }

    /// The game's own things, so Ctrl+K can take you to a particular zone, set, card and so on.
    /// Keys are `item:<page id>:<kind>:<index>`.
    fn add_item_entries(&self, entries: &mut Vec<PickerEntry>) {
        let game = &self.model.game;
        let mut add = |page: Page, kind: &str, index: usize, label: &str, detail: String| {
            let label = if label.is_empty() { "(unnamed)".to_string() } else { label.to_string() };
            entries.push(PickerEntry::new(format!("item:{}:{kind}:{index}", page.id()), label).detail(detail));
        };
        for (index, group) in game.tag_groups.iter().enumerate() {
            add(Page::Tags, "group", index, &group.name, "Tag group".to_string());
        }
        for (index, board) in game.game_boards.iter().enumerate() {
            add(Page::Boards, "board", index, &board.image_path, "Board".to_string());
        }
        for (index, zone) in game.zones.iter().enumerate() {
            add(Page::Zones, "zone", index, &zone.name, "Zone".to_string());
        }
        for (index, set) in game.sets.iter().enumerate() {
            add(Page::Sets, "set", index, &set.name, "Set".to_string());
        }
        for (index, card) in game.cards().iter().enumerate() {
            let set = card.set_id.as_deref().unwrap_or("no set");
            add(Page::Cards, "card", index, &card.card_title, format!("Card, {set}"));
        }
        for (index, field) in game.field_schema.iter().enumerate() {
            add(Page::Fields, "field", index, &field.label, "Field".to_string());
        }
        if game.uses_tokens {
            for (index, token) in game.tokens.iter().enumerate() {
                add(Page::Tokens, "token", index, token.display_name(), "Token".to_string());
            }
        }
        if game.uses_custom_dice {
            for (index, glyph) in game.custom_glyphs.iter().enumerate() {
                add(Page::CustomDice, "glyph", index, &glyph.name, "Glyph".to_string());
            }
            for (index, die) in game.custom_dice.iter().enumerate() {
                add(Page::CustomDice, "die", index, &die.name, "Die".to_string());
            }
        }
        if game.has_scenarios {
            for (index, scenario) in game.scenarios.iter().enumerate() {
                add(Page::Scenarios, "scenario", index, &scenario.name, "Scenario".to_string());
            }
        }
    }

    /// Goes to the item a jump entry names.
    fn jump_to_item(&mut self, frame: &mut Frame, key: &str) {
        let mut parts = key.splitn(4, ':').skip(1);
        let (Some(page_id), Some(kind), Some(index)) =
            (parts.next(), parts.next(), parts.next().and_then(|index| index.parse::<usize>().ok()))
        else {
            return;
        };
        let Some(page) = Page::from_id(page_id) else { return };
        self.page = page;
        frame.ui.blur();
        let model = &self.model;
        match kind {
            "group" => self.settings_tab.select_group(model, index),
            "board" => self.game_board_tab.select_index(model, index),
            "zone" => self.zones_tab.select_index(model, index),
            "set" => self.sets_tab.select_index(model, index),
            "card" => self.cards_tab.select_index(model, index),
            "field" => self.fields_tab.get_or_insert_with(FieldsTab::default).select_index(model, index),
            "token" => self.tokens_tab.get_or_insert_with(TokensTab::default).select_index(model, index),
            "glyph" => self.custom_dice_tab.get_or_insert_with(CustomDiceTab::default).select_index(model, true, index),
            "die" => self.custom_dice_tab.get_or_insert_with(CustomDiceTab::default).select_index(model, false, index),
            "scenario" => self.scenario_tab.get_or_insert_with(ScenarioTab::new).select_index(model, index),
            _ => {}
        }
    }

    fn page_is_on_id(&self, id: &str) -> bool {
        Page::from_id(id).is_none_or(|page| self.page_is_on(page))
    }

    fn show_jump_palette(&mut self, frame: &mut Frame) {
        let Some(palette) = &mut self.jump_palette else { return };
        match palette.show(frame) {
            PickerResponse::Open => return,
            PickerResponse::Cancelled => {}
            PickerResponse::Picked(key) => match key.as_str() {
                "action:save" => self.save(frame),
                "action:undo" => self.undo(frame),
                "action:redo" => self.redo(frame),
                "action:rail" => {
                    let collapsed = self.rail_collapsed.unwrap_or(frame.ui.screen_size().0 < RAIL_AUTO_COLLAPSE_WIDTH);
                    self.rail_collapsed = Some(!collapsed);
                }
                "action:rulebook" => self.toggle_rulebook(frame),
                "action:import" => self.carry_out_file_action(frame, FileAction::Import),
                other if other.starts_with("item:") => self.jump_to_item(frame, other),
                other => {
                    if let Some(page) = other.strip_prefix("page:").and_then(Page::from_id) {
                        self.page = page;
                        frame.ui.blur();
                    }
                }
            },
        }
        self.jump_palette = None;
    }

    /// Re-compares the game with the saved one at most four times a second (and at once after a
    /// save or an edit that has just settled).
    fn refresh_unsaved_for_display(&mut self, frame: &mut Frame) {
        let now = frame.ui.time();
        if now - self.unsaved_checked_at >= 0.25 || self.draft_dirty {
            self.unsaved_for_display = self.has_unsaved_changes();
            self.unsaved_checked_at = now;
        }
    }

    /// The settings key holding this game's remembered page and rail choice.
    fn view_key(&self) -> Option<String> {
        (!self.model.folder_path.is_empty()).then(|| format!("gde_view:{}", self.model.folder_path))
    }

    fn view_text(&self) -> String {
        let rail = match self.rail_collapsed {
            None => "auto",
            Some(true) => "collapsed",
            Some(false) => "expanded",
        };
        format!("{};{rail}", self.page.id())
    }

    /// Opens on the page the game was last left on, with the rail as the user left it. Skipped
    /// when a development hook has chosen the page.
    fn restore_remembered_view(&mut self, frame: &mut Frame) {
        if std::mem::replace(&mut self.view_restored, true) {
            return;
        }
        let Some(key) = self.view_key() else { return };
        if std::env::var_os("GAMETABLE_GAMEDEF_TAB").is_some() {
            return;
        }
        let Some(text) = frame.settings.text(&key).map(str::to_string) else { return };
        let (page_id, rail) = text.split_once(';').unwrap_or((text.as_str(), "auto"));
        if let Some(page) = Page::from_id(page_id) {
            self.page = page;
        }
        self.rail_collapsed = match rail {
            "collapsed" => Some(true),
            "expanded" => Some(false),
            _ => None,
        };
        self.remembered_view = self.view_text();
    }

    /// On opening a game: a draft from a session that stopped unexpectedly is offered for restore
    /// (one identical to the game as saved is just removed).
    fn check_for_draft(&mut self, frame: &mut Frame) {
        if std::mem::replace(&mut self.draft_checked, true) || self.model.folder_path.is_empty() {
            return;
        }
        let save_folder = frame.paths.save_folder().to_path_buf();
        match autosave::read_draft(&save_folder, &self.model.folder_path) {
            Some(draft) if draft.game != self.model.game => self.recovery = Some(draft),
            Some(_) => autosave::delete_draft(&save_folder, &self.model.folder_path),
            None => {}
        }
    }

    fn show_recovery_prompt(&mut self, frame: &mut Frame) {
        let Some(draft) = &self.recovery else { return };
        let message = format!(
            "The editor stopped before this game's changes were saved. Restore the unsaved changes from {}?",
            autosave::age_text(draft.age)
        );
        let actions = [DialogAction::text("Discard"), DialogAction::filled("Restore")];
        let spec = DialogSpec {
            title: Some("Recover Unsaved Changes"),
            message: Some(&message),
            width: 460.0,
            actions: &actions,
            dismissible: false,
            ..DialogSpec::default()
        };
        match frame.dialog("gde:recover", &spec, |_, _, _, _| 0.0) {
            DialogResponse::Open | DialogResponse::Enter | DialogResponse::Dismissed => {}
            DialogResponse::Action(1) => {
                if let Some(draft) = self.recovery.take() {
                    self.model.game = draft.game;
                    self.model.card_keys.sync(self.model.game.cards().len());
                    self.problems = find_problems(&self.model.game);
                    self.draft_dirty = true;
                    frame.ui.toast("Restored the unsaved changes. Save to keep them.", None);
                }
            }
            DialogResponse::Action(_) => {
                self.recovery = None;
                autosave::delete_draft(frame.paths.save_folder(), &self.model.folder_path);
            }
        }
    }

    /// Keeps a draft of unsaved edits in the save folder, at most every few seconds.
    fn autosave_draft(&mut self, frame: &mut Frame) {
        const MINIMUM_SECONDS_BETWEEN_WRITES: u64 = 3;
        if !self.draft_dirty || self.recovery.is_some() || self.model.folder_path.is_empty() {
            return;
        }
        let waited_long_enough =
            self.last_draft_write.is_none_or(|written| written.elapsed().as_secs() >= MINIMUM_SECONDS_BETWEEN_WRITES);
        if !waited_long_enough {
            return;
        }
        self.draft_dirty = false;
        self.last_draft_write = Some(std::time::Instant::now());
        let save_folder = frame.paths.save_folder().to_path_buf();
        if self.has_unsaved_changes() {
            let _ = autosave::write_draft(&save_folder, &self.model.folder_path, &self.model.game);
        } else {
            autosave::delete_draft(&save_folder, &self.model.folder_path);
        }
    }

    /// Writes the page and rail choice to the app settings when they have changed.
    fn remember_view(&mut self, frame: &mut Frame) {
        let Some(key) = self.view_key() else { return };
        let text = self.view_text();
        if text != self.remembered_view {
            frame.settings.set(&key, text.clone());
            self.remembered_view = text;
        }
    }

    /// Steps back one change, carrying the editor's view of the game along with it.
    fn undo(&mut self, frame: &mut Frame) {
        if let Some(previous) = self.history.undo(&self.model.game) {
            self.model.game = previous;
            self.model.card_keys.sync(self.model.game.cards().len());
            self.problems = find_problems(&self.model.game);
            frame.ui.blur();
        }
    }

    fn redo(&mut self, frame: &mut Frame) {
        if let Some(next) = self.history.redo() {
            self.model.game = next;
            self.model.card_keys.sync(self.model.game.cards().len());
            self.problems = find_problems(&self.model.game);
            frame.ui.blur();
        }
    }

    /// Records the game as an Undo step once the user has finished an edit: no text field is
    /// being typed in and no mouse button is held, so a title typed or a slider dragged is one
    /// step.
    fn commit_finished_edit(&mut self, frame: &mut Frame) {
        let in_the_middle_of_an_edit = frame.ui.focus.is_some() || frame.ui.active.is_some() || frame.ui.mouse_down(1);
        if in_the_middle_of_an_edit || !self.history.has_uncommitted_changes(&self.model.game) {
            return;
        }
        // An id renamed in this edit: whatever referred to the old id follows it.
        let report = update_references_to_renamed_ids(self.history.committed(), &mut self.model.game);
        if !report.is_empty() {
            frame.ui.toast(&report.message(), None);
        }
        if self.history.commit(&self.model.game, "Edit") {
            self.problems = find_problems(&self.model.game);
            self.draft_dirty = true;
        }
    }

    /// The header: the game's name with an unsaved-changes dot, Undo, Redo, File and Save.
    /// Returns what was clicked.
    fn draw_header(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32) -> Option<HeaderAction> {
        let palette = frame.palette();
        let busy = self.sets_tab.busy;
        let height = EDITOR_TOOLBAR_HEIGHT;
        frame.fill_rect(x, y, width, height, 0.0, palette.surface);
        frame.fill_rect(x, y + height, width, 1.0, 0.0, with_alpha(palette.shadow, 0.12));
        let mut clicked = None;
        let button_y = y + (height - 40.0) / 2.0;

        // Right to left: Save, File, Redo, Undo.
        let mut right = x + width - 12.0;
        let save_options = ButtonOptions::default().icon("save").id("gde:save").disabled(busy);
        let save_width = frame.button_width("Save", &save_options);
        right -= save_width;
        if frame.button("Save", right, button_y, Some(save_width), None, &save_options) {
            clicked = Some(HeaderAction::Save);
        }
        let file_options = ButtonOptions::text().id("gde:file").icon("more_horiz");
        let file_width = frame.button_width("File", &file_options);
        right -= 8.0 + file_width;
        if frame.button("File", right, button_y, Some(file_width), None, &file_options) {
            clicked = Some(HeaderAction::OpenFileMenu { button_x: right, button_bottom: button_y + 40.0 });
        }
        let redo_tooltip = match self.history.redo_description() {
            Some(description) => format!("Redo: {description} (Ctrl+Y)"),
            None => "Redo (Ctrl+Y)".to_string(),
        };
        let undo_tooltip = match self.history.undo_description() {
            Some(description) => format!("Undo: {description} (Ctrl+Z)"),
            None => "Undo (Ctrl+Z)".to_string(),
        };
        right -= 8.0 + 40.0;
        let redo_options = IconButtonOptions::tooltip(&redo_tooltip).id("gde:redo").disabled(!self.history.can_redo());
        if frame.icon_button("redo", right, button_y, &redo_options) {
            clicked = Some(HeaderAction::Redo);
        }
        right -= 40.0;
        let undo_options = IconButtonOptions::tooltip(&undo_tooltip).id("gde:undo").disabled(!self.history.can_undo());
        if frame.icon_button("undo", right, button_y, &undo_options) {
            clicked = Some(HeaderAction::Undo);
        }

        // The title, the unsaved dot, and how edits reach a packaged game.
        let name = &self.model.game.name;
        let title = if name.is_empty() { "Game Definition Editor" } else { name.as_str() };
        let title_x = x + 16.0;
        let available = (right - 16.0 - title_x).max(0.0);
        let title_width = frame.text_width(title, 16.0, Weight::Medium).min(available * 0.6);
        let title_options = TextOptions::new().size(16.0).medium().middle_of(height).width(title_width).ellipsis();
        frame.text(title, title_x, y, title_options);
        let mut next_x = title_x + title_width + 10.0;
        if self.unsaved_for_display {
            frame.dot(next_x + 4.0, y + height / 2.0, 4.0, palette.primary);
            next_x += 18.0;
        }
        if !self.model.folder_path.is_empty() {
            let package_path = game_package_path(&self.model.folder_path);
            let zip_is_current = self.zip_current_at == Some(self.save_count) && !self.unsaved_for_display;
            if std::path::Path::new(&package_path).is_file() && !zip_is_current {
                let note = format!("Plays from {}. Save to Zip to update it.", base_name(&package_path));
                let options = TextOptions::new()
                    .size(12.0)
                    .color(palette.on_surface_variant)
                    .middle_of(height)
                    .width((right - 16.0 - next_x).max(0.0))
                    .ellipsis();
                frame.text(&note, next_x, y, options);
            }
        }
        clicked
    }

    fn page_for_problem(target: ProblemPage) -> Page {
        match target {
            ProblemPage::Zones => Page::Zones,
            ProblemPage::Boards => Page::Boards,
            ProblemPage::Scenarios => Page::Scenarios,
            ProblemPage::CustomDice => Page::CustomDice,
            ProblemPage::Cards => Page::Cards,
            ProblemPage::Fields => Page::Fields,
            ProblemPage::Sets => Page::Sets,
            ProblemPage::Tags => Page::Tags,
            ProblemPage::Tokens => Page::Tokens,
            ProblemPage::CardBacks => Page::CardBacks,
        }
    }

    /// The Problems page: each problem with a button to the page that can fix it. Returns the page
    /// to go to when a button is clicked.
    fn draw_problems_page(
        &mut self,
        frame: &mut Frame,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> Option<ProblemPage> {
        let palette = frame.palette();
        let scroll_id = "gde:problems";
        let offset = frame.begin_scroll(scroll_id, x, y, width, height);
        let content_width = (width - 2.0 * common::PAD).min(900.0);
        let content_x = x + common::PAD;
        let mut row_y = y + common::PAD - offset;
        frame.text("Problems", content_x, row_y, TextOptions::new().size(18.0).medium());
        row_y += 28.0;
        let intro = "Things that will misbehave in play. Each one has a button to the page where it can be fixed.";
        frame.text(intro, content_x, row_y, TextOptions::new().width(content_width).color(palette.on_surface_variant));
        row_y += 36.0;
        let check_options = ButtonOptions::variant(ButtonVariant::Tonal).icon("image").id("gde:checkimages");
        let check_label = if self.image_problems.is_some() { "Check image files again" } else { "Check image files" };
        let check_width = frame.button_width(check_label, &check_options);
        if frame.button(check_label, content_x, row_y, Some(check_width), Some(40.0), &check_options) {
            let folder = self.model.folder_path.clone();
            let found =
                find_missing_image_files(&folder, &self.model.game, |path| std::path::Path::new(path).is_file());
            let message = if found.is_empty() {
                "Every image file is in the game folder."
            } else {
                "Some image files are missing."
            };
            frame.ui.toast(message, None);
            self.image_problems = Some(found);
            // The files were looked for just now: what an import could not fetch is among what is missing.
            self.download_problems.clear();
        }
        let note = "Looks for the card, card back, board, token and glyph images in the game folder.";
        let note_options = TextOptions::new().size(12.0).middle_of(40.0).color(palette.on_surface_variant);
        frame.text(note, content_x + check_width + 12.0, row_y, note_options);
        row_y += 40.0 + common::GAP;
        let mut go_to = None;
        if self.problem_count() == 0 {
            frame.icon("check", content_x, row_y, 24.0, palette.primary);
            frame.text("No problems found.", content_x + 32.0, row_y, TextOptions::new().middle_of(24.0));
            row_y += 40.0;
        }
        let mut problems = self.problems.clone();
        problems.extend(self.download_problems.clone());
        problems.extend(self.image_problems.clone().unwrap_or_default());
        for (index, problem) in problems.iter().enumerate() {
            let button_label = problem.page.label();
            let button_id = format!("gde:problem:{index}");
            let button_options = ButtonOptions::variant(ButtonVariant::Outlined).id(&button_id);
            let button_width = frame.button_width(button_label, &button_options);
            let text_width = content_width - button_width - 48.0;
            let text_height = frame.text_height(&problem.message, text_width, 14.0, Weight::Regular);
            let row_height = text_height.max(36.0) + 20.0;
            let color =
                if problem.severity == Severity::Error { palette.error } else { crate::ui::theme::fixed::ORANGE };
            frame.dot(content_x + 6.0, row_y + row_height / 2.0, 5.0, color);
            frame.text(&problem.message, content_x + 24.0, row_y + 10.0, TextOptions::new().width(text_width));
            let button_y = row_y + (row_height - 36.0) / 2.0;
            if frame.button(
                button_label,
                content_x + content_width - button_width,
                button_y,
                Some(button_width),
                Some(36.0),
                &button_options,
            ) {
                go_to = Some(problem.page);
            }
            frame.fill_rect(content_x, row_y + row_height - 1.0, content_width, 1.0, 0.0, palette.outline_variant);
            row_y += row_height;
        }
        frame.end_scroll(scroll_id, row_y + common::PAD + offset - y, &crate::ui::widgets::ScrollbarStyle::default());
        go_to
    }

    /// The page for a feature that is switched off: what it is for, and a button to turn it on.
    fn draw_feature_off(&mut self, frame: &mut Frame, page: Page, x: f32, y: f32, width: f32, height: f32) {
        let palette = frame.palette();
        let (title, description, button_label) = match page {
            Page::Tokens => (
                "Tokens are off for this game",
                "Tokens are images players draw from token bags and place on the table.",
                "Turn on Tokens",
            ),
            Page::CustomDice => (
                "Custom dice are off for this game",
                "Custom dice have faces made of your own glyphs, and can be added to cards.",
                "Turn on Custom Dice",
            ),
            _ => (
                "Scenarios are off for this game",
                "Scenarios are ready-made table setups with their own zones, cards and tokens.",
                "Turn on Scenarios",
            ),
        };
        let (column_x, column_width) = common::column(x, width);
        let mut row_y = y + (height / 3.0).floor();
        frame.text(title, column_x, row_y, TextOptions::new().size(20.0).medium().width(column_width).centered());
        row_y += 36.0;
        let description_options = TextOptions::new().width(column_width).centered().color(palette.on_surface_variant);
        frame.text(description, column_x, row_y, description_options);
        row_y += frame.text_height(description, column_width, 14.0, Weight::Regular) + 20.0;
        let options = ButtonOptions::default().id("gde:turnon");
        let button_width = frame.button_width(button_label, &options);
        if frame.button(
            button_label,
            column_x + (column_width - button_width) / 2.0,
            row_y,
            Some(button_width),
            None,
            &options,
        ) {
            match page {
                Page::Tokens => self.model.game.uses_tokens = true,
                Page::CustomDice => self.model.game.uses_custom_dice = true,
                _ => self.model.game.has_scenarios = true,
            }
        }
    }

    /// The import wizard; when it finishes, the plan is applied to the game (one undoable step) and the
    /// image downloads it asked for start.
    fn show_import_wizard(&mut self, frame: &mut Frame) {
        let Some(wizard) = &mut self.import_wizard else { return };
        match wizard.show(frame, &self.model) {
            WizardResponse::Open => {}
            WizardResponse::Cancelled => self.import_wizard = None,
            WizardResponse::Finished(request) => {
                self.import_wizard = None;
                request.plan.apply(&mut self.model.game);
                let mut message = format!("Imported: {}.", request.summary);
                if !request.downloads.is_empty() {
                    message.push_str(&format!(" Downloading {} images...", request.downloads.len()));
                    self.download_problems.clear();
                    self.import_download = Some(CardArtJob::start(request.downloads, "import-images", fetch_image));
                }
                frame.ui.toast(&format!("{message} Undo with Ctrl+Z."), None);
            }
        }
    }

    /// The tray for the image downloads, and what to tell the designer when they are done.
    fn show_import_download_progress(&mut self, frame: &mut Frame) {
        mark_file_job(frame, "import", self.import_download.is_some());
        let Some(job) = &mut self.import_download else { return };
        if !job.poll() {
            job.show_progress(frame, TraySlot::ImportImages, "Downloading card images");
            return;
        }
        let results = job.take_results();
        let stopped_early = job.stopped_early();
        self.import_download = None;
        let downloaded =
            results.iter().filter(|(_, outcome)| matches!(outcome, DownloadOutcome::Downloaded { .. })).count();
        let failures: Vec<&(DownloadItem, DownloadOutcome)> =
            results.iter().filter(|(_, outcome)| matches!(outcome, DownloadOutcome::Failed(_))).collect();
        for (item, outcome) in &results {
            if matches!(outcome, DownloadOutcome::Downloaded { .. }) {
                frame.images.invalidate(&item.destination.to_string_lossy());
            }
        }
        clear_existence_cache();
        let mut message = format!("Downloaded {downloaded} image{}.", if downloaded == 1 { "" } else { "s" });
        if !failures.is_empty() {
            let (item, outcome) = failures[0];
            let reason = if let DownloadOutcome::Failed(reason) = outcome { reason.as_str() } else { "" };
            message.push_str(&format!(
                " {} failed (first: {} - {reason}); they show on the Problems page.",
                failures.len(),
                item.url
            ));
        }
        if let Some((done, total)) = stopped_early {
            message.push_str(&format!(" Stopped after {done} of {total}; run the import again to fetch the rest."));
        }
        let failed: Vec<DownloadFailure> = failures
            .iter()
            .map(|(item, outcome)| {
                let file_name =
                    item.destination.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                let reason = if let DownloadOutcome::Failed(reason) = outcome { reason.clone() } else { String::new() };
                (file_name, item.url.clone(), reason)
            })
            .collect();
        self.download_problems = download_failure_problems(&failed);
        self.image_problems = None;
        frame.ui.toast(&message, Some(10.0));
    }

    /// The dialog offered when a game is opened that has extra data on its cards but declares no fields:
    /// "Declare Fields" adds them (one undo step); "Not now" is remembered for this game.
    fn show_fields_prompt(&mut self, frame: &mut Frame) {
        let setting_key = format!("gde_fields_prompt:{}", self.model.folder_path);
        match &self.fields_prompt {
            FieldsPrompt::Done => {}
            FieldsPrompt::NotChecked => {
                self.fields_prompt = FieldsPrompt::Done;
                let skipped = self.model.folder_path.is_empty()
                    || std::env::var_os("GAMETABLE_GAMEDEF_TAB").is_some()
                    || frame.settings.text(&setting_key) == Some("dismissed");
                if skipped {
                    return;
                }
                if let Some(message) = FieldsTab::first_open_message(&self.model) {
                    self.fields_prompt = FieldsPrompt::Asking(message);
                }
            }
            FieldsPrompt::Asking(message) => {
                let actions = [
                    DialogAction::text("Don't ask again"),
                    DialogAction::text("Not now"),
                    DialogAction::filled("Declare Fields"),
                ];
                let spec = DialogSpec {
                    title: Some("Declare this game's card fields?"),
                    message: Some(message),
                    width: 460.0,
                    actions: &actions,
                    ..DialogSpec::default()
                };
                match frame.dialog("gde:fieldsprompt", &spec, |_, _, _, _| 0.0) {
                    DialogResponse::Open | DialogResponse::Enter => {}
                    DialogResponse::Action(0) => {
                        frame.settings.set(&setting_key, "dismissed");
                        self.fields_prompt = FieldsPrompt::Done;
                    }
                    DialogResponse::Action(2) => {
                        self.fields_prompt = FieldsPrompt::Done;
                        let tab = self.fields_tab.get_or_insert_with(FieldsTab::default);
                        if let Some(done) = tab.apply_found_fields(&mut self.model) {
                            frame.ui.toast(&format!("{done} Undo with Ctrl+Z."), None);
                        }
                    }
                    // Not now (or closed): ask again the next time the game is opened.
                    _ => self.fields_prompt = FieldsPrompt::Done,
                }
            }
        }
    }

    fn draw_dialogs(&mut self, frame: &mut Frame) {
        self.show_fields_prompt(frame);
        if let Some(dialog) = &mut self.new_game {
            match dialog.show(frame) {
                NewGameResponse::Open => {}
                NewGameResponse::Created(game) => {
                    self.new_game = None;
                    self.load(*game);
                }
                NewGameResponse::Cancelled => self.new_game = None,
            }
        }
        if let Some(game) = show_open_picker(frame, &mut self.open_picker) {
            self.load(game);
        }
        if let Some(menu) = &mut self.file_menu {
            match menu.show(frame) {
                MenuResponse::Open => {}
                MenuResponse::Closed => self.file_menu = None,
                MenuResponse::Selected(action) => {
                    self.file_menu = None;
                    self.carry_out_file_action(frame, action);
                }
            }
        }
        self.show_import_wizard(frame);
        if let Some(dialog) = &mut self.tool_dialog
            && !dialog.show(frame, &mut self.model.game, &mut self.model.card_keys)
        {
            self.tool_dialog = None;
        }
        if let Some(message) = self.save_warning.clone() {
            let actions = [DialogAction::text("Cancel"), DialogAction::new("Save Anyway", ButtonVariant::Danger)];
            let spec = DialogSpec {
                title: Some("Cards Without a Set"),
                message: Some(&message),
                width: 480.0,
                actions: &actions,
                ..DialogSpec::default()
            };
            match frame.dialog("savewarning", &spec, |_, _, _, _| 0.0) {
                DialogResponse::Open | DialogResponse::Enter => {}
                DialogResponse::Action(1) => {
                    self.save_warning = None;
                    self.write(frame);
                }
                _ => self.save_warning = None,
            }
        }
        if self.save_to_zip_after_saving && self.save_warning.is_none() {
            self.save_to_zip_after_saving = false;
            self.start_save_to_zip_if_saved();
        }
        if let Some(flow) = &mut self.save_to_zip
            && !flow.show(frame)
        {
            if flow.packed() {
                self.zip_current_at = Some(self.save_count);
            }
            self.save_to_zip = None;
        }
        self.draw_unsaved_changes_prompt(frame);
    }
}

impl Screen for GameDefinitionEditor {
    fn title(&self) -> String {
        "Game Definition Editor".to_string()
    }

    fn on_back(&mut self, frame: &mut Frame) {
        self.leave_or_confirm(frame, LeaveAction::Back);
    }

    /// Closing the app with unsaved changes asks first (and cancels this quit).
    fn quit(&mut self, _frame: &mut Frame) -> bool {
        if self.has_unsaved_changes() {
            self.pending_leave = Some(LeaveAction::Quit);
            return true;
        }
        false
    }

    fn update(&mut self, frame: &mut Frame, _dt: f32) {
        self.model.card_keys.sync(self.model.game.cards().len());
        self.sets_tab.update(frame, &mut self.model);
    }

    fn key_pressed(&mut self, frame: &mut Frame, key: &'static str, is_repeat: bool) {
        if self.rulebook.is_open() {
            if key == "r" && frame.keyboard.ctrl() && !is_repeat {
                self.toggle_rulebook(frame);
            }
            return;
        }
        if key == "r" && frame.keyboard.ctrl() && !is_repeat {
            self.toggle_rulebook(frame);
            return;
        }
        if frame.keyboard.ctrl() {
            match key {
                "s" => {
                    if !is_repeat {
                        self.save(frame);
                    }
                    return;
                }
                "z" if frame.keyboard.shift() => {
                    self.redo(frame);
                    return;
                }
                "z" => {
                    self.undo(frame);
                    return;
                }
                "y" => {
                    self.redo(frame);
                    return;
                }
                "k" => {
                    if !is_repeat {
                        self.open_jump_palette();
                    }
                    return;
                }
                _ => {}
            }
        }
        match self.page {
            Page::Cards => {
                self.cards_tab.key_pressed(frame, &self.model, key);
            }
            Page::Scenarios => {
                if let Some(tab) = &mut self.scenario_tab {
                    tab.key_pressed(frame, &mut self.model, key);
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        self.model.card_keys.sync(self.model.game.cards().len());
        self.restore_remembered_view(frame);
        self.refresh_unsaved_for_display(frame);
        let header_action = self.draw_header(frame, x, y, width);
        let body_y = y + EDITOR_TOOLBAR_HEIGHT + 1.0;
        let body_height = y + height - body_y;

        // The rail follows the window width until the user chooses.
        let collapsed = self.rail_collapsed.unwrap_or(width < RAIL_AUTO_COLLAPSE_WIDTH);
        let groups = self.rail_groups();
        let rail = frame.nav_rail("gde:rail", x, body_y, body_height, &groups, self.page.id(), collapsed);
        if rail.toggled {
            self.rail_collapsed = Some(!collapsed);
        }
        if let Some(id) = rail.clicked
            && let Some(page) = Page::from_id(&id)
            && page != self.page
        {
            self.page = page;
            frame.ui.blur();
        }

        let page_x = x + rail_width(collapsed);
        let page_width = width - rail_width(collapsed);
        frame.ui.push_clip(page_x, body_y, page_width, body_height);
        if self.page_is_on(self.page) {
            let model = &mut self.model;
            match self.page {
                Page::Overview | Page::Colors | Page::CardBacks | Page::Tags => {
                    let section = match self.page {
                        Page::Overview => GeneralSection::Overview,
                        Page::Colors => GeneralSection::Colors,
                        Page::CardBacks => GeneralSection::CardBacks,
                        _ => GeneralSection::Tags,
                    };
                    self.settings_tab.draw(frame, model, section, page_x, body_y, page_width, body_height)
                }
                Page::Boards => self.game_board_tab.draw(frame, model, page_x, body_y, page_width, body_height),
                Page::Zones => self.zones_tab.draw(frame, model, page_x, body_y, page_width, body_height),
                Page::Sets => self.sets_tab.draw(frame, model, page_x, body_y, page_width, body_height),
                Page::CustomDice => self.custom_dice_tab.get_or_insert_with(CustomDiceTab::default).draw(
                    frame,
                    model,
                    page_x,
                    body_y,
                    page_width,
                    body_height,
                ),
                Page::Fields => self.fields_tab.get_or_insert_with(FieldsTab::default).draw(
                    frame,
                    model,
                    page_x,
                    body_y,
                    page_width,
                    body_height,
                ),
                Page::Tokens => self.tokens_tab.get_or_insert_with(TokensTab::default).draw(
                    frame,
                    model,
                    page_x,
                    body_y,
                    page_width,
                    body_height,
                ),
                Page::Scenarios => self.scenario_tab.get_or_insert_with(ScenarioTab::new).draw(
                    frame,
                    model,
                    page_x,
                    body_y,
                    page_width,
                    body_height,
                ),
                Page::Cards => self.cards_tab.draw(frame, model, page_x, body_y, page_width, body_height),
                Page::Problems => {
                    if let Some(target) = self.draw_problems_page(frame, page_x, body_y, page_width, body_height) {
                        self.page = Self::page_for_problem(target);
                    }
                }
            }
        } else {
            self.draw_feature_off(frame, self.page, page_x, body_y, page_width, body_height);
        }
        frame.ui.pop_clip();
        if self.page != Page::Cards {
            self.cards_tab.show_flows(frame, &mut self.model);
        }
        self.sets_tab.show_progress(frame);
        self.show_import_download_progress(frame);
        self.apply_finished_webp_conversion(frame);
        if self.rulebook.is_open() {
            let close = frame.overlay(|frame| self.rulebook.draw(frame, None));
            if close {
                self.toggle_rulebook(frame);
            }
        }
        match header_action {
            Some(HeaderAction::Save) => self.save(frame),
            Some(HeaderAction::Undo) => self.undo(frame),
            Some(HeaderAction::Redo) => self.redo(frame),
            Some(HeaderAction::OpenFileMenu { button_x, button_bottom }) => {
                self.open_file_menu(button_x, button_bottom)
            }
            None => {}
        }
        self.draw_dialogs(frame);
        self.show_jump_palette(frame);
        self.remember_view(frame);
        self.check_for_draft(frame);
        self.show_recovery_prompt(frame);
        self.autosave_draft(frame);
        self.commit_finished_edit(frame);
    }
}

// ---------------------------------------------------------------------------
// Entry screen
// ---------------------------------------------------------------------------

/// Pick a game definition to edit, make a new one, or open one from anywhere.
pub struct GameDefinitionEntry {
    root: String,
    busy: bool,
    /// Frames until the scan runs (so the progress bar gets a frame first).
    pending_scan: Option<u32>,
    entries: Option<Vec<GameDefinition>>,
    error: Option<String>,
    folder_picker: Option<FilePicker>,
    move_prompt: Option<MoveLibraryPrompt>,
    new_game: Option<NewGameDialog>,
    open_picker: Option<FilePicker>,
    /// A packaged game the user picked, waiting for "Extract".
    extract_prompt: Option<GameDefinition>,
    /// Unpacking it into a folder to edit.
    extracting: Option<GameExtractJob>,
}

impl GameDefinitionEntry {
    pub fn new(frame: &Frame) -> GameDefinitionEntry {
        GameDefinitionEntry {
            root: frame.paths.games_folder(frame.settings).to_string_lossy().into_owned(),
            busy: true,
            pending_scan: Some(2),
            entries: None,
            error: None,
            folder_picker: None,
            move_prompt: None,
            new_game: None,
            open_picker: None,
            extract_prompt: None,
            extracting: None,
        }
    }

    /// The list with the Extract prompt already open for this packaged game (Home's Game
    /// Definition Editor button on a `.gamedef` active game); the editor opens once it's unpacked.
    pub fn extract_first(frame: &Frame, packaged_game: GameDefinition) -> GameDefinitionEntry {
        GameDefinitionEntry { extract_prompt: Some(packaged_game), ..GameDefinitionEntry::new(frame) }
    }

    /// The Extract prompt for a packaged game, then the progress while it unpacks, then the
    /// editor on the new folder.
    fn show_extract_dialogs(&mut self, frame: &mut Frame) {
        if let Some(game) = &self.extract_prompt {
            let package_path = game.folder_path.clone().unwrap_or_default();
            let package_name = base_name(&package_path).to_string();
            let folder = extraction_folder(&package_path).unwrap_or_default();
            let mut message = format!(
                "\"{}\" is installed as {package_name}. Extract it to a folder so it can be edited? The game keeps \
                 playing from {package_name} until you use Save to Zip.",
                game.name
            );
            if std::path::Path::new(&folder).exists() {
                message.push_str(&format!(" The existing \"{}\" folder will be replaced.", base_name(&folder)));
            }
            match frame.confirm_dialog("gdx:extract", "Extract Game", &message, "Extract", false) {
                ConfirmResponse::Open => {}
                ConfirmResponse::Cancelled => self.extract_prompt = None,
                ConfirmResponse::Confirmed => {
                    self.extract_prompt = None;
                    match GameExtractJob::start(&package_path) {
                        Ok(job) => self.extracting = Some(job),
                        Err(error) => frame.ui.alert("Couldn't Extract Game", &error),
                    }
                }
            }
        }
        let Some(job) = &self.extracting else { return };
        match job.poll() {
            None => {
                let spec = DialogSpec {
                    title: Some("Extracting Game"),
                    width: 420.0,
                    dismissible: false,
                    ..DialogSpec::default()
                };
                let progress = job.progress();
                frame.dialog("gdx:extracting", &spec, |frame, x, y, width| {
                    frame.progress_bar(x, y + 4.0, width, 4.0, Some(progress), None);
                    28.0
                });
            }
            Some(result) => {
                let folder = job.destination_folder.clone();
                self.extracting = None;
                clear_existence_cache();
                self.refresh();
                let opened = result.and_then(|()| {
                    let path = find_game_definition_file(&folder)
                        .ok_or_else(|| format!("No gamedef.json found in {folder}."))?;
                    load_game_definition_file(&path, &folder)
                });
                match opened {
                    Ok(game) => GameDefinitionEntry::open_editor(frame, game),
                    Err(error) => frame.ui.alert("Couldn't Extract Game", &error),
                }
            }
        }
    }

    fn refresh(&mut self) {
        self.busy = true;
        self.pending_scan = Some(2);
    }

    fn open_editor(frame: &mut Frame, game: GameDefinition) {
        frame.commands.push(ScreenCommand::Push(Box::new(GameDefinitionEditor::new(game))));
    }

    fn use_folder(&mut self, frame: &mut Frame, folder: String) {
        let _ = set_games_folder(frame.settings, &folder);
        self.root = folder;
        self.refresh();
    }
}

impl Screen for GameDefinitionEntry {
    fn title(&self) -> String {
        "Game Definition Editor".to_string()
    }

    fn resume(&mut self, frame: &mut Frame) {
        self.root = frame.paths.games_folder(frame.settings).to_string_lossy().into_owned();
        self.refresh();
    }

    fn update(&mut self, _frame: &mut Frame, _dt: f32) {
        let Some(frames_left) = self.pending_scan else { return };
        if frames_left > 1 {
            self.pending_scan = Some(frames_left - 1);
            return;
        }
        self.pending_scan = None;
        clear_existence_cache();
        self.error = None;
        match scan_game_library(&self.root) {
            Ok(entries) => {
                if entries.is_empty() {
                    self.error = Some("No games found in this folder.".to_string());
                }
                if let Ok(wanted) = std::env::var("GAMETABLE_GAMEDEF_EXTRACT")
                    && self.extracting.is_none()
                {
                    self.extract_prompt = entries
                        .iter()
                        .find(|game| {
                            game.id == wanted && game.folder_path.as_deref().is_some_and(is_packaged_game_folder)
                        })
                        .cloned();
                }
                self.entries = Some(entries);
            }
            Err(error) => {
                self.entries = Some(Vec::new());
                self.error = Some(format!("Could not read that folder: {error}"));
            }
        }
        self.busy = false;
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let palette = frame.palette();
        let padding = 24.0;
        let (x, y, width, height) = (x + padding, y + padding, width - 2.0 * padding, height - 2.0 * padding);
        let mut row_y = y;
        let options =
            TextOptions::new().size(12.0).color(palette.primary).width(width - 96.0).middle_of(40.0).ellipsis();
        frame.text(&self.root, x, row_y, options);
        let refresh = IconButtonOptions::tooltip("Refresh").id("gdx:refresh").disabled(self.busy);
        if frame.icon_button("refresh", x + width - 88.0, row_y, &refresh) {
            self.refresh();
        }
        let change = IconButtonOptions::tooltip("Change Folder...").id("gdx:folder").disabled(self.busy);
        if frame.icon_button("folder_open", x + width - 44.0, row_y, &change) {
            self.folder_picker = Some(FilePicker::new(
                frame,
                PickerMode::Folder,
                Some("Choose your game library folder"),
                None,
                Some(&self.root),
            ));
        }
        row_y += 40.0;
        if self.busy {
            frame.progress_bar(x, row_y + 4.0, width, 2.0, None, None);
        }
        row_y += 10.0 + 12.0;

        // New (filled), a divider, Open Existing (outlined) at the bottom.
        let button_height = 48.0;
        let bottom_height = 8.0 + button_height + 20.0 + 1.0 + 8.0 + button_height;
        let grid_height = y + height - bottom_height - row_y;
        match &self.entries {
            None => frame.spinner(x + width / 2.0, row_y + grid_height / 2.0, 12.0, None),
            Some(entries) if entries.is_empty() => {
                let message = self.error.as_deref().unwrap_or("No games found in this folder.");
                let options =
                    TextOptions::new().width(width).middle_of(grid_height).centered().color(palette.on_surface_variant);
                frame.text(message, x, row_y, options);
            }
            Some(entries) => {
                let tiles: Vec<GameTile> = entries
                    .iter()
                    .map(|game| {
                        let mut tile = GameTile::for_game(game);
                        if game.folder_path.as_deref().is_some_and(is_packaged_game_folder) {
                            tile.caption = Some(format!("{} card(s) \u{00b7} .gamedef package", game.cards().len()));
                        }
                        tile
                    })
                    .collect();
                if let Some(index) = frame.game_grid("gdx:grid", &tiles, x, row_y, width, grid_height, padding) {
                    let game = entries[index].clone();
                    if game.folder_path.as_deref().is_some_and(is_packaged_game_folder) {
                        self.extract_prompt = Some(game);
                    } else {
                        GameDefinitionEntry::open_editor(frame, game);
                    }
                }
            }
        }
        let mut button_y = y + height - bottom_height + 8.0;
        let new_options = ButtonOptions { id: Some("gdx:new"), ..ButtonOptions::default() };
        if frame.button("New Game Definition...", x, button_y, Some(width), Some(button_height), &new_options) {
            self.new_game = Some(NewGameDialog::new(frame));
        }
        button_y += button_height + 20.0;
        frame.divider(x, button_y, width, None);
        button_y += 1.0 + 8.0;
        let open_options = ButtonOptions::variant(ButtonVariant::Outlined).id("gdx:open");
        if frame.button("Open Existing...", x, button_y, Some(width), Some(button_height), &open_options) {
            self.open_picker = Some(open_existing_picker(frame));
        }

        if let Some(dialog) = &mut self.new_game {
            match dialog.show(frame) {
                NewGameResponse::Open => {}
                NewGameResponse::Created(game) => {
                    self.new_game = None;
                    GameDefinitionEntry::open_editor(frame, *game);
                }
                NewGameResponse::Cancelled => self.new_game = None,
            }
        }
        if let Some(game) = show_open_picker(frame, &mut self.open_picker) {
            GameDefinitionEntry::open_editor(frame, game);
        }
        if let Some(picker) = &mut self.folder_picker {
            match picker.show(frame) {
                FilePickerResponse::Open => {}
                FilePickerResponse::Cancelled => self.folder_picker = None,
                FilePickerResponse::Picked(mut paths) => {
                    self.folder_picker = None;
                    let chosen = paths.remove(0);
                    match MoveLibraryPrompt::needed(&self.root, &chosen, "game") {
                        Some(prompt) => self.move_prompt = Some(prompt),
                        None => self.use_folder(frame, chosen),
                    }
                }
            }
        }
        if let Some(prompt) = &self.move_prompt
            && prompt.show(frame) == MovePromptResponse::Finished
        {
            let chosen = prompt.new_root.clone();
            self.move_prompt = None;
            self.use_folder(frame, chosen);
        }
        self.show_extract_dialogs(frame);
    }
}
