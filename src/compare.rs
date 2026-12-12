//! Compares a photo edited with a preset against a reference photo shot on the film the
//! preset imitates: color histograms, mean color, contrast and saturation, with a rating
//! and tuning suggestions. Ported from `tools/lr_compare.py`'s local comparison.

use std::path::Path;

use anyhow::{Context, Result};
use image::{DynamicImage, ImageBuffer, Rgb, RgbImage, imageops::FilterType};
use serde::Serialize;

/// Both images are resized to this before measuring, as the Python tool did.
const SIZE: u32 = 512;
const BINS: usize = 64;

/// An image as rows of RGB values from 0 to 1.
pub struct Pixels {
    data: Vec<[f64; 3]>,
}

impl Pixels {
    pub fn from_image(image: &DynamicImage) -> Self {
        let resized = image
            .resize_exact(SIZE, SIZE, FilterType::Lanczos3)
            .to_rgb8();
        Self::from_rgb(&resized)
    }

    pub fn from_rgb(image: &RgbImage) -> Self {
        let data = image
            .pixels()
            .map(|p| {
                [
                    p[0] as f64 / 255.0,
                    p[1] as f64 / 255.0,
                    p[2] as f64 / 255.0,
                ]
            })
            .collect();
        Self { data }
    }

    fn len(&self) -> f64 {
        self.data.len().max(1) as f64
    }

    fn mean(&self) -> [f64; 3] {
        let mut sum = [0.0; 3];
        for p in &self.data {
            for c in 0..3 {
                sum[c] += p[c];
            }
        }
        sum.map(|s| s / self.len())
    }

