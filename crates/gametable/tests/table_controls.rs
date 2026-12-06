//! Phase 12 parity walk through `CONTROLS.md`'s game-table section, driven through real frames
//! with simulated mouse and keys on a two-seat Standard 52 practice table: piles (click to draw,
//! drag to peel, Alt+drag to move or deal into the hand), the board menu's widgets (Simple
//! Counter double-click halves and menu), Ctrl+click and Shift+box selection with Create Pile
//! Here, Tab arrows, Z, and Give to.

use std::collections::HashMap;

use gametable::app::harness::UiHarness;
use gametable::data::game_loader::load_standard_deck;
use gametable::table::{PracticeBackend, TableAction, TableOptions, TableScreen};
use gametable_core::models::{
    BoardWidgetInstance, BoardWidgetKind, CardInstance, CardZone, CustomDie, CustomDieColor, CustomGlyph,
    GameDefinition, PlayerInfo, PlayerRole,
};
use gametable_core::session::{DealOptions, Session, SessionEnvironment};

/// The shared deck in the left sidebar at 1280×720.
const DECK: (f32, f32) = (55.0, 284.0);
/// The middle of the local hand band (a single card fans at the centre).
const HAND_CARD: (f32, f32) = (695.0, 640.0);
const PILE_SPOT: (f32, f32) = (640.0, 300.0);

fn practice_table() -> TableScreen {
    practice_table_with(load_standard_deck())
}

fn practice_table_with(game: GameDefinition) -> TableScreen {
    let players = vec![
        PlayerInfo::new("seat1", "Ann", PlayerRole::Host, 0xFF45_5A64),
        PlayerInfo::new("seat2", "Bea", PlayerRole::Host, 0xFFE9_1E63),
    ];
    let empty = HashMap::new();
    let options = DealOptions {
        game,
        players,
        local_player_id: "seat1".to_string(),
        deck_configs_by_player_id: Some(&empty),
        shared_deck_configs_by_zone_id: None,
        is_local_practice: true,
    };
    let session = Session::deal_from_zones(options, SessionEnvironment::system());
    TableScreen::new(TableOptions {
        backend: Box::new(PracticeBackend { session }),
        is_mirrored: false,
        local_avatar_path: None,
        avatar_keys: HashMap::new(),
        leave_button_label: "Leave Game".to_string(),
        leave_confirmation_message: "Leave?".to_string(),
        can_save_game: false,
        can_kick_players: false,
        can_load_scenario: true,
        collection_mode: false,
        spectator: false,
        deck_store: None,
    })
}

fn frame(harness: &mut UiHarness, table: &mut TableScreen) {
    harness.frame(|frame| {
        table.update(frame, 1.0 / 60.0);
        table.draw(frame, 0.0, 0.0, 1280.0, 720.0);
    });
}

fn key(harness: &mut UiHarness, table: &mut TableScreen, key: &'static str) {
    harness.frame(|frame| {
        table.update(frame, 1.0 / 60.0);
        table.key_pressed(frame, key, false);
        table.draw(frame, 0.0, 0.0, 1280.0, 720.0);
    });
}

fn hover(harness: &mut UiHarness, table: &mut TableScreen, at: (f32, f32)) {
    harness.move_mouse(at.0, at.1);
    frame(harness, table);
    frame(harness, table);
}

fn click(harness: &mut UiHarness, table: &mut TableScreen, at: (f32, f32), button: u8, clicks: u8) {
    hover(harness, table, at);
    harness.press(at.0, at.1, button, clicks);
    frame(harness, table);
    harness.release(at.0, at.1, button);
    frame(harness, table);
    frame(harness, table);
}

