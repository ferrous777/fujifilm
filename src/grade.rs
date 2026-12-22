//! Colour grades: finished looks built the way a colourist builds them, baked into 3D LUTs.
//!
//! A film simulation says which film is in the camera. A grade is what happens afterwards,
//! on the finished picture: the print stock, the toning, the lab process. Each built-in grade
//! is a short list of the moves colourists use, in the usual order:
//!
//! 1. Silver retention (bleach bypass): the picture is overlaid with its own luminance and
//!    loses colour, as film does when the silver is left in.
//! 2. The tone curve: contrast about middle grey, a midtone density, and where black and
//!    white land. Print film never reaches paper white, and a matte look never reaches black.
//! 3. Hue against hue, saturation and lightness, in Lightroom's eight colour bands.
//! 4. Skin protection: hues near the skin-tone line keep their hue and most of their colour,
//!    whatever the bands around them do.
//! 5. Saturation against luminance: colour thins out toward white and toward black.
//! 6. Density (subtractive saturation): the more saturated a colour, the darker it gets, as
//!    dyes behave. Digital saturation does the opposite and looks thin.
//! 7. Split toning: one tint in the shadows, another in the highlights, none at the ends.
//! 8. Contrast per channel: a mismatch between red, green and blue makes the colour balance
//!    cross over from shadows to highlights, which is much of a print stock's character.
//!
//! [`Grade::to_lut`] bakes a grade into a table that any `.cube` reader can use, and
//! `fuji2lr-luts` writes them out. A recipe names its grade with the `lut` key.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};

use crate::looks::Lut3d;
use crate::render::{
    ab_to_chroma_hue, band_weights, hue_chroma_to_ab, into_gamut, linear_to_oklab, linear_to_srgb,
    s_curve, smoothstep, srgb_to_linear,
};

/// Points per axis of a baked grade: the usual size for a creative LUT.
pub const LUT_SIZE: usize = 33;

/// The OkLCh hue (degrees) of the skin-tone line.
const SKIN_HUE: f32 = 55.0;

/// A finished look, applied to a rendered picture: sRGB in, sRGB out.
#[derive(Clone, Debug, PartialEq)]
pub struct Grade {
    pub name: &'static str,
    /// One line on what the grade is, for lists.
    pub about: &'static str,
    /// Silver retention, 0 to 1.
    pub bleach: f32,
    /// S-curve contrast about middle grey: positive is harder.
    pub contrast: f32,
    /// Midtone density: above 1 darkens the middle, below 1 opens it.
    pub gamma: f32,
    /// Where black and white land, as display (sRGB) levels from 0 to 1.
    pub black: f32,
    pub white: f32,
    /// Black and white: colour is removed before toning.
    pub monochrome: bool,
    /// Overall chroma multiplier.
    pub saturation: f32,
    /// Per colour band (Lightroom's eight): hue shift in degrees, chroma multiplier, and
    /// lightness change for saturated colours.
    pub hue_shift: [f32; 8],
    pub band_saturation: [f32; 8],
    pub band_lightness: [f32; 8],
    /// How far skin hues are kept out of the band moves and the overall saturation, 0 to 1.
    pub skin_protect: f32,
    /// How much colour is lost toward white and toward black, 0 to 1.
    pub highlight_desat: f32,
    pub shadow_desat: f32,
    /// How much a fully saturated colour darkens, 0 to about 0.3.
    pub density: f32,
    /// OkLab a/b added in the shadows and in the highlights.
    pub shadow_tint: [f32; 2],
    pub highlight_tint: [f32; 2],
    /// Extra S-curve contrast for red, green and blue.
    pub channel_contrast: [f32; 3],
}

const ONES: [f32; 8] = [1.0; 8];
const ZEROS: [f32; 8] = [0.0; 8];