    /// Standard deviation of luminance (Rec. 709 weights).
    fn contrast(&self) -> f64 {
        let lum: Vec<f64> = self
            .data
            .iter()
            .map(|p| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2])
            .collect();
        let mean = lum.iter().sum::<f64>() / self.len();
        (lum.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / self.len()).sqrt()
    }

    /// Mean chroma: the brightest channel minus the darkest, per pixel.
    fn saturation(&self) -> f64 {
        self.data
            .iter()
            .map(|p| {
                p.iter().cloned().fold(f64::MIN, f64::max)
                    - p.iter().cloned().fold(f64::MAX, f64::min)
            })
            .sum::<f64>()
            / self.len()
    }

    /// Per-channel histograms, each normalized to sum to 1.
    fn histograms(&self) -> [[f64; BINS]; 3] {
        let mut h = [[0.0; BINS]; 3];
        for p in &self.data {
            for c in 0..3 {
                // Like numpy, the top edge (1.0) falls in the last bin.
                let bin = ((p[c] * BINS as f64) as usize).min(BINS - 1);
                h[c][bin] += 1.0;
            }
        }
        for channel in &mut h {
            for v in channel.iter_mut() {
                *v /= self.len();
            }
        }
        h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MeanColor {
    pub red_diff: f64,
    pub green_diff: f64,
    pub blue_diff: f64,
    pub euclidean: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Contrast {
    pub contrast_a: f64,
    pub contrast_b: f64,
    pub contrast_diff: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Saturation {
    pub saturation_a: f64,
    pub saturation_b: f64,
    pub saturation_diff: f64,
}

/// How a result compares with a reference. Field names match the Python tool's JSON.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Metrics {
    /// Histogram intersection averaged over channels: 1.0 means identical distributions.
    pub histogram_similarity: f64,
    pub mean_color: MeanColor,
    pub contrast: Contrast,
    pub saturation: Saturation,
}

/// Measures `result` (a) against `reference` (b).
pub fn compare(result: &Pixels, reference: &Pixels) -> Metrics {
    let (ha, hb) = (result.histograms(), reference.histograms());
    let histogram_similarity = (0..3)
        .map(|c| (0..BINS).map(|i| ha[c][i].min(hb[c][i])).sum::<f64>())
        .sum::<f64>()
        / 3.0;

    let (ma, mb) = (result.mean(), reference.mean());
    let diff = [ma[0] - mb[0], ma[1] - mb[1], ma[2] - mb[2]];
    let (ca, cb) = (result.contrast(), reference.contrast());
    let (sa, sb) = (result.saturation(), reference.saturation());

    Metrics {
        histogram_similarity,
        mean_color: MeanColor {
            red_diff: diff[0],
            green_diff: diff[1],
            blue_diff: diff[2],
            euclidean: diff.iter().map(|d| d * d).sum::<f64>().sqrt(),
        },
        contrast: Contrast {
            contrast_a: ca,
            contrast_b: cb,
            contrast_diff: ca - cb,
        },
        saturation: Saturation {
            saturation_a: sa,
            saturation_b: sb,
            saturation_diff: sa - sb,
        },
    }
}

/// Loads and compares two image files.
pub fn compare_files(result: &Path, reference: &Path) -> Result<Metrics> {
    let load = |p: &Path| -> Result<Pixels> {
        let image = image::open(p).with_context(|| format!("Could not open {}", p.display()))?;
        Ok(Pixels::from_image(&image))
    };
    Ok(compare(&load(result)?, &load(reference)?))
}

impl Metrics {
    pub fn rating(&self) -> &'static str {
        match self.histogram_similarity {
            s if s > 0.85 => "EXCELLENT",
            s if s > 0.70 => "GOOD",
            s if s > 0.55 => "FAIR",
            _ => "POOR",
        }
    }

    /// What to change in the preset, from the same thresholds as the Python tool.
    pub fn suggestions(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mc = &self.mean_color;
        if mc.red_diff.abs() > 0.05 {
            let d = if mc.red_diff > 0.0 { "warm" } else { "cool" };
            out.push(format!(
                "Image is too {d} (red channel off by {:+.3})",
                mc.red_diff
            ));
        }
        if mc.blue_diff.abs() > 0.05 {
            let d = if mc.blue_diff > 0.0 { "blue" } else { "yellow" };
            out.push(format!(
                "Image is too {d} (blue channel off by {:+.3})",
                mc.blue_diff
            ));
        }
        let c = self.contrast.contrast_diff;
        if c.abs() > 0.02 {
            let d = if c > 0.0 { "contrasty" } else { "flat" };
            out.push(format!("Image is too {d} (contrast diff: {c:+.3})"));
        }
        let s = self.saturation.saturation_diff;
        if s.abs() > 0.03 {
            let d = if s > 0.0 { "saturated" } else { "desaturated" };
            out.push(format!("Image is too {d} (saturation diff: {s:+.3})"));
        }
        out
    }

    /// A plain-text report.
    pub fn report(&self, name: &str) -> String {
        let mc = &self.mean_color;
        let mut lines = vec![
            format!("Film preset comparison: {name}"),
            String::new(),
            format!(
                "Histogram similarity: {:.3}  (1.0 = identical)",
                self.histogram_similarity
            ),
            String::new(),
            "Mean color difference:".to_owned(),
            format!("  Red:    {:+.4}", mc.red_diff),
            format!("  Green:  {:+.4}", mc.green_diff),
            format!("  Blue:   {:+.4}", mc.blue_diff),
            format!("  Total:  {:.4}", mc.euclidean),
            String::new(),
            "Contrast:".to_owned(),
            format!("  Result:     {:.4}", self.contrast.contrast_a),
            format!("  Reference:  {:.4}", self.contrast.contrast_b),
            format!("  Diff:       {:+.4}", self.contrast.contrast_diff),
            String::new(),
            "Saturation:".to_owned(),
            format!("  Result:     {:.4}", self.saturation.saturation_a),
            format!("  Reference:  {:.4}", self.saturation.saturation_b),
            format!("  Diff:       {:+.4}", self.saturation.saturation_diff),
            String::new(),
            format!("Overall rating: {}", self.rating()),
        ];
        let suggestions = self.suggestions();
        if suggestions.is_empty() {
            lines.push("No significant adjustments needed.".to_owned());
        } else {
            lines.push("Tuning suggestions:".to_owned());
            lines.extend(suggestions.into_iter().map(|s| format!("  - {s}")));
        }
        lines.join("\n") + "\n"
    }
}

/// The two photos next to each other at the same height (at most 1080 px), on a dark
/// background, result on the left.
pub fn side_by_side(result: &DynamicImage, reference: &DynamicImage) -> RgbImage {
    const GAP: u32 = 20;
    const TOP: u32 = 40;
    let height = result.height().min(reference.height()).clamp(1, 1080);
    let scale = |img: &DynamicImage| {
        let width = ((img.width() as f64) * height as f64 / img.height() as f64)
            .round()
            .max(1.0) as u32;
        img.resize_exact(width, height, FilterType::Lanczos3)
            .to_rgb8()
    };
    let (a, b) = (scale(result), scale(reference));
    let mut canvas: RgbImage =
        ImageBuffer::from_pixel(a.width() + GAP + b.width(), height + TOP, Rgb([30, 30, 30]));
    image::imageops::replace(&mut canvas, &a, 0, TOP as i64);
    image::imageops::replace(&mut canvas, &b, (a.width() + GAP) as i64, TOP as i64);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(r: u8, g: u8, b: u8) -> Pixels {
        Pixels::from_rgb(&ImageBuffer::from_pixel(8, 8, Rgb([r, g, b])))
    }

    #[test]
    fn identical_images_match_perfectly() {
        let a = flat(120, 100, 80);
        let m = compare(&a, &flat(120, 100, 80));
        assert!((m.histogram_similarity - 1.0).abs() < 1e-12);
        assert_eq!(m.mean_color.euclidean, 0.0);
        assert_eq!(m.rating(), "EXCELLENT");
        assert!(m.suggestions().is_empty());
    }

    #[test]
    fn a_redder_result_is_too_warm() {
        let m = compare(&flat(200, 100, 100), &flat(150, 100, 100));
        assert!(m.mean_color.red_diff > 0.19 && m.mean_color.red_diff < 0.2);
        assert!(m.suggestions().iter().any(|s| s.contains("too warm (")));
        assert!(m.saturation.saturation_diff > 0.0);
    }

    #[test]
    fn contrast_is_luminance_spread() {
        let mut img: RgbImage = ImageBuffer::from_pixel(2, 1, Rgb([0, 0, 0]));
        img.put_pixel(1, 0, Rgb([255, 255, 255]));
        let m = compare(&Pixels::from_rgb(&img), &flat(128, 128, 128));
        assert!((m.contrast.contrast_a - 0.5).abs() < 1e-9);
        assert!(m.contrast.contrast_b.abs() < 1e-9);
        assert!(m.suggestions().iter().any(|s| s.contains("contrasty")));
    }

    #[test]
    fn white_lands_in_the_last_bin() {
        let h = flat(255, 255, 255).histograms();
        assert_eq!(h[0][BINS - 1], 1.0);
    }

    #[test]
    fn report_and_json_name_every_metric() {
        let m = compare(&flat(10, 20, 30), &flat(10, 20, 30));
        let report = m.report("Kodachrome 64");
        assert!(report.contains("Kodachrome 64") && report.contains("Overall rating: EXCELLENT"));
        let json = serde_json::to_value(m).unwrap();
        for key in [
            "histogram_similarity",
            "mean_color",
            "contrast",
            "saturation",
        ] {
            assert!(json.get(key).is_some(), "{key}");
        }
        assert!(json["mean_color"].get("euclidean").is_some());
    }

    #[test]
    fn side_by_side_matches_heights() {
        let a = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(200, 100, Rgb([255, 0, 0])));
        let b = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(50, 50, Rgb([0, 0, 255])));
        let out = side_by_side(&a, &b);
        // Both scaled to 50 px tall: 100 + 20 + 50 wide, 50 + 40 tall.
        assert_eq!((out.width(), out.height()), (170, 90));
        assert_eq!(out.get_pixel(0, 0), &Rgb([30, 30, 30]));
        assert_eq!(out.get_pixel(10, 60), &Rgb([255, 0, 0]));
        assert_eq!(out.get_pixel(130, 60), &Rgb([0, 0, 255]));
    }
}
