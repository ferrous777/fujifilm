//! What a node does to the pixels it selects: the controls of a grading desk, in the order a
//! colourist reaches for them.
//!
//! 1. Light, as the film lab sets it: exposure in stops, printer lights in points for red,
//!    green and blue, a colour temperature, and flare. These work in linear light, like more
//!    or less light through the lens or the printer.
//! 2. The colour wheels of the telecine: offset, lift, gamma and gain, each a push toward a
//!    colour and a master level. These work on the signal as displayed.
//! 3. Tone: contrast about a pivot, and a custom curve.
//! 4. Vectors: hue shift, a squeeze of hues toward one hue, saturation, and the curves that
//!    change hue, saturation or lightness by hue, by lightness or by saturation.
//! 5. Density: saturated colours get darker, as dyes do.
//!
//! Everything is neutral by default; a correction with nothing set returns the pixel it is
//! given.

use crate::render::{
    ab_to_chroma_hue, hue_chroma_to_ab, linear_to_oklab, linear_to_srgb, oklab_to_linear,
    srgb_to_linear,
};

use super::curve::Curve;
use super::{l_of_level, level_of, saturation_of};

/// Printer points to a stop: the lab's scale, on which twelve points double the light.
pub const POINTS_PER_STOP: f32 = 12.0;

/// One colour wheel: a push toward a hue, and a master level for all three channels.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Wheel {
    /// The OkLCh hue (degrees) the wheel is pushed toward.
    pub hue: f32,
    /// How far it is pushed; 0.05 is a clear tint.
    pub amount: f32,
    /// The ring around the wheel: raises or lowers red, green and blue together.
    pub level: f32,
}

impl Wheel {
    pub fn is_neutral(&self) -> bool {
        self.amount == 0.0 && self.level == 0.0
    }

    /// The wheel's setting for red, green and blue. The colour push adds no brightness of its
    /// own: what one channel gains the others lose.
    pub fn rgb(&self) -> [f32; 3] {
        if self.amount == 0.0 {
            return [self.level; 3];
        }
        let [a, b] = hue_chroma_to_ab(self.hue, 0.1);
        let grey = oklab_to_linear([0.75, 0.0, 0.0]);
        let colour = oklab_to_linear([0.75, a, b]);
        let mut push = [0.0; 3];
        for c in 0..3 {
            push[c] = colour[c] - grey[c];
        }
        let luma = 0.2126 * push[0] + 0.7152 * push[1] + 0.0722 * push[2];
        let push = push.map(|p| p - luma);
        let size = push.iter().fold(0.0_f32, |m, p| m.max(p.abs())).max(1e-6);
        push.map(|p| self.level + self.amount * p / size)
    }
}

/// Draws hues toward one hue: at 1 every selected colour takes that hue, at 0.5 each moves
/// half way. A negative amount spreads hues apart instead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Squeeze {
    pub toward: f32,
    pub amount: f32,
}

/// The adjustments of one node.
#[derive(Clone, Debug, PartialEq)]
pub struct Correction {
    /// Exposure in stops.
    pub exposure: f32,
    /// Printer lights for red, green and blue, in points: twelve to a stop, more is more
    /// light of that colour.
    pub printer_lights: [f32; 3],
    /// Warmer (positive) or cooler, -1 to 1.
    pub temperature: f32,
    /// Toward magenta (positive) or green, -1 to 1.
    pub tint: f32,
    /// Stray light: positive veils the picture and lifts the blacks, negative takes a veil
    /// away, deepening the shadows without clipping them. As a share of white.
    pub flare: f32,
    pub offset: Wheel,
    pub lift: Wheel,
    pub gamma: Wheel,
    pub gain: Wheel,
    /// Contrast about the pivot, -1 to 1.
    pub contrast: f32,
    /// The level (0 to 1, as displayed) that contrast leaves where it is.
    pub pivot: f32,
    /// A custom curve from level to level.
    pub tone: Curve,
    /// Turns every hue by this many degrees.
    pub hue_shift: f32,
    pub squeeze: Option<Squeeze>,
    /// Degrees of hue shift, by hue.
    pub hue_vs_hue: Curve,
    /// Overall saturation, as a multiplier.
    pub saturation: f32,
    /// Saturation for muted colours more than vivid ones, -1 to 1.
    pub vibrance: f32,
    /// Saturation multipliers by hue, by level and by saturation.
    pub hue_vs_sat: Curve,
    pub lum_vs_sat: Curve,
    pub sat_vs_sat: Curve,
    /// Lightness changes by hue and by saturation; 0.1 is a clear step.
    pub hue_vs_lum: Curve,
    pub sat_vs_lum: Curve,
    /// How much a fully saturated colour darkens, as dyes do; negative brightens.
    pub density: f32,
}

