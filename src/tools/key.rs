//! The qualifier: a key pulled from a pixel's own hue, saturation and luminance.
//!
//! This is the HSL keyer of a grading desk. Each of the three parts is a range with a soft
//! edge; a pixel's place in the key is how far inside all the ranges it sits, from 0 (left
//! alone) to 1 (fully selected). A part that isn't given doesn't narrow the key, so a key
//! with only a luminance range is the "lum-only" qualifier colourists use for clean tonal
//! selections.

use crate::render::{ab_to_chroma_hue, smoothstep};

use super::{level_of, saturation_of};

/// A range of hues: `width` degrees centred on `center`, fading out over `soft` more degrees
/// on each side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HueRange {
    pub center: f32,
    pub width: f32,
    pub soft: f32,
}

impl HueRange {
    /// How far inside the range a hue is, 0 to 1.
    pub fn holds(&self, hue: f32) -> f32 {
        let away = ((hue - self.center + 180.0).rem_euclid(360.0) - 180.0).abs();
        let edge = self.width / 2.0;
        if self.soft <= 0.0 {
            return if away <= edge { 1.0 } else { 0.0 };
        }
        1.0 - smoothstep(edge, edge + self.soft, away)
    }
}

/// A range of saturation or luminance, 0 to 1: everything from `low` to `high`, fading out
/// over `soft` beyond each end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub low: f32,
    pub high: f32,
    pub soft: f32,
}

impl Band {
    /// How far inside the range a value is, 0 to 1.
    pub fn holds(&self, value: f32) -> f32 {
        if self.soft <= 0.0 {
            return if value >= self.low && value <= self.high {
                1.0
            } else {
                0.0
            };
        }
        // An end at the limit of the scale has nothing beyond it to fade into.
        let above = if self.low <= 0.0 {
            1.0
        } else {
            smoothstep(self.low - self.soft, self.low, value)
        };
        let below = if self.high >= 1.0 {
            1.0
        } else {
            1.0 - smoothstep(self.high, self.high + self.soft, value)
        };
        above * below
    }
}

/// A key from hue, saturation and luminance. The default key selects everything.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Key {
    pub hue: Option<HueRange>,
    /// Saturation, 0 (grey) to 1 (the most vivid colours a screen shows).
    pub saturation: Option<Band>,
    /// Luminance as a display level, 0 (black) to 1 (white), as a histogram shows it.
    pub luminance: Option<Band>,
}

/// Below this chroma a colour is too close to grey for its hue to mean anything, so a hue
/// key lets go of it; by the second figure the hue counts in full.
const HUE_FLOOR: [f32; 2] = [0.008, 0.02];

impl Key {
    /// Whether the key selects every pixel.
    pub fn is_open(&self) -> bool {
        self.hue.is_none() && self.saturation.is_none() && self.luminance.is_none()
    }

