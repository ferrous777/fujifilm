//! Nodes as a recipe file writes them, and the checks that turn them into a [`Stack`].
//!
//! ```yaml
//! grade:
//!   - name: "Greens toward teal"
//!     select:
//!       hue: { center: green, width: 60, soft: 20 }
//!     hue_shift: 25
//!     saturation: 0.85
//! ```
//!
//! A range of hues is one hue, `[from, to]` going up the wheel, or `{ center, width, soft }`.
//! A hue is a name (`red`, `orange`, `yellow`, `green`, `aqua`, `blue`, `purple`, `magenta`,
//! `cyan`, `teal`, `skin`, `foliage`, `sky`) or an OkLCh hue angle in degrees. A curve is a
//! list of `[x, y]` points.

use serde::Deserialize;

use super::{
    Band, Bloom, Correction, Curve, Effects, HUE_NAMES, HueRange, Key, Node, Part, Selection,
    Squeeze, Stack, Wheel, Window, hue_named,
};

/// The most nodes a recipe may have, and the most points one curve may have.
pub const MAX_NODES: usize = 32;
pub const MAX_POINTS: usize = 32;

/// How wide a hue range is, and how soft its edge, when a recipe only names the hue.
const HUE_WIDTH: f64 = 40.0;
const HUE_SOFT: f64 = 15.0;
/// How soft the ends of a saturation or luminance range are unless told.
const BAND_SOFT: f64 = 0.1;
/// How soft a radial window's edge is unless told, and the ends of a named depth range.
const WINDOW_SOFT: f32 = 0.5;
const DEPTH_SOFT: f32 = 0.15;
/// How far glow and halation spread (as shares of the longer side) and the level above
/// which a pixel gives off light, unless told. Glow is wide and soft; halation hugs the
/// brightest lights.
const GLOW_SIZE: f32 = 0.03;
const GLOW_THRESHOLD: f32 = 0.7;
const HALATION_SIZE: f32 = 0.012;
const HALATION_THRESHOLD: f32 = 0.88;

/// A hue: a name or degrees.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged, expecting = "a hue name or a number of degrees")]
pub enum RawHue {
    Degrees(f64),
    Name(String),
}

/// A range of hues: one hue (given the usual width), `[from, to]` going up the wheel, or
/// `{ center, width, soft }`. Read by hand, so each shape gets its own message.
#[derive(Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct RawHueRange(serde_norway::Value);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawBandSpan {
    low: Option<f64>,
    high: Option<f64>,
    soft: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    untagged,
    expecting = "a range written [low, high] or { low, high, soft }"
)]
pub enum RawBand {
    Pair([f64; 2]),
    Span(RawBandSpan),
}

/// A window as written: `{ shape: radial, center, size, angle, soft }` or
/// `{ shape: linear, from, to }`, with places as `[across, down]` shares of the picture.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "shape", rename_all = "lowercase", deny_unknown_fields)]
pub enum RawWindow {
    Radial {
        center: Option<[f64; 2]>,
        size: [f64; 2],
        angle: Option<f64>,
        soft: Option<f64>,
    },
    Linear {
        from: [f64; 2],
        to: [f64; 2],
    },
}

/// A range of distance: `near`, `middle`, `far`, or a range from 0 (nearest) to 1.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    untagged,
    expecting = "near, middle or far, or a range written [low, high] or { low, high, soft }"
)]
pub enum RawDepth {
    Name(String),
    Band(RawBand),
}