impl Default for Correction {
    fn default() -> Self {
        Correction {
            exposure: 0.0,
            printer_lights: [0.0; 3],
            temperature: 0.0,
            tint: 0.0,
            flare: 0.0,
            offset: Wheel::default(),
            lift: Wheel::default(),
            gamma: Wheel::default(),
            gain: Wheel::default(),
            contrast: 0.0,
            pivot: DEFAULT_PIVOT,
            tone: Curve::default(),
            hue_shift: 0.0,
            squeeze: None,
            hue_vs_hue: Curve::default(),
            saturation: 1.0,
            vibrance: 0.0,
            hue_vs_sat: Curve::default(),
            lum_vs_sat: Curve::default(),
            sat_vs_sat: Curve::default(),
            hue_vs_lum: Curve::default(),
            sat_vs_lum: Curve::default(),
            density: 0.0,
        }
    }
}

/// Where contrast pivots unless told: a little under the middle of the histogram, where
/// mid grey sits in a finished picture.
pub const DEFAULT_PIVOT: f32 = 0.45;

impl Correction {
    /// Whether the correction changes nothing.
    pub fn is_neutral(&self) -> bool {
        !self.has_light() && !self.has_tone() && !self.has_vectors()
    }

    fn has_light(&self) -> bool {
        self.exposure != 0.0
            || self.printer_lights != [0.0; 3]
            || self.temperature != 0.0
            || self.tint != 0.0
            || self.flare != 0.0
            || !self.offset.is_neutral()
            || !self.lift.is_neutral()
            || !self.gamma.is_neutral()
            || !self.gain.is_neutral()
    }

    fn has_tone(&self) -> bool {
        self.contrast != 0.0 || !self.tone.is_empty()
    }

    fn has_vectors(&self) -> bool {
        self.hue_shift != 0.0
            || self.squeeze.is_some_and(|s| s.amount != 0.0)
            || !self.hue_vs_hue.is_empty()
            || self.saturation != 1.0
            || self.vibrance != 0.0
            || !self.hue_vs_sat.is_empty()
            || !self.lum_vs_sat.is_empty()
            || !self.sat_vs_sat.is_empty()
            || !self.hue_vs_lum.is_empty()
            || !self.sat_vs_lum.is_empty()
            || self.density != 0.0
    }