fn drag(harness: &mut UiHarness, table: &mut TableScreen, from: (f32, f32), to: (f32, f32)) {
    hover(harness, table, from);
    harness.press(from.0, from.1, 1, 1);
    frame(harness, table);
    for step in 1..=8 {
        let t = step as f32 / 8.0;
        harness.move_mouse(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        frame(harness, table);
    }
    harness.release(to.0, to.1, 1);
    frame(harness, table);
    frame(harness, table);
}

/// Right-clicks `at`, then clicks each label in turn (submenus open on hover).
fn menu(harness: &mut UiHarness, table: &mut TableScreen, at: (f32, f32), labels: &[&str]) {
    click(harness, table, at, 2, 1);
    for label in labels {
        let rect = table.menu_item_rect(label).unwrap_or_else(|| panic!("menu item {label:?} is showing"));
        click(harness, table, (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0), 1, 1);
    }
}

fn cards_in(table: &TableScreen, zone: CardZone) -> Vec<CardInstance> {
    table.backend().session().state().cards().iter().filter(|card| card.zone == zone).cloned().collect()
}

fn widgets(table: &TableScreen, kind: BoardWidgetKind) -> Vec<BoardWidgetInstance> {
    table.backend().session().state().widgets().iter().filter(|widget| widget.kind == kind).cloned().collect()
}

/// Draws one card from the shared deck and drops it at `at` (Alt held: stacks onto a card there).
fn play_card(harness: &mut UiHarness, table: &mut TableScreen, at: (f32, f32), with_alt: bool) {
    hover(harness, table, DECK);
    key(harness, table, "1");
    if with_alt {
        harness.hold("lalt");
    }
    drag(harness, table, HAND_CARD, at);
    harness.let_go("lalt");
}

/// Plays three cards stacked into one pile at [`PILE_SPOT`].
fn build_pile(harness: &mut UiHarness, table: &mut TableScreen) {
    play_card(harness, table, PILE_SPOT, false);
    play_card(harness, table, PILE_SPOT, true);
    play_card(harness, table, PILE_SPOT, true);
    let on_table = cards_in(table, CardZone::Table);
    assert_eq!(on_table.len(), 3);
    assert_eq!(
        on_table.iter().filter(|card| card.stack_parent_id.is_some()).count(),
        2,
        "Alt+drop stacks: {on_table:?}"
    );
}

#[test]
fn clicking_a_pile_draws_its_top_card() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    build_pile(&mut harness, &mut table);
    let top = cards_in(&table, CardZone::Table).into_iter().max_by_key(|card| card.z_index).unwrap();
    click(&mut harness, &mut table, PILE_SPOT, 1, 1);
    let hand = cards_in(&table, CardZone::Hand);
    assert_eq!(hand.len(), 1, "a click draws one card");
    assert_eq!(hand[0].instance_id, top.instance_id, "the top card");
    assert_eq!(cards_in(&table, CardZone::Table).len(), 2);
}

#[test]
fn dragging_a_pile_peels_the_top_card_and_alt_moves_it_whole() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    build_pile(&mut harness, &mut table);

    // A plain drag peels off just the top card.
    drag(&mut harness, &mut table, PILE_SPOT, (400.0, 300.0));
    let loose: Vec<CardInstance> = cards_in(&table, CardZone::Table).into_iter().filter(|card| card.x < 0.45).collect();
    assert_eq!(loose.len(), 1, "one card peeled off");
    assert!(loose[0].stack_parent_id.is_none());

    // Alt + drag moves the remaining two-card pile together.
    harness.hold("lalt");
    drag(&mut harness, &mut table, PILE_SPOT, (850.0, 300.0));
    harness.let_go("lalt");
    let moved: Vec<CardInstance> = cards_in(&table, CardZone::Table).into_iter().filter(|card| card.x > 0.55).collect();
    assert_eq!(moved.len(), 2, "the whole pile moved");

    // Alt + drag the pile onto the hand deals every card into it.
    harness.hold("lalt");
    drag(&mut harness, &mut table, (850.0, 300.0), HAND_CARD);
    harness.let_go("lalt");
    assert_eq!(cards_in(&table, CardZone::Hand).len(), 2, "the pile went into the hand");
    assert_eq!(cards_in(&table, CardZone::Table).len(), 1);
}

