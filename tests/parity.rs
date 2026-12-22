//! The Rust port must write exactly the presets the original Python tool wrote.
//!
//! `tests/fixtures/python_output/` holds the Python version's output (with fixed
//! IDs) for every recipe in `recipes/recipes.yaml` that the Python tool had, followed by the
//! edge cases in `tests/fixtures/edge_cases.yaml`. The graded looks (recipes with a `lut` or
//! `grade` nodes) came after it, so they have no Python output to match.

use std::path::Path;

use fuji2lr::{PresetIds, load_recipes, recipe_to_xmp};

fn fixed_ids() -> PresetIds {
    PresetIds {
        document_id: "xmp.did:DOC".into(),
        instance_id: "xmp.iid:INST".into(),
        preset_uuid: "UUID".into(),
    }
}

#[test]
fn matches_python_output_byte_for_byte() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut recipes = load_recipes(&root.join("recipes/recipes.yaml")).unwrap();
    recipes.retain(|r| !r.is_graded());
    recipes.extend(load_recipes(&root.join("tests/fixtures/edge_cases.yaml")).unwrap());

    let ids = fixed_ids();
    let mut checked = 0;
    for (i, recipe) in recipes.iter().enumerate() {
        let expected_path = root.join(format!("tests/fixtures/python_output/{i:02}.xmp"));
        let expected = std::fs::read_to_string(&expected_path)
            .unwrap_or_else(|e| panic!("{}: {e}", expected_path.display()));
        let actual = recipe_to_xmp(recipe, "Fuji2LR", &ids);
        assert_eq!(
            actual, expected,
            "preset '{}' ({i:02}.xmp) differs",
            recipe.preset_name
        );
        checked += 1;
    }
    assert_eq!(checked, 45);
}
