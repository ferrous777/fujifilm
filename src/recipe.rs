//! Recipe loading and validation.
//!
//! Recipes live in a YAML file under a top-level `recipes` key. Every recipe is
//! checked against the same rules as `schema/recipe_schema.json`: known keys
//! only, allowed simulation and mode names, and numeric ranges.

use std::fmt;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;

/// A Fujifilm film simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Simulation {
    Provia,
    Velvia,
    Astia,
    #[serde(rename = "Classic Chrome")]
    ClassicChrome,
    #[serde(rename = "Classic Negative")]
    ClassicNegative,
    #[serde(rename = "Pro Neg. Hi")]
    ProNegHi,
    #[serde(rename = "Pro Neg. Std")]
    ProNegStd,
    Eterna,
    #[serde(rename = "Eterna Bleach Bypass")]
    EternaBleachBypass,
    Acros,
    #[serde(rename = "Acros+Ye")]
    AcrosYe,
    #[serde(rename = "Acros+R")]
    AcrosR,
    #[serde(rename = "Acros+G")]
    AcrosG,
    Monochrome,
    #[serde(rename = "Monochrome+Ye")]
    MonochromeYe,
    #[serde(rename = "Monochrome+R")]
    MonochromeR,
    #[serde(rename = "Monochrome+G")]
    MonochromeG,
    #[serde(rename = "Reala Ace")]
    RealaAce,
    #[serde(rename = "Nostalgic Negative")]
    NostalgicNegative,
    Sepia,
}

impl Simulation {
    /// Every simulation, in the order the schema lists them.
    pub const ALL: [Simulation; 20] = [
        Self::Provia,
        Self::Velvia,
        Self::Astia,
        Self::ClassicChrome,
        Self::ClassicNegative,
        Self::ProNegHi,
        Self::ProNegStd,
        Self::Eterna,
        Self::EternaBleachBypass,
        Self::Acros,
        Self::AcrosYe,
        Self::AcrosR,
        Self::AcrosG,
        Self::Monochrome,
        Self::MonochromeYe,
        Self::MonochromeR,
        Self::MonochromeG,
        Self::RealaAce,
        Self::NostalgicNegative,
        Self::Sepia,
    ];

    /// The name used in recipe files and in the camera menus.
    pub fn name(self) -> &'static str {
        match self {
            Self::Provia => "Provia",
            Self::Velvia => "Velvia",
            Self::Astia => "Astia",
            Self::ClassicChrome => "Classic Chrome",
            Self::ClassicNegative => "Classic Negative",
            Self::ProNegHi => "Pro Neg. Hi",
            Self::ProNegStd => "Pro Neg. Std",
            Self::Eterna => "Eterna",
            Self::EternaBleachBypass => "Eterna Bleach Bypass",
            Self::Acros => "Acros",
            Self::AcrosYe => "Acros+Ye",
            Self::AcrosR => "Acros+R",
            Self::AcrosG => "Acros+G",
            Self::Monochrome => "Monochrome",
            Self::MonochromeYe => "Monochrome+Ye",
            Self::MonochromeR => "Monochrome+R",
            Self::MonochromeG => "Monochrome+G",
            Self::RealaAce => "Reala Ace",
            Self::NostalgicNegative => "Nostalgic Negative",
            Self::Sepia => "Sepia",
        }
    }
}

impl fmt::Display for Simulation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Sensor generation, which changes a few mappings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub enum Sensor {
    #[serde(rename = "X-Trans III")]
    XTransIII,
    #[default]
    #[serde(rename = "X-Trans IV")]
    XTransIV,
    #[serde(rename = "X-Trans V")]
    XTransV,
}

impl Sensor {
    pub fn name(self) -> &'static str {
        match self {
            Self::XTransIII => "X-Trans III",
            Self::XTransIV => "X-Trans IV",
            Self::XTransV => "X-Trans V",
        }
    }
}