#[test]
fn simple_counter_from_the_board_menu() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    let spot = (900.0, 250.0);
    menu(&mut harness, &mut table, spot, &["Widgets", "Simple Counter"]);
    let counters = widgets(&table, BoardWidgetKind::SimpleCounter);
    assert_eq!(counters.len(), 1, "a counter was created");
    assert_eq!(counters[0].value, 0.0);
    let value = |table: &TableScreen| widgets(table, BoardWidgetKind::SimpleCounter)[0].value;

    // Double-click the right half adds one, the left half takes one away (never below 0).
    click(&mut harness, &mut table, (spot.0 + 12.0, spot.1), 1, 2);
    click(&mut harness, &mut table, (spot.0 + 12.0, spot.1), 1, 2);
    assert_eq!(value(&table), 2.0);
    click(&mut harness, &mut table, (spot.0 - 12.0, spot.1), 1, 2);
    assert_eq!(value(&table), 1.0);
    click(&mut harness, &mut table, (spot.0 - 12.0, spot.1), 1, 2);
    click(&mut harness, &mut table, (spot.0 - 12.0, spot.1), 1, 2);
    assert_eq!(value(&table), 0.0, "clamped at the minimum");

    // Its menu: Increment, then Delete.
    menu(&mut harness, &mut table, spot, &["Increment"]);
    assert_eq!(value(&table), 1.0);
    menu(&mut harness, &mut table, spot, &["Delete"]);
    assert!(widgets(&table, BoardWidgetKind::SimpleCounter).is_empty(), "deleted");
}

#[test]
fn pass_turn_marks_the_current_player() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    menu(&mut harness, &mut table, (900.0, 250.0), &["Pass Turn To", "Bea"]);
    assert_eq!(table.backend().session().state().current_player_id.as_deref(), Some("seat2"));
    // In practice it also switches to playing as that seat, as clicking its avatar does.
    assert_eq!(table.backend().session().acting_player_id(), "seat2");
}

#[test]
fn ctrl_click_and_shift_box_select_then_create_pile_here() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    let spots = [(450.0, 250.0), (640.0, 250.0), (830.0, 250.0)];
    for spot in spots {
        play_card(&mut harness, &mut table, spot, false);
    }

    // Ctrl+click the first two, Shift+box the third.
    harness.hold("lctrl");
    click(&mut harness, &mut table, spots[0], 1, 1);
    click(&mut harness, &mut table, spots[1], 1, 1);
    harness.let_go("lctrl");
    harness.hold("lshift");
    drag(&mut harness, &mut table, (780.0, 150.0), (900.0, 350.0));
    harness.let_go("lshift");

    // The selection menu piles them all at the click.
    menu(&mut harness, &mut table, spots[1], &["Create Pile Here"]);
    let on_table = cards_in(&table, CardZone::Table);
    assert_eq!(on_table.len(), 3);
    assert_eq!(on_table.iter().filter(|card| card.stack_parent_id.is_some()).count(), 2, "{on_table:?}");

    // Esc clears the selection first; a plain click on empty table also clears it.
    key(&mut harness, &mut table, "escape");
}

#[test]
fn tab_drag_draws_an_arrow() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    harness.hold("tab");
    drag(&mut harness, &mut table, (500.0, 200.0), (800.0, 350.0));
    harness.let_go("tab");
    frame(&mut harness, &mut table);
    assert_eq!(widgets(&table, BoardWidgetKind::Arrow).len(), 1, "an arrow everyone can see");
    assert!(cards_in(&table, CardZone::Table).is_empty(), "no box selection or card move");
}

#[test]
fn tab_drag_from_your_own_table_card_draws_an_arrow_without_moving_it() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    play_card(&mut harness, &mut table, PILE_SPOT, false);
    let before = cards_in(&table, CardZone::Table);
    assert_eq!(before.len(), 1);
    harness.hold("tab");
    drag(&mut harness, &mut table, PILE_SPOT, (900.0, 400.0));
    harness.let_go("tab");
    frame(&mut harness, &mut table);
    assert_eq!(widgets(&table, BoardWidgetKind::Arrow).len(), 1, "an arrow from the card");
    let after = cards_in(&table, CardZone::Table);
    assert_eq!((after[0].x, after[0].y), (before[0].x, before[0].y), "the card stays put");
}

#[test]
fn tab_press_on_a_hand_card_does_not_pick_it_up() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    hover(&mut harness, &mut table, DECK);
    key(&mut harness, &mut table, "1");
    assert_eq!(cards_in(&table, CardZone::Hand).len(), 1);
    harness.hold("tab");
    drag(&mut harness, &mut table, HAND_CARD, PILE_SPOT);
    harness.let_go("tab");
    frame(&mut harness, &mut table);
    assert_eq!(cards_in(&table, CardZone::Hand).len(), 1, "the card stays in the hand");
    assert!(cards_in(&table, CardZone::Table).is_empty());
}

