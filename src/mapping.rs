//! Turns a Fujifilm recipe into Lightroom / Camera Raw develop settings.

use crate::profiles::is_monochrome;
use crate::recipe::{
    DynamicRange, GrainSize, Recipe, Sensor, Simulation, Strength, WhiteBalanceMode,
};

/// The eight HSL and grayscale-mixer colours, in Lightroom's order.
pub const HSL_COLORS: [&str; 8] = [
    "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple", "Magenta",
];

const RED: usize = 0;
const ORANGE: usize = 1;
const YELLOW: usize = 2;
const GREEN: usize = 3;
const AQUA: usize = 4;
const BLUE: usize = 5;

/// White balance in Lightroom terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LrWhiteBalance {
    AsShot,
    Custom { temperature: i64, tint: i64 },
}

/// Split toning used by the Sepia simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitToning {
    pub shadow_hue: i64,
    pub shadow_saturation: i64,
    pub highlight_hue: i64,
    pub highlight_saturation: i64,
    pub balance: i64,
}

/// Black-and-white conversion settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grayscale {
    /// Grayscale mixer values, indexed like [`HSL_COLORS`].
    pub mixer: [i64; 8],
    pub split_toning: Option<SplitToning>,
}

/// Hue, saturation and luminance adjustments for one colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hsl {
    pub hue: i64,
    pub saturation: i64,
    pub luminance: i64,
}

/// Every Camera Raw value a preset writes.
#[derive(Debug, Clone, PartialEq)]
pub struct DevelopSettings {
    /// Exposure offset in stops; `None` when no compensation is needed.
    pub exposure: Option<f64>,
    pub white_balance: LrWhiteBalance,
    pub contrast: i64,
    pub highlights: i64,
    pub shadows: i64,
    pub clarity: i64,
    pub vibrance: i64,
    pub saturation: i64,
    pub sharpness: i64,
    pub luminance_smoothing: i64,
    pub grain_amount: i64,
    pub grain_size: i64,
    pub grain_frequency: i64,
    /// Set for monochrome simulations.
    pub grayscale: Option<Grayscale>,
    /// Per-colour HSL adjustments, indexed like [`HSL_COLORS`]. Colour
    /// simulations only.
    pub hsl: Option<[Hsl; 8]>,
}

/// Fujifilm highlight/shadow (-2 to +4) to a Lightroom slider value.
pub fn map_tone(fuji: i64) -> i64 {
    match fuji {
        -2 => -36,
        -1 => -18,
        0 => 0,
        1 => 18,
        2 => 36,
        3 => 55,
        4 => 75,
        other => other * 18,
    }
}

/// Exposure offset that compensates for DR200/DR400 underexposure: log2(DR / 100).
pub fn dr_exposure_offset(dr: DynamicRange) -> f64 {
    match dr {
        DynamicRange::Dr100 | DynamicRange::Auto => 0.0,
        DynamicRange::Dr200 => 1.0,
        DynamicRange::Dr400 => 2.0,
    }
}

/// Fujifilm red/blue shift grid to Lightroom (temperature delta, tint delta).
/// The Fujifilm grid is rotated about 45 degrees from Lightroom's axes.
pub fn wb_shift_to_lr(shift_red: i64, shift_blue: i64) -> (i64, i64) {
    ((shift_red - shift_blue) * 120, (shift_red + shift_blue) * 2)
}

fn preset_temperature(mode: WhiteBalanceMode) -> i64 {
    match mode {
        WhiteBalanceMode::Auto | WhiteBalanceMode::Kelvin => 0,
        WhiteBalanceMode::Daylight => 5500,
        WhiteBalanceMode::Shade => 7500,
        WhiteBalanceMode::Fluorescent1 => 4000,
        WhiteBalanceMode::Fluorescent2 => 4500,
        WhiteBalanceMode::Fluorescent3 => 5000,
        WhiteBalanceMode::Incandescent => 2850,
        WhiteBalanceMode::Underwater => 6500,
    }
}

fn gray_mixer(sim: Simulation) -> [i64; 8] {
    let mut mix = [0; 8];
    match sim {
        Simulation::AcrosYe | Simulation::MonochromeYe => {
            mix[YELLOW] = 40;
            mix[GREEN] = 20;
            mix[BLUE] = -30;
        }
        Simulation::AcrosR | Simulation::MonochromeR => {
            mix[RED] = 50;
            mix[ORANGE] = 30;
            mix[GREEN] = -20;
            mix[BLUE] = -40;
        }
        Simulation::AcrosG | Simulation::MonochromeG => {
            mix[GREEN] = 50;
            mix[YELLOW] = 20;
            mix[RED] = -20;
            mix[BLUE] = -20;
        }
        _ => {}
    }
    mix
}

