//! Grading tools: the controls of a colourist's desk, for building a look out of nodes.
//!
//! A [`Node`] is one idea: a selection (which pixels) and a correction (what happens to
//! them). A [`Stack`] is a list of nodes, each working on the picture the one before it
//! left, the way serial nodes do on a grading system. The tools are modelled on what the
//! machines in a grading suite do; `docs/colour-grading.md` says which, and where each idea
//! comes from.
//!
//! - [`key`]: the qualifier, a key from hue, saturation and luminance.
//! - [`correction`]: exposure and printer lights, the lift/gamma/gain/offset wheels,
//!   contrast, hue and saturation vectors, and density.
//! - [`curve`]: the curves those tools read ("hue vs hue", "lum vs sat" and the rest).
//! - [`spec`]: nodes as a recipe file writes them, under its `grade` key.
//!
//! Work happens in OkLab, as in the rest of the renderer, so a hue is an OkLCh hue angle
//! (see [`hue_named`] for where the familiar colours sit).

pub mod correction;
pub mod curve;
pub mod key;
pub mod spec;

use crate::looks::Lut3d;
use crate::render::{into_gamut, linear_to_oklab, linear_to_srgb, srgb_to_linear};

pub use correction::{Correction, Squeeze, Wheel};
pub use curve::Curve;
pub use key::{Band, HueRange, Key};

/// The OkLCh chroma counted as full saturation: about the most vivid colour a screen shows.
pub const FULL_CHROMA: f32 = 0.3;

/// Saturation from 0 (grey) to 1 (the most vivid colours), from OkLCh chroma.
pub fn saturation_of(chroma: f32) -> f32 {
    (chroma / FULL_CHROMA).min(1.0)
}

/// The display level, 0 (black) to 1 (white), of an OkLab lightness: where a grey of that
/// lightness sits on a histogram.
pub fn level_of(l: f32) -> f32 {
    let l = l.clamp(0.0, 1.0);
    linear_to_srgb(l * l * l)
}

/// The OkLab lightness of a display level.
pub fn l_of_level(level: f32) -> f32 {
    srgb_to_linear(level.clamp(0.0, 1.0)).cbrt()
}

/// The hues that have names, as OkLCh hue angles in degrees. The first eight are Lightroom's
/// colour bands; the rest are the colours people look for in a photograph.
pub const HUE_NAMES: [(&str, f32); 13] = [
    ("red", 25.0),
    ("orange", 55.0),
    ("yellow", 100.0),
    ("green", 140.0),
    ("aqua", 195.0),
    ("blue", 255.0),
    ("purple", 300.0),
    ("magenta", 340.0),
    ("cyan", 195.0),
    ("teal", 195.0),
    ("skin", 55.0),
    ("foliage", 135.0),
    ("sky", 245.0),
];

/// The hue a name stands for; capitals don't matter.
pub fn hue_named(name: &str) -> Option<f32> {
    HUE_NAMES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name.trim()))
        .map(|&(_, hue)| hue)
}

/// Which pixels a node works on.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Selection {
    /// The qualifier. The default key selects everything.
    pub key: Key,
    /// Selects everything the rest of the selection leaves out instead.
    pub invert: bool,
}

impl Selection {
    /// Whether every pixel is selected in full.
    pub fn is_everything(&self) -> bool {
        self.key.is_open() && !self.invert
    }

    /// How strongly an OkLab colour is selected, 0 to 1.
    pub fn matte(&self, lab: [f32; 3]) -> f32 {
        let matte = self.key.matte(lab);
        if self.invert { 1.0 - matte } else { matte }
    }
}

/// One step of a grade: a selection, and what happens inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// What the node is for, in a few words.
    pub name: String,
    pub select: Selection,
    pub correction: Correction,
    /// How much of the correction is kept, 0 to 1: the node's key output gain.
    pub mix: f32,
}

impl Default for Node {
    fn default() -> Self {
        Node {
            name: String::new(),
            select: Selection::default(),
            correction: Correction::default(),
            mix: 1.0,
        }
    }
}

impl Node {
    /// Whether the node leaves every pixel as it is.
    pub fn is_neutral(&self) -> bool {
        self.mix <= 0.0 || self.correction.is_neutral()
    }
}

/// A grade: nodes in order, each working on the picture the one before it left.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stack {
    pub nodes: Vec<Node>,
}