#[test]
fn flipping_a_held_card_flips_the_dragged_image_too() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    hover(&mut harness, &mut table, DECK);
    key(&mut harness, &mut table, "1");
    let hand_card = cards_in(&table, CardZone::Hand)[0].clone();

    hover(&mut harness, &mut table, HAND_CARD);
    harness.press(HAND_CARD.0, HAND_CARD.1, 1, 1);
    frame(&mut harness, &mut table);
    for step in 1..=8 {
        let t = step as f32 / 8.0;
        harness.move_mouse(HAND_CARD.0 + (PILE_SPOT.0 - HAND_CARD.0) * t, HAND_CARD.1 + (PILE_SPOT.1 - HAND_CARD.1) * t);
        frame(&mut harness, &mut table);
    }
    assert_eq!(table.dragged_card_faces(), [(hand_card.instance_id.clone(), hand_card.face_up)]);

    key(&mut harness, &mut table, "f");
    frame(&mut harness, &mut table);
    assert_eq!(
        table.dragged_card_faces(),
        [(hand_card.instance_id.clone(), !hand_card.face_up)],
        "the image under the pointer shows the flipped side"
    );

    harness.release(PILE_SPOT.0, PILE_SPOT.1, 1);
    frame(&mut harness, &mut table);
    frame(&mut harness, &mut table);
    assert_eq!(cards_in(&table, CardZone::Table)[0].face_up, !hand_card.face_up, "and it lands that way");
}

#[test]
fn z_sends_a_stack_to_the_back() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    play_card(&mut harness, &mut table, (600.0, 300.0), false);
    play_card(&mut harness, &mut table, (640.0, 300.0), false);
    let newest = cards_in(&table, CardZone::Table).into_iter().max_by_key(|card| card.z_index).unwrap();
    hover(&mut harness, &mut table, (660.0, 300.0));
    key(&mut harness, &mut table, "z");
    let lowest = cards_in(&table, CardZone::Table).into_iter().min_by_key(|card| card.z_index).unwrap();
    assert_eq!(lowest.instance_id, newest.instance_id, "the front card went to the back");
}

#[test]
fn give_to_asks_first() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    // Standard 52's shared deck deals unownable cards; a Card Library card belongs to its creator.
    // Played to the spot first to learn its table position, then sent back.
    play_card(&mut harness, &mut table, PILE_SPOT, false);
    let played = cards_in(&table, CardZone::Table)[0].clone();
    table.backend_mut().perform(TableAction::MoveToHand { instance_id: played.instance_id });
    let definition_id = table.game().cards()[0].id.clone();
    table.backend_mut().perform(TableAction::CreateCardFromLibrary { definition_id, x: played.x, y: played.y });
    frame(&mut harness, &mut table);
    let owned = |table: &TableScreen| cards_in(table, CardZone::Table)[0].owner_id.clone();
    assert_eq!(owned(&table).as_deref(), Some("seat1"));
    menu(&mut harness, &mut table, PILE_SPOT, &["Give to Bea"]);
    assert!(table.is_dialog_open(), "Give to asks first");
    assert_eq!(owned(&table).as_deref(), Some("seat1"));
    // As in the original, a confirmation has no Enter action; Escape cancels it.
    harness.key("return");
    frame(&mut harness, &mut table);
    assert!(table.is_dialog_open(), "Enter doesn't confirm");
    harness.key("escape");
    frame(&mut harness, &mut table);
    frame(&mut harness, &mut table);
    assert!(!table.is_dialog_open(), "Escape cancels");
    assert_eq!(owned(&table).as_deref(), Some("seat1"), "still ours");
}

/// Types into the quick chat box: Enter opens it, the field takes focus, then the text goes in.
fn open_quick_chat_and_type(harness: &mut UiHarness, table: &mut TableScreen, text: &str) {
    key(harness, table, "return");
    assert!(table.is_quick_chat_open(), "Enter opens quick chat");
    frame(harness, table);
    assert!(harness.type_text(text), "the quick chat field has the keyboard");
    frame(harness, table);
}

