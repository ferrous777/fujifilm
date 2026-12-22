//! Curves through control points: the "hue vs" and "lum vs" curves of a grading desk, and a
//! custom tone curve.
//!
//! A curve passes through every point it is given, smoothly, and never overshoots between two
//! of them (monotone cubic interpolation), so a gentle curve of a few points stays gentle.
//! Hue curves wrap around the colour wheel; the others hold their end values beyond the first
//! and last point.

/// A curve through control points, `[x, y]`.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Curve {
    /// Sorted by `x`; for a curve that wraps, every `x` is within one turn.
    points: Vec<[f32; 2]>,
    /// The slope at each point.
    slopes: Vec<f32>,
    /// The length of one turn, for a curve that wraps (360 for hue).
    period: Option<f32>,
}

impl Curve {
    /// A curve that holds its first and last values beyond its ends.
    pub fn open(points: &[[f32; 2]]) -> Curve {
        Curve::build(points.to_vec(), None)
    }

    /// A curve around a circle of `period` (360 for hue): after the last point it carries on
    /// to the first.
    pub fn around(points: &[[f32; 2]], period: f32) -> Curve {
        let wrapped = points
            .iter()
            .map(|&[x, y]| [x.rem_euclid(period), y])
            .collect();
        Curve::build(wrapped, Some(period))
    }

    /// A tone curve from levels to levels, 0 (black) to 1 (white). Black stays black and white
    /// stays white unless a point at 0 or 1 says otherwise.
    pub fn tone(points: &[[f32; 2]]) -> Curve {
        if points.is_empty() {
            return Curve::default();
        }
        let mut all = points.to_vec();
        if !all.iter().any(|p| p[0] <= 0.0) {
            all.push([0.0, 0.0]);
        }
        if !all.iter().any(|p| p[0] >= 1.0) {
            all.push([1.0, 1.0]);
        }
        Curve::build(all, None)
    }

    fn build(mut points: Vec<[f32; 2]>, period: Option<f32>) -> Curve {
        points.retain(|p| p[0].is_finite() && p[1].is_finite());
        points.sort_by(|a, b| a[0].total_cmp(&b[0]));
        // Two points at one place can't both be passed through: the first one stands.
        points.dedup_by(|later, first| later[0] == first[0]);
        let slopes = slopes(&points, period);
        Curve {
            points,
            slopes,
            period,
        }
    }

    /// A curve with no points changes nothing.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn points(&self) -> &[[f32; 2]] {
        &self.points
    }

    /// The curve's value at `x`, or `default` when the curve has no points.
    pub fn at(&self, x: f32, default: f32) -> f32 {
        let n = self.points.len();
        match n {
            0 => return default,
            1 => return self.points[0][1],
            _ => {}
        }
        let (first, last) = (self.points[0], self.points[n - 1]);
        let (i, x) = match self.period {
            Some(period) => {
                let x = x.rem_euclid(period);
                if x < first[0] {
                    // Between the last point and the first, a turn later.
                    let (x0, x1) = (last[0], first[0] + period);
                    let (m0, m1) = (self.slopes[n - 1], self.slopes[0]);
                    return hermite(x + period, [x0, last[1]], [x1, first[1]], m0, m1);
                }
                if x >= last[0] {
                    let (x0, x1) = (last[0], first[0] + period);
                    let (m0, m1) = (self.slopes[n - 1], self.slopes[0]);
                    return hermite(x, [x0, last[1]], [x1, first[1]], m0, m1);
                }
                (self.segment(x), x)
            }
            None => {
                if x <= first[0] {
                    return first[1];
                }
                if x >= last[0] {
                    return last[1];
                }
                (self.segment(x), x)
            }
        };
        hermite(
            x,
            self.points[i],
            self.points[i + 1],
            self.slopes[i],
            self.slopes[i + 1],
        )
    }

    /// The point at or before `x`, which is inside the curve.
    fn segment(&self, x: f32) -> usize {
        let after = self.points.partition_point(|p| p[0] <= x);
        after.clamp(1, self.points.len() - 1) - 1
    }
}

/// A cubic through two points with given slopes.
fn hermite(x: f32, [x0, y0]: [f32; 2], [x1, y1]: [f32; 2], m0: f32, m1: f32) -> f32 {
    let h = x1 - x0;
    if h <= 0.0 {
        return y0;
    }
    let t = ((x - x0) / h).clamp(0.0, 1.0);
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * y0
        + (t3 - 2.0 * t2 + t) * h * m0
        + (-2.0 * t3 + 3.0 * t2) * y1
        + (t3 - t2) * h * m1
}

