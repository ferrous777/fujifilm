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
//! - [`effects`]: texture that looks at a pixel's neighbours: glow, halation and blur.
//! - [`matte`]: selections by place: windows, and planes such as a subject mask or a depth
//!   map.
//! - [`spec`]: nodes as a recipe file writes them, under its `grade` key.
//! - `analyse` (with the `scene` feature): finds a photo's subject and depth with two small
//!   neural networks.
//!
//! Work happens in OkLab, as in the rest of the renderer, so a hue is an OkLCh hue angle
//! (see [`hue_named`] for where the familiar colours sit).

#[cfg(feature = "scene")]
pub mod analyse;
pub mod correction;
pub mod curve;
pub mod effects;
pub mod key;
pub mod matte;
pub mod spec;

use crate::looks::Lut3d;
use crate::render::{Image, box_blur, into_gamut, linear_to_oklab, linear_to_srgb, srgb_to_linear};

pub use correction::{Correction, Squeeze, Wheel};
pub use curve::Curve;
pub use effects::{Bloom, Effects};
pub use key::{Band, HueRange, Key};
pub use matte::{Mattes, Plane, Scene, Window};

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

/// A part of the picture found by looking at what is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// What the photo is of.
    Subject,
    /// Everything else.
    Background,
}

/// Which pixels a node works on. Every part that is set narrows the selection.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Selection {
    /// The qualifier. The default key selects everything.
    pub key: Key,
    /// The key reads the photo as it was, before the film simulation and the grade, in
    /// place of the picture the node is given. A key from the photo finds the same pixels
    /// whatever was done to them since, a black-and-white film included.
    pub from_photo: bool,
    /// A shape the selection stays inside.
    pub window: Option<Window>,
    /// The subject or the background, from the scene's subject plane.
    pub part: Option<Part>,
    /// A range of distance, 0 (nearest) to 1 (farthest), from the scene's depth plane.
    pub depth: Option<Band>,
    /// Starts from what the node before this one left out: its outside.
    pub outside: bool,
    /// Selects everything the rest of the selection leaves out instead.
    pub invert: bool,
    /// Cleans the matte: values at or below the first become 0 and at or above the second
    /// become 1, which closes holes and drops stray specks.
    pub clean: Option<[f32; 2]>,
    /// Softens the matte's edge: a blur, as a share of the picture's longer side.
    pub feather: f32,
}

impl Selection {
    /// Whether every pixel is selected in full.
    pub fn is_everything(&self) -> bool {
        self.key.is_open() && !self.invert && !self.depends_on_place()
    }

    /// Whether the selection depends on where a pixel is, or on anything but its own
    /// colour. Such a selection can't be baked into a LUT.
    pub fn depends_on_place(&self) -> bool {
        self.window.is_some()
            || self.part.is_some()
            || self.depth.is_some()
            || self.outside
            || self.from_photo
            || self.feather > 0.0
    }

    /// How strongly an OkLab colour is selected, 0 to 1, by the parts that look at colour
    /// alone.
    pub fn matte(&self, lab: [f32; 3]) -> f32 {
        self.finish(self.key.matte(lab))
    }

    /// Inverts and cleans a matte value.
    fn finish(&self, mut matte: f32) -> f32 {
        if self.invert {
            matte = 1.0 - matte;
        }
        if let Some([black, white]) = self.clean {
            matte = ((matte - black) / (white - black).max(1e-4)).clamp(0.0, 1.0);
        }
        matte
    }

    /// The scene planes the selection can't work without and `scene` doesn't have.
    fn missing(&self, scene: &Scene) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if self.part.is_some() && scene.subject.is_none() {
            missing.push("subject");
        }
        if self.depth.is_some() && scene.depth.is_none() {
            missing.push("depth");
        }
        missing
    }
}

/// One step of a grade: a selection, and what happens inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// What the node is for, in a few words.
    pub name: String,
    pub select: Selection,
    pub correction: Correction,
    /// Glow, halation and blur, after the correction.
    pub effects: Effects,
    /// How much of the node is kept, 0 to 1: its key output gain.
    pub mix: f32,
}

