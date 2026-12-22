//! Texture: what light does in a lens and in film, beyond a pixel's own colour.
//!
//! - **Glow** (bloom): bright areas spread a soft light over their surroundings, as a
//!   diffusion filter or an old lens does.
//! - **Halation**: on film, strong light passes through the emulsion, bounces off the back
//!   of the base and exposes the red-sensitive layer again, leaving a red-orange halo round
//!   highlights.
//! - **Blur**: a soft focus over what the node selects; on a far depth it is a shallower
//!   depth of field.
//!
//! These look at a pixel's neighbours, so a node with any of them works on the picture as a
//! whole and can't be baked into a LUT. They run after the node's correction, in linear
//! light, where spreading light is a sum.

use crate::render::{box_blur, linear_to_oklab, oklab_to_linear, smoothstep};

use super::l_of_level;
use super::matte::each_row;

/// Light spread from the bright parts of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    /// How strong the spread light is; 0.3 is plain to see.
    pub amount: f32,
    /// How far it spreads, as a share of the picture's longer side.
    pub size: f32,
    /// The level (0 to 1, as displayed) above which a pixel gives off light.
    pub threshold: f32,
}

/// The texture effects of one node.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Effects {
    pub glow: Option<Bloom>,
    pub halation: Option<Bloom>,
    /// Soft focus: the blur's reach, as a share of the picture's longer side.
    pub blur: f32,
}

/// The colour of halation in linear light: the red layer takes nearly all of it.
const HALATION: [f32; 3] = [1.0, 0.24, 0.05];

/// How wide the threshold's soft edge is, in levels.
const KNEE: f32 = 0.12;

impl Effects {
    pub fn is_none(&self) -> bool {
        let off = |bloom: &Option<Bloom>| bloom.is_none_or(|b| b.amount <= 0.0);
        off(&self.glow) && off(&self.halation) && self.blur <= 0.0
    }

    /// Runs the effects over a picture of OkLab pixels. `matte` is the node's selection:
    /// only what it selects is mixed into the blur, so a blurred background doesn't pick up
    /// the colour of the subject in front of it.
    pub fn apply(&self, lab: &mut [[f32; 3]], width: usize, height: usize, matte: &[f32]) {
        if self.is_none() || lab.is_empty() {
            return;
        }
        let long = width.max(height) as f32;
        let reach = |share: f32| ((share * long).round() as usize).max(1);
        // Red, green and blue planes in linear light.
        let mut planes: [Vec<f32>; 3] = [0, 1, 2].map(|c| {
            lab.iter()
                .map(|&pixel| oklab_to_linear(pixel)[c].max(0.0))
                .collect()
        });

        if self.blur > 0.0 {
            let radius = reach(self.blur);
            let weight = soft_blur(matte, width, height, radius);
            for plane in &mut planes {
                let weighted: Vec<f32> = plane.iter().zip(matte).map(|(v, m)| v * m).collect();
                let blurred = soft_blur(&weighted, width, height, radius);
                for (i, value) in plane.iter_mut().enumerate() {
                    // Where nothing nearby is selected there is nothing to blur with.
                    if weight[i] > 1e-3 {
                        *value = blurred[i] / weight[i];
                    }
                }
            }
        }

        // What each pixel gives off: its light, where it is above the threshold.
        let emitted = |bloom: &Bloom| -> Vec<f32> {
            let edge = l_of_level(bloom.threshold);
            let knee = l_of_level((bloom.threshold + KNEE).min(1.0)).max(edge + 1e-3);
            lab.iter()
                .map(|pixel| smoothstep(edge, knee, pixel[0]))
                .collect()
        };
        if let Some(glow) = self.glow.filter(|g| g.amount > 0.0) {
            let bright = emitted(&glow);
            for plane in &mut planes {
                let source: Vec<f32> = plane.iter().zip(&bright).map(|(v, b)| v * b).collect();
                let spread = soft_blur(&source, width, height, reach(glow.size));
                for (value, light) in plane.iter_mut().zip(spread) {
                    // Added as light is on a screen: it brightens, and never past white.
                    *value += glow.amount * light * (1.0 - *value).max(0.0);
                }
            }
        }
        if let Some(halation) = self.halation.filter(|h| h.amount > 0.0) {
            let bright = emitted(&halation);
            let light: Vec<f32> = (0..lab.len())
                .map(|i| {
                    let luma =
                        0.2126 * planes[0][i] + 0.7152 * planes[1][i] + 0.0722 * planes[2][i];
                    luma * bright[i]
                })
                .collect();
            let spread = soft_blur(&light, width, height, reach(halation.size));
            for (plane, tint) in planes.iter_mut().zip(HALATION) {
                for (value, light) in plane.iter_mut().zip(&spread) {
                    *value += halation.amount * tint * light * (1.0 - *value).max(0.0);
                }
            }
        }

        each_row(lab, width, |y, row| {
            for (x, pixel) in row.iter_mut().enumerate() {
                let i = y * width + x;
                *pixel = linear_to_oklab([planes[0][i], planes[1][i], planes[2][i]]);
            }
        });
    }
}