/// What a key reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RawFrom {
    /// The picture as the node finds it.
    #[default]
    Picture,
    /// The photo as it was, before the film simulation and the grade.
    Photo,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSelect {
    hue: Option<RawHueRange>,
    saturation: Option<RawBand>,
    luminance: Option<RawBand>,
    #[serde(default)]
    from: RawFrom,
    window: Option<RawWindow>,
    #[serde(default)]
    subject: bool,
    #[serde(default)]
    background: bool,
    depth: Option<RawDepth>,
    #[serde(default)]
    outside: bool,
    #[serde(default)]
    invert: bool,
    clean: Option<[f64; 2]>,
    feather: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawWheel {
    hue: Option<RawHue>,
    #[serde(default)]
    amount: f64,
    #[serde(default)]
    level: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSqueeze {
    toward: RawHue,
    amount: f64,
}

/// Glow or halation as written: `{ amount, size, threshold }`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawBloom {
    amount: f64,
    size: Option<f64>,
    threshold: Option<f64>,
}

/// One node exactly as written.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawNode {
    name: Option<String>,
    select: Option<RawSelect>,
    mix: Option<f64>,
    exposure: Option<f64>,
    printer_lights: Option<[f64; 3]>,
    temperature: Option<f64>,
    tint: Option<f64>,
    flare: Option<f64>,
    offset: Option<RawWheel>,
    lift: Option<RawWheel>,
    gamma: Option<RawWheel>,
    gain: Option<RawWheel>,
    contrast: Option<f64>,
    pivot: Option<f64>,
    tone_curve: Option<Vec<[f64; 2]>>,
    hue_shift: Option<f64>,
    hue_squeeze: Option<RawSqueeze>,
    saturation: Option<f64>,
    vibrance: Option<f64>,
    density: Option<f64>,
    hue_vs_hue: Option<Vec<(RawHue, f64)>>,
    hue_vs_sat: Option<Vec<(RawHue, f64)>>,
    hue_vs_lum: Option<Vec<(RawHue, f64)>>,
    lum_vs_sat: Option<Vec<[f64; 2]>>,
    sat_vs_sat: Option<Vec<[f64; 2]>>,
    sat_vs_lum: Option<Vec<[f64; 2]>>,
    glow: Option<RawBloom>,
    halation: Option<RawBloom>,
    blur: Option<f64>,
}

/// Collects what is wrong with a recipe's nodes, each with where it is.
struct Checker<'a> {
    errors: &'a mut Vec<String>,
    /// Where the node is: `grade.2`.
    node: String,
}

