//! File > Import Data, driven through real frames: read a file, accept the guessed mapping, review, import.

use gametable::app::harness::UiHarness;
use gametable::screens::gamedef::EditorModel;
use gametable::screens::gamedef::common::StableKeys;
use gametable::screens::gamedef::import_wizard::{ImportWizard, WizardResponse};
use gametable_core::models::GameDefinition;

const SOURCE: &str = r#"[
    {"code": "1", "name": "Roland", "pack": "core", "kind": "Investigator", "cost": 0, "img": "http://127.0.0.1:9/1.png"},
    {"code": "2", "name": "Daisy", "pack": "core", "kind": "Investigator", "cost": 2, "img": "http://127.0.0.1:9/2.png"},
    {"code": "3", "name": "Knife", "pack": "core", "kind": "Asset", "cost": 1, "img": "http://127.0.0.1:9/3.png"},
    {"code": "4", "name": "Flashlight", "pack": "core", "kind": "Asset", "cost": 2, "img": "http://127.0.0.1:9/4.png"},
    {"code": "5", "name": "Magnifier", "pack": "core", "kind": "Asset", "cost": 3, "img": "http://127.0.0.1:9/5.png"},
    {"code": "6", "name": "Dodge", "pack": "core", "kind": "Event", "cost": 1, "img": "http://127.0.0.1:9/6.png"}
]"#;

fn scratch_folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("gametable_import_wizard_test_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn model(folder: &std::path::Path) -> EditorModel {
    EditorModel {
        folder_path: folder.to_string_lossy().into_owned(),
        game: GameDefinition::new("test", "Test Game"),
        card_keys: StableKeys::default(),
    }
}

#[test]
fn a_file_is_imported_through_the_wizard_and_images_are_queued() {
    let folder = scratch_folder("flow");
    let source = folder.join("cards.json");
    std::fs::write(&source, SOURCE).unwrap();
    let model = model(&folder);
    let mut wizard = ImportWizard::for_development(source.to_str().unwrap(), &model.folder_path);
    let mut harness = UiHarness::new();

    let show = |harness: &mut UiHarness, wizard: &mut ImportWizard| -> WizardResponse {
        let mut response = None;
        harness.frame(|frame| response = Some(wizard.show(frame, &model)));
        response.unwrap()
    };
    assert!(matches!(show(&mut harness, &mut wizard), WizardResponse::Open));

    harness.click_region("gde:import:mapping:a2", &mut |frame| {
        wizard.show(frame, &model);
    });
    assert!(matches!(show(&mut harness, &mut wizard), WizardResponse::Open), "now on the review");

    let mut finished = None;
    harness.click_region("gde:import:review:a3", &mut |frame| {
        if let WizardResponse::Finished(request) = wizard.show(frame, &model) {
            finished = Some(request);
        }
    });
    let request = finished.expect("the import finished");
    assert_eq!(request.summary, "6 new, 0 changed");
    // The guess found the image address field, so every card's image is queued for its set folder.
    assert_eq!(request.downloads.len(), 6);
    assert_eq!(request.downloads[0].url, "http://127.0.0.1:9/1.png");
    assert_eq!(request.downloads[0].destination, folder.join("core").join("1.png"));

    let mut game = model.game.clone();
    request.plan.apply(&mut game);
    assert_eq!(game.cards().len(), 6);
    assert_eq!(game.sets[0].id, "core");
    assert!(
        game.tag_groups.iter().any(|group| group.name == "Kind" && group.tags == ["Investigator", "Asset", "Event"])
    );
    assert!(game.field_schema.iter().any(|field| field.key == "cost"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn cancelling_the_wizard_changes_nothing() {
    let folder = scratch_folder("cancel");
    let source = folder.join("cards.json");
    std::fs::write(&source, SOURCE).unwrap();
    let model = model(&folder);
    let mut wizard = ImportWizard::for_development(source.to_str().unwrap(), &model.folder_path);
    let mut harness = UiHarness::new();
    harness.frame(|frame| {
        wizard.show(frame, &model);
    });
    let mut cancelled = false;
    harness.click_region("gde:import:mapping:a1", &mut |frame| {
        cancelled |= matches!(wizard.show(frame, &model), WizardResponse::Cancelled);
    });
    assert!(cancelled);
    assert!(model.game.cards().is_empty());
    let _ = std::fs::remove_dir_all(&folder);
}
