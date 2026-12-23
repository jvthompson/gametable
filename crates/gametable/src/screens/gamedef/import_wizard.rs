//! File > Import Data...: brings cards from a JSON file in another shape into the game. Pick the file,
//! check how its fields map onto card data (a built-in preset or a guess fills this in), review what would
//! be added and changed, and apply it as one undoable step. Images can be downloaded from an address
//! template afterwards. The engine is in `gametable_core::import`; this is the screen on top of it.

use std::path::Path;

use gametable_core::import::{
    ExistingCards, FieldSummary, ImportMapping, ImportOutput, ImportPlan, Record, RecordList, build_import,
    built_in_presets, extract_records, find_record_lists, parse_source, plan_import, recognize_preset, suggest_mapping,
    summarize_fields,
};
use gametable_core::json::{JsonValue, decode, encode_indented};

use crate::app::Frame;
use crate::data::file_system::join_path;
use crate::data::image_download::{DownloadItem, count_missing, items_for_jobs};
use crate::screens::file_picker::{FileFilter, FilePicker, FilePickerResponse, PickerMode};
use crate::screens::gamedef::EditorModel;
use crate::screens::gamedef::import_rows::{MappingTable, TargetChoice};
use crate::ui::draw::TextOptions;
use crate::ui::dropdown::DropdownOptions;
use crate::ui::overlays::{DialogAction, DialogResponse, DialogSpec};
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::{Weight, fixed};
use crate::ui::widgets::{ButtonOptions, ButtonVariant, Choice, ToggleOptions};

const SOURCE_FILTERS: &[FileFilter] =
    &[FileFilter { name: "JSON, JSON Lines, NDJSON", extensions: &["json", "jsonl", "ndjson"] }];
/// Files bigger than this are refused: the whole file is read and decoded at once.
const MAX_SOURCE_BYTES: u64 = 250 * 1024 * 1024;
const PROFILE_FOLDER: &str = "_import";
const DIALOG_WIDTH: f32 = 980.0;
const ROW_HEIGHT: f32 = 52.0;
/// How many changed cards and warnings the review lists.
const REVIEW_LIST_LIMIT: usize = 12;

/// What the wizard reports each frame.
pub enum WizardResponse {
    Open,
    Cancelled,
    Finished(Box<ImportRequest>),
}

/// What the designer chose to import.
pub struct ImportRequest {
    pub plan: ImportPlan,
    /// Images to fetch into the game folder once the plan is applied (empty when not asked for).
    pub downloads: Vec<DownloadItem>,
    /// For the toast after applying: "5 new, 2 changed".
    pub summary: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Mapping,
    Review,
}

/// A source file after reading.
#[derive(Debug)]
struct Source {
    file_name: String,
    root: JsonValue,
    lists: Vec<RecordList>,
    record_path: String,
    records: Vec<Record>,
    fields: Vec<FieldSummary>,
}

/// A mapping the designer can start from.
struct StartingPoint {
    label: String,
    /// `None` is the guess from the field names.
    mapping: Option<ImportMapping>,
}

/// What a review shows, worked out once and again when an option changes.
struct Review {
    output: ImportOutput,
    plan: ImportPlan,
    missing_images: usize,
    present_images: usize,
}

pub struct ImportWizard {
    picker: Option<FilePicker>,
    source: Option<Source>,
    starting_points: Vec<StartingPoint>,
    starting_point: usize,
    table: MappingTable,
    step: Step,
    existing: ExistingCards,
    download_images: bool,
    review: Option<Review>,
    error: Option<String>,
}

impl ImportWizard {
    /// Opens the wizard with its file picker.
    pub fn new(frame: &Frame, game_folder: &str) -> ImportWizard {
        let start = (!game_folder.is_empty()).then_some(game_folder);
        let picker =
            FilePicker::new(frame, PickerMode::File, Some("Choose a JSON file to import"), Some(SOURCE_FILTERS), start);
        ImportWizard::with_picker(Some(picker))
    }

    fn with_picker(picker: Option<FilePicker>) -> ImportWizard {
        ImportWizard {
            picker,
            source: None,
            starting_points: Vec::new(),
            starting_point: 0,
            table: MappingTable::default(),
            step: Step::Mapping,
            existing: ExistingCards::Update,
            download_images: true,
            review: None,
            error: None,
        }
    }