#[test]
fn enter_opens_quick_chat_and_enter_again_sends_and_opens_the_chat_panel() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    open_quick_chat_and_type(&mut harness, &mut table, "hello");
    assert!(!table.is_chat_open(), "the panel stays shut while typing");
    assert!(harness.key("return"), "the field takes Enter");
    frame(&mut harness, &mut table);
    assert!(!table.is_quick_chat_open(), "sending closes quick chat");
    assert!(table.is_chat_open(), "sending opens the chat panel");
    let lines = table.local_chat_lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "hello");
}

#[test]
fn quick_chat_runs_slash_commands() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    open_quick_chat_and_type(&mut harness, &mut table, "/roll d6");
    harness.key("return");
    frame(&mut harness, &mut table);
    let lines = table.local_chat_lines();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].text.starts_with("rolled d6: "), "got {:?}", lines[0].text);
}

#[test]
fn escape_dismisses_quick_chat_and_clears_its_text() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    open_quick_chat_and_type(&mut harness, &mut table, "never sent");
    assert!(harness.key("escape"), "the field takes Escape, so the game menu stays shut");
    frame(&mut harness, &mut table);
    frame(&mut harness, &mut table);
    assert!(!table.is_quick_chat_open(), "Escape closes quick chat");
    assert!(!table.is_chat_open());
    assert!(table.local_chat_lines().is_empty(), "nothing was sent");
    // Reopened, the box is empty: Enter straight away sends nothing.
    key(&mut harness, &mut table, "return");
    frame(&mut harness, &mut table);
    harness.key("return");
    frame(&mut harness, &mut table);
    assert!(!table.is_quick_chat_open());
    assert!(table.local_chat_lines().is_empty(), "the old text was thrown away");
    assert!(!table.is_chat_open(), "an empty Enter doesn't open the panel");
}

#[test]
fn rolling_several_dice_throws_them_posts_each_result_and_leaves_the_chat_shut() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    open_quick_chat_and_type(&mut harness, &mut table, "/roll 3d6");
    harness.key("return");
    frame(&mut harness, &mut table);
    frame(&mut harness, &mut table);
    assert!(!table.is_chat_open(), "the banner shows the result, so the chat stays shut");
    let shown = table.shown_dice_rolls();
    assert_eq!(shown.len(), 1, "the dice are thrown");
    let dice_roll = &shown[0];
    assert_eq!((dice_roll.sides, dice_roll.count()), (6, 3));
    let lines = table.local_chat_lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, dice_roll.chat_text(), "the chat has the same results as the dice");
    assert!(lines[0].text.starts_with(&format!("rolled 3d6: {} [", dice_roll.total())));
    // Rolling and gathering (2.5 s), the result (3 s) and the fade (0.3 s), at 60 frames a second.
    for _ in 0..(60 * 7) {
        frame(&mut harness, &mut table);
    }
    assert!(table.shown_dice_rolls().is_empty(), "the dice and banner go away by themselves");
}

/// The standard deck with custom dice: every card comes with two Luke dice and a Vader die.
fn custom_dice_game() -> GameDefinition {
    let mut game = load_standard_deck();
    game.uses_custom_dice = true;
    game.custom_glyphs = ["S", "C"]
        .iter()
        .zip(["Sword", "Coin"])
        .map(|(glyph_id, name)| CustomGlyph {
            glyph_id: glyph_id.to_string(),
            name: name.to_string(),
            image_path: None,
            colorable: true,
        })
        .collect();
    game.custom_dice = vec![
        CustomDie {
            id: "luke".into(),
            name: "Luke".into(),
            sides: 6,
            faces_text: "1S, 2S, 3S, 1C, 2C, 0".into(),
            color: CustomDieColor::PlayerColor,
        },
        CustomDie {
            id: "vader".into(),
            name: "Vader".into(),
            sides: 4,
            faces_text: "1S, 2S, 1C, 0".into(),
            color: CustomDieColor::Fixed(0xFFD32F2F),
        },
    ];
    for card in game.cards_mut() {
        card.dice = vec!["luke".into(), "luke".into(), "vader".into()];
    }
    game
}

