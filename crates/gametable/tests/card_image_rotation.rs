//! The card form's Rotate Image Left / Right buttons, in front of its Image field: each turns the
//! card's image file 90° on disk, driven through real frames.

use gametable::app::Frame;
use gametable::app::harness::UiHarness;
use gametable::data::image_resolver::{resolve_bare_image_path, unique_card_back_path_for};
use gametable::graphics::draw_list::{TextureId, TextureInfo};
use gametable::graphics::image_cache::ImageStatus;
use gametable::graphics::image_data::RgbaImage;
use gametable::screens::gamedef::EditorModel;
use gametable::screens::gamedef::card_view_tab::CardViewTab;
use gametable::screens::gamedef::common::StableKeys;
use gametable_core::models::{CardDefinition, GameDefinition, UNIQUE_CARD_BACK_ID};

const RED: [u8; 4] = [255, 0, 0, 255];

/// A game in its own temporary folder with one card, `card.png`: 40×20, white with a red
/// top-left pixel to follow the rotation.
fn model_with_one_card_image(folder_name: &str) -> (EditorModel, std::path::PathBuf) {
    let folder = std::env::temp_dir().join(format!("{folder_name}_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut pixels = vec![255u8; 40 * 20 * 4];
    pixels[0..4].copy_from_slice(&RED);
    RgbaImage { width: 40, height: 20, pixels }.save_png(&folder.join("card.png")).unwrap();

    let mut game = GameDefinition::new("test", "Test Game");
    let mut card = CardDefinition::new("card-one", "Card One");
    card.image_path = Some("card.png".to_string());
    game.cards_mut().push(card);
    let mut card_keys = StableKeys::default();
    card_keys.sync(game.cards().len());
    let model = EditorModel { folder_path: folder.to_string_lossy().into_owned(), game, card_keys };
    (model, folder)
}

fn region_ending_with(harness: &UiHarness, suffix: &str) -> String {
    harness.ui.recorded_regions.as_ref().unwrap().keys().find(|id| id.ends_with(suffix)).cloned().unwrap()
}

#[test]
fn the_rotate_buttons_turn_the_cards_image_file() {
    let (mut model, folder) = model_with_one_card_image("gametable_card_rotation");
    let image_file = folder.join("card.png");
    let image_path = resolve_bare_image_path(&model.folder_path, "card.png", None);
    let mut harness = UiHarness::new();
    // The harness has no GPU: stand in a texture for the card's picture.
    harness.images.put_ready_texture(&image_path, TextureInfo { id: TextureId(1), width: 40.0, height: 20.0 });
    let mut tab = CardViewTab::new(&model.game);
    tab.select_first(&model);
    let mut draw = |frame: &mut Frame| tab.draw(frame, &mut model, 0.0, 40.0, 1280.0, 680.0);
    harness.frame(|frame| draw(frame));
    let rotate_right = region_ending_with(&harness, ":rotateright");
    let rotate_left = region_ending_with(&harness, ":rotateleft");

    harness.click_region(&rotate_right, &mut draw);
    let turned_right = RgbaImage::load(&image_file).unwrap();
    assert_eq!((turned_right.width, turned_right.height), (20, 40));
    // Clockwise: the top-left pixel ends up top-right.
    assert_eq!(&turned_right.pixels[19 * 4..20 * 4], &RED);
    assert_ne!(harness.images.status(&image_path), Some(ImageStatus::Ready), "the old picture is dropped");

    harness.click_region(&rotate_left, &mut draw);
    harness.click_region(&rotate_left, &mut draw);
    let turned_left = RgbaImage::load(&image_file).unwrap();
    assert_eq!((turned_left.width, turned_left.height), (20, 40));
    // Counter-clockwise from the original: the top-left pixel ends up bottom-left.
    assert_eq!(&turned_left.pixels[39 * 20 * 4..39 * 20 * 4 + 4], &RED);

    // The game definition itself is untouched: the file keeps its name.
    assert_eq!(model.game.cards()[0].image_path.as_deref(), Some("card.png"));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_card_without_an_image_has_nothing_to_rotate() {
    let (mut model, folder) = model_with_one_card_image("gametable_card_rotation_none");
    model.game.cards_mut()[0].image_path = None;
    let mut harness = UiHarness::new();
    let mut tab = CardViewTab::new(&model.game);
    tab.select_first(&model);
    let mut draw = |frame: &mut Frame| tab.draw(frame, &mut model, 0.0, 40.0, 1280.0, 680.0);
    harness.frame(|frame| draw(frame));
    // The buttons are disabled, so they record no clickable region.
    let regions = harness.ui.recorded_regions.as_ref().unwrap();
    assert!(regions.keys().any(|id| id.ends_with(":choose")), "the card form is showing");
    assert!(!regions.keys().any(|id| id.ends_with(":rotateright") || id.ends_with(":rotateleft")));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_unique_card_back_has_its_own_rotate_buttons() {
    let (mut model, folder) = model_with_one_card_image("gametable_card_rotation_back");
    let back_path = unique_card_back_path_for(&resolve_bare_image_path(&model.folder_path, "card.png", None));
    std::fs::copy(folder.join("card.png"), &back_path).unwrap();
    let mut harness = UiHarness::new();
    let mut tab = CardViewTab::new(&model.game);
    tab.select_first(&model);

    // Not shown until the card back is Unique.
    {
        let mut draw = |frame: &mut Frame| tab.draw(frame, &mut model, 0.0, 40.0, 1280.0, 680.0);
        harness.frame(|frame| draw(frame));
    }
    assert!(!harness.ui.recorded_regions.as_ref().unwrap().keys().any(|id| id.ends_with(":rotatebackright")));

    model.game.cards_mut()[0].card_back_id = Some(UNIQUE_CARD_BACK_ID.to_string());
    let mut draw = |frame: &mut Frame| tab.draw(frame, &mut model, 0.0, 40.0, 1280.0, 680.0);
    harness.frame(|frame| draw(frame));
    let rotate_back_left = region_ending_with(&harness, ":rotatebackleft");
    harness.click_region(&rotate_back_left, &mut draw);

    let turned_back = RgbaImage::load(std::path::Path::new(&back_path)).unwrap();
    assert_eq!((turned_back.width, turned_back.height), (20, 40));
    assert_eq!(&turned_back.pixels[39 * 20 * 4..39 * 20 * 4 + 4], &RED);
    let front = RgbaImage::load(&folder.join("card.png")).unwrap();
    assert_eq!((front.width, front.height), (40, 20), "the front image is untouched");
    std::fs::remove_dir_all(&folder).unwrap();
}