    /// Works out what doesn't change from pixel to pixel, once.
    pub fn prepare(&self) -> Prepared<'_> {
        let warm = 2_f32.powf(0.35 * self.temperature.clamp(-1.0, 1.0));
        let green = 2_f32.powf(-0.25 * self.tint.clamp(-1.0, 1.0));
        let balance = [warm, green, 1.0 / warm];
        // A change of colour temperature isn't a change of exposure.
        let luma = 0.2126 * balance[0] + 0.7152 * balance[1] + 0.0722 * balance[2];
        let mut gains = [0.0; 3];
        for c in 0..3 {
            let stops = self.exposure + self.printer_lights[c] / POINTS_PER_STOP;
            gains[c] = 2_f32.powf(stops) * balance[c] / luma;
        }
        let wheels = [self.offset, self.lift, self.gamma, self.gain];
        Prepared {
            correction: self,
            light: self.has_light(),
            tone: self.has_tone(),
            vectors: self.has_vectors(),
            gains,
            shoulders: gains.map(|g| {
                if g > 1.0 {
                    1.0 - g.powf(-SHOULDER)
                } else {
                    0.0
                }
            }),
            wheels: wheels.iter().any(|w| !w.is_neutral()).then(|| Wheels {
                offset: self.offset.rgb(),
                lift: self.lift.rgb(),
                // The gamma wheel is a power: pushed up, the middle brightens.
                power: self.gamma.rgb().map(|g| 1.0 / (1.0 + g).max(0.1)),
                gain: self.gain.rgb().map(|g| (1.0 + g).max(0.0)),
            }),
            contrast: 2_f32.powf(self.contrast.clamp(-1.0, 1.0) * 1.5),
            pivot: l_of_level(self.pivot.clamp(0.05, 0.95)),
        }
    }

    /// Corrects one OkLab colour. For many pixels, [`Correction::prepare`] once instead.
    pub fn apply(&self, lab: [f32; 3]) -> [f32; 3] {
        self.prepare().apply(lab)
    }
}

/// How sharply added exposure rolls off into white: higher keeps the middle truer to a real
/// stop and bends later.
const SHOULDER: f32 = 3.0;

struct Wheels {
    offset: [f32; 3],
    lift: [f32; 3],
    power: [f32; 3],
    gain: [f32; 3],
}

/// A correction ready to run over pixels.
pub struct Prepared<'a> {
    correction: &'a Correction,
    light: bool,
    tone: bool,
    vectors: bool,
    gains: [f32; 3],
    shoulders: [f32; 3],
    wheels: Option<Wheels>,
    contrast: f32,
    pivot: f32,
}

impl Prepared<'_> {
    /// Corrects one OkLab colour.
    pub fn apply(&self, mut lab: [f32; 3]) -> [f32; 3] {
        if self.light {
            lab = self.light(lab);
        }
        if self.tone {
            lab = self.tone(lab);
        }
        if self.vectors {
            lab = self.vectors(lab);
        }
        lab
    }

    /// Exposure, printer lights, temperature and flare in linear light, then the wheels on
    /// the displayed signal.
    fn light(&self, lab: [f32; 3]) -> [f32; 3] {
        let c = self.correction;
        let mut rgb = oklab_to_linear(lab);
        for (ch, value) in rgb.iter_mut().enumerate() {
            let mut x = value.max(0.0) * self.gains[ch];
            if self.shoulders[ch] > 0.0 {
                // More light rolls off into white, as film and sensors do, so white stays
                // white and nothing clips.
                x /= (1.0 + self.shoulders[ch] * x.powf(SHOULDER)).powf(1.0 / SHOULDER);
            }
            if c.flare > 0.0 {
                x += c.flare * (1.0 - x);
            } else if c.flare < 0.0 {
                let veil = -c.flare;
                let cleared = (x - veil) / (1.0 - veil).max(1e-3);
                // Below the veil the shadows are pressed together, never cut off.
                x = if cleared >= veil {
                    cleared
                } else {
                    veil * ((cleared - veil) / veil).exp()
                };
            }
            if let Some(w) = &self.wheels {
                let mut v = linear_to_srgb(x) + w.offset[ch];
                v = w.gain[ch] * (v + w.lift[ch] * (1.0 - v));
                v = v.clamp(0.0, 1.0).powf(w.power[ch]);
                x = srgb_to_linear(v);
            }
            *value = x;
        }
        linear_to_oklab(rgb)
    }

    /// Contrast about the pivot and the custom curve, on lightness.
    fn tone(&self, [mut l, mut a, mut b]: [f32; 3]) -> [f32; 3] {
        let c = self.correction;
        if c.contrast != 0.0 {
            l = pivot_contrast(l, self.pivot, self.contrast);
            // Contrast carries colour with it, as it does on film and on a video signal.
            let colour = self.contrast.powf(0.35);
            a *= colour;
            b *= colour;
        }
        if !c.tone.is_empty() {
            let level = level_of(l);
            l = l_of_level(c.tone.at(level, level).clamp(0.0, 1.0));
        }
        [l, a, b]
    }

    /// Hue, saturation and lightness by vector. Every curve reads the colour as it came in,
    /// so two curves over the same range of hues act on the same pixels.
    fn vectors(&self, [mut l, a, b]: [f32; 3]) -> [f32; 3] {
        let c = self.correction;
        let (chroma_in, hue_in) = ab_to_chroma_hue(a, b);
        let sat_in = saturation_of(chroma_in);

        let mut hue = hue_in + c.hue_shift + c.hue_vs_hue.at(hue_in, 0.0);
        if let Some(squeeze) = c.squeeze {
            let away = (squeeze.toward - hue + 180.0).rem_euclid(360.0) - 180.0;
            hue += away * squeeze.amount.clamp(-1.0, 1.0);
        }

        let mut chroma = chroma_in;
        chroma *= 1.0 + c.vibrance * (1.0 - (chroma / 0.2).min(1.0));
        chroma *= c.saturation * c.hue_vs_sat.at(hue_in, 1.0) * c.sat_vs_sat.at(sat_in, 1.0);
        if !c.lum_vs_sat.is_empty() {
            chroma *= c.lum_vs_sat.at(level_of(l), 1.0);
        }
        let chroma = chroma.max(0.0);

        // A colour near grey has no hue worth trusting, so hue-led lightness fades out there.
        let colourful = (chroma_in / 0.08).min(1.0);
        l += c.hue_vs_lum.at(hue_in, 0.0) * colourful + c.sat_vs_lum.at(sat_in, 0.0);
        l *= 1.0 - c.density * (chroma / 0.25).min(1.0);

        let [a, b] = hue_chroma_to_ab(hue, chroma);
        [l, a, b]
    }
}