/// Plays a card to [`PILE_SPOT`] and spawns its dice; returns the dice's screen centres.
fn spawn_dice(harness: &mut UiHarness, table: &mut TableScreen) -> Vec<(f32, f32)> {
    play_card(harness, table, PILE_SPOT, false);
    menu(harness, table, PILE_SPOT, &["Spawn Dice"]);
    frame(harness, table);
    table.hit_item_centers().into_iter().filter(|(kind, _, _)| *kind == "token").map(|(_, x, y)| (x, y)).collect()
}

fn log_messages(table: &TableScreen) -> Vec<String> {
    table.backend().session().state().log.iter().map(|entry| entry.message.clone()).collect()
}

#[test]
fn spawn_dice_puts_the_cards_dice_just_below_it_attached() {
    let mut harness = UiHarness::new();
    let mut table = practice_table_with(custom_dice_game());
    frame(&mut harness, &mut table);
    let centres = spawn_dice(&mut harness, &mut table);
    let card = cards_in(&table, CardZone::Table)[0].clone();
    let dice = widgets(&table, BoardWidgetKind::CustomDie);
    let die_ids: Vec<&str> = dice.iter().filter_map(|die| die.custom_die_id.as_deref()).collect();
    assert_eq!(die_ids, ["luke", "luke", "vader"]);
    assert!(dice.iter().all(|die| die.attached_card_id.as_deref() == Some(card.instance_id.as_str())));
    assert!(dice.iter().all(|die| die.y > card.y && die.value == 1.0 && die.roll_count == 0));
    assert_eq!(centres.len(), 3, "the dice are drawn and can be clicked");
    assert!(centres.iter().all(|&(_, y)| y > PILE_SPOT.1), "below the card on screen");
}

#[test]
fn double_click_rolls_a_die_and_turn_to_face_sets_one() {
    let mut harness = UiHarness::new();
    let mut table = practice_table_with(custom_dice_game());
    frame(&mut harness, &mut table);
    let centres = spawn_dice(&mut harness, &mut table);
    let first_id = widgets(&table, BoardWidgetKind::CustomDie)[0].instance_id.clone();
    let die = |table: &TableScreen| {
        widgets(table, BoardWidgetKind::CustomDie).into_iter().find(|die| die.instance_id == first_id).unwrap()
    };

    click(&mut harness, &mut table, centres[0], 1, 2);
    let rolled = die(&table);
    assert_eq!(rolled.roll_count, 1, "a double-click rolls");
    assert!((1.0..=6.0).contains(&rolled.value));
    assert!(
        log_messages(&table).iter().any(|message| message.starts_with("Ann rolled Luke: ")),
        "{:?}",
        log_messages(&table)
    );

    menu(&mut harness, &mut table, centres[0], &["Turn to Face", "6: Blank"]);
    let turned = die(&table);
    assert_eq!((turned.value, turned.roll_count), (6.0, 1), "turned, not rolled");
    assert!(log_messages(&table).iter().any(|message| message == "Ann turned Luke to Blank."));
}

#[test]
fn r_rolls_the_selected_dice_together() {
    let mut harness = UiHarness::new();
    let mut table = practice_table_with(custom_dice_game());
    frame(&mut harness, &mut table);
    let centres = spawn_dice(&mut harness, &mut table);
    harness.hold("lctrl");
    click(&mut harness, &mut table, centres[0], 1, 1);
    click(&mut harness, &mut table, centres[2], 1, 1);
    harness.let_go("lctrl");
    key(&mut harness, &mut table, "r");
    let roll_counts: Vec<i64> = widgets(&table, BoardWidgetKind::CustomDie).iter().map(|die| die.roll_count).collect();
    assert_eq!(roll_counts, [1, 0, 1], "only the selected dice rolled");
}

/// Clicks the confirm button of the Give Die / Remove Ownership dialog.
fn confirm_give_die(harness: &mut UiHarness, table: &mut TableScreen) {
    harness.click_region("table:confirmgivedie:a2", &mut |frame| {
        table.update(frame, 1.0 / 60.0);
        table.draw(frame, 0.0, 0.0, 1280.0, 720.0);
    });
}