impl Default for Node {
    fn default() -> Self {
        Node {
            name: String::new(),
            select: Selection::default(),
            correction: Correction::default(),
            effects: Effects::default(),
            mix: 1.0,
        }
    }
}

impl Node {
    /// Whether the node leaves every pixel as it is.
    pub fn is_neutral(&self) -> bool {
        self.mix <= 0.0 || (self.correction.is_neutral() && self.effects.is_none())
    }

    /// Whether the node needs the picture as a whole: its selection works by place, or it
    /// has an effect that looks at a pixel's neighbours.
    pub fn depends_on_place(&self) -> bool {
        self.select.depends_on_place() || !self.effects.is_none()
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

    /// Whether any node works by place (a window, a plane, a feathered edge) and not by
    /// colour alone.
    pub fn depends_on_place(&self) -> bool {
        self.nodes
            .iter()
            .any(|node| !node.is_neutral() && node.depends_on_place())
    }

    /// Bakes the stack into a 3D LUT with `size` points per axis. A LUT maps a colour to a
    /// colour wherever it is, so a stack with a node that works by place has none.
    pub fn to_lut(&self, size: usize) -> Option<Lut3d> {
        if self.depends_on_place() {
            return None;
        }
        let ready = self.prepare();
        Some(Lut3d::from_fn(size, |rgb| ready.apply(rgb)))
    }

    /// The scene planes ("subject", "depth") that nodes of this stack select by.
    pub fn planes_used(&self) -> Vec<&'static str> {
        self.missing(&Scene::default())
    }

