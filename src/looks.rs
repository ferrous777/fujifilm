//! Film looks for the preview renderer: one per simulation, plus 3D LUTs to replace them.
//!
//! Adobe's Camera Matching profiles only exist inside Adobe's apps, so the preview needs looks
//! of its own. The built-in ones are hand-set starting points from how each simulation is
//! usually described (Classic Chrome's muted colour and hard shadows, Velvia's saturation,
//! Eterna's flat tone, and so on), applied relative to a Provia-like photo. They are meant to
//! be replaced by `.cube` LUTs fitted from camera JPEGs; see `fuji2lr-testset`.

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::recipe::Simulation;
use crate::render::{ab_to_chroma_hue, band_weights, hue_chroma_to_ab, s_curve, smoothstep};

/// A simulation's tone and colour character, applied in OkLab.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Extra S-curve contrast: positive is harder, negative softer.
    pub contrast: f32,
    /// Raises the black point (0..0.1), for faded, low-contrast looks.
    pub black_lift: f32,
    /// Overall chroma multiplier.
    pub saturation: f32,
    /// Per colour band (Lightroom's eight), hue shift in degrees.
    pub hue_shift: [f32; 8],
    /// Per colour band, chroma multiplier.
    pub band_saturation: [f32; 8],
    /// Per colour band, lightness change for saturated colours (-0.1..0.1).
    pub band_lightness: [f32; 8],
    /// OkLab a/b added in the shadows and in the highlights.
    pub shadow_tint: [f32; 2],
    pub highlight_tint: [f32; 2],
    /// Black and white: chroma is removed after the tone.
    pub monochrome: bool,
}

const ONES: [f32; 8] = [1.0; 8];
const ZEROS: [f32; 8] = [0.0; 8];

// Band order, as in Lightroom: red, orange, yellow, green, aqua, blue, purple, magenta.
impl Look {
    /// Changes nothing.
    pub fn identity() -> Look {
        Look {
            contrast: 0.0,
            black_lift: 0.0,
            saturation: 1.0,
            hue_shift: ZEROS,
            band_saturation: ONES,
            band_lightness: ZEROS,
            shadow_tint: [0.0; 2],
            highlight_tint: [0.0; 2],
            monochrome: false,
        }
    }