    /// Development hook: opens the wizard on `path` as if it had just been picked.
    pub fn for_development(path: &str, game_folder: &str) -> ImportWizard {
        let mut wizard = ImportWizard::with_picker(None);
        wizard.load_file(path, game_folder);
        wizard
    }

    /// Development hook: goes straight to the review.
    pub fn go_to_review_for_development(&mut self, model: &EditorModel) {
        self.open_review(model);
    }

    fn load_file(&mut self, path: &str, game_folder: &str) {
        self.error = None;
        match read_source(path) {
            Ok(source) => {
                self.starting_points = starting_points_for(&source.fields, game_folder);
                self.starting_point = 0;
                self.source = Some(source);
                self.use_starting_point(0);
            }
            Err(message) => self.error = Some(message),
        }
    }

    /// Fills the table from starting point `index` (0 is the best match: a recognised preset, else a guess).
    fn use_starting_point(&mut self, index: usize) {
        let Some(source) = &self.source else { return };
        self.starting_point = index;
        let mapping = match self.starting_points.get(index).and_then(|point| point.mapping.clone()) {
            Some(mapping) => mapping,
            None => suggest_mapping(&source.fields, &source.record_path),
        };
        self.table = MappingTable::from_mapping(&source.fields, &mapping);
        self.review = None;
    }

    fn choose_record_list(&mut self, record_path: String, game_folder: &str) {
        let Some(source) = &mut self.source else { return };
        source.record_path = record_path;
        source.records = extract_records(&source.root, &source.record_path);
        source.fields = summarize_fields(&source.records);
        self.starting_points = starting_points_for(&source.fields, game_folder);
        self.use_starting_point(0);
    }

    fn mapping(&self) -> ImportMapping {
        let (name, record_path) = match &self.source {
            Some(source) => (source.file_name.clone(), source.record_path.clone()),
            None => (String::new(), String::new()),
        };
        self.table.to_mapping(&name, &record_path)
    }

    fn open_review(&mut self, model: &EditorModel) {
        let Some(source) = &self.source else { return };
        let mapping = self.mapping();
        let output = build_import(&source.records, &mapping);
        let plan = plan_import(&model.game, &output, mapping.match_by, self.existing);
        let items = items_for_jobs(&model.folder_path, &plan.image_jobs);
        let (missing_images, present_images) = count_missing(&items);
        self.review = Some(Review { output, plan, missing_images, present_images });
        self.step = Step::Review;
    }

    fn refresh_review(&mut self, model: &EditorModel) {
        if self.step == Step::Review {
            self.open_review(model);
        }
    }