#[test]
fn another_players_dice_cannot_be_used_until_given_to_them() {
    let mut harness = UiHarness::new();
    let mut table = practice_table_with(custom_dice_game());
    frame(&mut harness, &mut table);
    let centres = spawn_dice(&mut harness, &mut table);
    let first_id = widgets(&table, BoardWidgetKind::CustomDie)[0].instance_id.clone();
    let die = |table: &TableScreen| {
        widgets(table, BoardWidgetKind::CustomDie).into_iter().find(|die| die.instance_id == first_id).unwrap()
    };
    assert_eq!(die(&table).owner_id.as_deref(), Some("seat1"), "Ann spawned it, so it's hers");

    // Acting as Bea: double-click, right-click and R do nothing to Ann's die.
    table.backend_mut().session_mut().set_active_seat(Some("seat2"));
    frame(&mut harness, &mut table);
    click(&mut harness, &mut table, centres[0], 1, 2);
    click(&mut harness, &mut table, centres[0], 2, 1);
    assert!(table.menu_item_rect("Roll").is_none(), "no die menu on Ann's die");
    assert!(table.menu_item_rect("Card Library").is_some(), "just the table's own menu");
    harness.key("escape");
    frame(&mut harness, &mut table);
    assert!(table.menu_item_rect("Card Library").is_none());
    hover(&mut harness, &mut table, centres[0]);
    key(&mut harness, &mut table, "r");
    assert_eq!(die(&table).roll_count, 0);

    // Ann gives it to Bea (after confirming); then Bea can roll it.
    table.backend_mut().session_mut().set_active_seat(Some("seat1"));
    frame(&mut harness, &mut table);
    menu(&mut harness, &mut table, centres[0], &["Give to Bea"]);
    assert_eq!(die(&table).owner_id.as_deref(), Some("seat1"), "Give to asks first");
    confirm_give_die(&mut harness, &mut table);
    assert_eq!(die(&table).owner_id.as_deref(), Some("seat2"));
    assert!(log_messages(&table).iter().any(|message| message == "Ann gave the Luke die to Bea."));
    click(&mut harness, &mut table, centres[0], 1, 2);
    assert_eq!(die(&table).roll_count, 0, "Ann gave it away");
    table.backend_mut().session_mut().set_active_seat(Some("seat2"));
    frame(&mut harness, &mut table);
    click(&mut harness, &mut table, centres[0], 1, 2);
    assert_eq!(die(&table).roll_count, 1, "Bea rolls her die");

    // Bea releases it; Ann takes it back without being asked.
    menu(&mut harness, &mut table, centres[0], &["Remove Ownership"]);
    confirm_give_die(&mut harness, &mut table);
    assert_eq!(die(&table).owner_id, None);
    table.backend_mut().session_mut().set_active_seat(Some("seat1"));
    frame(&mut harness, &mut table);
    menu(&mut harness, &mut table, centres[0], &["Take Ownership"]);
    assert_eq!(die(&table).owner_id.as_deref(), Some("seat1"));
}

#[test]
fn dice_cannot_be_copied_or_recoloured() {
    let mut harness = UiHarness::new();
    let mut table = practice_table_with(custom_dice_game());
    frame(&mut harness, &mut table);
    spawn_dice(&mut harness, &mut table);
    let die = widgets(&table, BoardWidgetKind::CustomDie)[0].clone();
    table.backend_mut().perform(TableAction::DuplicateWidget {
        source_instance_id: die.instance_id.clone(),
        new_instance_id: "copy".into(),
        x: 0.5,
        y: 0.5,
    });
    table.backend_mut().perform(TableAction::SetWidgetColors {
        instance_id: die.instance_id.clone(),
        background_color: 0xFF000000,
        text_color: 0xFFFFFFFF,
    });
    let after = widgets(&table, BoardWidgetKind::CustomDie);
    assert_eq!(after.len(), 3, "no copy was made");
    assert_eq!(after[0].background_color, die.background_color, "not recoloured");
}

#[test]
fn a_rolled_die_is_thrown_for_everyone_then_returns() {
    let mut harness = UiHarness::new();
    let mut table = practice_table_with(custom_dice_game());
    frame(&mut harness, &mut table);
    let centres = spawn_dice(&mut harness, &mut table);
    assert!(table.thrown_custom_dice().is_empty(), "placing dice doesn't throw them");
    let rolled_id = widgets(&table, BoardWidgetKind::CustomDie)[0].instance_id.clone();
    click(&mut harness, &mut table, centres[0], 1, 2);
    assert_eq!(table.thrown_custom_dice(), [rolled_id], "the rolled die is in the air");
    // Thrown (1.6 s), lying where it fell (0.35 s), back to its place (0.55 s).
    for _ in 0..(60 * 3) {
        frame(&mut harness, &mut table);
    }
    assert!(table.thrown_custom_dice().is_empty(), "back on the table");
}