/// An S-curve of slope `gain` through `pivot`, which stays where it is, as do 0 and 1.
fn pivot_contrast(x: f32, pivot: f32, gain: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= pivot {
        pivot * (x / pivot).powf(gain)
    } else {
        1.0 - (1.0 - pivot) * ((1.0 - x) / (1.0 - pivot)).powf(gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab(srgb: [f32; 3]) -> [f32; 3] {
        linear_to_oklab(srgb.map(srgb_to_linear))
    }

    fn srgb(lab: [f32; 3]) -> [f32; 3] {
        oklab_to_linear(lab).map(|c| linear_to_srgb(c.clamp(0.0, 1.0)))
    }

    fn hue(lab: [f32; 3]) -> f32 {
        ab_to_chroma_hue(lab[1], lab[2]).1
    }

    fn chroma(lab: [f32; 3]) -> f32 {
        ab_to_chroma_hue(lab[1], lab[2]).0
    }

    /// The same colour, give or take rounding.
    fn same(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|c| (a[c] - b[c]).abs() < 1e-5)
    }

    const SAMPLES: [[f32; 3]; 6] = [
        [0.0; 3],
        [1.0; 3],
        [0.5; 3],
        [0.8, 0.3, 0.1],
        [0.1, 0.4, 0.9],
        [0.2, 0.7, 0.3],
    ];

    #[test]
    fn a_correction_with_nothing_set_returns_the_pixel() {
        let neutral = Correction::default();
        assert!(neutral.is_neutral());
        for sample in SAMPLES {
            assert_eq!(neutral.apply(lab(sample)), lab(sample));
        }
    }

    #[test]
    fn a_stop_of_exposure_doubles_the_light_in_the_middle_and_keeps_white() {
        let brighter = Correction {
            exposure: 1.0,
            ..Correction::default()
        };
        let grey = oklab_to_linear(brighter.apply(linear_to_oklab([0.1; 3])));
        assert!((grey[0] - 0.2).abs() < 0.005, "{grey:?}");
        let white = srgb(brighter.apply(lab([1.0; 3])));
        assert!(white.iter().all(|c| (c - 1.0).abs() < 2e-3), "{white:?}");
        // Brighter all the way up: nothing folds over on the shoulder.
        let mut last = -1.0;
        for step in 0..=50 {
            let l = brighter.apply(lab([step as f32 / 50.0; 3]))[0];
            assert!(l >= last, "level {step}");
            last = l;
        }
        let darker = Correction {
            exposure: -1.0,
            ..Correction::default()
        };
        let grey = oklab_to_linear(darker.apply(linear_to_oklab([0.4; 3])));
        assert!((grey[0] - 0.2).abs() < 1e-3, "{grey:?}");
    }

    #[test]
    fn twelve_printer_points_are_a_stop_and_one_channel_tints() {
        let points = Correction {
            printer_lights: [12.0; 3],
            ..Correction::default()
        };
        let stop = Correction {
            exposure: 1.0,
            ..Correction::default()
        };
        let sample = lab([0.4, 0.3, 0.2]);
        let (a, b) = (points.apply(sample), stop.apply(sample));
        for c in 0..3 {
            assert!((a[c] - b[c]).abs() < 1e-5);
        }
        let red = Correction {
            printer_lights: [4.0, 0.0, 0.0],
            ..Correction::default()
        };
        let out = srgb(red.apply(lab([0.5; 3])));
        assert!(out[0] > 0.52 && (out[1] - 0.5).abs() < 0.01, "{out:?}");
    }

    #[test]
    fn temperature_warms_without_brightening() {
        let warm = Correction {
            temperature: 0.5,
            ..Correction::default()
        };
        let out = warm.apply(lab([0.5; 3]));
        let rgb = srgb(out);
        assert!(rgb[0] > rgb[1] && rgb[1] > rgb[2], "{rgb:?}");
        assert!((out[0] - lab([0.5; 3])[0]).abs() < 0.02, "about as bright");
        let magenta = Correction {
            tint: 0.5,
            ..Correction::default()
        };
        let rgb = srgb(magenta.apply(lab([0.5; 3])));
        assert!(rgb[1] < rgb[0] && rgb[1] < rgb[2], "{rgb:?}");
    }

    #[test]
    fn flare_veils_the_blacks_and_taking_it_away_never_clips() {
        let veiled = Correction {
            flare: 0.05,
            ..Correction::default()
        };
        assert!(srgb(veiled.apply(lab([0.0; 3])))[0] > 0.15);
        let white = srgb(veiled.apply(lab([1.0; 3])));
        assert!((white[0] - 1.0).abs() < 2e-3, "white stays");

        let cleared = Correction {
            flare: -0.05,
            ..Correction::default()
        };
        let mut last = -1.0;
        for step in 0..=40 {
            let level = step as f32 / 40.0;
            let out = cleared.apply(lab([level; 3]))[0];
            assert!(out > last, "level {level} still separates");
            last = out;
        }
        assert!(cleared.apply(lab([0.3; 3]))[0] < lab([0.3; 3])[0], "deeper");
    }

    #[test]
    fn lift_moves_the_blacks_gain_the_whites_and_gamma_the_middle() {
        let level = |c: &Correction, v: f32| srgb(c.apply(lab([v; 3])))[1];
        let lift = Correction {
            lift: Wheel {
                level: 0.1,
                ..Wheel::default()
            },
            ..Correction::default()
        };
        assert!((level(&lift, 0.0) - 0.1).abs() < 5e-3);
        assert!((level(&lift, 1.0) - 1.0).abs() < 5e-3, "white is held");

        let gain = Correction {
            gain: Wheel {
                level: -0.2,
                ..Wheel::default()
            },
            ..Correction::default()
        };
        assert!((level(&gain, 1.0) - 0.8).abs() < 5e-3);
        assert!(level(&gain, 0.0).abs() < 5e-3, "black is held");

        let gamma = Correction {
            gamma: Wheel {
                level: 0.2,
                ..Wheel::default()
            },
            ..Correction::default()
        };
        assert!(level(&gamma, 0.5) > 0.54);
        assert!(level(&gamma, 0.0).abs() < 5e-3 && (level(&gamma, 1.0) - 1.0).abs() < 5e-3);

        let offset = Correction {
            offset: Wheel {
                level: 0.1,
                ..Wheel::default()
            },
            ..Correction::default()
        };
        assert!((level(&offset, 0.4) - 0.5).abs() < 5e-3, "everything moves");
    }

    #[test]
    fn a_wheel_pushes_toward_its_hue_without_adding_light() {
        let teal = Wheel {
            hue: 195.0,
            amount: 0.05,
            level: 0.0,
        };
        let push = teal.rgb();
        assert!(push[0] < 0.0 && push[1] > 0.0 && push[2] > 0.0, "{push:?}");
        let luma = 0.2126 * push[0] + 0.7152 * push[1] + 0.0722 * push[2];
        assert!(luma.abs() < 1e-4);

        let shadows = Correction {
            lift: teal,
            ..Correction::default()
        };
        let dark = shadows.apply(lab([0.15; 3]));
        assert!((hue(dark) - 195.0).abs() < 25.0, "hue {}", hue(dark));
        // Lift works on the shadows: white keeps clear of the tint.
        assert!(chroma(shadows.apply(lab([1.0; 3]))) < 3e-3);
        assert_eq!(Wheel::default().rgb(), [0.0; 3]);
    }

    #[test]
    fn contrast_turns_about_its_pivot() {
        let hard = Correction {
            contrast: 0.4,
            pivot: 0.4,
            ..Correction::default()
        };
        let level = |c: &Correction, v: f32| srgb(c.apply(lab([v; 3])))[0];
        assert!((level(&hard, 0.4) - 0.4).abs() < 2e-3, "the pivot stays");
        assert!(level(&hard, 0.2) < 0.2 && level(&hard, 0.7) > 0.7);
        assert!(level(&hard, 0.0).abs() < 1e-3 && (level(&hard, 1.0) - 1.0).abs() < 1e-3);
        // More contrast, more colour; less, less.
        let colour = lab([0.7, 0.4, 0.3]);
        assert!(chroma(hard.apply(colour)) > chroma(colour));
        let soft = Correction {
            contrast: -0.4,
            ..Correction::default()
        };
        assert!(level(&soft, 0.2) > 0.2 && level(&soft, 0.8) < 0.8);
        assert!(chroma(soft.apply(colour)) < chroma(colour));
        // Still rising everywhere at the strongest setting.
        let hardest = Correction {
            contrast: 1.0,
            ..Correction::default()
        };
        let levels: Vec<f32> = (0..=50).map(|i| level(&hardest, i as f32 / 50.0)).collect();
        assert!(levels.windows(2).all(|w| w[1] >= w[0]));
    }

    #[test]
    fn a_tone_curve_moves_levels_as_drawn() {
        let matte = Correction {
            tone: Curve::tone(&[[0.0, 0.08], [1.0, 0.95]]),
            ..Correction::default()
        };
        let black = srgb(matte.apply(lab([0.0; 3])));
        let white = srgb(matte.apply(lab([1.0; 3])));
        assert!((black[0] - 0.08).abs() < 2e-3 && (white[0] - 0.95).abs() < 2e-3);
    }

    #[test]
    fn hue_shift_turns_every_hue_and_a_curve_turns_only_its_own() {
        let turned = Correction {
            hue_shift: 30.0,
            ..Correction::default()
        };
        let green = lab([0.2, 0.7, 0.3]);
        assert!((hue(turned.apply(green)) - hue(green) - 30.0).abs() < 0.01);

        // Greens toward yellow, fenced so blue and red stay put.
        let autumn = Correction {
            hue_vs_hue: Curve::around(&[[100.0, 0.0], [140.0, -40.0], [180.0, 0.0]], 360.0),
            ..Correction::default()
        };
        assert!(hue(autumn.apply(green)) < hue(green) - 25.0);
        let blue = lab([0.1, 0.3, 0.9]);
        assert!((hue(autumn.apply(blue)) - hue(blue)).abs() < 0.01);
        assert!((autumn.apply(green)[0] - green[0]).abs() < 1e-6, "as light");
    }

    #[test]
    fn a_squeeze_gathers_hues_on_one_hue() {
        let gather = |amount| Correction {
            squeeze: Some(Squeeze {
                toward: 140.0,
                amount,
            }),
            ..Correction::default()
        };
        let lime = lab([0.6, 0.8, 0.1]);
        let teal = lab([0.1, 0.7, 0.6]);
        let spread = |c: &Correction| (hue(c.apply(teal)) - hue(c.apply(lime))).abs();
        let before = (hue(teal) - hue(lime)).abs();
        assert!((spread(&gather(0.5)) - before * 0.5).abs() < 0.5);
        assert!(spread(&gather(1.0)) < 0.01, "all one green");
        assert!(spread(&gather(-0.3)) > before, "spread apart");
        assert!((chroma(gather(1.0).apply(lime)) - chroma(lime)).abs() < 1e-5);
    }

    #[test]
    fn saturation_curves_work_by_hue_by_level_and_by_saturation() {
        let red = lab([0.8, 0.2, 0.2]);
        let blue = lab([0.2, 0.3, 0.8]);
        let no_blue = Correction {
            hue_vs_sat: Curve::around(&[[200.0, 1.0], [255.0, 0.2], [310.0, 1.0]], 360.0),
            ..Correction::default()
        };
        assert!(chroma(no_blue.apply(blue)) < chroma(blue) * 0.4);
        assert!((chroma(no_blue.apply(red)) - chroma(red)).abs() < 1e-5);

        // The film-like shape: colour thins out toward white.
        let filmic = Correction {
            lum_vs_sat: Curve::open(&[[0.6, 1.0], [1.0, 0.3]]),
            ..Correction::default()
        };
        let pale = lab([1.0, 0.85, 0.8]);
        let deep = lab([0.4, 0.1, 0.1]);
        assert!(chroma(filmic.apply(pale)) < chroma(pale) * 0.7);
        assert!((chroma(filmic.apply(deep)) - chroma(deep)).abs() < 1e-5);

        // Only the loudest colours are reined in.
        let tame = Correction {
            sat_vs_sat: Curve::open(&[[0.5, 1.0], [1.0, 0.6]]),
            ..Correction::default()
        };
        let loud = lab([1.0, 0.0, 0.0]);
        let quiet = lab([0.6, 0.5, 0.45]);
        assert!(chroma(tame.apply(loud)) < chroma(loud) * 0.85);
        assert!((chroma(tame.apply(quiet)) - chroma(quiet)).abs() < 1e-5);

        let grey = Correction {
            saturation: 0.0,
            ..Correction::default()
        };
        assert!(chroma(grey.apply(red)) < 1e-6);
    }

    #[test]
    fn hue_vs_lum_darkens_a_colour_and_leaves_greys() {
        let deep_sky = Correction {
            hue_vs_lum: Curve::around(&[[200.0, 0.0], [255.0, -0.12], [310.0, 0.0]], 360.0),
            ..Correction::default()
        };
        let sky = lab([0.3, 0.5, 0.9]);
        assert!(deep_sky.apply(sky)[0] < sky[0] - 0.08);
        assert!(same(deep_sky.apply(lab([0.6; 3])), lab([0.6; 3])));
    }

    #[test]
    fn density_darkens_the_saturated_and_vibrance_lifts_the_muted() {
        let dense = Correction {
            density: 0.2,
            ..Correction::default()
        };
        let red = lab([0.9, 0.1, 0.1]);
        assert!(dense.apply(red)[0] < red[0] - 0.05);
        assert!(same(dense.apply(lab([0.5; 3])), lab([0.5; 3])));

        let vibrant = Correction {
            vibrance: 0.5,
            ..Correction::default()
        };
        let muted = lab([0.55, 0.5, 0.45]);
        let gain = |c: [f32; 3]| chroma(vibrant.apply(c)) / chroma(c);
        assert!(gain(muted) > 1.3 && gain(red) < 1.1);
    }
}