    /// The built-in approximation of a simulation.
    pub fn for_simulation(simulation: Simulation) -> Look {
        use Simulation::*;
        let base = Look::identity();
        match simulation {
            Provia => Look {
                contrast: 0.04,
                ..base
            },
            Velvia => Look {
                contrast: 0.14,
                saturation: 1.25,
                band_saturation: [1.12, 1.08, 1.05, 1.15, 1.08, 1.05, 1.05, 1.08],
                hue_shift: [0.0, 0.0, -3.0, -6.0, 0.0, -2.0, 0.0, 0.0],
                band_lightness: [0.0, 0.0, 0.0, -0.02, 0.0, -0.04, 0.0, 0.0],
                ..base
            },
            Astia => Look {
                contrast: -0.06,
                saturation: 1.08,
                band_saturation: [1.0, 0.92, 1.0, 1.05, 1.1, 1.12, 1.0, 1.0],
                band_lightness: [0.0, 0.02, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                ..base
            },
            ClassicChrome => Look {
                contrast: 0.12,
                saturation: 0.72,
                hue_shift: [6.0, 2.0, -4.0, -10.0, -6.0, -8.0, 0.0, 0.0],
                band_saturation: [0.8, 0.9, 0.75, 0.7, 0.85, 0.85, 0.8, 0.8],
                band_lightness: [-0.02, 0.0, 0.0, -0.02, 0.0, -0.03, 0.0, 0.0],
                shadow_tint: [-0.004, -0.008],
                highlight_tint: [0.002, 0.006],
                ..base
            },
            ClassicNegative => Look {
                contrast: 0.18,
                saturation: 0.85,
                hue_shift: [-4.0, 0.0, -6.0, 12.0, 6.0, -6.0, 0.0, 0.0],
                band_saturation: [0.95, 0.9, 0.75, 0.85, 0.9, 0.9, 0.9, 0.9],
                shadow_tint: [-0.012, -0.006],
                highlight_tint: [0.004, 0.009],
                ..base
            },
            ProNegHi => Look {
                contrast: 0.08,
                saturation: 0.9,
                band_saturation: [0.95, 0.95, 0.95, 0.9, 0.95, 0.95, 0.95, 0.95],
                ..base
            },
            ProNegStd => Look {
                contrast: -0.04,
                saturation: 0.85,
                black_lift: 0.01,
                ..base
            },
            Eterna => Look {
                contrast: -0.16,
                black_lift: 0.025,
                saturation: 0.66,
                hue_shift: [0.0, 0.0, -4.0, 6.0, 0.0, -4.0, 0.0, 0.0],
                shadow_tint: [-0.006, -0.004],
                ..base
            },
            EternaBleachBypass => Look {
                contrast: 0.26,
                saturation: 0.35,
                ..base
            },
            RealaAce => Look {
                contrast: 0.08,
                saturation: 1.04,
                hue_shift: [0.0, 0.0, -2.0, -4.0, 0.0, 0.0, 0.0, 0.0],
                ..base
            },
            NostalgicNegative => Look {
                contrast: 0.02,
                saturation: 0.95,
                hue_shift: [0.0, -2.0, -6.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                band_saturation: [1.0, 1.05, 1.05, 0.9, 0.9, 0.9, 1.0, 1.0],
                highlight_tint: [0.006, 0.018],
                ..base
            },
            Acros | AcrosYe | AcrosR | AcrosG => Look {
                contrast: 0.12,
                monochrome: true,
                ..base
            },
            Monochrome | MonochromeYe | MonochromeR | MonochromeG => Look {
                contrast: 0.05,
                monochrome: true,
                ..base
            },
            Sepia => Look {
                contrast: 0.0,
                monochrome: true,
                ..base
            },
        }
    }

    /// Applies the look to an OkLab colour.
    pub fn apply(&self, [l, a, b]: [f32; 3]) -> [f32; 3] {
        let mut l = s_curve(l, self.contrast);
        l = self.black_lift + l * (1.0 - self.black_lift);
        if self.monochrome {
            return [l, 0.0, 0.0];
        }
        let (mut c, mut hue) = ab_to_chroma_hue(a, b);
        let weights = band_weights(hue);
        let blend =
            |values: &[f32; 8]| -> f32 { weights.iter().zip(values).map(|(w, v)| w * v).sum() };
        let (dh, sat, dl) = (
            blend(&self.hue_shift),
            blend(&self.band_saturation),
            blend(&self.band_lightness),
        );
        hue += dh;
        c *= self.saturation * sat;
        l += dl * (c / 0.08).min(1.0);
        let [mut a, mut b] = hue_chroma_to_ab(hue, c);
        // Tints fade out toward pure black and pure white, which stay neutral.
        let t = smoothstep(0.2, 0.8, l);
        let ends = smoothstep(0.0, 0.12, l) * (1.0 - smoothstep(0.85, 1.0, l));
        a += (self.shadow_tint[0] * (1.0 - t) + self.highlight_tint[0] * t) * ends;
        b += (self.shadow_tint[1] * (1.0 - t) + self.highlight_tint[1] * t) * ends;
        [l, a, b]
    }
}

/// A 3D colour lookup table in the `.cube` format: sRGB in, sRGB out.
#[derive(Clone, Debug, PartialEq)]
pub struct Lut3d {
    pub size: usize,
    /// Red varies fastest, as in the file.
    pub table: Vec<[f32; 3]>,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
}

impl Lut3d {
    /// Reads a `.cube` file's text: `LUT_3D_SIZE`, optional `DOMAIN_MIN`/`DOMAIN_MAX`, and
    /// size³ rows of three numbers.
    pub fn parse(text: &str) -> Result<Lut3d> {
        let mut size = None;
        let mut domain_min = [0.0; 3];
        let mut domain_max = [1.0; 3];
        let mut table = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("TITLE") {
                continue;
            }
            let mut words = line.split_whitespace();
            let first = words.next().unwrap_or_default();
            let three = |words: std::str::SplitWhitespace| -> Result<[f32; 3]> {
                let v: Vec<f32> = words
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .with_context(|| format!("line {}", number + 1))?;
                v.try_into()
                    .map_err(|_| anyhow::anyhow!("line {}: expected three numbers", number + 1))
            };
            match first {
                "LUT_3D_SIZE" => {
                    size = Some(
                        words
                            .next()
                            .context("LUT_3D_SIZE needs a number")?
                            .parse::<usize>()?,
                    )
                }
                "LUT_1D_SIZE" => bail!("1D LUTs aren't supported; use a 3D .cube"),
                "DOMAIN_MIN" => domain_min = three(words)?,
                "DOMAIN_MAX" => domain_max = three(words)?,
                "LUT_3D_INPUT_RANGE" => {
                    let lo: f32 = words.next().context("range")?.parse()?;
                    let hi: f32 = words.next().context("range")?.parse()?;
                    domain_min = [lo; 3];
                    domain_max = [hi; 3];
                }
                _ if first
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit() || c == '-' || c == '.') =>
                {
                    table.push(three(line.split_whitespace())?);
                }
                _ => {} // Other keywords don't change the table.
            }
        }
        let size = size.context("missing LUT_3D_SIZE")?;
        if !(2..=256).contains(&size) {
            bail!("LUT_3D_SIZE {size} is out of range");
        }
        if table.len() != size * size * size {
            bail!(
                "expected {} rows for size {size}, found {}",
                size * size * size,
                table.len()
            );
        }
        Ok(Lut3d {
            size,
            table,
            domain_min,
            domain_max,
        })
    }

