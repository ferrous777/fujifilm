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
    assert_eq!(recipes.len(), 64);
    assert_eq!(recipes[0].preset_name, "Kodachrome 25");
    assert_eq!(recipes[0].dynamic_range, DynamicRange::Dr200);
    // Presets are written to files by name, so no two share one.
    let mut names: Vec<&str> = recipes.iter().map(|r| r.preset_name.as_str()).collect();
    names.sort_unstable();
    let count = names.len();
    names.dedup();
    assert_eq!(names.len(), count, "two presets share a name");
}

#[test]
fn the_studio_grades_use_the_grading_tools() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let recipes = load_recipes(&root.join("recipes/recipes.yaml")).unwrap();
    let studio: Vec<_> = recipes
        .iter()
        .filter(|r| r.group.as_deref() == Some("Fuji2LR — Studio Grades"))
        .collect();
    assert_eq!(studio.len(), 13);
    for recipe in &studio {
        let nodes = &recipe.grade.nodes;
        assert!(nodes.len() >= 2, "{}", recipe.preset_name);
        assert!(
            nodes.iter().all(|node| !node.name.is_empty()),
            "{}: every node says what it is for",
            recipe.preset_name
        );
        // A node that only marks a place for the next one is the only kind that may
        // change nothing itself.
        for (index, node) in nodes.iter().enumerate() {
            let marks = nodes.get(index + 1).is_some_and(|next| next.select.outside);
            assert!(
                !node.is_neutral() || marks,
                "{}: node '{}' does nothing",
                recipe.preset_name,
                node.name
            );
        }
    }
    // Between them they select by hue, by tone, by place, by subject and by depth.
    let any = |test: &dyn Fn(&fuji2lr::tools::Node) -> bool| {
        studio.iter().any(|r| r.grade.nodes.iter().any(test))
    };
    assert!(any(&|n| n.select.key.hue.is_some()));
    assert!(any(&|n| n.select.key.luminance.is_some()));
    assert!(any(&|n| n.select.window.is_some()));
    assert!(any(&|n| n.select.part.is_some()));
    assert!(any(&|n| n.select.depth.is_some()));
    assert!(any(&|n| n.select.from_photo));
    assert!(any(&|n| !n.effects.is_none()));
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