    /// Writes the current mapping into the game folder's `_import` folder so it can be chosen again.
    fn save_profile(&self, model: &EditorModel) -> Result<String, String> {
        if model.folder_path.is_empty() {
            return Err("Save the game first; profiles are kept in the game's folder.".to_string());
        }
        let stem = self
            .source
            .as_ref()
            .map(|source| {
                Path::new(&source.file_name)
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
            .filter(|stem| !stem.is_empty())
            .unwrap_or_else(|| "profile".to_string());
        let folder = join_path(&[&model.folder_path, PROFILE_FOLDER]);
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let mut mapping = self.mapping();
        mapping.name = stem.clone();
        let text = encode_indented(&mapping.to_json()).map_err(|_| "Could not write the profile.".to_string())?;
        std::fs::write(join_path(&[&folder, &format!("{stem}.json")]), text).map_err(|error| error.to_string())?;
        Ok(stem)
    }

    pub fn show(&mut self, frame: &mut Frame, model: &EditorModel) -> WizardResponse {
        if let Some(picker) = &mut self.picker {
            match picker.show(frame) {
                FilePickerResponse::Open => return WizardResponse::Open,
                FilePickerResponse::Cancelled if self.source.is_none() => return WizardResponse::Cancelled,
                FilePickerResponse::Cancelled => self.picker = None,
                FilePickerResponse::Picked(mut paths) => {
                    self.picker = None;
                    let path = paths.remove(0);
                    self.load_file(&path, &model.folder_path);
                }
            }
        }
        if self.source.is_none() {
            return self.show_error_or_wait(frame);
        }
        match self.step {
            Step::Mapping => self.show_mapping(frame, model),
            Step::Review => self.show_review(frame, model),
        }
    }

    /// After a file failed to read: say why, and offer the picker again.
    fn show_error_or_wait(&mut self, frame: &mut Frame) -> WizardResponse {
        let Some(message) = self.error.clone() else { return WizardResponse::Cancelled };
        let actions = [DialogAction::text("Close"), DialogAction::filled("Choose Another File")];
        let spec = DialogSpec {
            title: Some("Could Not Read the File"),
            message: Some(&message),
            actions: &actions,
            ..DialogSpec::default()
        };
        match frame.dialog("gde:import:error", &spec, |_, _, y, _| y) {
            DialogResponse::Action(1) => {
                self.error = None;
                self.picker = Some(FilePicker::new(
                    frame,
                    PickerMode::File,
                    Some("Choose a JSON file to import"),
                    Some(SOURCE_FILTERS),
                    None,
                ));
                WizardResponse::Open
            }
            DialogResponse::Action(_) | DialogResponse::Dismissed => WizardResponse::Cancelled,
            _ => WizardResponse::Open,
        }
    }

    fn show_mapping(&mut self, frame: &mut Frame, model: &EditorModel) -> WizardResponse {
        let problem = self.table.problem();
        let actions = [DialogAction::text("Cancel"), DialogAction::filled("Next: Review").disabled(problem.is_some())];
        let title = "Import Data";
        let spec = DialogSpec {
            title: Some(title),
            width: DIALOG_WIDTH,
            actions: &actions,
            dismissible: false,
            ..DialogSpec::default()
        };
        let mut chosen_list: Option<String> = None;
        let mut chosen_start: Option<usize> = None;
        let mut save_profile = false;
        let this = &mut *self;
        let response = frame.dialog("gde:import:mapping", &spec, |frame, x, y, width| {
            draw_mapping(frame, this, problem, x, y, width, &mut chosen_list, &mut chosen_start, &mut save_profile)
        });
        if let Some(path) = chosen_list {
            self.choose_record_list(path, &model.folder_path);
        }
        if let Some(index) = chosen_start {
            self.use_starting_point(index);
        }
        if save_profile {
            match self.save_profile(model) {
                Ok(name) => {
                    self.starting_points = starting_points_for(
                        self.source.as_ref().map_or(&[][..], |source| &source.fields),
                        &model.folder_path,
                    );
                    frame.ui.toast(&format!("Saved the mapping as \"{name}\" in the game's _import folder."), None);
                }
                Err(message) => frame.ui.toast(&message, None),
            }
        }
        match response {
            DialogResponse::Action(0) => WizardResponse::Cancelled,
            DialogResponse::Action(1) => {
                self.open_review(model);
                WizardResponse::Open
            }
            _ => WizardResponse::Open,
        }
    }

    fn show_review(&mut self, frame: &mut Frame, model: &EditorModel) -> WizardResponse {
        let Some(review) = &self.review else { return WizardResponse::Cancelled };
        let nothing_to_do = review.plan.is_empty();
        let has_folder = !model.folder_path.is_empty();
        let actions = [
            DialogAction::text("Cancel"),
            DialogAction::text("Back"),
            DialogAction::filled("Import").disabled(nothing_to_do),
        ];
        let spec = DialogSpec {
            title: Some("Import Data: Review"),
            width: DIALOG_WIDTH,
            actions: &actions,
            dismissible: false,
            ..DialogSpec::default()
        };
        let mut options_changed = false;
        let this = &mut *self;
        let response = frame.dialog("gde:import:review", &spec, |frame, x, y, width| {
            draw_review(frame, this, has_folder, x, y, width, &mut options_changed)
        });
        if options_changed {
            self.refresh_review(model);
        }
        match response {
            DialogResponse::Action(0) => WizardResponse::Cancelled,
            DialogResponse::Action(1) => {
                self.step = Step::Mapping;
                WizardResponse::Open
            }
            DialogResponse::Action(2) => {
                let Some(review) = self.review.take() else { return WizardResponse::Cancelled };
                let downloads = if self.download_images && has_folder {
                    items_for_jobs(&model.folder_path, &review.plan.image_jobs)
                        .into_iter()
                        .filter(|item| !item.destination.is_file())
                        .collect()
                } else {
                    Vec::new()
                };
                let summary = review.plan.summary();
                WizardResponse::Finished(Box::new(ImportRequest { plan: review.plan, downloads, summary }))
            }
            _ => WizardResponse::Open,
        }
    }
}

/// The starting points for a source: the best match first (a recognised preset, else a guess), then the
/// guess, the other presets and the profiles saved in the game folder.
fn starting_points_for(fields: &[FieldSummary], game_folder: &str) -> Vec<StartingPoint> {
    let mut points = Vec::new();
    match recognize_preset(fields) {
        Some(preset) => points.push(StartingPoint {
            label: format!("{} (recognised)", preset.name),
            mapping: Some(preset.mapping_for(fields)),
        }),
        None => points.push(StartingPoint { label: "Guess from the field names".to_string(), mapping: None }),
    }
    if points[0].mapping.is_some() {
        points.push(StartingPoint { label: "Guess from the field names".to_string(), mapping: None });
    }
    for preset in built_in_presets() {
        if !points.iter().any(|point| point.label.starts_with(preset.name)) {
            points.push(StartingPoint { label: preset.name.to_string(), mapping: Some(preset.mapping_for(fields)) });
        }
    }
    for (name, mapping) in saved_profiles(game_folder) {
        points.push(StartingPoint { label: format!("Saved: {name}"), mapping: Some(mapping) });
    }
    points
}

/// The profiles in `<game folder>/_import`, by file name.
fn saved_profiles(game_folder: &str) -> Vec<(String, ImportMapping)> {
    if game_folder.is_empty() {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(join_path(&[game_folder, PROFILE_FOLDER])) else { return Vec::new() };
    let mut found: Vec<(String, ImportMapping)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "json"))
        .filter_map(|entry| {
            let text = std::fs::read_to_string(entry.path()).ok()?;
            let mapping = ImportMapping::from_json(&decode(&text).ok()?).ok()?;
            Some((entry.path().file_stem()?.to_string_lossy().into_owned(), mapping))
        })
        .collect();
    found.sort_by(|first, second| first.0.cmp(&second.0));
    found
}

fn read_source(path: &str) -> Result<Source, String> {
    let size = std::fs::metadata(path).map_err(|error| format!("Could not open the file: {error}"))?.len();
    if size > MAX_SOURCE_BYTES {
        return Err(format!(
            "The file is {} MB; the importer reads files up to {} MB.",
            size / (1024 * 1024),
            MAX_SOURCE_BYTES / (1024 * 1024)
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|error| format!("Could not read the file: {error}"))?;
    let root = parse_source(&text)?;
    let lists = find_record_lists(&root);
    let Some(biggest) = lists.first() else {
        return Err("The file has no list of cards (a list of objects) in it.".to_string());
    };
    let record_path = biggest.path.clone();
    let records = extract_records(&root, &record_path);
    let fields = summarize_fields(&records);
    let file_name = Path::new(path).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Source { file_name, root, lists, record_path, records, fields })
}

fn list_label(list: &RecordList) -> String {
    let place = if list.path.is_empty() { "the whole file".to_string() } else { list.path.clone() };
    format!("{place} ({} items)", list.count)
}

#[allow(clippy::too_many_arguments)]
fn draw_mapping(
    frame: &mut Frame,
    wizard: &mut ImportWizard,
    problem: Option<&str>,
    x: f32,
    y: f32,
    width: f32,
    chosen_list: &mut Option<String>,
    chosen_start: &mut Option<usize>,
    save_profile: &mut bool,
) -> f32 {
    let palette = frame.palette();
    let Some(source) = &wizard.source else { return 0.0 };
    let mut row_y = y;
    let summary = format!(
        "{}: {} cards, {} fields. Say what each field is; the values under each name are examples.",
        source.file_name,
        source.records.len(),
        source.fields.len()
    );
    frame.text(&summary, x, row_y, TextOptions::new().width(width).color(palette.on_surface_variant));
    row_y += 28.0;

    let half = (width - 12.0) / 2.0;
    if source.lists.len() > 1 {
        let choices: Vec<Choice<String>> =
            source.lists.iter().map(|list| Choice::new(list.path.clone(), list_label(list))).collect();
        let options = DropdownOptions {
            label: Some("Where the cards are in the file"),
            height: Some(48.0),
            ..DropdownOptions::default()
        };
        let picked = frame.dropdown("gde:import:list", x, row_y, half, &choices, source.record_path.clone(), &options);
        if picked != source.record_path {
            *chosen_list = Some(picked);
        }
    }
    let start_choices: Vec<Choice<usize>> = wizard
        .starting_points
        .iter()
        .enumerate()
        .map(|(index, point)| Choice::new(index, point.label.clone()))
        .collect();
    let start_options = DropdownOptions { label: Some("Start from"), height: Some(48.0), ..DropdownOptions::default() };
    let start_x = if source.lists.len() > 1 { x + half + 12.0 } else { x };
    let picked =
        frame.dropdown("gde:import:start", start_x, row_y, half, &start_choices, wizard.starting_point, &start_options);
    if picked != wizard.starting_point {
        *chosen_start = Some(picked);
    }
    row_y += 48.0 + 12.0;

    let image_options = TextFieldOptions {
        height: Some(48.0),
        hint: Some("https://example.com/{set_code}/{code}.jpg   (leave empty to skip images)"),
        ..TextFieldOptions::label("Image address (each {field} is replaced by that card's value)")
    };
    let mut address = std::mem::take(&mut wizard.table.image_address);
    let response = frame.text_field("gde:import:image", x, row_y, width, &mut address, &image_options);
    wizard.table.image_address = address;
    if response.changed {
        wizard.review = None;
    }
    row_y += 48.0 + 14.0;

    // The table: source field and what it holds | what it becomes | its name | split.
    let columns = [x, x + 330.0, x + 330.0 + 190.0, x + 330.0 + 190.0 + 200.0];
    let column_widths = [318.0, 178.0, 188.0, width - (330.0 + 190.0 + 200.0)];
    let header_options = TextOptions::new().size(12.0).color(palette.on_surface_variant);
    for (label, column) in ["SOURCE FIELD", "BECOMES", "NAME", "SPLIT ON"].iter().zip(columns) {
        frame.text(label, column, row_y, header_options);
    }
    row_y += 22.0;
    let target_choices: Vec<Choice<TargetChoice>> =
        TargetChoice::ALL.iter().map(|choice| Choice::new(*choice, choice.label())).collect();
    let fields = &source.fields;
    for (index, row) in wizard.table.rows.iter_mut().enumerate() {
        let id = format!("gde:import:row{index}");
        let summary = fields.iter().find(|field| field.path == row.path);
        frame.text(&row.path, columns[0], row_y + 4.0, TextOptions::new().width(column_widths[0]).ellipsis().medium());
        if let Some(summary) = summary {
            let kind = match summary.kind {
                gametable_core::import::SourceKind::Text => "text",
                gametable_core::import::SourceKind::Number => "number",
                gametable_core::import::SourceKind::Flag => "yes/no",
                gametable_core::import::SourceKind::List => "list",
            };
            let distinct = if summary.distinct_is_capped {
                format!("{}+", summary.distinct)
            } else {
                summary.distinct.to_string()
            };
            let detail = format!("{kind}, {distinct} different: {}", summary.samples.join(" | "));
            let options =
                TextOptions::new().width(column_widths[0]).size(12.0).ellipsis().color(palette.on_surface_variant);
            frame.text(&detail, columns[0], row_y + 26.0, options);
        }
        let dropdown_options = DropdownOptions { height: Some(44.0), ..DropdownOptions::default() };
        let picked = frame.dropdown(
            &format!("{id}:to"),
            columns[1],
            row_y,
            column_widths[1],
            &target_choices,
            row.choice,
            &dropdown_options,
        );
        if picked != row.choice {
            row.choice = picked;
            row.name = row.default_name_for(picked);
            wizard.review = None;
        }
        if row.choice.needs_name() {
            let options = TextFieldOptions { height: Some(44.0), ..TextFieldOptions::default() };
            let changed = frame
                .text_field(&format!("{id}:name"), columns[2], row_y, column_widths[2], &mut row.name, &options)
                .changed;
            let split_options =
                TextFieldOptions { height: Some(44.0), hint: Some("e.g. ."), ..TextFieldOptions::default() };
            let split_changed = frame
                .text_field(
                    &format!("{id}:split"),
                    columns[3],
                    row_y,
                    column_widths[3].min(120.0),
                    &mut row.split_on,
                    &split_options,
                )
                .changed;
            if changed || split_changed {
                wizard.review = None;
            }
        }
        row_y += ROW_HEIGHT;
    }
    if let Some(problem) = problem {
        frame.text(problem, x, row_y + 4.0, TextOptions::new().width(width).color(fixed::RED));
        row_y += 28.0;
    }
    let profile_options = ButtonOptions::variant(ButtonVariant::Text).icon("save").id("gde:import:saveprofile");
    if frame.button("Save this mapping as a profile", x - 8.0, row_y + 4.0, None, Some(40.0), &profile_options) {
        *save_profile = true;
    }
    row_y + 48.0 - y
}

fn draw_review(
    frame: &mut Frame,
    wizard: &mut ImportWizard,
    has_folder: bool,
    x: f32,
    y: f32,
    width: f32,
    options_changed: &mut bool,
) -> f32 {
    let palette = frame.palette();
    let Some(review) = &wizard.review else { return 0.0 };
    let mut row_y = y;
    frame.text(&review.plan.summary(), x, row_y, TextOptions::new().size(20.0).medium().width(width));
    row_y += 36.0;

    let mut notes: Vec<String> = Vec::new();
    if !review.plan.new_sets.is_empty() {
        notes.push(format!(
            "{} new set{}: {}",
            review.plan.new_sets.len(),
            plural_s(review.plan.new_sets.len()),
            review.plan.new_sets.iter().map(|set| set.name.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    if !review.plan.new_tag_groups.is_empty() {
        notes.push(format!(
            "{} new tag group{}: {}",
            review.plan.new_tag_groups.len(),
            plural_s(review.plan.new_tag_groups.len()),
            review.plan.new_tag_groups.iter().map(|group| group.name.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    if !review.plan.new_tags.is_empty() {
        notes.push(format!(
            "{} new tag{} in existing groups",
            review.plan.new_tags.len(),
            plural_s(review.plan.new_tags.len())
        ));
    }
    if !review.plan.new_fields.is_empty() {
        notes.push(format!(
            "{} new card field{}: {}",
            review.plan.new_fields.len(),
            plural_s(review.plan.new_fields.len()),
            review.plan.new_fields.iter().map(|field| field.label.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    for note in &notes {
        frame.text(note, x, row_y, TextOptions::new().width(width).color(palette.on_surface_variant));
        row_y += frame.text_height(note, width, 14.0, Weight::Regular) + 4.0;
    }
    row_y += 8.0;

    let update = wizard.existing == ExistingCards::Update;
    let label = "Update cards the game already has (otherwise only new cards are added)";
    let updated = frame.checkbox("gde:import:update", x + 2.0, row_y, update, &ToggleOptions::label(label));
    if updated != update {
        wizard.existing = if updated { ExistingCards::Update } else { ExistingCards::Leave };
        *options_changed = true;
    }
    row_y += 36.0;
    let by_title = wizard.table.match_by_title_and_set;
    let match_label = "Match existing cards by title and set instead of by card ID";
    let matched = frame.checkbox("gde:import:matchtitle", x + 2.0, row_y, by_title, &ToggleOptions::label(match_label));
    if matched != by_title {
        wizard.table.match_by_title_and_set = matched;
        *options_changed = true;
    }
    row_y += 36.0;

    if !review.plan.image_jobs.is_empty() {
        let message = if !has_folder {
            "Save the game first to download images; it needs a folder to put them in.".to_string()
        } else if review.missing_images == 0 {
            format!("All {} images are already in the game folder.", review.present_images)
        } else {
            format!("{} images to download ({} already in the folder).", review.missing_images, review.present_images)
        };
        if has_folder && review.missing_images > 0 {
            let box_label = format!(
                "Download the missing images now ({}); this adds files to the game folder and can't be undone",
                review.missing_images
            );
            wizard.download_images = frame.checkbox(
                "gde:import:download",
                x + 2.0,
                row_y,
                wizard.download_images,
                &ToggleOptions::label(&box_label),
            );
            row_y += 30.0;
        }
        frame.text(&message, x, row_y, TextOptions::new().width(width).size(12.0).color(palette.on_surface_variant));
        row_y += 24.0;
    }

    if !review.plan.changed_cards.is_empty() {
        frame.text("Changes to existing cards", x, row_y, TextOptions::new().medium());
        row_y += 26.0;
        for change in review.plan.changed_cards.iter().take(REVIEW_LIST_LIMIT) {
            let list: Vec<String> = change
                .changes
                .iter()
                .take(4)
                .map(|value| format!("{}: {} → {}", value.what, shorten(&value.before), shorten(&value.after)))
                .collect();
            let line = format!("{}  ({})", change.title, list.join("; "));
            frame.text(&line, x + 8.0, row_y, TextOptions::new().width(width - 8.0).size(13.0).ellipsis());
            row_y += 22.0;
        }
        if review.plan.changed_cards.len() > REVIEW_LIST_LIMIT {
            let more = format!("and {} more", review.plan.changed_cards.len() - REVIEW_LIST_LIMIT);
            frame.text(&more, x + 8.0, row_y, TextOptions::new().size(13.0).color(palette.on_surface_variant));
            row_y += 22.0;
        }
        row_y += 8.0;
    }
    if !review.plan.missing_from_source.is_empty() {
        let note = format!(
            "{} card{} in these sets are not in the file. They are kept.",
            review.plan.missing_from_source.len(),
            plural_s(review.plan.missing_from_source.len())
        );
        frame.text(&note, x, row_y, TextOptions::new().width(width).color(palette.on_surface_variant));
        row_y += 26.0;
    }
    if !review.output.warnings.is_empty() {
        let heading = format!("{} warning{}", review.output.warnings.len(), plural_s(review.output.warnings.len()));
        frame.text(&heading, x, row_y, TextOptions::new().medium().color(fixed::ORANGE));
        row_y += 26.0;
        for warning in review.output.warnings.iter().take(REVIEW_LIST_LIMIT) {
            let line = match warning.record_number {
                Some(number) => format!("Item {number}: {}", warning.message),
                None => warning.message.clone(),
            };
            frame.text(&line, x + 8.0, row_y, TextOptions::new().width(width - 8.0).size(13.0).ellipsis());
            row_y += 22.0;
        }
    }
    row_y - y + 8.0
}

fn plural_s(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn shorten(text: &str) -> String {
    const LIMIT: usize = 24;
    if text.chars().count() <= LIMIT {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(LIMIT).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"{"sets": [
        {"code": "core", "name": "Core Set", "cards": [{"id": "1", "name": "Roland", "type": "Investigator"}, {"id": "2", "name": "Daisy", "type": "Investigator"}]}
    ], "note": "x"}"#;

    fn write_source(test_name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let folder = std::env::temp_dir().join(format!("gametable_import_wizard_{test_name}_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("cards.json");
        std::fs::write(&file, SOURCE).unwrap();
        (folder, file)
    }

    #[test]
    fn a_file_is_read_with_its_biggest_list_chosen_and_a_guess_ready() {
        let (folder, file) = write_source("read");
        let source = read_source(file.to_str().unwrap()).unwrap();
        assert_eq!(source.record_path, "sets.cards");
        assert_eq!(source.records.len(), 2);
        let points = starting_points_for(&source.fields, folder.to_str().unwrap());
        assert_eq!(points[0].label, "Guess from the field names");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_file_that_is_not_json_or_has_no_cards_is_explained() {
        let folder = std::env::temp_dir().join(format!("gametable_import_wizard_bad_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let bad = folder.join("bad.json");
        std::fs::write(&bad, "this is not json").unwrap();
        assert!(read_source(bad.to_str().unwrap()).is_err());
        let empty = folder.join("empty.json");
        std::fs::write(&empty, r#"{"a": 1}"#).unwrap();
        assert!(read_source(empty.to_str().unwrap()).unwrap_err().contains("no list of cards"));
        assert!(read_source(folder.join("missing.json").to_str().unwrap()).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_saved_profile_is_offered_the_next_time() {
        let (folder, file) = write_source("profile");
        let source = read_source(file.to_str().unwrap()).unwrap();
        let wizard_table =
            MappingTable::from_mapping(&source.fields, &suggest_mapping(&source.fields, &source.record_path));
        let mapping = wizard_table.to_mapping("cards", &source.record_path);
        let profile_folder = folder.join(PROFILE_FOLDER);
        std::fs::create_dir_all(&profile_folder).unwrap();
        std::fs::write(profile_folder.join("cards.json"), encode_indented(&mapping.to_json()).unwrap()).unwrap();
        let points = starting_points_for(&source.fields, folder.to_str().unwrap());
        assert!(points.iter().any(|point| point.label == "Saved: cards" && point.mapping.as_ref() == Some(&mapping)));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