    pub fn load(path: &Path) -> Result<Lut3d> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Lut3d::parse(&text).with_context(|| format!("in {}", path.display()))
    }

    /// Writes the table as `.cube` text.
    pub fn to_cube(&self, title: &str) -> String {
        let mut out = format!("TITLE \"{title}\"\nLUT_3D_SIZE {}\n", self.size);
        if self.domain_min != [0.0; 3] || self.domain_max != [1.0; 3] {
            let [a, b, c] = self.domain_min;
            let [d, e, f] = self.domain_max;
            out += &format!("DOMAIN_MIN {a} {b} {c}\nDOMAIN_MAX {d} {e} {f}\n");
        }
        for [r, g, b] in &self.table {
            out += &format!("{r:.6} {g:.6} {b:.6}\n");
        }
        out
    }

    /// A table that maps every colour through `f`.
    ///
    /// # Panics
    /// If `size` is below 2: a table needs a point at each end of every axis.
    pub fn from_fn(size: usize, f: impl Fn([f32; 3]) -> [f32; 3]) -> Lut3d {
        assert!(
            size >= 2,
            "a 3D LUT needs at least 2 points per axis, not {size}"
        );
        let step = (size - 1) as f32;
        let mut table = Vec::with_capacity(size * size * size);
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    table.push(f([r as f32 / step, g as f32 / step, b as f32 / step]));
                }
            }
        }
        Lut3d {
            size,
            table,
            domain_min: [0.0; 3],
            domain_max: [1.0; 3],
        }
    }

    /// Looks up a colour with trilinear interpolation.
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let n = self.size - 1;
        let mut index = [0usize; 3];
        let mut frac = [0.0f32; 3];
        for c in 0..3 {
            let span = (self.domain_max[c] - self.domain_min[c]).max(1e-6);
            let t = ((rgb[c] - self.domain_min[c]) / span).clamp(0.0, 1.0) * n as f32;
            index[c] = (t.floor() as usize).min(n.saturating_sub(1));
            frac[c] = t - index[c] as f32;
        }
        let at = |r: usize, g: usize, b: usize| self.table[(b * self.size + g) * self.size + r];
        let mut out = [0.0; 3];
        for (corner, weight) in (0..8).map(|i| {
            let (dr, dg, db) = (i & 1, (i >> 1) & 1, (i >> 2) & 1);
            let w = [dr, dg, db]
                .iter()
                .zip(frac)
                .map(|(&d, f)| if d == 1 { f } else { 1.0 - f })
                .product::<f32>();
            (at(index[0] + dr, index[1] + dg, index[2] + db), w)
        }) {
            for c in 0..3 {
                out[c] += corner[c] * weight;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{linear_to_oklab, linear_to_srgb, oklab_to_linear, srgb_to_linear};

    fn chroma(lab: [f32; 3]) -> f32 {
        (lab[1] * lab[1] + lab[2] * lab[2]).sqrt()
    }

    #[test]
    fn identity_changes_nothing() {
        let colour = linear_to_oklab([0.4, 0.2, 0.1]);
        let out = Look::identity().apply(colour);
        for c in 0..3 {
            assert!((out[c] - colour[c]).abs() < 1e-5);
        }
    }

    #[test]
    fn looks_have_their_character() {
        let red = linear_to_oklab([0.5, 0.08, 0.05]);
        let c = |sim| chroma(Look::for_simulation(sim).apply(red));
        let provia = c(Simulation::Provia);
        assert!(c(Simulation::Velvia) > provia * 1.2, "Velvia is vivid");
        assert!(
            c(Simulation::ClassicChrome) < provia * 0.85,
            "Classic Chrome is muted"
        );
        assert!(
            c(Simulation::EternaBleachBypass) < provia * 0.5,
            "bleach bypass drains colour"
        );
        assert!(c(Simulation::Acros) == 0.0, "Acros is black and white");

        let shadow = linear_to_oklab([0.03; 3]);
        let soft = Look::for_simulation(Simulation::Eterna).apply(shadow)[0];
        let hard = Look::for_simulation(Simulation::ClassicNegative).apply(shadow)[0];
        assert!(
            soft > shadow[0] && hard < shadow[0],
            "Eterna lifts shadows; Classic Negative deepens them"
        );
    }

    #[test]
    fn every_simulation_has_a_look_that_keeps_greys_near_grey() {
        for sim in Simulation::ALL {
            let look = Look::for_simulation(sim);
            let out = look.apply(linear_to_oklab([0.18; 3]));
            assert!(
                chroma(out) < 0.02,
                "{sim} tints mid grey by {}",
                chroma(out)
            );
            assert!(
                (out[0] - 0.565).abs() < 0.1,
                "{sim} moves mid grey to {}",
                out[0]
            );
        }
    }

    #[test]
    fn pure_white_and_black_stay_neutral() {
        for sim in Simulation::ALL {
            for grey in [0.0, 1.0] {
                let out = Look::for_simulation(sim).apply(linear_to_oklab([grey; 3]));
                assert!(chroma(out) < 1e-3, "{sim} tints {grey} by {}", chroma(out));
            }
        }
    }

    #[test]
    fn cube_files_round_trip_and_interpolate() {
        let invert = Lut3d::from_fn(5, |[r, g, b]| [1.0 - r, 1.0 - g, 1.0 - b]);
        let parsed = Lut3d::parse(&invert.to_cube("Invert")).unwrap();
        assert_eq!(parsed.size, 5);
        for (a, b) in parsed.table.iter().zip(&invert.table) {
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 1e-5);
            }
        }
        // Between grid points, interpolation is exact for a linear map.
        let out = parsed.apply([0.3, 0.55, 0.9]);
        for (o, e) in out.iter().zip([0.7, 0.45, 0.1]) {
            assert!((o - e).abs() < 1e-5, "{out:?}");
        }
        // Out-of-range input clamps.
        assert_eq!(parsed.apply([-1.0, 2.0, 0.0]), [1.0, 0.0, 1.0]);
    }

    #[test]
    fn a_lut_baked_from_a_look_matches_the_look() {
        let look = Look::for_simulation(Simulation::ClassicChrome);
        let lut = Lut3d::from_fn(33, |rgb| {
            let lab = look.apply(linear_to_oklab(rgb.map(srgb_to_linear)));
            oklab_to_linear(lab).map(|c| linear_to_srgb(c.clamp(0.0, 1.0)))
        });
        let sample = [0.62, 0.41, 0.33];
        let direct = oklab_to_linear(look.apply(linear_to_oklab(sample.map(srgb_to_linear))))
            .map(|c| linear_to_srgb(c.clamp(0.0, 1.0)));
        let via_lut = lut.apply(sample);
        for c in 0..3 {
            assert!(
                (direct[c] - via_lut[c]).abs() < 0.01,
                "{direct:?} vs {via_lut:?}"
            );
        }
    }

    #[test]
    #[should_panic(expected = "at least 2 points")]
    fn a_table_needs_two_points_per_axis() {
        Lut3d::from_fn(1, |rgb| rgb);
    }

    #[test]
    fn bad_cube_files_are_refused() {
        assert!(
            Lut3d::parse("LUT_3D_SIZE 2\n0 0 0\n").is_err(),
            "too few rows"
        );
        assert!(Lut3d::parse("0 0 0\n").is_err(), "no size");
        assert!(Lut3d::parse("LUT_1D_SIZE 4\n").is_err());
        assert!(Lut3d::parse("LUT_3D_SIZE 2\n0 0 x\n").is_err());
    }
}