impl Grade {
    /// Changes nothing.
    pub const NEUTRAL: Grade = Grade {
        name: "Neutral",
        about: "No grade.",
        bleach: 0.0,
        contrast: 0.0,
        gamma: 1.0,
        black: 0.0,
        white: 1.0,
        monochrome: false,
        saturation: 1.0,
        hue_shift: ZEROS,
        band_saturation: ONES,
        band_lightness: ZEROS,
        skin_protect: 0.0,
        highlight_desat: 0.0,
        shadow_desat: 0.0,
        density: 0.0,
        shadow_tint: [0.0; 2],
        highlight_tint: [0.0; 2],
        channel_contrast: [0.0; 3],
    };

    // Band order: red, orange, yellow, green, aqua, blue, purple, magenta. A positive hue
    // shift turns a band toward the next one (green toward aqua, blue toward purple).

    /// The built-in grades.
    pub const ALL: [Grade; 10] = [
        Grade {
            name: "Print Film",
            about: "Cinema print stock in the 2383 manner: dense blacks, a soft shoulder, warm highlights over cool shadows.",
            contrast: 0.16,
            gamma: 1.04,
            black: 0.012,
            white: 0.975,
            saturation: 0.96,
            hue_shift: [2.0, 0.0, -3.0, 6.0, 0.0, -6.0, 0.0, 0.0],
            band_saturation: [1.05, 1.0, 0.92, 0.85, 0.9, 0.95, 0.9, 0.95],
            band_lightness: [0.0, 0.0, 0.0, -0.02, 0.0, -0.03, 0.0, 0.0],
            skin_protect: 0.6,
            highlight_desat: 0.45,
            shadow_desat: 0.2,
            density: 0.10,
            shadow_tint: [-0.008, -0.006],
            highlight_tint: [0.004, 0.012],
            channel_contrast: [0.03, 0.0, -0.03],
            ..Grade::NEUTRAL
        },
        Grade {
            name: "Print Film Cool",
            about: "A cooler print stock in the 3513 manner: gentler contrast, green-cyan shadows, clean whites.",
            contrast: 0.10,
            gamma: 1.02,
            black: 0.015,
            white: 0.98,
            saturation: 0.92,
            hue_shift: [0.0, -2.0, -4.0, 4.0, 4.0, -4.0, 0.0, 0.0],
            band_saturation: [0.95, 0.95, 0.9, 0.95, 1.0, 0.95, 0.9, 0.9],
            skin_protect: 0.6,
            highlight_desat: 0.35,
            shadow_desat: 0.15,
            density: 0.08,
            shadow_tint: [-0.010, -0.002],
            highlight_tint: [-0.001, 0.005],
            channel_contrast: [-0.02, 0.02, 0.0],
            ..Grade::NEUTRAL
        },
        Grade {
            name: "Teal and Orange",
            about: "The blockbuster split: cool hues gather on teal, warm ones on orange, and skin stays skin.",
            contrast: 0.10,
            saturation: 1.04,
            hue_shift: [8.0, 0.0, -18.0, 28.0, 0.0, -34.0, -20.0, 0.0],
            band_saturation: [1.0, 1.1, 0.9, 0.85, 1.15, 1.0, 0.8, 0.8],
            band_lightness: [0.0, 0.01, 0.0, -0.02, -0.01, -0.02, 0.0, 0.0],
            skin_protect: 0.8,
            highlight_desat: 0.3,
            density: 0.06,
            shadow_tint: [-0.020, -0.012],
            highlight_tint: [0.008, 0.016],
            ..Grade::NEUTRAL
        },
        Grade {
            name: "Bleach Bypass",
            about: "Silver left in the print: hard contrast, thin colour, dense blacks, faces kept alive.",
            bleach: 0.6,
            contrast: 0.06,
            saturation: 0.9,
            skin_protect: 0.5,
            highlight_desat: 0.5,
            shadow_desat: 0.3,
            shadow_tint: [-0.003, -0.006],
            ..Grade::NEUTRAL
        },
        Grade {
            name: "Faded Matte",
            about: "An old print left in the sun: lifted blacks, soft whites, blue-green shadows under cream highlights.",
            contrast: -0.05,
            black: 0.07,
            white: 0.95,
            saturation: 0.82,
            hue_shift: [0.0, 0.0, 0.0, -8.0, 0.0, 0.0, 0.0, 0.0],
            band_saturation: [0.95, 1.0, 0.9, 0.8, 0.9, 0.9, 0.9, 0.9],
            skin_protect: 0.4,
            shadow_desat: 0.4,
            highlight_desat: 0.2,
            shadow_tint: [-0.006, -0.012],
            highlight_tint: [0.003, 0.012],
            ..Grade::NEUTRAL
        },
        Grade {
            name: "Cross Process",
            about: "Slide film through negative chemistry: yellow-green highlights, blue shadows, loud colour.",
            contrast: 0.12,
            saturation: 1.1,
            hue_shift: [0.0, 0.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            skin_protect: 0.5,
            density: 0.08,
            shadow_tint: [-0.004, -0.022],
            highlight_tint: [-0.008, 0.022],
            channel_contrast: [0.08, 0.05, -0.12],
            ..Grade::NEUTRAL
        },
        Grade {
            name: "Golden Hour",
            about: "Low sun: amber highlights, warm shadows, quieter blues.",
            contrast: 0.04,
            gamma: 0.97,
            saturation: 1.06,
            hue_shift: [0.0, 0.0, -6.0, -6.0, 0.0, 0.0, 0.0, 0.0],
            band_saturation: [1.0, 1.1, 1.1, 0.95, 0.85, 0.85, 0.9, 1.0],
            skin_protect: 0.5,
            highlight_desat: 0.2,
            density: 0.05,
            shadow_tint: [0.006, 0.002],
            highlight_tint: [0.008, 0.022],
            ..Grade::NEUTRAL
        },
        Grade {
            name: "Moonlight",
            about: "Day for night: a darker middle, thin colour, blue throughout and whites held back.",
            contrast: 0.08,
            gamma: 1.18,
            white: 0.94,
            saturation: 0.7,
            band_saturation: [0.8, 0.8, 0.85, 0.9, 1.0, 1.05, 1.0, 0.9],
            skin_protect: 0.3,
            shadow_desat: 0.3,
            shadow_tint: [-0.010, -0.022],
            highlight_tint: [-0.006, -0.010],
            ..Grade::NEUTRAL
        },
        Grade {
            name: "Selenium",
            about: "A selenium-toned silver print: black and white with cool purple shadows and clean highlights.",
            monochrome: true,
            contrast: 0.08,
            shadow_tint: [0.008, -0.012],
            highlight_tint: [0.001, 0.004],
            ..Grade::NEUTRAL
        },
        Grade {
            name: "Sepia Split",
            about: "A warm-toned silver print: black and white with brown shadows, cream highlights and a soft black.",
            monochrome: true,
            contrast: 0.04,
            black: 0.02,
            white: 0.98,
            shadow_tint: [0.005, 0.010],
            highlight_tint: [0.006, 0.022],
            ..Grade::NEUTRAL
        },
    ];

    /// The built-in grade of this name; capitals don't matter.
    pub fn named(name: &str) -> Option<&'static Grade> {
        Grade::ALL
            .iter()
            .find(|g| g.name.eq_ignore_ascii_case(name.trim()))
    }