/// Slopes that keep the curve from overshooting (Fritsch and Carlson's monotone cubic): where
/// the points turn, the curve is flat; elsewhere the slope is the harmonic mean of the
/// straight lines on either side.
fn slopes(points: &[[f32; 2]], period: Option<f32>) -> Vec<f32> {
    let n = points.len();
    if n < 2 {
        return vec![0.0; n];
    }
    // The straight-line slope and length of the segment after point `i`.
    let after = |i: usize| -> Option<(f32, f32)> {
        if i + 1 < n {
            let h = points[i + 1][0] - points[i][0];
            Some(((points[i + 1][1] - points[i][1]) / h, h))
        } else {
            period.map(|period| {
                let h = points[0][0] + period - points[i][0];
                ((points[0][1] - points[i][1]) / h, h)
            })
        }
    };
    (0..n)
        .map(|i| {
            let before = if i > 0 {
                after(i - 1)
            } else if period.is_some() {
                after(n - 1)
            } else {
                None
            };
            match (before, after(i)) {
                (Some((d0, h0)), Some((d1, h1))) => {
                    if d0 * d1 <= 0.0 {
                        0.0
                    } else {
                        let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
                        (w0 + w1) / (w0 / d0 + w1 / d1)
                    }
                }
                // An open curve's ends leave along the straight line to their neighbour.
                (None, Some((d, _))) | (Some((d, _)), None) => d,
                (None, None) => 0.0,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn an_empty_curve_gives_the_default_and_one_point_is_a_constant() {
        assert_eq!(Curve::default().at(0.3, 1.0), 1.0);
        assert!(Curve::default().is_empty());
        let flat = Curve::open(&[[0.5, 0.8]]);
        assert_eq!(flat.at(0.0, 1.0), 0.8);
        assert_eq!(flat.at(9.0, 1.0), 0.8);
    }

    #[test]
    fn a_curve_passes_through_its_points_in_any_order() {
        let curve = Curve::open(&[[0.8, 0.2], [0.0, 1.0], [0.4, 0.6]]);
        for [x, y] in [[0.0, 1.0], [0.4, 0.6], [0.8, 0.2]] {
            assert!(close(curve.at(x, 0.0), y), "at {x}");
        }
        // Beyond the ends it holds the end values.
        assert_eq!(curve.at(-1.0, 0.0), 1.0);
        assert_eq!(curve.at(2.0, 0.0), 0.2);
    }

    #[test]
    fn a_curve_never_overshoots_its_points() {
        // A step: a plain cubic spline would ring above 1 and below 0.
        let curve = Curve::open(&[[0.0, 0.0], [0.45, 0.0], [0.55, 1.0], [1.0, 1.0]]);
        let mut last = 0.0;
        for step in 0..=200 {
            let y = curve.at(step as f32 / 200.0, 0.0);
            assert!((0.0..=1.0).contains(&y), "{y}");
            assert!(y >= last - 1e-6, "rising throughout");
            last = y;
        }
    }

    #[test]
    fn a_hue_curve_wraps_around_the_wheel() {
        // One bump at red, fenced with zeros either side of the join at 0/360.
        let curve = Curve::around(&[[340.0, 0.0], [10.0, 20.0], [40.0, 0.0]], 360.0);
        assert!(close(curve.at(10.0, 0.0), 20.0));
        assert!(close(curve.at(370.0, 0.0), 20.0), "a turn later");
        assert!(close(curve.at(-350.0, 0.0), 20.0), "a turn earlier");
        let (before, after) = (curve.at(355.0, 0.0), curve.at(0.0, 0.0));
        assert!(before > 0.0 && before < 20.0, "{before}");
        assert!(after > before && after < 20.0, "rising across the join");
        assert!(close(curve.at(180.0, 0.0), 0.0), "flat on the far side");
    }

    #[test]
    fn two_points_on_a_hue_curve_make_a_smooth_wave() {
        let curve = Curve::around(&[[90.0, 1.0], [270.0, -1.0]], 360.0);
        assert!(close(curve.at(0.0, 0.0), 0.0));
        assert!(close(curve.at(180.0, 0.0), 0.0));
        for hue in (0..360).step_by(5) {
            let y = curve.at(hue as f32, 0.0);
            assert!((-1.0..=1.0).contains(&y));
        }
    }

    #[test]
    fn a_tone_curve_keeps_black_and_white_unless_told() {
        let s = Curve::tone(&[[0.25, 0.18], [0.75, 0.82]]);
        assert!(close(s.at(0.0, 0.0), 0.0) && close(s.at(1.0, 0.0), 1.0));
        assert!(s.at(0.5, 0.0) > 0.45 && s.at(0.5, 0.0) < 0.55);
        let matte = Curve::tone(&[[0.0, 0.06], [1.0, 0.94]]);
        assert!(close(matte.at(0.0, 0.0), 0.06) && close(matte.at(1.0, 0.0), 0.94));
        assert!(Curve::tone(&[]).is_empty());
    }

    #[test]
    fn repeated_and_broken_points_are_dropped() {
        let curve = Curve::open(&[[0.5, 1.0], [0.5, 3.0], [f32::NAN, 2.0], [1.0, 2.0]]);
        assert_eq!(curve.points(), &[[0.5, 1.0], [1.0, 2.0]]);
        assert!(close(curve.at(0.75, 0.0), 1.5));
    }
}
