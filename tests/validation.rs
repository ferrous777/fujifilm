//! Recipe loading and validation.

use std::path::Path;

use fuji2lr::recipe::{DynamicRange, Sensor};
use fuji2lr::{Simulation, load_recipes, load_single_recipe, parse_recipes};

fn err(yaml: &str) -> String {
    parse_recipes(yaml, "test.yaml").unwrap_err().to_string()
}

#[test]
fn bundled_recipes_load() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let recipes = load_recipes(&root.join("recipes/recipes.yaml")).unwrap();
    assert_eq!(recipes.len(), 41);
    assert_eq!(recipes[0].preset_name, "Kodachrome 25");
    assert_eq!(recipes[0].dynamic_range, DynamicRange::Dr200);
}

#[test]
fn example_recipe_loads() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let recipes = load_recipes(&root.join("examples/custom_recipe.yaml")).unwrap();
    assert!(!recipes.is_empty());
}

#[test]
fn minimal_recipe_gets_defaults() {
    let r = &parse_recipes(
        "recipes:\n  - preset_name: A\n    base_simulation: Provia\n",
        "t",
    )
    .unwrap()[0];
    assert_eq!(r.base_simulation, Simulation::Provia);
    assert_eq!(r.sensor_generation, Sensor::XTransIV);
    assert_eq!(r.dynamic_range, DynamicRange::Dr100);
    assert_eq!(r.color, 0);
}

#[test]
fn missing_recipes_key() {
    assert!(err("presets: []\n").contains("top-level 'recipes' key"));
}

#[test]
fn missing_file() {
    let e = load_recipes(Path::new("/no/such/file.yaml"))
        .unwrap_err()
        .to_string();
    assert!(e.contains("Recipe file not found"));
}

#[test]
fn missing_required_field() {
    let e = err("recipes:\n  - preset_name: A\n");
    assert!(
        e.contains("Recipe 'A'") && e.contains("base_simulation"),
        "{e}"
    );
}

#[test]
fn unknown_simulation() {
    let e = err("recipes:\n  - preset_name: A\n    base_simulation: Kodak\n");
    assert!(e.contains("Recipe 'A'") && e.contains("Kodak"), "{e}");
}

#[test]
fn unknown_key_rejected() {
    let e = err("recipes:\n  - preset_name: A\n    base_simulation: Provia\n    hue: 3\n");
    assert!(e.contains("hue"), "{e}");
}

#[test]
fn out_of_range_values() {
    let e = err(
        "recipes:\n  - preset_name: A\n    base_simulation: Provia\n    color: 9\n    tone_curve:\n      shadows: -3\n",
    );
    assert!(e.contains("[color] 9"), "{e}");
    assert!(e.contains("[tone_curve.shadows] -3"), "{e}");
}

#[test]
fn bad_dynamic_range() {
    let e =
        err("recipes:\n  - preset_name: A\n    base_simulation: Provia\n    dynamic_range: 300\n");
    assert!(e.contains("[dynamic_range] 300"), "{e}");
    let ok = parse_recipes(
        "recipes:\n  - preset_name: A\n    base_simulation: Provia\n    dynamic_range: Auto\n",
        "t",
    )
    .unwrap();
    assert_eq!(ok[0].dynamic_range, DynamicRange::Auto);
}

#[test]
fn every_bad_recipe_is_reported() {
    let e = err(
        "recipes:\n  - preset_name: A\n    base_simulation: Nope\n  - preset_name: B\n    base_simulation: Provia\n    clarity: 6\n",
    );
    assert!(e.contains("Recipe 'A'") && e.contains("Recipe 'B'"), "{e}");
}

#[test]
fn single_recipe_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one.yaml");
    std::fs::write(&path, "preset_name: One\nbase_simulation: Astia\n").unwrap();
    assert_eq!(load_single_recipe(&path).unwrap().preset_name, "One");
}