    /// The scene planes that nodes need and `scene` doesn't have. Those nodes are left out
    /// of [`Stack::run`].
    pub fn missing(&self, scene: &Scene) -> Vec<&'static str> {
        let mut missing: Vec<&'static str> = self
            .nodes
            .iter()
            .filter(|node| !node.is_neutral())
            .flat_map(|node| node.select.missing(scene))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        missing
    }

    /// Whether any node would change a picture with this scene: one that isn't neutral,
    /// has the planes it selects by, and (for an outside node) a node before it to be
    /// outside of.
    fn changes_anything(&self, scene: &Scene) -> bool {
        let mut marked = false;
        let has_subject = scene.has_subject();
        self.nodes.iter().any(|node| {
            let runs = node.select.missing(scene).is_empty()
                && (node.select.part.is_none() || has_subject)
                && (!node.select.outside || marked);
            marked = runs;
            runs && !node.is_neutral()
        })
    }

    /// Runs the stack over a finished picture.
    ///
    /// `photo` is the photo as it was before the film simulation and the grade, for nodes
    /// that key from it; it must be the size of `image` to be used. `scene` holds what is
    /// known about the photo; a node that selects by a plane the scene lacks is left out
    /// (see [`Stack::missing`]), and so are nodes that select the subject or the background
    /// of a photo that has no subject, with any outside node that follows them.
    pub fn run(&self, image: &Image, photo: Option<&Image>, scene: &Scene) -> Image {
        if !self.changes_anything(scene) {
            return image.clone();
        }
        match self.work(image, photo, scene, None) {
            Worked::Picture(picture) => picture,
            Worked::Selection(_) => unreachable!("no node was asked for"),
        }
    }

    /// What node `index` selects, as a plane the size of the picture: 1 where the node
    /// works in full, 0 where it leaves the picture alone. The nodes before it are run
    /// first, since a key reads the picture they leave. `None` when there is no such node;
    /// an empty plane when the node is left out (a scene plane it needs is missing, or the
    /// photo has no subject).
    pub fn selection(
        &self,
        index: usize,
        image: &Image,
        photo: Option<&Image>,
        scene: &Scene,
    ) -> Option<Plane> {
        if index >= self.nodes.len() || image.pixels.is_empty() {
            return None;
        }
        match self.work(image, photo, scene, Some(index)) {
            Worked::Selection(matte) => Some(Plane::new(image.width, image.height, matte)),
            Worked::Picture(_) => None,
        }
    }

    /// Runs the nodes in order. With `show`, stops at that node and answers with its
    /// matte in place of the picture.
    fn work(
        &self,
        image: &Image,
        photo: Option<&Image>,
        scene: &Scene,
        show: Option<usize>,
    ) -> Worked {
        let (w, h) = (image.width, image.height);
        let aspect = w as f32 / h.max(1) as f32;
        let to_lab =
            |srgb: [f32; 3]| linear_to_oklab(srgb.map(|c| srgb_to_linear(c.clamp(0.0, 1.0))));
        let mut lab = vec![[0.0_f32; 3]; w * h];
        matte::each_row(&mut lab, w, |y, row| {
            for (x, pixel) in row.iter_mut().enumerate() {
                *pixel = to_lab(image.pixels[y * w + x]);
            }
        });
        // A node that only marks a place for the next one may key from the photo too.
        let wants_photo = self.nodes.iter().any(|node| node.select.from_photo);
        let photo: Option<Vec<[f32; 3]>> = photo
            .filter(|photo| wants_photo && (photo.width, photo.height) == (w, h))
            .map(|photo| photo.pixels.iter().map(|&p| to_lab(p)).collect());

        let has_subject = scene.has_subject();
        // The matte of the node before, kept when the next node works on its outside.
        let mut before: Option<Vec<f32>> = None;
        for (index, node) in self.nodes.iter().enumerate() {
            let select = &node.select;
            let next_is_outside = self
                .nodes
                .get(index + 1)
                .is_some_and(|next| next.select.outside);
            let inside = before.take();
            let shown = show == Some(index);
            let left_out = !select.missing(scene).is_empty()
                || (select.part.is_some() && !has_subject)
                || (select.outside && inside.is_none());
            if shown && left_out {
                return Worked::Selection(vec![0.0; w * h]);
            }
            if left_out || (node.is_neutral() && !next_is_outside && !shown) {
                continue;
            }
            // How strongly the pixel at `i` (column `x`, row `y`) is selected, before the
            // edge is feathered.
            let matte_at = |i: usize, x: usize, y: usize, colour: [f32; 3]| -> f32 {
                let colour = match &photo {
                    Some(photo) if select.from_photo => photo[i],
                    _ => colour,
                };
                let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                let mut matte = select.key.matte(colour);
                if let Some(window) = &select.window {
                    matte *= window.at(u, v, aspect);
                }
                if let (Some(part), Some(subject)) = (select.part, scene.subject) {
                    let on_subject = subject.at(u, v);
                    matte *= match part {
                        Part::Subject => on_subject,
                        Part::Background => 1.0 - on_subject,
                    };
                }
                if let (Some(band), Some(depth)) = (&select.depth, scene.depth) {
                    matte *= band.holds(depth.at(u, v));
                }
                if let Some(inside) = &inside {
                    matte *= 1.0 - inside[i];
                }
                select.finish(matte)
            };
            let correction = node.correction.prepare();
            let mix = node.mix.clamp(0.0, 1.0);
            let blend = |pixel: &mut [f32; 3], matte: f32| {
                let matte = matte * mix;
                if matte <= 0.0 {
                    return;
                }
                let graded = correction.apply(*pixel);
                for c in 0..3 {
                    pixel[c] += (graded[c] - pixel[c]) * matte;
                }
            };

            let has_effects = !node.effects.is_none() && !node.is_neutral();
            if select.feather > 0.0 || next_is_outside || has_effects || shown {
                let mut matte = vec![0.0_f32; w * h];
                matte::each_row(&mut matte, w, |y, row| {
                    for (x, value) in row.iter_mut().enumerate() {
                        *value = matte_at(y * w + x, x, y, lab[y * w + x]);
                    }
                });
                if select.feather > 0.0 {
                    let radius = (select.feather * w.max(h) as f32).round() as usize;
                    // Twice over, so the edge eases in and out instead of ramping.
                    matte = box_blur(&box_blur(&matte, w, h, radius), w, h, radius);
                }
                if shown {
                    return Worked::Selection(matte);
                }
                if has_effects {
                    // Effects look at neighbours, so the whole picture is corrected and
                    // given its texture first, then mixed in through the matte.
                    let mut graded = lab.clone();
                    matte::each_row(&mut graded, w, |_, row| {
                        for pixel in row {
                            *pixel = correction.apply(*pixel);
                        }
                    });
                    node.effects.apply(&mut graded, w, h, &matte);
                    matte::each_row(&mut lab, w, |y, row| {
                        for (x, pixel) in row.iter_mut().enumerate() {
                            let i = y * w + x;
                            let keep = matte[i] * mix;
                            for c in 0..3 {
                                pixel[c] += (graded[i][c] - pixel[c]) * keep;
                            }
                        }
                    });
                } else if !node.is_neutral() {
                    matte::each_row(&mut lab, w, |y, row| {
                        for (x, pixel) in row.iter_mut().enumerate() {
                            blend(pixel, matte[y * w + x]);
                        }
                    });
                }
                before = next_is_outside.then_some(matte);
            } else {
                matte::each_row(&mut lab, w, |y, row| {
                    for (x, pixel) in row.iter_mut().enumerate() {
                        let matte = matte_at(y * w + x, x, y, *pixel);
                        blend(pixel, matte);
                    }
                });
            }
        }
        matte::each_row(&mut lab, w, |_, row| {
            for pixel in row {
                *pixel = into_gamut(*pixel).map(linear_to_srgb);
            }
        });
        Worked::Picture(Image::new(w, h, lab))
    }
}