fn grain_amount(roughness: Strength) -> i64 {
    match roughness {
        Strength::Off => 0,
        Strength::Weak => 25,
        Strength::Strong => 50,
    }
}

fn grain_frequency(roughness: Strength) -> i64 {
    match roughness {
        Strength::Off => 0,
        Strength::Weak => 40,
        Strength::Strong => 70,
    }
}

/// Computes every develop setting for a validated recipe.
pub fn compute_develop_settings(recipe: &Recipe) -> DevelopSettings {
    let sim = recipe.base_simulation;
    let mono = is_monochrome(sim);
    let sensor = recipe.sensor_generation;

    let exposure = Some(dr_exposure_offset(recipe.dynamic_range)).filter(|e| *e != 0.0);

    let wb = &recipe.white_balance;
    let white_balance = if wb.mode == WhiteBalanceMode::Auto {
        LrWhiteBalance::AsShot
    } else {
        let base = wb
            .temperature
            .unwrap_or_else(|| preset_temperature(wb.mode));
        let (delta_temp, delta_tint) = wb_shift_to_lr(wb.shift_red, wb.shift_blue);
        LrWhiteBalance::Custom {
            temperature: base + delta_temp,
            tint: delta_tint,
        }
    };

    let (vibrance, saturation) = if mono {
        (0, 0)
    } else {
        (recipe.color * 6, recipe.color * 4)
    };

    let grayscale = mono.then(|| Grayscale {
        mixer: gray_mixer(sim),
        split_toning: (sim == Simulation::Sepia).then_some(SplitToning {
            shadow_hue: 47,
            shadow_saturation: 40,
            highlight_hue: 40,
            highlight_saturation: 25,
            balance: 0,
        }),
    });

    // Fujifilm clarity is much stronger than Lightroom's: x10, then damped by half.
    // X-Trans III has no clarity, so it becomes a contrast bump instead.
    let (clarity, contrast) = if sensor == Sensor::XTransIII && recipe.clarity != 0 {
        (0, recipe.clarity * 5)
    } else {
        (recipe.clarity * 5, 0)
    };

    let roughness = recipe.grain_effect.roughness;
    let grain_size = if roughness == Strength::Off {
        0
    } else {
        match recipe.grain_effect.size {
            GrainSize::Small => 25,
            GrainSize::Large => 60,
        }
    };

    let hsl = (!mono).then(|| {
        let mut lum = [0_i64; 8];
        match recipe.color_chrome_effect {
            Strength::Off => {}
            Strength::Weak => {
                lum[RED] = -15;
                lum[ORANGE] = -12;
                lum[YELLOW] = -10;
            }
            Strength::Strong => {
                lum[RED] = -30;
                lum[ORANGE] = -25;
                lum[YELLOW] = -20;
            }
        }
        match recipe.color_chrome_fx_blue {
            Strength::Off => {}
            Strength::Weak => {
                lum[BLUE] = -15;
                lum[AQUA] = -10;
            }
            Strength::Strong => {
                lum[BLUE] = -35;
                lum[AQUA] = -25;
            }
        }
        // X-Trans V renders blues more deeply; lift blue luminance to compensate.
        if sensor == Sensor::XTransV {
            lum[BLUE] += 8;
        }
        lum.map(|luminance| Hsl {
            hue: 0,
            saturation: 0,
            luminance,
        })
    });

    DevelopSettings {
        exposure,
        white_balance,
        contrast,
        highlights: map_tone(recipe.tone_curve.highlights),
        shadows: map_tone(recipe.tone_curve.shadows),
        clarity,
        vibrance,
        saturation,
        sharpness: (40 + recipe.sharpness * 8).max(0),
        luminance_smoothing: (recipe.noise_reduction * 8).max(0),
        grain_amount: grain_amount(roughness),
        grain_size,
        grain_frequency: grain_frequency(roughness),
        grayscale,
        hsl,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::{GrainEffect, Recipe, Simulation, WhiteBalance};

    fn base() -> Recipe {
        Recipe::new("Test", Simulation::ClassicChrome)
    }

    #[test]
    fn tone_curve_table() {
        assert_eq!(map_tone(-2), -36);
        assert_eq!(map_tone(0), 0);
        assert_eq!(map_tone(1), 18);
        assert_eq!(map_tone(4), 75);
    }

    #[test]
    fn dynamic_range_exposure() {
        let mut r = base();
        assert_eq!(compute_develop_settings(&r).exposure, None);
        r.dynamic_range = DynamicRange::Dr200;
        assert_eq!(compute_develop_settings(&r).exposure, Some(1.0));
        r.dynamic_range = DynamicRange::Dr400;
        assert_eq!(compute_develop_settings(&r).exposure, Some(2.0));
        r.dynamic_range = DynamicRange::Auto;
        assert_eq!(compute_develop_settings(&r).exposure, None);
    }

    #[test]
    fn white_balance_auto_and_shift() {
        assert_eq!(
            compute_develop_settings(&base()).white_balance,
            LrWhiteBalance::AsShot
        );
        let mut r = base();
        r.white_balance = WhiteBalance {
            mode: WhiteBalanceMode::Daylight,
            temperature: None,
            shift_red: 2,
            shift_blue: -5,
        };
        assert_eq!(
            compute_develop_settings(&r).white_balance,
            LrWhiteBalance::Custom {
                temperature: 5500 + 7 * 120,
                tint: -6
            }
        );
    }

    #[test]
    fn kelvin_uses_temperature() {
        let mut r = base();
        r.white_balance = WhiteBalance {
            mode: WhiteBalanceMode::Kelvin,
            temperature: Some(3200),
            ..Default::default()
        };
        assert_eq!(
            compute_develop_settings(&r).white_balance,
            LrWhiteBalance::Custom {
                temperature: 3200,
                tint: 0
            }
        );
    }

    #[test]
    fn color_to_vibrance_and_saturation() {
        let mut r = base();
        r.color = 3;
        let s = compute_develop_settings(&r);
        assert_eq!((s.vibrance, s.saturation), (18, 12));
    }

    #[test]
    fn monochrome_has_no_color_or_hsl() {
        let mut r = Recipe::new("Mono", Simulation::AcrosR);
        r.color = 4;
        r.color_chrome_effect = Strength::Strong;
        let s = compute_develop_settings(&r);
        assert_eq!((s.vibrance, s.saturation), (0, 0));
        assert!(s.hsl.is_none());
        let g = s.grayscale.expect("grayscale");
        assert_eq!(g.mixer, [50, 30, 0, -20, 0, -40, 0, 0]);
        assert!(g.split_toning.is_none());
    }

    #[test]
    fn sepia_split_toning() {
        let s = compute_develop_settings(&Recipe::new("Sepia", Simulation::Sepia));
        assert_eq!(s.grayscale.unwrap().split_toning.unwrap().shadow_hue, 47);
    }

    #[test]
    fn clarity_and_xtrans_iii_fallback() {
        let mut r = base();
        r.clarity = 3;
        let s = compute_develop_settings(&r);
        assert_eq!((s.clarity, s.contrast), (15, 0));
        r.sensor_generation = Sensor::XTransIII;
        let s = compute_develop_settings(&r);
        assert_eq!((s.clarity, s.contrast), (0, 15));
    }

    #[test]
    fn sharpness_and_noise_reduction() {
        let mut r = base();
        r.sharpness = -4;
        r.noise_reduction = -2;
        let s = compute_develop_settings(&r);
        assert_eq!(s.sharpness, 8);
        assert_eq!(s.luminance_smoothing, 0);
        r.noise_reduction = 3;
        assert_eq!(compute_develop_settings(&r).luminance_smoothing, 24);
    }

    #[test]
    fn grain() {
        let mut r = base();
        let s = compute_develop_settings(&r);
        assert_eq!((s.grain_amount, s.grain_size, s.grain_frequency), (0, 0, 0));
        r.grain_effect = GrainEffect {
            roughness: Strength::Strong,
            size: GrainSize::Large,
        };
        let s = compute_develop_settings(&r);
        assert_eq!(
            (s.grain_amount, s.grain_size, s.grain_frequency),
            (50, 60, 70)
        );
    }

    #[test]
    fn color_chrome_and_xtrans_v_blue() {
        let mut r = base();
        r.color_chrome_effect = Strength::Weak;
        r.color_chrome_fx_blue = Strength::Strong;
        let hsl = compute_develop_settings(&r).hsl.unwrap();
        assert_eq!(hsl[RED].luminance, -15);
        assert_eq!(hsl[BLUE].luminance, -35);
        assert_eq!(hsl[AQUA].luminance, -25);
        r.sensor_generation = Sensor::XTransV;
        assert_eq!(
            compute_develop_settings(&r).hsl.unwrap()[BLUE].luminance,
            -27
        );
    }
}