impl Checker<'_> {
    fn fail(&mut self, field: &str, message: String) {
        self.errors
            .push(format!("[{}.{field}] {message}", self.node));
    }

    /// A number within `min` to `max`, or `default` when it wasn't written.
    fn number(&mut self, field: &str, value: Option<f64>, min: f64, max: f64, default: f32) -> f32 {
        let Some(value) = value else {
            return default;
        };
        if !(min..=max).contains(&value) {
            self.fail(
                field,
                format!("{value} is outside the allowed range {min} to {max}"),
            );
            return default;
        }
        value as f32
    }

    fn hue(&mut self, field: &str, hue: &RawHue) -> f32 {
        match hue {
            RawHue::Degrees(degrees) if degrees.is_finite() => degrees.rem_euclid(360.0) as f32,
            RawHue::Degrees(degrees) => {
                self.fail(field, format!("{degrees} is not a hue"));
                0.0
            }
            RawHue::Name(name) => hue_named(name).unwrap_or_else(|| {
                let known: Vec<&str> = HUE_NAMES.iter().map(|(name, _)| *name).collect();
                self.fail(
                    field,
                    format!(
                        "'{name}' is not a hue: use degrees or one of {}",
                        known.join(", ")
                    ),
                );
                0.0
            }),
        }
    }

    fn hue_value(&mut self, field: &str, value: &serde_norway::Value) -> f32 {
        use serde_norway::Value;
        match value {
            Value::Number(n) => self.hue(field, &RawHue::Degrees(n.as_f64().unwrap_or(f64::NAN))),
            Value::String(name) => self.hue(field, &RawHue::Name(name.clone())),
            _ => {
                self.fail(field, "a hue is a name or a number of degrees".into());
                0.0
            }
        }
    }

    fn hue_range(&mut self, field: &str, range: &RawHueRange) -> HueRange {
        use serde_norway::Value;
        let mut found = HueRange {
            center: 0.0,
            width: HUE_WIDTH as f32,
            soft: HUE_SOFT as f32,
        };
        match &range.0 {
            Value::Sequence(ends) if ends.len() == 2 => {
                // From the first hue up the wheel to the second.
                let from = self.hue_value(field, &ends[0]);
                let to = self.hue_value(field, &ends[1]);
                found.width = (to - from).rem_euclid(360.0);
                found.center = (from + found.width / 2.0).rem_euclid(360.0);
            }
            Value::Mapping(map) => {
                let mut center = None;
                for (key, value) in map {
                    let number = value.as_f64();
                    match key.as_str() {
                        Some("center") => center = Some(self.hue_value(field, value)),
                        Some("width") => {
                            let at = format!("{field}.width");
                            found.width = self.number(&at, number, 0.0, 360.0, found.width);
                        }
                        Some("soft") => {
                            let at = format!("{field}.soft");
                            found.soft = self.number(&at, number, 0.0, 180.0, found.soft);
                        }
                        _ => self.fail(
                            field,
                            "a range of hues has only center, width and soft".into(),
                        ),
                    }
                    let needs_number = matches!(key.as_str(), Some("width" | "soft"));
                    if needs_number && number.is_none() {
                        self.fail(field, "width and soft are numbers of degrees".into());
                    }
                }
                match center {
                    Some(center) => found.center = center,
                    None => self.fail(field, "a range of hues needs a center".into()),
                }
            }
            one @ (Value::Number(_) | Value::String(_)) => {
                found.center = self.hue_value(field, one);
            }
            _ => self.fail(
                field,
                "write a hue, [from, to], or { center, width, soft }".into(),
            ),
        }
        found
    }

    fn band(&mut self, field: &str, band: &RawBand) -> Band {
        let (low, high, soft) = match band {
            RawBand::Pair([low, high]) => (Some(*low), Some(*high), None),
            RawBand::Span(span) => (span.low, span.high, span.soft),
        };
        let band = Band {
            low: self.number(&format!("{field}.low"), low, 0.0, 1.0, 0.0),
            high: self.number(&format!("{field}.high"), high, 0.0, 1.0, 1.0),
            soft: self.number(&format!("{field}.soft"), soft, 0.0, 1.0, BAND_SOFT as f32),
        };
        if band.low > band.high {
            self.fail(
                field,
                format!(
                    "the low end ({}) is above the high end ({})",
                    band.low, band.high
                ),
            );
        }
        band
    }

    /// A place on (or just off) the picture, as `[across, down]`.
    fn place(&mut self, field: &str, place: [f64; 2]) -> [f32; 2] {
        place.map(|share| self.number(field, Some(share), -1.0, 2.0, 0.5))
    }

    fn window(&mut self, window: &RawWindow) -> Window {
        match window {
            RawWindow::Radial {
                center,
                size,
                angle,
                soft,
            } => Window::Radial {
                center: self.place("select.window.center", center.unwrap_or([0.5, 0.5])),
                size: size
                    .map(|side| self.number("select.window.size", Some(side), 0.01, 4.0, 1.0)),
                angle: self.number("select.window.angle", *angle, -360.0, 360.0, 0.0),
                soft: self.number("select.window.soft", *soft, 0.0, 1.0, WINDOW_SOFT),
            },
            RawWindow::Linear { from, to } => {
                if from == to {
                    self.fail("select.window", "from and to are the same place".into());
                }
                Window::Linear {
                    from: self.place("select.window.from", *from),
                    to: self.place("select.window.to", *to),
                }
            }
        }
    }

    fn depth(&mut self, depth: &RawDepth) -> Band {
        let named = |low, high| Band {
            low,
            high,
            soft: DEPTH_SOFT,
        };
        match depth {
            RawDepth::Band(band) => self.band("select.depth", band),
            RawDepth::Name(name) => match name.trim().to_ascii_lowercase().as_str() {
                "near" => named(0.0, 0.3),
                "middle" => named(0.35, 0.65),
                "far" => named(0.7, 1.0),
                _ => {
                    self.fail(
                        "select.depth",
                        format!("'{name}' is not near, middle or far"),
                    );
                    named(0.0, 1.0)
                }
            },
        }
    }

    fn select(&mut self, select: &RawSelect) -> Selection {
        let key = Key {
            hue: select.hue.as_ref().map(|r| self.hue_range("select.hue", r)),
            saturation: select
                .saturation
                .as_ref()
                .map(|b| self.band("select.saturation", b)),
            luminance: select
                .luminance
                .as_ref()
                .map(|b| self.band("select.luminance", b)),
        };
        let part = match (select.subject, select.background) {
            (true, true) => {
                self.fail(
                    "select",
                    "subject and background together select nothing: use one".into(),
                );
                None
            }
            (true, false) => Some(Part::Subject),
            (false, true) => Some(Part::Background),
            (false, false) => None,
        };
        let clean = select.clean.map(|[black, white]| {
            if black >= white {
                self.fail(
                    "select.clean",
                    format!("the black end ({black}) must be below the white end ({white})"),
                );
            }
            [
                self.number("select.clean", Some(black), 0.0, 1.0, 0.0),
                self.number("select.clean", Some(white), 0.0, 1.0, 1.0),
            ]
        });
        Selection {
            key,
            from_photo: select.from == RawFrom::Photo,
            window: select.window.as_ref().map(|w| self.window(w)),
            part,
            depth: select.depth.as_ref().map(|d| self.depth(d)),
            outside: select.outside,
            invert: select.invert,
            clean,
            feather: self.number("select.feather", select.feather, 0.0, 0.25, 0.0),
        }
    }

    /// Glow or halation, with its usual reach and threshold unless told.
    fn bloom(
        &mut self,
        field: &str,
        bloom: &Option<RawBloom>,
        size: f32,
        threshold: f32,
    ) -> Option<Bloom> {
        let bloom = bloom.as_ref()?;
        Some(Bloom {
            amount: self.number(
                &format!("{field}.amount"),
                Some(bloom.amount),
                0.0,
                2.0,
                0.0,
            ),
            size: self.number(&format!("{field}.size"), bloom.size, 0.001, 0.2, size),
            threshold: self.number(
                &format!("{field}.threshold"),
                bloom.threshold,
                0.0,
                1.0,
                threshold,
            ),
        })
    }

    fn wheel(&mut self, field: &str, wheel: &Option<RawWheel>) -> Wheel {
        let Some(wheel) = wheel else {
            return Wheel::default();
        };
        let amount = self.number(
            &format!("{field}.amount"),
            Some(wheel.amount),
            0.0,
            0.5,
            0.0,
        );
        let hue = match &wheel.hue {
            Some(hue) => self.hue(&format!("{field}.hue"), hue),
            None => {
                if amount != 0.0 {
                    self.fail(field, "an amount needs a hue to push toward".into());
                }
                0.0
            }
        };
        Wheel {
            hue,
            amount,
            level: self.number(&format!("{field}.level"), Some(wheel.level), -1.0, 1.0, 0.0),
        }
    }

    /// Checks a curve's points: `x` within `x_range` and `y` within `y_range`.
    fn points(
        &mut self,
        field: &str,
        points: &[[f64; 2]],
        x_range: Option<[f64; 2]>,
        y_range: [f64; 2],
    ) -> Vec<[f32; 2]> {
        if points.len() > MAX_POINTS {
            self.fail(
                field,
                format!(
                    "{} points is more than the {MAX_POINTS} allowed",
                    points.len()
                ),
            );
        }
        for [x, y] in points {
            let x_ok = match x_range {
                Some([min, max]) => (min..=max).contains(x),
                None => x.is_finite(),
            };
            if !x_ok || !(y_range[0]..=y_range[1]).contains(y) {
                let across = match x_range {
                    Some([min, max]) => format!("{min} to {max}"),
                    None => "any hue".into(),
                };
                self.fail(
                    field,
                    format!(
                        "the point [{x}, {y}] is outside the curve: {across} across, {} to {} up",
                        y_range[0], y_range[1]
                    ),
                );
            }
        }
        points.iter().map(|&[x, y]| [x as f32, y as f32]).collect()
    }

    /// A curve over the hues, with values within `y_range`.
    fn hue_curve(
        &mut self,
        field: &str,
        points: &Option<Vec<(RawHue, f64)>>,
        y_range: [f64; 2],
    ) -> Curve {
        let Some(points) = points else {
            return Curve::default();
        };
        let degrees: Vec<[f64; 2]> = points
            .iter()
            .map(|(hue, y)| [self.hue(field, hue) as f64, *y])
            .collect();
        Curve::around(&self.points(field, &degrees, None, y_range), 360.0)
    }

    /// A curve over levels or saturations, 0 to 1, with values within `y_range`.
    fn curve(&mut self, field: &str, points: &Option<Vec<[f64; 2]>>, y_range: [f64; 2]) -> Curve {
        match points {
            Some(points) => Curve::open(&self.points(field, points, Some([0.0, 1.0]), y_range)),
            None => Curve::default(),
        }
    }

    fn node(&mut self, raw: &RawNode) -> Node {
        let select = self.select(&raw.select.clone().unwrap_or_default());
        let lights = raw.printer_lights.unwrap_or([0.0; 3]);
        let squeeze = raw.hue_squeeze.as_ref().map(|squeeze| Squeeze {
            toward: self.hue("hue_squeeze.toward", &squeeze.toward),
            amount: self.number("hue_squeeze.amount", Some(squeeze.amount), -1.0, 1.0, 0.0),
        });
        let tone = match &raw.tone_curve {
            Some(points) => {
                Curve::tone(&self.points("tone_curve", points, Some([0.0, 1.0]), [0.0, 1.0]))
            }
            None => Curve::default(),
        };
        // Multipliers for saturation, and lightness steps, within sensible limits.
        const TIMES: [f64; 2] = [0.0, 4.0];
        const STEP: [f64; 2] = [-0.5, 0.5];
        let correction = Correction {
            exposure: self.number("exposure", raw.exposure, -5.0, 5.0, 0.0),
            printer_lights: [0, 1, 2]
                .map(|c| self.number("printer_lights", Some(lights[c]), -50.0, 50.0, 0.0)),
            temperature: self.number("temperature", raw.temperature, -100.0, 100.0, 0.0) / 100.0,
            tint: self.number("tint", raw.tint, -100.0, 100.0, 0.0) / 100.0,
            flare: self.number("flare", raw.flare, -0.5, 0.5, 0.0),
            offset: self.wheel("offset", &raw.offset),
            lift: self.wheel("lift", &raw.lift),
            gamma: self.wheel("gamma", &raw.gamma),
            gain: self.wheel("gain", &raw.gain),
            contrast: self.number("contrast", raw.contrast, -1.0, 1.0, 0.0),
            pivot: self.number(
                "pivot",
                raw.pivot,
                0.05,
                0.95,
                super::correction::DEFAULT_PIVOT,
            ),
            tone,
            hue_shift: self.number("hue_shift", raw.hue_shift, -180.0, 180.0, 0.0),
            squeeze,
            hue_vs_hue: self.hue_curve("hue_vs_hue", &raw.hue_vs_hue, [-180.0, 180.0]),
            saturation: self.number("saturation", raw.saturation, 0.0, 4.0, 1.0),
            vibrance: self.number("vibrance", raw.vibrance, -1.0, 1.0, 0.0),
            hue_vs_sat: self.hue_curve("hue_vs_sat", &raw.hue_vs_sat, TIMES),
            lum_vs_sat: self.curve("lum_vs_sat", &raw.lum_vs_sat, TIMES),
            sat_vs_sat: self.curve("sat_vs_sat", &raw.sat_vs_sat, TIMES),
            hue_vs_lum: self.hue_curve("hue_vs_lum", &raw.hue_vs_lum, STEP),
            sat_vs_lum: self.curve("sat_vs_lum", &raw.sat_vs_lum, STEP),
            density: self.number("density", raw.density, -1.0, 1.0, 0.0),
        };
        Node {
            name: raw.name.clone().unwrap_or_default(),
            select,
            correction,
            effects: Effects {
                glow: self.bloom("glow", &raw.glow, GLOW_SIZE, GLOW_THRESHOLD),
                halation: self.bloom("halation", &raw.halation, HALATION_SIZE, HALATION_THRESHOLD),
                blur: self.number("blur", raw.blur, 0.0, 0.1, 0.0),
            },
            mix: self.number("mix", raw.mix, 0.0, 1.0, 1.0),
        }
    }
}