impl Stack {
    /// Whether the stack changes nothing.
    pub fn is_neutral(&self) -> bool {
        self.nodes.iter().all(Node::is_neutral)
    }

    /// Gets the stack ready to run over pixels.
    pub fn prepare(&self) -> Ready<'_> {
        Ready {
            nodes: self
                .nodes
                .iter()
                .filter(|node| !node.is_neutral())
                .map(|node| (node, node.correction.prepare()))
                .collect(),
        }
    }

    /// Grades one sRGB colour. For many pixels, [`Stack::prepare`] once instead.
    pub fn apply(&self, srgb: [f32; 3]) -> [f32; 3] {
        self.prepare().apply(srgb)
    }

    /// Bakes the stack into a 3D LUT with `size` points per axis.
    pub fn to_lut(&self, size: usize) -> Lut3d {
        let ready = self.prepare();
        Lut3d::from_fn(size, |rgb| ready.apply(rgb))
    }
}

/// A stack ready to run over pixels.
pub struct Ready<'a> {
    nodes: Vec<(&'a Node, correction::Prepared<'a>)>,
}

impl Ready<'_> {
    /// Grades one OkLab colour. The result may lie outside what a screen can show.
    pub fn apply_lab(&self, mut lab: [f32; 3]) -> [f32; 3] {
        for (node, correction) in &self.nodes {
            let matte = node.select.matte(lab) * node.mix.min(1.0);
            if matte <= 0.0 {
                continue;
            }
            let graded = correction.apply(lab);
            for c in 0..3 {
                lab[c] += (graded[c] - lab[c]) * matte;
            }
        }
        lab
    }

    /// Grades one sRGB colour, bringing the result back inside what a screen can show.
    pub fn apply(&self, srgb: [f32; 3]) -> [f32; 3] {
        if self.nodes.is_empty() {
            return srgb;
        }
        let lab = linear_to_oklab(srgb.map(|c| srgb_to_linear(c.clamp(0.0, 1.0))));
        into_gamut(self.apply_lab(lab)).map(linear_to_srgb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::ab_to_chroma_hue;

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

    /// Selects the yellows.
    fn yellows() -> Selection {
        Selection {
            key: Key {
                hue: Some(HueRange {
                    center: 100.0,
                    width: 50.0,
                    soft: 15.0,
                }),
                ..Key::default()
            },
            invert: false,
        }
    }

    #[test]
    fn levels_and_lightness_convert_both_ways() {
        for level in [0.0, 0.18, 0.5, 0.9, 1.0] {
            assert!((level_of(l_of_level(level)) - level).abs() < 1e-4);
        }
        // Mid grey as displayed is a lightness of about 0.6.
        assert!((l_of_level(0.5) - 0.6).abs() < 0.01);
        assert_eq!(saturation_of(0.0), 0.0);
        assert_eq!(saturation_of(0.9), 1.0);
    }

    #[test]
    fn hues_have_names() {
        assert_eq!(hue_named("Yellow"), Some(100.0));
        assert_eq!(hue_named(" teal "), hue_named("aqua"));
        assert_eq!(hue_named("skin"), Some(55.0));
        assert_eq!(hue_named("puce"), None);
        // The names sit where the colours are.
        assert!((hue([1.0, 1.0, 0.0]) - 100.0).abs() < 15.0);
        assert!((hue([0.0, 1.0, 1.0]) - 195.0).abs() < 5.0);
        assert!((hue([0.78, 0.57, 0.44]) - 55.0).abs() < 10.0, "skin");
    }

    #[test]
    fn an_empty_stack_and_a_stack_of_neutral_nodes_change_nothing() {
        let empty = Stack::default();
        let idle = Stack {
            nodes: vec![Node::default(), Node::default()],
        };
        assert!(empty.is_neutral() && idle.is_neutral());
        for sample in [[0.0; 3], [1.0; 3], [0.3, 0.6, 0.9]] {
            assert_eq!(empty.apply(sample), sample);
            assert_eq!(idle.apply(sample), sample);
        }
    }

    #[test]
    fn a_node_changes_what_it_selects_and_nothing_else() {
        // Select all the yellows and turn them orange.
        let stack = Stack {
            nodes: vec![Node {
                name: "Yellows to orange".into(),
                select: yellows(),
                correction: Correction {
                    hue_shift: -40.0,
                    ..Correction::default()
                },
                ..Node::default()
            }],
        };
        let yellow = [0.9, 0.85, 0.2];
        assert!(hue(stack.apply(yellow)) < hue(yellow) - 30.0);
        for other in [[0.2, 0.3, 0.9], [0.8, 0.2, 0.2], [0.5; 3]] {
            let out = stack.apply(other);
            for c in 0..3 {
                assert!((out[c] - other[c]).abs() < 2e-3, "{other:?} became {out:?}");
            }
        }
    }

    #[test]
    fn an_inverted_selection_is_everything_else() {
        // Everything but the yellows loses its colour.
        let stack = Stack {
            nodes: vec![Node {
                select: Selection {
                    invert: true,
                    ..yellows()
                },
                correction: Correction {
                    saturation: 0.0,
                    ..Correction::default()
                },
                ..Node::default()
            }],
        };
        let yellow = [0.9, 0.85, 0.2];
        assert!((chroma(stack.apply(yellow)) - chroma(yellow)).abs() < 2e-3);
        assert!(chroma(stack.apply([0.2, 0.3, 0.9])) < 2e-3);
        assert!(!stack.nodes[0].select.is_everything());
        assert!(Selection::default().is_everything());
    }

    #[test]
    fn mix_keeps_part_of_a_correction() {
        let node = |mix| Stack {
            nodes: vec![Node {
                correction: Correction {
                    saturation: 0.0,
                    ..Correction::default()
                },
                mix,
                ..Node::default()
            }],
        };
        let red = [0.8, 0.2, 0.2];
        let half = chroma(node(0.5).apply(red));
        assert!((half - chroma(red) * 0.5).abs() < 5e-3, "{half}");
        assert_eq!(node(0.0).apply(red), red);
        assert!(node(0.0).is_neutral());
    }

    #[test]
    fn nodes_run_in_order_each_on_the_last_ones_picture() {
        let to_orange = Node {
            select: yellows(),
            correction: Correction {
                hue_shift: -45.0,
                ..Correction::default()
            },
            ..Node::default()
        };
        let mute_yellows = Node {
            select: yellows(),
            correction: Correction {
                saturation: 0.0,
                ..Correction::default()
            },
            ..Node::default()
        };
        let yellow = [0.9, 0.85, 0.2];
        // Muted first: nothing yellow is left for the second node to turn.
        let mute_first = Stack {
            nodes: vec![mute_yellows.clone(), to_orange.clone()],
        };
        assert!(chroma(mute_first.apply(yellow)) < 2e-3);
        // Turned first: the orange is out of the second node's key, and keeps its colour.
        let turn_first = Stack {
            nodes: vec![to_orange, mute_yellows],
        };
        assert!(chroma(turn_first.apply(yellow)) > 0.08);
    }

    #[test]
    fn colours_pushed_too_far_come_back_inside_the_screen() {
        let loud = Stack {
            nodes: vec![Node {
                correction: Correction {
                    saturation: 3.0,
                    exposure: 1.0,
                    ..Correction::default()
                },
                ..Node::default()
            }],
        };
        for sample in [[0.9, 0.2, 0.1], [0.1, 0.2, 0.9], [0.2, 0.9, 0.3]] {
            let out = loud.apply(sample);
            assert!(out.iter().all(|c| (0.0..=1.0).contains(c)), "{out:?}");
            assert!((hue(out) - hue(sample)).abs() < 12.0, "the hue is kept");
        }
    }

    #[test]
    fn a_baked_stack_matches_the_stack() {
        let stack = Stack {
            nodes: vec![
                Node {
                    correction: Correction {
                        contrast: 0.2,
                        lum_vs_sat: Curve::open(&[[0.6, 1.0], [1.0, 0.5]]),
                        ..Correction::default()
                    },
                    ..Node::default()
                },
                Node {
                    select: yellows(),
                    correction: Correction {
                        hue_shift: -20.0,
                        ..Correction::default()
                    },
                    ..Node::default()
                },
            ],
        };
        let lut = stack.to_lut(33);
        for sample in [[0.31, 0.52, 0.77], [0.8, 0.75, 0.3], [0.1, 0.12, 0.09]] {
            let (direct, baked) = (stack.apply(sample), lut.apply(sample));
            for c in 0..3 {
                assert!(
                    (direct[c] - baked[c]).abs() < 0.015,
                    "{direct:?} vs {baked:?}"
                );
            }
        }
    }
}
