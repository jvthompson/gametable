//! The bulk form for several selected cards marks what differs between them: a tag only some of the cards
//! have shows as partial and a click gives it to all of them; a flag that differs is marked "(mixed)".

use gametable::app::Frame;
use gametable::app::harness::UiHarness;
use gametable::screens::gamedef::EditorModel;
use gametable::screens::gamedef::card_view_tab::CardViewTab;
use gametable::screens::gamedef::common::StableKeys;
use gametable_core::models::{CardDefinition, GameDefinition, TagGroup};

fn model() -> EditorModel {
    let mut game = GameDefinition::new("test", "Test Game");
    game.tag_groups.push(TagGroup {
        id: "type".into(),
        name: "Type".into(),
        tags: vec!["Hero".into(), "Villain".into()],
    });
    let mut first = CardDefinition::new("a", "A");
    first.types.push("Type|Hero".into());
    first.unownable = true;
    game.cards_mut().push(first);
    game.cards_mut().push(CardDefinition::new("b", "B"));
    let mut card_keys = StableKeys::default();
    card_keys.sync(game.cards().len());
    EditorModel { folder_path: std::env::temp_dir().to_string_lossy().into_owned(), game, card_keys }
}

fn has_region(harness: &UiHarness, id: &str) -> bool {
    harness.ui.recorded_regions.as_ref().unwrap().contains_key(id)
}

/// Draws the bulk form for every card, then clicks the region `click` if given.
fn draw_and_click(harness: &mut UiHarness, tab: &mut CardViewTab, model: &mut EditorModel, click: Option<&str>) {
    let mut draw = |frame: &mut Frame| tab.draw(frame, model, 0.0, 40.0, 1280.0, 680.0);
    harness.frame(|frame| draw(frame));
    if let Some(id) = click {
        harness.click_region(id, &mut draw);
    }
}

#[test]
fn a_tag_some_cards_have_is_given_to_all_by_a_click_and_taken_from_all_by_the_next() {
    let mut model = model();
    let mut tab = CardViewTab::new(&model.game);
    tab.select_all_for_development(&model);
    let mut harness = UiHarness::new();
    draw_and_click(&mut harness, &mut tab, &mut model, None);
    assert!(has_region(&harness, "cv:bulk:tag:type:1"), "the Hero chip is drawn in the bulk form");

    draw_and_click(&mut harness, &mut tab, &mut model, Some("cv:bulk:tag:type:1"));
    assert_eq!(model.game.cards()[0].types, ["Type|Hero"], "the card that had the tag is not given it twice");
    assert_eq!(model.game.cards()[1].types, ["Type|Hero"], "the other card now has it");

    draw_and_click(&mut harness, &mut tab, &mut model, Some("cv:bulk:tag:type:1"));
    assert!(model.game.cards().iter().all(|card| card.types.is_empty()), "every card lost it");
}

#[test]
fn a_flag_that_differs_between_the_cards_is_set_on_all_by_the_toggle() {
    let mut model = model();
    let mut tab = CardViewTab::new(&model.game);
    tab.select_all_for_development(&model);
    let mut harness = UiHarness::new();
    draw_and_click(&mut harness, &mut tab, &mut model, None);
    assert!(has_region(&harness, "cv:bulk:unownable"));
    // The first card is unownable and the second is not; the toggle shows the first card's value, so a
    // click turns it off for both.
    draw_and_click(&mut harness, &mut tab, &mut model, Some("cv:bulk:unownable"));
    assert!(model.game.cards().iter().all(|card| !card.unownable));
}