/// A blur with a soft, round falloff: three box blurs, which together are close to a
/// Gaussian of about `radius` pixels.
fn soft_blur(values: &[f32], width: usize, height: usize, radius: usize) -> Vec<f32> {
    let once = box_blur(values, width, height, radius);
    let twice = box_blur(&once, width, height, radius);
    box_blur(&twice, width, height, radius)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{ab_to_chroma_hue, srgb_to_linear};

    fn lab(srgb: [f32; 3]) -> [f32; 3] {
        linear_to_oklab(srgb.map(srgb_to_linear))
    }

    /// A dark picture with one white square in the middle.
    fn light_in_the_dark(side: usize) -> Vec<[f32; 3]> {
        (0..side * side)
            .map(|i| {
                let (x, y) = (i % side, i / side);
                let middle = side / 2 - 2..side / 2 + 2;
                if middle.contains(&x) && middle.contains(&y) {
                    lab([1.0; 3])
                } else {
                    lab([0.05; 3])
                }
            })
            .collect()
    }

    const SIDE: usize = 48;

    fn run(effects: Effects, mut picture: Vec<[f32; 3]>) -> Vec<[f32; 3]> {
        let matte = vec![1.0; picture.len()];
        effects.apply(&mut picture, SIDE, SIDE, &matte);
        picture
    }

    #[test]
    fn no_effects_leave_the_picture_alone() {
        let picture = light_in_the_dark(SIDE);
        assert!(Effects::default().is_none());
        assert_eq!(run(Effects::default(), picture.clone()), picture);
        let off = Effects {
            glow: Some(Bloom {
                amount: 0.0,
                size: 0.05,
                threshold: 0.7,
            }),
            ..Effects::default()
        };
        assert!(off.is_none());
    }

    #[test]
    fn glow_spreads_light_round_a_highlight_and_fades_with_distance() {
        let glow = Effects {
            glow: Some(Bloom {
                amount: 0.8,
                size: 0.08,
                threshold: 0.7,
            }),
            ..Effects::default()
        };
        let before = light_in_the_dark(SIDE);
        let after = run(glow, before.clone());
        let at = |picture: &[[f32; 3]], x: usize| picture[(SIDE / 2) * SIDE + x][0];
        let (near, far) = (SIDE / 2 + 5, SIDE - 2);
        assert!(
            at(&after, near) > at(&before, near) + 0.05,
            "lit beside the light"
        );
        assert!(at(&after, near) > at(&after, far), "less further off");
        assert!(
            (at(&after, far) - at(&before, far)).abs() < 0.03,
            "the far dark stays dark"
        );
        // The glow is the colour of the light, and white is still white.
        let beside = after[(SIDE / 2) * SIDE + near];
        assert!(ab_to_chroma_hue(beside[1], beside[2]).0 < 0.01);
        assert!((at(&after, SIDE / 2) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn halation_is_a_red_halo_and_dark_pictures_have_none() {
        let halation = Effects {
            halation: Some(Bloom {
                amount: 1.0,
                size: 0.06,
                threshold: 0.8,
            }),
            ..Effects::default()
        };
        let after = run(halation, light_in_the_dark(SIDE));
        let beside = after[(SIDE / 2) * SIDE + SIDE / 2 + 4];
        let (chroma, hue) = ab_to_chroma_hue(beside[1], beside[2]);
        assert!(chroma > 0.03, "the halo has colour: {chroma}");
        assert!((15.0..60.0).contains(&hue), "red to orange: {hue}");
        // Nothing bright enough to give off light: nothing changes.
        let dull = vec![lab([0.3, 0.35, 0.4]); SIDE * SIDE];
        let after = run(halation, dull.clone());
        for (a, b) in after.iter().zip(&dull) {
            assert!((0..3).all(|c| (a[c] - b[c]).abs() < 1e-4));
        }
    }

    #[test]
    fn blur_mixes_only_what_is_selected() {
        // Red on the left, blue on the right; only the right is selected.
        let mut picture: Vec<[f32; 3]> = (0..SIDE * SIDE)
            .map(|i| {
                if i % SIDE < SIDE / 2 {
                    lab([0.8, 0.1, 0.1])
                } else {
                    lab([0.1, 0.2, 0.8])
                }
            })
            .collect();
        let matte: Vec<f32> = (0..SIDE * SIDE)
            .map(|i| if i % SIDE < SIDE / 2 { 0.0 } else { 1.0 })
            .collect();
        let blur = Effects {
            blur: 0.1,
            ..Effects::default()
        };
        let blue = picture[SIDE - 1];
        blur.apply(&mut picture, SIDE, SIDE, &matte);
        // Just right of the edge the blur would have pulled red in; the matte keeps it out.
        let edge = picture[(SIDE / 2) * SIDE + SIDE / 2 + 1];
        assert!((0..3).all(|c| (edge[c] - blue[c]).abs() < 0.01), "{edge:?}");

        // Selected throughout, the same blur does mix the two.
        let mut picture: Vec<[f32; 3]> = (0..SIDE * SIDE)
            .map(|i| {
                if i % SIDE < SIDE / 2 {
                    lab([0.8, 0.1, 0.1])
                } else {
                    lab([0.1, 0.2, 0.8])
                }
            })
            .collect();
        blur.apply(&mut picture, SIDE, SIDE, &vec![1.0; SIDE * SIDE]);
        let edge = picture[(SIDE / 2) * SIDE + SIDE / 2 + 1];
        assert!((edge[2] - blue[2]).abs() > 0.03, "mixed: {edge:?}");
    }
}
