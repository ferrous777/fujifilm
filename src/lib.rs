//! fuji2lr: converts Fujifilm in-camera film simulation recipes into Adobe
//! Lightroom XMP develop presets.

pub mod compare;
pub mod filmmode;
pub mod grade;
pub mod looks;
pub mod mapping;
pub mod profiles;
pub mod recipe;
pub mod render;
pub mod tools;
pub mod xmp;

pub use mapping::{DevelopSettings, compute_develop_settings};
pub use profiles::{camera_profile, is_monochrome};
pub use recipe::{Recipe, Simulation, load_recipes, load_single_recipe, parse_recipes};
pub use xmp::{PresetIds, PresetInfo, render_xmp, write_new_file, write_new_xmp, write_xmp};

/// The fuji2lr version, written into each preset's `xmp:CreatorTool`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Renders the XMP preset for one recipe.
pub fn recipe_to_xmp(recipe: &Recipe, default_group: &str, ids: &PresetIds) -> String {
    let settings = compute_develop_settings(recipe);
    render_xmp(
        &PresetInfo {
            preset_name: &recipe.preset_name,
            camera_profile: camera_profile(recipe.base_simulation),
            group: recipe.group.as_deref().unwrap_or(default_group),
            version: VERSION,
            ids,
        },
        &settings,
    )
}