/// Checks a recipe's nodes and builds its stack. What is wrong is added to `errors`, each
/// with its place (`[grade.2.contrast] ...`, counting nodes from 1).
pub fn stack(nodes: &[RawNode], errors: &mut Vec<String>) -> Stack {
    if nodes.len() > MAX_NODES {
        errors.push(format!(
            "[grade] {} nodes is more than the {MAX_NODES} allowed",
            nodes.len()
        ));
    }
    let nodes = nodes
        .iter()
        .enumerate()
        .map(|(index, raw)| {
            Checker {
                errors,
                node: format!("grade.{}", index + 1),
            }
            .node(raw)
        })
        .collect();
    Stack { nodes }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(yaml: &str) -> Result<Stack, Vec<String>> {
        let raw: Vec<RawNode> = serde_norway::from_str(yaml).map_err(|e| vec![e.to_string()])?;
        let mut errors = Vec::new();
        let stack = stack(&raw, &mut errors);
        if errors.is_empty() {
            Ok(stack)
        } else {
            Err(errors)
        }
    }

    #[test]
    fn a_node_reads_as_written() {
        let stack = parse(
            r#"
- name: "Greens toward teal"
  select:
    hue: { center: green, width: 60, soft: 20 }
    saturation: [0.2, 1.0]
    luminance: { low: 0.1, high: 0.9 }
  mix: 0.8
  exposure: -0.3
  printer_lights: [1, 0, -2]
  temperature: 20
  lift: { hue: teal, amount: 0.04, level: -0.01 }
  contrast: 0.2
  pivot: 0.4
  tone_curve: [[0.25, 0.2], [0.75, 0.8]]
  hue_shift: 25
  hue_squeeze: { toward: 150, amount: 0.4 }
  saturation: 0.85
  hue_vs_sat: [[yellow, 1.0], [green, 0.7], [aqua, 1.0]]
  lum_vs_sat: [[0.6, 1.0], [1.0, 0.4]]
"#,
        )
        .unwrap();
        let node = &stack.nodes[0];
        assert_eq!(node.name, "Greens toward teal");
        assert_eq!(
            node.select.key.hue,
            Some(HueRange {
                center: 140.0,
                width: 60.0,
                soft: 20.0
            })
        );
        assert_eq!(
            node.select.key.saturation,
            Some(Band {
                low: 0.2,
                high: 1.0,
                soft: 0.1
            })
        );
        assert_eq!(node.select.key.luminance.unwrap().low, 0.1);
        assert_eq!(node.mix, 0.8);
        let c = &node.correction;
        assert_eq!((c.exposure, c.printer_lights), (-0.3, [1.0, 0.0, -2.0]));
        assert_eq!(c.temperature, 0.2, "written out of 100");
        assert_eq!(
            (c.lift.hue, c.lift.amount, c.lift.level),
            (195.0, 0.04, -0.01)
        );
        assert_eq!((c.contrast, c.pivot, c.hue_shift), (0.2, 0.4, 25.0));
        assert_eq!(
            c.squeeze,
            Some(Squeeze {
                toward: 150.0,
                amount: 0.4
            })
        );
        assert_eq!(c.tone.points().len(), 4, "black and white are added");
        assert_eq!(c.hue_vs_sat.points()[1], [140.0, 0.7]);
        assert!((c.lum_vs_sat.at(0.8, 1.0) - 0.7).abs() < 0.05);
    }

    #[test]
    fn a_bare_hue_gets_a_width_and_a_node_with_nothing_set_is_neutral() {
        let stack = parse("- select: { hue: sky }\n  saturation: 1.2\n- name: Idle\n").unwrap();
        assert_eq!(
            stack.nodes[0].select.key.hue,
            Some(HueRange {
                center: 245.0,
                width: 40.0,
                soft: 15.0
            })
        );
        assert!(stack.nodes[1].is_neutral());
        assert_eq!(stack.nodes[1].correction, Correction::default());
        // From one hue up the wheel to another, across the join at 0 too.
        let arc = |yaml: &str| parse(yaml).unwrap().nodes[0].select.key.hue.unwrap();
        let greens = arc("- select: { hue: [100, 180] }\n");
        assert_eq!((greens.center, greens.width), (140.0, 80.0));
        let reds = arc("- select: { hue: [magenta, orange] }\n");
        assert_eq!((reds.center, reds.width), (17.5, 75.0));
        assert!(parse("[]").unwrap().is_neutral());
    }

    #[test]
    fn selections_by_place_read_as_written() {
        let stack = parse(
            r#"
- select:
    subject: true
    feather: 0.01
    clean: [0.1, 0.9]
- select:
    outside: true
    depth: far
    from: photo
    hue: sky
- select:
    background: true
    depth: { low: 0.2, high: 0.8, soft: 0.05 }
    window: { shape: radial, size: [0.6, 0.8], soft: 0.3 }
- select:
    window: { shape: linear, from: [0.5, 0.0], to: [0.5, 0.6] }
"#,
        )
        .unwrap();
        let select = |i: usize| &stack.nodes[i].select;
        assert_eq!(select(0).part, Some(Part::Subject));
        assert_eq!(
            (select(0).feather, select(0).clean),
            (0.01, Some([0.1, 0.9]))
        );
        assert!(select(1).outside && select(1).from_photo);
        assert_eq!(select(1).depth.unwrap().low, 0.7, "far");
        assert_eq!(select(2).part, Some(Part::Background));
        assert_eq!(select(2).depth.unwrap().soft, 0.05);
        assert_eq!(
            select(2).window,
            Some(Window::Radial {
                center: [0.5, 0.5],
                size: [0.6, 0.8],
                angle: 0.0,
                soft: 0.3
            })
        );
        assert_eq!(
            select(3).window,
            Some(Window::Linear {
                from: [0.5, 0.0],
                to: [0.5, 0.6]
            })
        );
        assert!(stack.nodes.iter().all(|n| n.select.depends_on_place()));

        let errors = parse(
            "- select: { subject: true, background: true, depth: deep, clean: [0.9, 0.1], feather: 0.9, window: { shape: linear, from: [0.5, 0.5], to: [0.5, 0.5] } }\n",
        )
        .unwrap_err()
        .join("\n");
        for part in [
            "subject and background together",
            "'deep' is not near, middle or far",
            "[grade.1.select.clean] the black end",
            "[grade.1.select.feather] 0.9 is outside",
            "from and to are the same place",
        ] {
            assert!(errors.contains(part), "missing '{part}' in:\n{errors}");
        }
        assert!(parse("- select: { window: { shape: star } }\n").is_err());
        assert!(parse("- select: { from: film }\n").is_err());
    }

    #[test]
    fn texture_reads_as_written_with_its_usual_reach() {
        let stack = parse(
            "- glow: { amount: 0.4 }\n  halation: { amount: 0.6, size: 0.02, threshold: 0.9 }\n- select: { depth: far }\n  blur: 0.01\n",
        )
        .unwrap();
        let effects = stack.nodes[0].effects;
        assert_eq!(
            effects.glow,
            Some(Bloom {
                amount: 0.4,
                size: 0.03,
                threshold: 0.7
            })
        );
        assert_eq!(
            effects.halation,
            Some(Bloom {
                amount: 0.6,
                size: 0.02,
                threshold: 0.9
            })
        );
        assert_eq!(stack.nodes[1].effects.blur, 0.01);
        assert!(!stack.nodes[0].is_neutral() && stack.depends_on_place());
        let errors = parse("- glow: { amount: 9 }\n  blur: 0.5\n")
            .unwrap_err()
            .join("\n");
        assert!(
            errors.contains("[grade.1.glow.amount] 9 is outside"),
            "{errors}"
        );
        assert!(errors.contains("[grade.1.blur] 0.5 is outside"), "{errors}");
        assert!(
            parse("- glow: { size: 0.1 }\n").is_err(),
            "an amount is needed"
        );
    }

    #[test]
    fn what_is_wrong_is_told_with_its_place() {
        let errors = parse(
            r#"
- contrast: 3
- select:
    hue: puce
    luminance: [0.8, 0.2]
  gain: { amount: 0.1 }
  lum_vs_sat: [[1.5, 1.0]]
  hue_vs_hue: [[red, 400]]
"#,
        )
        .unwrap_err();
        let all = errors.join("\n");
        assert!(
            all.contains("[grade.1.contrast] 3 is outside the allowed range -1 to 1"),
            "{all}"
        );
        assert!(
            all.contains("[grade.2.select.hue] 'puce' is not a hue"),
            "{all}"
        );
        assert!(
            all.contains("[grade.2.select.luminance] the low end"),
            "{all}"
        );
        assert!(
            all.contains("[grade.2.gain] an amount needs a hue"),
            "{all}"
        );
        assert!(
            all.contains("[grade.2.lum_vs_sat] the point [1.5, 1]"),
            "{all}"
        );
        assert!(
            all.contains("[grade.2.hue_vs_hue] the point [25, 400]"),
            "{all}"
        );
        assert_eq!(errors.len(), 6);
    }

    #[test]
    fn unknown_keys_and_wrong_shapes_are_refused() {
        assert!(parse("- sharpen: 2\n").is_err());
        assert!(parse("- select: { color: red }\n").is_err());
        let wrong = parse("- select: { hue: [1, 2, 3] }\n")
            .unwrap_err()
            .join("\n");
        assert!(wrong.contains("write a hue, [from, to], or"), "{wrong}");
        let wrong = parse("- select: { hue: { center: red, wide: 3 } }\n").unwrap_err();
        assert!(
            wrong[0].contains("only center, width and soft"),
            "{wrong:?}"
        );
        let wrong = parse("- select: { hue: { width: 30 } }\n").unwrap_err();
        assert!(wrong[0].contains("needs a center"), "{wrong:?}");
        let many: String = (0..MAX_NODES + 1).map(|_| "- contrast: 0.1\n").collect();
        assert!(parse(&many).unwrap_err()[0].contains("more than the 32 allowed"));
    }
}