/// Dynamic range setting as written in a recipe: 100, 200, 400 or "Auto".
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
enum RawDynamicRange {
    Percent(i64),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DynamicRange {
    #[default]
    Dr100,
    Dr200,
    Dr400,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub enum WhiteBalanceMode {
    #[default]
    Auto,
    Daylight,
    Shade,
    Fluorescent1,
    Fluorescent2,
    Fluorescent3,
    Incandescent,
    Underwater,
    Kelvin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub enum Strength {
    #[default]
    Off,
    Weak,
    Strong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub enum GrainSize {
    #[default]
    Small,
    Large,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WhiteBalance {
    #[serde(default)]
    pub mode: WhiteBalanceMode,
    pub temperature: Option<i64>,
    #[serde(default)]
    pub shift_red: i64,
    #[serde(default)]
    pub shift_blue: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToneCurve {
    #[serde(default)]
    pub highlights: i64,
    #[serde(default)]
    pub shadows: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrainEffect {
    #[serde(default)]
    pub roughness: Strength,
    #[serde(default)]
    pub size: GrainSize,
}

/// A recipe exactly as written in the YAML file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecipe {
    preset_name: String,
    base_simulation: Simulation,
    #[serde(default)]
    sensor_generation: Sensor,
    dynamic_range: Option<RawDynamicRange>,
    #[serde(default)]
    white_balance: WhiteBalance,
    #[serde(default)]
    tone_curve: ToneCurve,
    #[serde(default)]
    color: i64,
    #[serde(default)]
    sharpness: i64,
    #[serde(default)]
    noise_reduction: i64,
    #[serde(default)]
    clarity: i64,
    #[serde(default)]
    grain_effect: GrainEffect,
    #[serde(default)]
    color_chrome_effect: Strength,
    #[serde(default)]
    color_chrome_fx_blue: Strength,
    group: Option<String>,
    lut: Option<String>,
    grade: Option<Vec<crate::tools::spec::RawNode>>,
}

/// A validated recipe, ready for mapping.
#[derive(Debug, Clone)]
pub struct Recipe {
    pub preset_name: String,
    pub base_simulation: Simulation,
    pub sensor_generation: Sensor,
    pub dynamic_range: DynamicRange,
    pub white_balance: WhiteBalance,
    pub tone_curve: ToneCurve,
    pub color: i64,
    pub sharpness: i64,
    pub noise_reduction: i64,
    pub clarity: i64,
    pub grain_effect: GrainEffect,
    pub color_chrome_effect: Strength,
    pub color_chrome_fx_blue: Strength,
    /// Lightroom preset group; overrides the `--group` flag when set.
    pub group: Option<String>,
    /// A colour grade for the finished picture: a built-in grade's name (see
    /// [`crate::grade::Grade`]) or a `.cube` file beside the recipe file.
    pub lut: Option<String>,
    /// Grading nodes, run in order on the rendered picture, before `lut`. See
    /// [`crate::tools`].
    pub grade: crate::tools::Stack,
}

impl Recipe {
    /// Builds a minimal recipe with every optional setting at its default.
    pub fn new(preset_name: impl Into<String>, base_simulation: Simulation) -> Self {
        Self {
            preset_name: preset_name.into(),
            base_simulation,
            sensor_generation: Sensor::default(),
            dynamic_range: DynamicRange::default(),
            white_balance: WhiteBalance::default(),
            tone_curve: ToneCurve::default(),
            color: 0,
            sharpness: 0,
            noise_reduction: 0,
            clarity: 0,
            grain_effect: GrainEffect::default(),
            color_chrome_effect: Strength::Off,
            color_chrome_fx_blue: Strength::Off,
            group: None,
            lut: None,
            grade: crate::tools::Stack::default(),
        }
    }

    /// Whether the recipe carries something a Lightroom preset can't: a colour grade or
    /// grading nodes.
    pub fn is_graded(&self) -> bool {
        self.lut.is_some() || !self.grade.nodes.is_empty()
    }
}

fn check_range(errors: &mut Vec<String>, path: &str, value: i64, min: i64, max: i64) {
    if value < min || value > max {
        errors.push(format!(
            "[{path}] {value} is outside the allowed range {min} to {max}"
        ));
    }
}

impl TryFrom<RawRecipe> for Recipe {
    type Error = Vec<String>;

    fn try_from(raw: RawRecipe) -> Result<Self, Self::Error> {
        let mut errors = Vec::new();

        let dynamic_range = match raw.dynamic_range {
            None => DynamicRange::Dr100,
            Some(RawDynamicRange::Percent(100)) => DynamicRange::Dr100,
            Some(RawDynamicRange::Percent(200)) => DynamicRange::Dr200,
            Some(RawDynamicRange::Percent(400)) => DynamicRange::Dr400,
            Some(RawDynamicRange::Text(ref t)) if t == "Auto" => DynamicRange::Auto,
            Some(other) => {
                let shown = match other {
                    RawDynamicRange::Percent(n) => n.to_string(),
                    RawDynamicRange::Text(t) => format!("'{t}'"),
                };
                errors.push(format!(
                    "[dynamic_range] {shown} is not one of 100, 200, 400 or 'Auto'"
                ));
                DynamicRange::Dr100
            }
        };

        if let Some(t) = raw.white_balance.temperature {
            check_range(&mut errors, "white_balance.temperature", t, 2500, 10000);
        }
        check_range(
            &mut errors,
            "white_balance.shift_red",
            raw.white_balance.shift_red,
            -9,
            9,
        );
        check_range(
            &mut errors,
            "white_balance.shift_blue",
            raw.white_balance.shift_blue,
            -9,
            9,
        );
        check_range(
            &mut errors,
            "tone_curve.highlights",
            raw.tone_curve.highlights,
            -2,
            4,
        );
        check_range(
            &mut errors,
            "tone_curve.shadows",
            raw.tone_curve.shadows,
            -2,
            4,
        );
        check_range(&mut errors, "color", raw.color, -4, 4);
        check_range(&mut errors, "sharpness", raw.sharpness, -4, 4);
        check_range(&mut errors, "noise_reduction", raw.noise_reduction, -4, 4);
        check_range(&mut errors, "clarity", raw.clarity, -5, 5);
        let grade = crate::tools::spec::stack(&raw.grade.unwrap_or_default(), &mut errors);

        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Recipe {
            preset_name: raw.preset_name,
            base_simulation: raw.base_simulation,
            sensor_generation: raw.sensor_generation,
            dynamic_range,
            white_balance: raw.white_balance,
            tone_curve: raw.tone_curve,
            color: raw.color,
            sharpness: raw.sharpness,
            noise_reduction: raw.noise_reduction,
            clarity: raw.clarity,
            grain_effect: raw.grain_effect,
            color_chrome_effect: raw.color_chrome_effect,
            color_chrome_fx_blue: raw.color_chrome_fx_blue,
            group: raw.group,
            lut: raw.lut,
            grade,
        })
    }
}

/// Validates one recipe given as a YAML value. Returns readable errors.
fn parse_recipe(value: serde_norway::Value) -> Result<Recipe, Vec<String>> {
    let raw: RawRecipe =
        serde_norway::from_value(value).map_err(|e| vec![format!("[(root)] {e}")])?;
    Recipe::try_from(raw)
}

/// Parses and validates every recipe in YAML text with a top-level `recipes` key.
pub fn parse_recipes(yaml: &str, source: &str) -> Result<Vec<Recipe>> {
    let data: serde_norway::Value =
        serde_norway::from_str(yaml).with_context(|| format!("Could not read YAML in {source}"))?;

    let list = data
        .as_mapping()
        .and_then(|m| m.get("recipes"))
        .ok_or_else(|| anyhow!("Recipe file must contain a top-level 'recipes' key: {source}"))?;
    let list = list
        .as_sequence()
        .ok_or_else(|| anyhow!("The 'recipes' key must hold a list of recipes: {source}"))?;

    let mut recipes = Vec::with_capacity(list.len());
    let mut all_errors = Vec::new();

    for (index, value) in list.iter().enumerate() {
        let name = value
            .get("preset_name")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("<index {index}>"));
        match parse_recipe(value.clone()) {
            Ok(recipe) => recipes.push(recipe),
            Err(errors) => {
                all_errors.extend(errors.into_iter().map(|e| format!("Recipe '{name}': {e}")));
            }
        }
    }

    if !all_errors.is_empty() {
        bail!("Recipe validation failed:\n{}", all_errors.join("\n"));
    }
    Ok(recipes)
}

/// Loads and validates every recipe in a YAML file.
pub fn load_recipes(path: &Path) -> Result<Vec<Recipe>> {
    if !path.is_file() {
        bail!("Recipe file not found: {}", path.display());
    }
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("Could not read {}", path.display()))?;
    let recipes = parse_recipes(&text, &path.display().to_string())?;
    // A grade that can't be found is a mistake in the file, so it is told now, not later.
    for recipe in &recipes {
        if let Some(lut) = &recipe.lut {
            crate::grade::Luts::check(lut, path.parent())
                .with_context(|| format!("Recipe '{}': [lut]", recipe.preset_name))?;
        }
    }
    Ok(recipes)
}

/// Loads a YAML file holding a single recipe (no top-level `recipes` key).
pub fn load_single_recipe(path: &Path) -> Result<Recipe> {
    if !path.is_file() {
        bail!("Recipe file not found: {}", path.display());
    }
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("Could not read {}", path.display()))?;
    let value: serde_norway::Value = serde_norway::from_str(&text)
        .with_context(|| format!("Could not read YAML in {}", path.display()))?;
    if !value.is_mapping() {
        bail!("Expected a mapping in {}", path.display());
    }
    parse_recipe(value)
        .map_err(|errors| anyhow!("Recipe validation failed:\n{}", errors.join("\n")))
}