    /// Grades one sRGB colour.
    pub fn apply(&self, srgb: [f32; 3]) -> [f32; 3] {
        let [mut l, a, b] = linear_to_oklab(srgb.map(|c| srgb_to_linear(c.clamp(0.0, 1.0))));
        let (mut c, mut hue) = ab_to_chroma_hue(a, b);

        if self.bleach > 0.0 {
            let overlay = if l < 0.5 {
                2.0 * l * l
            } else {
                1.0 - 2.0 * (1.0 - l) * (1.0 - l)
            };
            l += (overlay - l) * self.bleach;
            c *= 1.0 - 0.55 * self.bleach;
        }

        l = s_curve(l, self.contrast).clamp(0.0, 1.0).powf(self.gamma);
        // Black and white are display levels, so the lift is the size it looks.
        let level = linear_to_srgb(l * l * l);
        l = srgb_to_linear(self.black + (self.white - self.black) * level).cbrt();

        if self.monochrome {
            c = 0.0;
        } else {
            let weights = band_weights(hue);
            let blend =
                |values: &[f32; 8]| -> f32 { weights.iter().zip(values).map(|(w, v)| w * v).sum() };
            let from_skin = ((hue - SKIN_HUE + 180.0).rem_euclid(360.0) - 180.0).abs();
            let skin = self.skin_protect * (1.0 - smoothstep(12.0, 32.0, from_skin));
            hue += blend(&self.hue_shift) * (1.0 - skin);
            let band = 1.0 + (blend(&self.band_saturation) - 1.0) * (1.0 - skin);
            let overall = self.saturation + (1.0 - self.saturation) * 0.5 * skin;
            let by_tone = (1.0 - self.highlight_desat * smoothstep(0.6, 1.0, l))
                * (1.0 - self.shadow_desat * (1.0 - smoothstep(0.0, 0.35, l)));
            c *= overall * band * by_tone;
            let saturated = (c / 0.25).min(1.0);
            l *= 1.0 - self.density * saturated;
            l += blend(&self.band_lightness) * (c / 0.08).min(1.0);
        }

        // Tints fade out toward pure black and pure white, which stay neutral.
        let [mut a, mut b] = hue_chroma_to_ab(hue, c);
        let t = smoothstep(0.2, 0.8, l);
        let ends = smoothstep(0.0, 0.12, l) * (1.0 - smoothstep(0.85, 1.0, l));
        a += (self.shadow_tint[0] * (1.0 - t) + self.highlight_tint[0] * t) * ends;
        b += (self.shadow_tint[1] * (1.0 - t) + self.highlight_tint[1] * t) * ends;

        let rgb = into_gamut([l, a, b]).map(linear_to_srgb);
        let mut out = [0.0; 3];
        for i in 0..3 {
            out[i] = s_curve(rgb[i], self.channel_contrast[i]).clamp(0.0, 1.0);
        }
        out
    }