#[test]
fn reveal_a_card_from_hand_to_everyone_then_dismiss_it() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    hover(&mut harness, &mut table, DECK);
    key(&mut harness, &mut table, "1");
    let card = cards_in(&table, CardZone::Hand)[0].clone();
    let title = table.backend().session().definition(&card.definition_id).unwrap().card_title.clone();

    menu(&mut harness, &mut table, HAND_CARD, &["Reveal to...", "Everyone"]);
    assert!(log_messages(&table).contains(&format!("Ann revealed {title} from hand.")), "{:?}", log_messages(&table));
    assert_eq!(cards_in(&table, CardZone::Hand).len(), 1, "the card stays in hand");

    // In practice the window shows here, as the other players would see it, until dismissed.
    frame(&mut harness, &mut table);
    let dismiss = harness.region_center("table:cardReveal:dismiss").expect("the reveal window shows");
    for _ in 0..600 {
        frame(&mut harness, &mut table);
    }
    assert_eq!(table.card_reveals_showing_count(), 1, "it stays until dismissed");
    click(&mut harness, &mut table, dismiss, 1, 1);
    assert_eq!(table.card_reveals_showing_count(), 0, "dismissed");
}

#[test]
fn reveal_a_card_from_hand_to_one_player_keeps_it_out_of_the_log() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    hover(&mut harness, &mut table, DECK);
    key(&mut harness, &mut table, "1");
    menu(&mut harness, &mut table, HAND_CARD, &["Reveal to...", "Bea"]);
    assert!(log_messages(&table).contains(&"Ann revealed a card from hand to Bea.".to_string()));
}

#[test]
fn look_at_the_top_cards_of_a_deck_and_drag_one_out() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    let deck_cards = || cards_in(&table, CardZone::Zone);
    let mut in_deck = deck_cards();
    in_deck.sort_by_key(|card| std::cmp::Reverse(card.z_index));
    let top_three: Vec<String> = in_deck.iter().take(3).map(|card| card.instance_id.clone()).collect();

    menu(&mut harness, &mut table, DECK, &["Look at Top", "3 cards"]);
    let searches = table.backend().session().state().searches.clone();
    assert_eq!(searches.len(), 1, "the look shows as a search (the eye badge)");
    assert_eq!(searches[0].looked_at_instance_ids, top_three, "the top three, top first");
    assert!(log_messages(&table).iter().any(|line| line.ends_with("looked at the top 3 cards of the Deck.")));

    // Only those three are in the window; drag the second onto the table.
    frame(&mut harness, &mut table);
    for id in &top_three {
        assert!(harness.region_center(&format!("search:{id}")).is_some(), "{id} shows");
    }
    let tile = harness.region_center(&format!("search:{}", top_three[1])).unwrap();
    drag(&mut harness, &mut table, tile, PILE_SPOT);
    let played = cards_in(&table, CardZone::Table);
    assert_eq!(played.len(), 1, "the card went onto the table");
    assert_eq!(played[0].instance_id, top_three[1]);
    let still_looking = &table.backend().session().state().searches[0];
    assert_eq!(still_looking.looked_at_instance_ids, top_three, "no new card joins the look");

    // Close the window; the other two are still on top of the deck.
    let close = harness.region_center("search:close").expect("the window's close button");
    click(&mut harness, &mut table, close, 1, 1);
    assert!(table.backend().session().state().searches.is_empty());
    assert!(log_messages(&table).iter().any(|line| line.ends_with("finished looking at the top cards.")));
    hover(&mut harness, &mut table, DECK);
    key(&mut harness, &mut table, "2");
    let mut drawn: Vec<String> = cards_in(&table, CardZone::Hand).into_iter().map(|card| card.instance_id).collect();
    drawn.sort();
    let mut expected = vec![top_three[0].clone(), top_three[2].clone()];
    expected.sort();
    assert_eq!(drawn, expected);
}