    /// How strongly an OkLab colour is selected, 0 to 1.
    pub fn matte(&self, [l, a, b]: [f32; 3]) -> f32 {
        if self.is_open() {
            return 1.0;
        }
        let (chroma, hue) = ab_to_chroma_hue(a, b);
        let mut matte = 1.0;
        if let Some(range) = &self.hue {
            matte *= range.holds(hue) * smoothstep(HUE_FLOOR[0], HUE_FLOOR[1], chroma);
        }
        if let Some(band) = &self.saturation {
            matte *= band.holds(saturation_of(chroma));
        }
        if let Some(band) = &self.luminance {
            matte *= band.holds(level_of(l));
        }
        matte
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{linear_to_oklab, srgb_to_linear};

    fn lab(srgb: [f32; 3]) -> [f32; 3] {
        linear_to_oklab(srgb.map(srgb_to_linear))
    }

    const YELLOW: HueRange = HueRange {
        center: 100.0,
        width: 40.0,
        soft: 15.0,
    };

    #[test]
    fn a_hue_range_is_full_inside_soft_at_the_edge_and_empty_beyond() {
        assert_eq!(YELLOW.holds(100.0), 1.0);
        assert_eq!(YELLOW.holds(119.0), 1.0);
        let edge = YELLOW.holds(127.0);
        assert!(edge > 0.0 && edge < 1.0, "{edge}");
        assert_eq!(YELLOW.holds(140.0), 0.0);
        assert_eq!(YELLOW.holds(280.0), 0.0);
        // The range is the same a turn away, and across the join at 0.
        assert_eq!(YELLOW.holds(460.0), 1.0);
        let red = HueRange {
            center: 5.0,
            width: 30.0,
            soft: 0.0,
        };
        assert_eq!(red.holds(355.0), 1.0);
        assert_eq!(red.holds(25.0), 0.0, "a hard edge without softness");
    }

    #[test]
    fn a_band_fades_at_both_ends_but_not_past_the_limits_of_the_scale() {
        let mids = Band {
            low: 0.3,
            high: 0.7,
            soft: 0.1,
        };
        assert_eq!(mids.holds(0.5), 1.0);
        assert!(mids.holds(0.25) > 0.0 && mids.holds(0.25) < 1.0);
        assert_eq!(mids.holds(0.1), 0.0);
        assert_eq!(mids.holds(0.9), 0.0);
        let shadows = Band {
            low: 0.0,
            high: 0.3,
            soft: 0.2,
        };
        assert_eq!(shadows.holds(0.0), 1.0, "black is a shadow");
        let hard = Band {
            low: 0.2,
            high: 0.4,
            soft: 0.0,
        };
        assert_eq!((hard.holds(0.2), hard.holds(0.41)), (1.0, 0.0));
    }

    #[test]
    fn a_hue_key_takes_the_colour_and_leaves_greys_and_other_colours() {
        let key = Key {
            hue: Some(YELLOW),
            ..Key::default()
        };
        assert!(key.matte(lab([0.9, 0.85, 0.2])) > 0.9, "yellow");
        assert_eq!(key.matte(lab([0.2, 0.3, 0.9])), 0.0, "blue");
        assert_eq!(key.matte(lab([0.5; 3])), 0.0, "grey has no hue to key");
        // A barely yellow grey is only partly taken, so the key has no hard edge at grey.
        let faint = key.matte(lab([0.52, 0.52, 0.485]));
        assert!(faint > 0.0 && faint < 1.0, "{faint}");
    }

    #[test]
    fn the_parts_of_a_key_narrow_each_other() {
        let bright_yellow = Key {
            hue: Some(YELLOW),
            luminance: Some(Band {
                low: 0.6,
                high: 1.0,
                soft: 0.05,
            }),
            ..Key::default()
        };
        assert!(bright_yellow.matte(lab([0.95, 0.9, 0.3])) > 0.9);
        assert_eq!(bright_yellow.matte(lab([0.3, 0.28, 0.05])), 0.0, "dark");

        let vivid = Key {
            saturation: Some(Band {
                low: 0.5,
                high: 1.0,
                soft: 0.1,
            }),
            ..Key::default()
        };
        assert_eq!(vivid.matte(lab([1.0, 0.0, 0.0])), 1.0);
        assert_eq!(vivid.matte(lab([0.6, 0.5, 0.5])), 0.0);
    }

    #[test]
    fn a_luminance_key_follows_the_histogram() {
        let shadows = Key {
            luminance: Some(Band {
                low: 0.0,
                high: 0.25,
                soft: 0.1,
            }),
            ..Key::default()
        };
        assert_eq!(shadows.matte(lab([0.1; 3])), 1.0);
        assert!(
            shadows.matte(lab([0.25; 3])) > 0.999,
            "the level, as displayed"
        );
        assert_eq!(shadows.matte(lab([0.5; 3])), 0.0);
        assert!(Key::default().is_open());
        assert_eq!(Key::default().matte(lab([0.3, 0.6, 0.1])), 1.0);
    }
}