    /// Bakes the grade into a 3D LUT with `size` points per axis.
    pub fn to_lut(&self, size: usize) -> Lut3d {
        Lut3d::from_fn(size, |rgb| self.apply(rgb))
    }
}

/// Finds the LUT a recipe names, and keeps it for next time: a built-in grade by name, or a
/// `.cube` file, looked for beside the recipe file.
#[derive(Default)]
pub struct Luts {
    loaded: Mutex<HashMap<String, Arc<Lut3d>>>,
}

impl Luts {
    pub fn new() -> Self {
        Self::default()
    }

    /// The `.cube` file a recipe's `lut` means, when it isn't a built-in grade.
    pub fn file(name: &str, recipe_dir: Option<&Path>) -> PathBuf {
        let path = Path::new(name);
        match recipe_dir {
            Some(dir) if path.is_relative() => dir.join(path),
            _ => path.to_path_buf(),
        }
    }

    /// Checks that `name` is a built-in grade or a `.cube` file that exists, without
    /// reading the file.
    pub fn check(name: &str, recipe_dir: Option<&Path>) -> Result<()> {
        if Grade::named(name).is_some() {
            return Ok(());
        }
        let file = Luts::file(name, recipe_dir);
        if file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("cube"))
            && file.is_file()
        {
            return Ok(());
        }
        let names: Vec<&str> = Grade::ALL.iter().map(|g| g.name).collect();
        bail!(
            "'{name}' is not a built-in grade ({}) or a .cube file at {}",
            names.join(", "),
            file.display()
        );
    }

    /// The LUT for a recipe's `lut` value.
    pub fn get(&self, name: &str, recipe_dir: Option<&Path>) -> Result<Arc<Lut3d>> {
        let grade = Grade::named(name);
        let key = match grade {
            Some(grade) => grade.name.to_owned(),
            None => Luts::file(name, recipe_dir).display().to_string(),
        };
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lut) = loaded.get(&key) {
            return Ok(lut.clone());
        }
        let lut = match grade {
            Some(grade) => grade.to_lut(LUT_SIZE),
            None => {
                Luts::check(name, recipe_dir)?;
                Lut3d::load(&Luts::file(name, recipe_dir))
                    .with_context(|| format!("the LUT '{name}'"))?
            }
        };
        let lut = Arc::new(lut);
        loaded.insert(key, lut.clone());
        Ok(lut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab(srgb: [f32; 3]) -> [f32; 3] {
        linear_to_oklab(srgb.map(srgb_to_linear))
    }

    fn hue(srgb: [f32; 3]) -> f32 {
        let [_, a, b] = lab(srgb);
        ab_to_chroma_hue(a, b).1
    }

    fn chroma(srgb: [f32; 3]) -> f32 {
        let [_, a, b] = lab(srgb);
        ab_to_chroma_hue(a, b).0
    }

    #[test]
    fn the_neutral_grade_changes_nothing() {
        for rgb in [
            [0.0; 3],
            [1.0; 3],
            [0.5; 3],
            [0.8, 0.3, 0.1],
            [0.1, 0.4, 0.9],
        ] {
            let out = Grade::NEUTRAL.apply(rgb);
            for c in 0..3 {
                assert!((out[c] - rgb[c]).abs() < 2e-3, "{rgb:?} became {out:?}");
            }
        }
    }

    #[test]
    fn every_grade_keeps_greys_in_order_and_colours_in_range() {
        for grade in &Grade::ALL {
            let mut last = -1.0;
            for step in 0..=32 {
                let v = step as f32 / 32.0;
                let out = grade.apply([v; 3]);
                let l = lab(out)[0];
                assert!(l >= last - 1e-4, "{}: grey {v} goes darker", grade.name);
                last = l;
            }
            for rgb in [
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 1.0, 0.0],
            ] {
                let out = grade.apply(rgb);
                assert!(
                    out.iter().all(|c| (0.0..=1.0).contains(c)),
                    "{}: {rgb:?} became {out:?}",
                    grade.name
                );
            }
        }
    }

    #[test]
    fn grades_have_their_own_names_and_do_different_things() {
        let sample = [0.25, 0.45, 0.7];
        for (i, one) in Grade::ALL.iter().enumerate() {
            assert_eq!(Grade::named(&one.name.to_uppercase()), Some(one));
            for other in &Grade::ALL[i + 1..] {
                assert_ne!(one.name, other.name);
                let (x, y) = (one.apply(sample), other.apply(sample));
                let apart: f32 = (0..3).map(|c| (x[c] - y[c]).abs()).sum();
                assert!(apart > 0.01, "{} and {} look alike", one.name, other.name);
            }
        }
        assert_eq!(Grade::named("No such grade"), None);
    }

    #[test]
    fn a_split_tone_cools_the_shadows_and_warms_the_highlights() {
        let grade = Grade::named("Teal and Orange").unwrap();
        let [_, _, shadow_b] = lab(grade.apply([0.2; 3]));
        let [_, _, highlight_b] = lab(grade.apply([0.8; 3]));
        assert!(shadow_b < -0.005, "shadows lean blue: {shadow_b}");
        assert!(highlight_b > 0.005, "highlights lean yellow: {highlight_b}");
        // Black and white themselves stay neutral.
        assert!(chroma(grade.apply([0.0; 3])) < 2e-3);
        assert!(chroma(grade.apply([1.0; 3])) < 2e-3);
    }

    #[test]
    fn skin_keeps_its_hue_while_the_colours_around_it_move() {
        let grade = Grade::named("Teal and Orange").unwrap();
        let skin = [0.78, 0.57, 0.44];
        let turned = (hue(grade.apply(skin)) - hue(skin)).abs();
        assert!(turned < 6.0, "skin turned {turned} degrees");
        let sky = [0.3, 0.45, 0.85];
        let turned = hue(sky) - hue(grade.apply(sky));
        assert!(turned > 15.0, "blue moved {turned} degrees toward teal");
    }

    #[test]
    fn density_darkens_saturated_colours_and_leaves_greys() {
        let dense = Grade {
            density: 0.2,
            ..Grade::NEUTRAL
        };
        let red = [0.9, 0.1, 0.1];
        assert!(lab(dense.apply(red))[0] < lab(red)[0] - 0.05);
        let grey = dense.apply([0.5; 3]);
        assert!((grey[0] - 0.5).abs() < 2e-3, "{grey:?}");
    }

    #[test]
    fn bleach_bypass_is_harder_and_thinner() {
        let grade = Grade::named("Bleach Bypass").unwrap();
        let spread = |g: &Grade| lab(g.apply([0.75; 3]))[0] - lab(g.apply([0.25; 3]))[0];
        assert!(spread(grade) > spread(&Grade::NEUTRAL) + 0.05);
        let green = [0.2, 0.6, 0.3];
        assert!(chroma(grade.apply(green)) < chroma(green) * 0.8);
    }

    #[test]
    fn a_matte_grade_never_reaches_black() {
        let grade = Grade::named("Faded Matte").unwrap();
        let black = grade.apply([0.0; 3]);
        assert!(black.iter().all(|&c| c > 0.05), "{black:?}");
        let white = grade.apply([1.0; 3]);
        assert!(white.iter().all(|&c| c < 0.97), "{white:?}");
    }

    #[test]
    fn toned_black_and_white_has_no_colour_of_the_photo_left() {
        let grade = Grade::named("Selenium").unwrap();
        // Two colours of the same lightness come out the same.
        let [l, _, _] = lab([0.2, 0.6, 0.3]);
        let grey = crate::render::oklab_to_linear([l, 0.0, 0.0]).map(linear_to_srgb);
        let (from_green, from_grey) = (grade.apply([0.2, 0.6, 0.3]), grade.apply(grey));
        for c in 0..3 {
            assert!((from_green[c] - from_grey[c]).abs() < 5e-3);
        }
    }

    #[test]
    fn a_baked_grade_matches_the_grade() {
        let grade = Grade::named("Print Film").unwrap();
        let lut = grade.to_lut(LUT_SIZE);
        for sample in [[0.31, 0.52, 0.77], [0.8, 0.6, 0.45], [0.1, 0.12, 0.09]] {
            let (direct, baked) = (grade.apply(sample), lut.apply(sample));
            for c in 0..3 {
                assert!(
                    (direct[c] - baked[c]).abs() < 0.01,
                    "{direct:?} vs {baked:?}"
                );
            }
        }
    }

    #[test]
    fn luts_are_found_by_grade_name_or_as_a_file_beside_the_recipes() {
        let dir = tempfile::tempdir().unwrap();
        let invert = Lut3d::from_fn(2, |[r, g, b]| [1.0 - r, 1.0 - g, 1.0 - b]);
        std::fs::write(dir.path().join("invert.cube"), invert.to_cube("Invert")).unwrap();
        let luts = Luts::new();

        let built_in = luts.get("print film", None).unwrap();
        assert_eq!(built_in.size, LUT_SIZE);
        assert!(Arc::ptr_eq(
            &built_in,
            &luts.get("Print Film", None).unwrap()
        ));

        let file = luts.get("invert.cube", Some(dir.path())).unwrap();
        assert_eq!(file.apply([1.0, 0.0, 0.0]), [0.0, 1.0, 1.0]);

        let missing = luts.get("missing.cube", Some(dir.path())).unwrap_err();
        assert!(format!("{missing:#}").contains("Print Film"), "{missing:#}");
        assert!(Luts::check("Moonlight", None).is_ok());
        assert!(Luts::check("recipes.yaml", Some(dir.path())).is_err());
    }
}
