//! The Game Definition Editor's custom dice: the General tab's "Uses Custom Dice" toggle, the
//! Custom Dice tab's glyph and die lists, and the Card View's dice search and counts, through real frames.

use gametable::app::Frame;
use gametable::app::harness::UiHarness;
use gametable::screens::gamedef::EditorModel;
use gametable::screens::gamedef::common::StableKeys;
use gametable::screens::gamedef::custom_dice_tab::{CustomDiceTab, dice_matching_search, draw_card_dice};
use gametable::screens::gamedef::settings_tab::{GeneralSection, SettingsTab};
use gametable_core::models::{CardDefinition, CustomDie, CustomDieColor, GameDefinition};

fn model() -> EditorModel {
    let mut game = GameDefinition::new("test", "Test Game");
    game.cards_mut().push(CardDefinition::new("luke-card", "Luke Skywalker"));
    let mut card_keys = StableKeys::default();
    card_keys.sync(game.cards().len());
    EditorModel { folder_path: std::env::temp_dir().to_string_lossy().into_owned(), game, card_keys }
}

fn die(id: &str, name: &str) -> CustomDie {
    CustomDie {
        id: id.into(),
        name: name.into(),
        sides: 6,
        faces_text: String::new(),
        color: CustomDieColor::PlayerColor,
    }
}

#[test]
fn the_general_tab_turns_custom_dice_on() {
    let mut harness = UiHarness::new();
    let mut model = model();
    let mut tab = SettingsTab::default();
    {
        let mut draw =
            |frame: &mut Frame| tab.draw(frame, &mut model, GeneralSection::Overview, 0.0, 40.0, 1280.0, 680.0);
        harness.click_region("gs:usescustomdice", &mut draw);
    }
    assert!(model.game.uses_custom_dice);
}

#[test]
fn adds_glyphs_and_dice_and_removing_a_die_takes_it_off_cards() {
    let mut harness = UiHarness::new();
    let mut model = model();
    model.game.uses_custom_dice = true;
    let mut tab = CustomDiceTab::default();
    {
        let mut draw = |frame: &mut Frame| tab.draw(frame, &mut model, 0.0, 40.0, 1280.0, 680.0);
        harness.click_region("cd:glyph:add", &mut draw);
        harness.click_region("cd:glyph:add", &mut draw);
    }
    let ids: Vec<&str> = model.game.custom_glyphs.iter().map(|glyph| glyph.glyph_id.as_str()).collect();
    assert_eq!(ids, ["A", "B"], "each new glyph gets an unused id");
    assert!(model.game.custom_glyphs.iter().all(|glyph| glyph.colorable));

    {
        let mut draw = |frame: &mut Frame| tab.draw(frame, &mut model, 0.0, 40.0, 1280.0, 680.0);
        harness.click_region("cd:mode:1", &mut draw);
        harness.click_region("cd:die:add", &mut draw);
    }
    assert_eq!(model.game.custom_dice.len(), 1);
    assert_eq!(model.game.custom_dice[0].sides, 6);

    let die_id = model.game.custom_dice[0].id.clone();
    model.game.cards_mut()[0].dice = vec![die_id.clone(), die_id];
    let delete_region = {
        let mut draw = |frame: &mut Frame| tab.draw(frame, &mut model, 0.0, 40.0, 1280.0, 680.0);
        harness.frame(|frame| draw(frame));
        harness
            .ui
            .recorded_regions
            .as_ref()
            .unwrap()
            .keys()
            .find(|id| id.starts_with("cd:d") && id.ends_with(":delete"))
            .cloned()
            .expect("a delete button")
    };
    {
        let mut draw = |frame: &mut Frame| tab.draw(frame, &mut model, 0.0, 40.0, 1280.0, 680.0);
        harness.click_region(&delete_region, &mut draw);
    }
    assert!(model.game.custom_dice.is_empty());
    assert!(model.game.cards()[0].dice.is_empty(), "the card no longer comes with the deleted die");
}

#[test]
fn card_dice_are_added_by_searching_then_counted_and_removed() {
    let mut harness = UiHarness::new();
    let dice = vec![die("vader", "Darth Vader"), die("luke", "Luke Skywalker"), die("leia", "Leia Organa")];
    let mut card_dice: Vec<String> = Vec::new();
    let draw = |frame: &mut Frame, card_dice: &mut Vec<String>| {
        draw_card_dice(frame, "card", card_dice, &dice, 20.0, 60.0, 400.0);
    };

    // Typing narrows the suggestions; clicking one adds it and clears the search.
    harness.click_region("card:dice:search", &mut |frame| draw(frame, &mut card_dice));
    harness.type_text("sky");
    harness.frame(|frame| draw(frame, &mut card_dice));
    harness.click_region("card:dice:search:sg1", &mut |frame| draw(frame, &mut card_dice));
    assert_eq!(card_dice, ["luke"]);

    // Enter picks the highlighted suggestion; dice already on the card aren't offered again.
    harness.click_region("card:dice:search", &mut |frame| draw(frame, &mut card_dice));
    harness.type_text("a");
    harness.frame(|frame| draw(frame, &mut card_dice));
    harness.key("return");
    harness.frame(|frame| draw(frame, &mut card_dice));
    assert_eq!(card_dice, ["luke", "vader"]);

    {
        let mut draw_once = |frame: &mut Frame| draw(frame, &mut card_dice);
        harness.click_region("card:dice:0:more", &mut draw_once);
        harness.click_region("card:dice:1:more", &mut draw_once);
        harness.click_region("card:dice:1:more", &mut draw_once);
        harness.click_region("card:dice:1:fewer", &mut draw_once);
    }
    assert_eq!(card_dice, ["luke", "luke", "vader", "vader"]);
    harness.click_region("card:dice:0:remove", &mut |frame| draw(frame, &mut card_dice));
    assert_eq!(card_dice, ["vader", "vader"]);
}

#[test]
fn die_search_matches_names_and_ids_with_name_starts_first() {
    let dice = vec![die("d1", "Rey's Staff"), die("rey", "Rey"), die("d3", "Luke"), die("d4", "Grey Jedi")];
    let names = |query: &str, card_dice: &[String]| -> Vec<String> {
        dice_matching_search(&dice, card_dice, query).iter().map(|die| die.name.clone()).collect()
    };
    assert_eq!(names("rey", &[]), ["Rey's Staff", "Rey", "Grey Jedi"]);
    assert_eq!(names("D3", &[]), ["Luke"], "ids match too, ignoring case");
    assert_eq!(names("", &["d3".to_string()]).len(), 3, "an empty search offers every die not on the card");
}