/// What [`Stack::work`] answers with.
enum Worked {
    Picture(Image),
    Selection(Vec<f32>),
}

/// A stack ready to run over pixels.
pub struct Ready<'a> {
    nodes: Vec<(&'a Node, correction::Prepared<'a>)>,
}

impl Ready<'_> {
    /// Grades one OkLab colour by the parts of each selection that look at colour alone;
    /// windows, planes and feathering need the picture, and [`Stack::run`]. The result may
    /// lie outside what a screen can show.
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
            ..Selection::default()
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

    /// A picture of one colour.
    fn flat(width: usize, height: usize, srgb: [f32; 3]) -> Image {
        Image::new(width, height, vec![srgb; width * height])
    }

    /// A node that takes all the colour out of what it selects.
    fn drain(select: Selection) -> Node {
        Node {
            select,
            correction: Correction {
                saturation: 0.0,
                ..Correction::default()
            },
            ..Node::default()
        }
    }

    const RED: [f32; 3] = [0.8, 0.2, 0.2];

    /// How much colour each pixel of a picture has, as a share of `RED`'s.
    fn colour_left(image: &Image) -> Vec<f32> {
        image
            .pixels
            .iter()
            .map(|&p| chroma(p) / chroma(RED))
            .collect()
    }

    #[test]
    fn running_a_stack_matches_grading_each_pixel() {
        let stack = Stack {
            nodes: vec![Node {
                select: yellows(),
                correction: Correction {
                    hue_shift: -30.0,
                    contrast: 0.2,
                    ..Correction::default()
                },
                ..Node::default()
            }],
        };
        let image = Image::new(
            3,
            2,
            vec![
                [0.9, 0.85, 0.2],
                [0.2, 0.3, 0.9],
                [0.5; 3],
                [0.7, 0.7, 0.1],
                [0.0; 3],
                [1.0; 3],
            ],
        );
        let out = stack.run(&image, None, &Scene::default());
        for (pixel, source) in out.pixels.iter().zip(&image.pixels) {
            let alone = stack.apply(*source);
            for c in 0..3 {
                assert!((pixel[c] - alone[c]).abs() < 1e-5);
            }
        }
        // A stack that changes nothing hands the picture back.
        assert_eq!(Stack::default().run(&image, None, &Scene::default()), image);
    }

    #[test]
    fn a_window_keeps_a_node_inside_its_shape() {
        let left = Selection {
            window: Some(Window::Linear {
                from: [0.25, 0.5],
                to: [0.75, 0.5],
            }),
            ..Selection::default()
        };
        let stack = Stack {
            nodes: vec![drain(left)],
        };
        let left = colour_left(&stack.run(&flat(8, 1, RED), None, &Scene::default()));
        assert!(left[0] < 0.02 && left[1] < 0.02, "grey behind the start");
        assert!(left[7] > 0.98, "untouched past the end");
        assert!(
            left.windows(2).all(|w| w[1] >= w[0] - 1e-4),
            "fading across"
        );
        assert!(stack.depends_on_place() && stack.to_lut(5).is_none());
    }

    #[test]
    fn subject_and_background_split_the_picture_by_the_scenes_plane() {
        // The subject is the left half.
        let subject = Plane::new(4, 1, vec![1.0, 1.0, 0.0, 0.0]);
        let scene = Scene {
            subject: Some(&subject),
            depth: None,
        };
        let part = |part| Stack {
            nodes: vec![drain(Selection {
                part: Some(part),
                ..Selection::default()
            })],
        };
        let image = flat(4, 1, RED);
        let on_subject = colour_left(&part(Part::Subject).run(&image, None, &scene));
        assert!(
            on_subject[0] < 0.02 && on_subject[3] > 0.98,
            "{on_subject:?}"
        );
        let on_background = colour_left(&part(Part::Background).run(&image, None, &scene));
        assert!(on_background[0] > 0.98 && on_background[3] < 0.02);

        // A photo with no subject to speak of: neither part is worked on, so a look that
        // darkens the background doesn't darken a whole landscape.
        let nothing = Plane::filled(4, 1, 0.0);
        let empty = Scene {
            subject: Some(&nothing),
            depth: None,
        };
        assert!(!empty.has_subject() && scene.has_subject());
        assert_eq!(part(Part::Background).run(&image, None, &empty), image);
        assert_eq!(part(Part::Subject).run(&image, None, &empty), image);
        assert!(
            part(Part::Background).missing(&empty).is_empty(),
            "known, and empty"
        );

        // Without the plane the node is left out, and the stack says what it lacks.
        let stack = part(Part::Subject);
        assert_eq!(stack.missing(&Scene::default()), vec!["subject"]);
        assert_eq!(stack.planes_used(), vec!["subject"]);
        assert!(stack.missing(&scene).is_empty());
        assert_eq!(stack.run(&image, None, &Scene::default()), image);
    }

    #[test]
    fn depth_selects_a_range_of_distance() {
        // Near on the left, far on the right.
        let depth = Plane::new(4, 1, vec![0.0, 0.3, 0.7, 1.0]);
        let scene = Scene {
            subject: None,
            depth: Some(&depth),
        };
        let far = Stack {
            nodes: vec![drain(Selection {
                depth: Some(Band {
                    low: 0.6,
                    high: 1.0,
                    soft: 0.1,
                }),
                ..Selection::default()
            })],
        };
        let left = colour_left(&far.run(&flat(4, 1, RED), None, &scene));
        assert!(
            left[0] > 0.98 && left[1] > 0.98,
            "the near side keeps its colour"
        );
        assert!(left[2] < 0.02 && left[3] < 0.02, "the far side is grey");
        assert_eq!(far.missing(&Scene::default()), vec!["depth"]);
    }

    #[test]
    fn an_outside_node_works_on_what_the_node_before_left_out() {
        let window = Selection {
            window: Some(Window::Radial {
                center: [0.5, 0.5],
                size: [0.5, 2.0],
                angle: 0.0,
                soft: 0.0,
            }),
            ..Selection::default()
        };
        // The first node only marks the place; the second darkens everything else.
        let stack = Stack {
            nodes: vec![
                Node {
                    select: window,
                    ..Node::default()
                },
                Node {
                    select: Selection {
                        outside: true,
                        ..Selection::default()
                    },
                    correction: Correction {
                        exposure: -2.0,
                        ..Correction::default()
                    },
                    ..Node::default()
                },
            ],
        };
        let out = stack.run(&flat(8, 1, [0.6; 3]), None, &Scene::default());
        let level = |x: usize| out.pixels[x][0];
        assert!(
            (level(3) - 0.6).abs() < 2e-3 && (level(4) - 0.6).abs() < 2e-3,
            "inside"
        );
        assert!(level(0) < 0.4 && level(7) < 0.4, "outside is darker");
        // With nothing before it, an outside node has nothing to be outside of.
        let alone = Stack {
            nodes: vec![stack.nodes[1].clone()],
        };
        assert_eq!(
            alone
                .run(&flat(4, 1, [0.6; 3]), None, &Scene::default())
                .pixels[0],
            [0.6; 3]
        );
    }

    #[test]
    fn a_feathered_matte_has_a_soft_edge() {
        let subject = Plane::new(
            16,
            1,
            (0..16).map(|x| if x < 8 { 1.0 } else { 0.0 }).collect(),
        );
        let scene = Scene {
            subject: Some(&subject),
            depth: None,
        };
        let with = |feather| Stack {
            nodes: vec![drain(Selection {
                part: Some(Part::Subject),
                feather,
                ..Selection::default()
            })],
        };
        let image = flat(16, 1, RED);
        let hard = colour_left(&with(0.0).run(&image, None, &scene));
        let soft = colour_left(&with(0.1).run(&image, None, &scene));
        assert!(hard[7] < 0.02 && hard[8] > 0.98, "a hard edge");
        assert!(soft[7] > 0.1 && soft[8] < 0.9, "eased: {soft:?}");
        assert!(
            soft[0] < 0.05 && soft[15] > 0.95,
            "the same far from the edge"
        );
    }

    #[test]
    fn a_key_from_the_photo_finds_colours_the_film_removed() {
        // The photo had a red half and a blue half; the film made both grey.
        let photo = Image::new(2, 1, vec![[0.8, 0.2, 0.2], [0.2, 0.3, 0.8]]);
        let rendered = Image::new(2, 1, vec![[0.45; 3], [0.4; 3]]);
        let darken_blue = |from_photo| Stack {
            nodes: vec![Node {
                select: Selection {
                    key: Key {
                        hue: Some(HueRange {
                            center: 255.0,
                            width: 60.0,
                            soft: 20.0,
                        }),
                        ..Key::default()
                    },
                    from_photo,
                    ..Selection::default()
                },
                correction: Correction {
                    exposure: -1.0,
                    ..Correction::default()
                },
                ..Node::default()
            }],
        };
        let out = darken_blue(true).run(&rendered, Some(&photo), &Scene::default());
        assert!((out.pixels[0][0] - 0.45).abs() < 2e-3, "what was red stays");
        assert!(out.pixels[1][0] < 0.33, "what was blue darkens");
        // A node that changes nothing can still mark what was blue for the node after it.
        let marked = Stack {
            nodes: vec![
                Node {
                    select: darken_blue(true).nodes[0].select.clone(),
                    ..Node::default()
                },
                Node {
                    select: Selection {
                        outside: true,
                        ..Selection::default()
                    },
                    correction: Correction {
                        exposure: -1.0,
                        ..Correction::default()
                    },
                    ..Node::default()
                },
            ],
        };
        let out = marked.run(&rendered, Some(&photo), &Scene::default());
        assert!(out.pixels[0][0] < 0.36, "what was red is outside the mark");
        assert!(
            (out.pixels[1][0] - 0.4).abs() < 2e-3,
            "what was blue is kept"
        );
        // Keyed from the grey picture itself, there is no blue to find.
        let out = darken_blue(false).run(&rendered, Some(&photo), &Scene::default());
        assert!((out.pixels[1][0] - 0.4).abs() < 2e-3);
        // A photo of another size can't be read by place, so the picture is keyed instead.
        let other = flat(4, 4, [0.2, 0.3, 0.8]);
        let out = darken_blue(true).run(&rendered, Some(&other), &Scene::default());
        assert!((out.pixels[1][0] - 0.4).abs() < 2e-3);
    }

    #[test]
    fn a_node_with_an_effect_runs_it_inside_its_selection_only() {
        // A white bar down the middle of a dark picture; the node selects the left half.
        let (w, h) = (32, 8);
        let image = Image::new(
            w,
            h,
            (0..w * h)
                .map(|i| {
                    if (14..18).contains(&(i % w)) {
                        [1.0; 3]
                    } else {
                        [0.04; 3]
                    }
                })
                .collect(),
        );
        let glow = Node {
            select: Selection {
                window: Some(Window::Linear {
                    from: [0.49, 0.5],
                    to: [0.51, 0.5],
                }),
                ..Selection::default()
            },
            effects: Effects {
                glow: Some(Bloom {
                    amount: 1.0,
                    size: 0.1,
                    threshold: 0.7,
                }),
                ..Effects::default()
            },
            ..Node::default()
        };
        assert!(!glow.is_neutral() && glow.depends_on_place());
        let stack = Stack { nodes: vec![glow] };
        assert!(stack.to_lut(5).is_none(), "an effect can't be a LUT");
        let out = stack.run(&image, None, &Scene::default());
        let level = |x: usize| out.pixels[4 * w + x][0];
        assert!(level(11) > 0.1, "glow on the selected side: {}", level(11));
        assert!(
            (level(20) - 0.04).abs() < 2e-3,
            "none on the other: {}",
            level(20)
        );
    }

    #[test]
    fn a_nodes_selection_can_be_seen_as_a_plane() {
        // Node 1 turns yellow to red; node 2 selects yellows; node 3 the subject.
        let subject = Plane::new(2, 1, vec![1.0, 0.0]);
        let scene = Scene {
            subject: Some(&subject),
            depth: None,
        };
        let stack = Stack {
            nodes: vec![
                Node {
                    select: yellows(),
                    correction: Correction {
                        hue_shift: -70.0,
                        ..Correction::default()
                    },
                    ..Node::default()
                },
                drain(yellows()),
                drain(Selection {
                    part: Some(Part::Subject),
                    ..Selection::default()
                }),
            ],
        };
        let image = Image::new(2, 1, vec![[0.9, 0.85, 0.2], [0.2, 0.3, 0.9]]);
        let first = stack.selection(0, &image, None, &scene).unwrap();
        assert!(first.values[0] > 0.9 && first.values[1] == 0.0, "{first:?}");
        // The second node sees the picture the first left: no yellow is left to select.
        let second = stack.selection(1, &image, None, &scene).unwrap();
        assert_eq!(second.values, vec![0.0, 0.0]);
        let third = stack.selection(2, &image, None, &scene).unwrap();
        assert_eq!(third.values, vec![1.0, 0.0]);
        // A node left out selects nothing, and there is no node past the end.
        let unknown = stack.selection(2, &image, None, &Scene::default()).unwrap();
        assert_eq!(unknown.values, vec![0.0, 0.0]);
        assert!(stack.selection(3, &image, None, &scene).is_none());
    }

    #[test]
    fn cleaning_a_matte_closes_its_holes() {
        let select = Selection {
            clean: Some([0.2, 0.6]),
            ..yellows()
        };
        // A colour only partly inside the key is taken in full once cleaned, or not at all.
        let at_hue = |hue: f32| {
            let [a, b] = crate::render::hue_chroma_to_ab(hue, 0.12);
            [0.75, a, b]
        };
        let raw = yellows().matte(at_hue(70.0));
        assert!(raw > 0.6 && raw < 1.0, "{raw}");
        assert_eq!(select.matte(at_hue(70.0)), 1.0);
        let raw = yellows().matte(at_hue(63.0));
        assert!(raw > 0.0 && raw < 0.2, "{raw}");
        assert_eq!(select.matte(at_hue(63.0)), 0.0);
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
        let lut = stack.to_lut(33).unwrap();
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
