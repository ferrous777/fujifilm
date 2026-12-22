//! A small renderer for previewing presets: applies the develop settings a recipe maps to,
//! and a film look for its simulation, to an already-rendered photo.
//!
//! It is not Lightroom's pipeline, and the film looks are fuji2lr's own approximations (see
//! [`crate::looks`]), so a preview shows the character of a recipe rather than a pixel match.
//! Work happens in OkLab, a perceptual space, so tone and colour adjustments behave evenly
//! across hues.

use crate::looks::{Look, Lut3d};
use crate::mapping::{DevelopSettings, LrWhiteBalance};

/// An image as sRGB-encoded floats in 0..=1, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 3]>,
}

impl Image {
    pub fn new(width: usize, height: usize, pixels: Vec<[f32; 3]>) -> Self {
        assert_eq!(
            pixels.len(),
            width * height,
            "pixel count must match the size"
        );
        Self {
            width,
            height,
            pixels,
        }
    }

    pub fn from_rgb8(width: usize, height: usize, bytes: &[u8]) -> Self {
        let pixels = bytes
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| {
                [
                    p[0] as f32 / 255.0,
                    p[1] as f32 / 255.0,
                    p[2] as f32 / 255.0,
                ]
            })
            .collect();
        Self::new(width, height, pixels)
    }

    /// Opens a JPEG or PNG, or a RAF, whose embedded camera JPEG is used.
    pub fn open(path: &std::path::Path) -> anyhow::Result<Self> {
        use anyhow::Context;
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let encoded = if crate::filmmode::is_raf(&bytes) {
            crate::filmmode::raf_preview(&bytes)?
        } else {
            &bytes[..]
        };
        let decoded =
            decode_upright(encoded).with_context(|| format!("decoding {}", path.display()))?;
        if decoded.width() == 0 || decoded.height() == 0 {
            anyhow::bail!("{} is empty", path.display());
        }
        Ok(Self::from_dynamic(&decoded))
    }

    pub fn from_dynamic(image: &image::DynamicImage) -> Self {
        let rgb = image.to_rgb8();
        Self::from_rgb8(rgb.width() as usize, rgb.height() as usize, rgb.as_raw())
    }

    pub fn to_rgb8(&self) -> Vec<u8> {
        self.pixels
            .iter()
            .flat_map(|p| p.map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8))
            .collect()
    }

    pub fn to_rgb_image(&self) -> image::RgbImage {
        image::RgbImage::from_raw(self.width as u32, self.height as u32, self.to_rgb8())
            .expect("buffer matches size")
    }

    /// A copy no larger than `max_side` on its long side, averaged down for a clean preview.
    pub fn downscaled(&self, max_side: usize) -> Image {
        let long = self.width.max(self.height);
        if long <= max_side || max_side == 0 {
            return self.clone();
        }
        let scale = long as f32 / max_side as f32;
        let w = ((self.width as f32 / scale).round() as usize).max(1);
        let h = ((self.height as f32 / scale).round() as usize).max(1);
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            let y0 = (y as f32 * scale) as usize;
            let y1 = (((y + 1) as f32 * scale) as usize).clamp(y0 + 1, self.height);
            for x in 0..w {
                let x0 = (x as f32 * scale) as usize;
                let x1 = (((x + 1) as f32 * scale) as usize).clamp(x0 + 1, self.width);
                let mut sum = [0.0_f32; 3];
                for yy in y0..y1 {
                    for p in &self.pixels[yy * self.width + x0..yy * self.width + x1] {
                        // Average in linear light so edges don't darken.
                        for c in 0..3 {
                            sum[c] += srgb_to_linear(p[c]);
                        }
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as f32;
                pixels.push(sum.map(|s| linear_to_srgb(s / n)));
            }
        }
        Image::new(w, h, pixels)
    }
}

/// Decodes an image and turns it the way the camera's EXIF orientation says, so a portrait
/// stored sideways comes out upright.
fn decode_upright(encoded: &[u8]) -> image::ImageResult<image::DynamicImage> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(encoded))
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut decoded = image::DynamicImage::from_decoder(decoder)?;
    decoded.apply_orientation(orientation);
    Ok(decoded)
}

/// Adapts a preset's settings for a photo that is already rendered, such as a camera JPEG:
/// the dynamic-range exposure offset is for raws shot darker to protect highlights, and
/// Lightroom's baseline sharpening of 40 is for raws, so neither applies here.
pub fn for_rendered_photo(mut settings: DevelopSettings) -> DevelopSettings {
    settings.exposure = None;
    settings.sharpness = (settings.sharpness - 40).max(0);
    settings
}

/// The colour temperature a rendered photo is taken to have been balanced for. Presets name
/// absolute temperatures; on a JPEG they act relative to this.
pub const AS_SHOT_KELVIN: f64 = 5500.0;

/// Renders `image` with a recipe's develop settings and its simulation's look. A LUT, when
/// given, replaces the look's colour and tone character (it is applied in sRGB).
pub fn render(
    image: &Image,
    settings: &DevelopSettings,
    look: &Look,
    lut: Option<&Lut3d>,
) -> Image {
    let (w, h) = (image.width, image.height);
    let gains = white_balance_gains(settings.white_balance);
    let exposure = 2_f32.powf(settings.exposure.unwrap_or(0.0) as f32);

    // Light, then the look, into OkLab.
    let mut lab: Vec<[f32; 3]> = image
        .pixels
        .iter()
        .map(|p| {
            let mut lin = [0.0; 3];
            for c in 0..3 {
                lin[c] = soft_clip(srgb_to_linear(p[c]) * gains[c] * exposure);
            }
            match lut {
                Some(lut) => {
                    let graded = lut.apply(lin.map(linear_to_srgb));
                    linear_to_oklab(graded.map(srgb_to_linear))
                }
                None => {
                    let lab = linear_to_oklab(lin);
                    let toned = look.apply(lab);
                    // A black-and-white look keeps the colour for now: the grey mixer
                    // (colour filters included) needs it, and drops it afterwards.
                    if look.monochrome {
                        [toned[0], lab[1], lab[2]]
                    } else {
                        toned
                    }
                }
            }
        })
        .collect();

    // Colour adjustments, per pixel.
    let mixer = settings.grayscale.map(|g| g.mixer);
    let mono = look.monochrome || mixer.is_some();
    for p in &mut lab {
        *p = adjust_colour(*p, settings, mono, mixer);
    }

    // Tone adjustments that look at neighbours: clarity, sharpening, noise reduction.
    let mut l: Vec<f32> = lab.iter().map(|p| p[0]).collect();
    if settings.clarity != 0 {
        let radius = (w.max(h) / 60).max(2);
        let blurred = box_blur(&l, w, h, radius);
        let amount = settings.clarity as f32 / 100.0 * 0.8;
        for (v, b) in l.iter_mut().zip(&blurred) {
            let mid = 1.0 - (2.0 * *v - 1.0).abs().min(1.0);
            *v += amount * (*v - b) * mid;
        }
    }
    if settings.luminance_smoothing > 0 {
        let blurred = box_blur(&l, w, h, 1);
        let t = (settings.luminance_smoothing as f32 / 100.0 * 0.6).min(1.0);
        for (v, b) in l.iter_mut().zip(&blurred) {
            *v += (b - *v) * t;
        }
    }
    if settings.sharpness > 0 {
        let blurred = box_blur(&l, w, h, 1);
        let amount = settings.sharpness as f32 / 150.0 * 0.8;
        for (v, b) in l.iter_mut().zip(&blurred) {
            *v += amount * (*v - b);
        }
    }
    if settings.grain_amount > 0 {
        add_grain(&mut l, w, h, settings);
    }
    for (p, v) in lab.iter_mut().zip(l) {
        p[0] = v;
    }

    // Split toning goes on after the grey is final.
    if let Some(tone) = settings.grayscale.and_then(|g| g.split_toning) {
        let shadow = hue_chroma_to_ab(
            tone.shadow_hue as f32,
            tone.shadow_saturation as f32 / 100.0 * 0.06,
        );
        let high = hue_chroma_to_ab(
            tone.highlight_hue as f32,
            tone.highlight_saturation as f32 / 100.0 * 0.06,
        );
        for p in &mut lab {
            let t = smoothstep(0.2, 0.8, p[0]);
            p[1] += shadow[0] * (1.0 - t) + high[0] * t;
            p[2] += shadow[1] * (1.0 - t) + high[1] * t;
        }
    }

    let pixels = lab
        .into_iter()
        .map(|p| into_gamut(p).map(linear_to_srgb))
        .collect();
    Image::new(w, h, pixels)
}

/// Puts a colour grade on a finished picture: every pixel goes through the LUT.
pub fn apply_lut(image: &Image, lut: &Lut3d) -> Image {
    let pixels = image.pixels.iter().map(|&p| lut.apply(p)).collect();
    Image::new(image.width, image.height, pixels)
}

/// Renders a rendered photo (a camera JPEG) with a recipe: its develop settings and its
/// simulation's look, or `look_lut` in place of that look; then the recipe's grading nodes;
/// and last the recipe's own colour grade when `grade` is given. `scene` is what is known
/// about the photo (its subject, its depth) for nodes that select by it.
pub fn render_recipe(
    image: &Image,
    recipe: &crate::recipe::Recipe,
    look_lut: Option<&Lut3d>,
    grade: Option<&Lut3d>,
    scene: &crate::tools::Scene,
) -> Image {
    let settings = for_rendered_photo(crate::mapping::compute_develop_settings(recipe));
    let look = Look::for_simulation(recipe.base_simulation);
    let mut rendered = render(image, &settings, &look, look_lut);
    if !recipe.grade.is_neutral() {
        rendered = recipe.grade.run(&rendered, Some(image), scene);
    }
    match grade {
        Some(grade) => apply_lut(&rendered, grade),
        None => rendered,
    }
}

/// What node `index` of a recipe's grade selects on a photo, as a grey picture: white where
/// the node works in full, black where it leaves the picture alone. The photo is rendered
/// with the recipe first, as for [`render_recipe`], since nodes key from that picture.
/// `None` when the recipe has no such node.
pub fn render_selection(
    image: &Image,
    recipe: &crate::recipe::Recipe,
    look_lut: Option<&Lut3d>,
    scene: &crate::tools::Scene,
    index: usize,
) -> Option<Image> {
    let settings = for_rendered_photo(crate::mapping::compute_develop_settings(recipe));
    let look = Look::for_simulation(recipe.base_simulation);
    let rendered = render(image, &settings, &look, look_lut);
    let matte = recipe
        .grade
        .selection(index, &rendered, Some(image), scene)?;
    let pixels = matte.values.iter().map(|&v| [v; 3]).collect();
    Some(Image::new(matte.width, matte.height, pixels))
}

/// Converts OkLab to linear sRGB, lowering chroma (keeping hue and lightness) when the colour
/// is outside sRGB, so vivid looks saturate rather than shift hue as channels clip.
pub fn into_gamut(lab: [f32; 3]) -> [f32; 3] {
    let inside = |rgb: [f32; 3]| rgb.iter().all(|c| (-1e-4..=1.0 + 1e-4).contains(c));
    let l = lab[0].clamp(0.0, 1.0);
    let rgb = oklab_to_linear([l, lab[1], lab[2]]);
    if inside(rgb) {
        return rgb.map(|c| c.clamp(0.0, 1.0));
    }
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..12 {
        let mid = (lo + hi) / 2.0;
        if inside(oklab_to_linear([l, lab[1] * mid, lab[2] * mid])) {
            lo = mid
        } else {
            hi = mid
        }
    }
    oklab_to_linear([l, lab[1] * lo, lab[2] * lo]).map(|c| c.clamp(0.0, 1.0))
}

/// Tone, saturation and HSL in OkLab: everything that needs only the pixel itself.
fn adjust_colour(
    lab: [f32; 3],
    s: &DevelopSettings,
    mono: bool,
    mixer: Option<[i64; 8]>,
) -> [f32; 3] {
    let [mut l, a, b] = lab;
    let (mut c, mut hue) = ab_to_chroma_hue(a, b);

    // Contrast, then highlights and shadows, like the sliders of the same names.
    l = s_curve(l, s.contrast as f32 / 100.0 * 0.5);
    let highlights = s.highlights as f32 / 100.0;
    let shadows = s.shadows as f32 / 100.0;
    l += 0.12 * highlights * smoothstep(0.45, 0.95, l);
    l += 0.12 * shadows * smoothstep(0.0, 0.12, l) * (1.0 - smoothstep(0.15, 0.6, l));

    let colourful = (c / 0.08).min(1.0);
    if mono {
        // Grey from the mixer: each band brightens or darkens where that colour was.
        if let Some(mixer) = mixer {
            let weights = band_weights(hue);
            let shift: f32 = (0..8).map(|i| weights[i] * mixer[i] as f32 / 100.0).sum();
            l += 0.2 * shift * colourful;
        }
        return [l, 0.0, 0.0];
    }

    // Vibrance favours muted colours; saturation scales all of them.
    let vibrance = s.vibrance as f32 / 100.0;
    c *= 1.0 + vibrance * (1.0 - (c / 0.2).min(1.0));
    c *= 1.0 + s.saturation as f32 / 100.0;

    if let Some(hsl) = s.hsl {
        let weights = band_weights(hue);
        let (mut dh, mut ds, mut dl) = (0.0, 0.0, 0.0);
        for i in 0..8 {
            dh += weights[i] * hsl[i].hue as f32 / 100.0 * 30.0;
            ds += weights[i] * hsl[i].saturation as f32 / 100.0;
            dl += weights[i] * hsl[i].luminance as f32 / 100.0;
        }
        hue += dh;
        c *= 1.0 + ds;
        l += 0.2 * dl * colourful;
    }
    let [a, b] = hue_chroma_to_ab(hue, c.max(0.0));
    [l, a, b]
}

/// White-balance gains that move a photo balanced for [`AS_SHOT_KELVIN`] to the preset's
/// temperature and tint, keeping brightness about the same.
pub fn white_balance_gains(wb: LrWhiteBalance) -> [f32; 3] {
    let LrWhiteBalance::Custom { temperature, tint } = wb else {
        return [1.0; 3];
    };
    // A higher temperature setting means the light was bluer, so the photo is warmed.
    let from = kelvin_to_rgb(AS_SHOT_KELVIN);
    let to = kelvin_to_rgb(temperature as f64);
    let mut gains = [0.0_f32; 3];
    for c in 0..3 {
        gains[c] = (from[c] / to[c]) as f32;
    }
    // Positive tint is magenta: less green.
    gains[1] *= 1.0 - (tint as f32 / 150.0) * 0.25;
    let luma = 0.2126 * gains[0] + 0.7152 * gains[1] + 0.0722 * gains[2];
    gains.map(|g| g / luma)
}

/// The linear RGB of a black body at `kelvin`, normalized to its largest channel
/// (after Tanner Helland's fit, converted to linear light).
pub fn kelvin_to_rgb(kelvin: f64) -> [f64; 3] {
    let t = kelvin.clamp(1000.0, 40000.0) / 100.0;
    let r = if t <= 66.0 {
        255.0
    } else {
        329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2)
    };
    let g = if t <= 66.0 {
        99.470_802_586_1 * t.ln() - 161.119_568_166_1
    } else {
        288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2)
    };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
    };
    let rgb = [r, g, b].map(|v| srgb_to_linear((v.clamp(1.0, 255.0) / 255.0) as f32) as f64);
    let max = rgb.iter().cloned().fold(0.0, f64::max);
    rgb.map(|v| v / max)
}

fn add_grain(l: &mut [f32], w: usize, h: usize, s: &DevelopSettings) {
    let noise: Vec<f32> = (0..w * h).map(|i| hash_noise(i as u32)).collect();
    // Larger grain is noise blurred a little; normalize so the strength stays the same.
    let radius = if s.grain_size >= 50 { 1 } else { 0 };
    let noise = if radius > 0 {
        let blurred = box_blur(&noise, w, h, radius);
        let spread = (blurred.iter().map(|v| v * v).sum::<f32>() / blurred.len() as f32)
            .sqrt()
            .max(1e-6);
        blurred.into_iter().map(|v| v / spread * 0.577).collect()
    } else {
        noise
    };
    let amount = s.grain_amount as f32 / 100.0 * 0.09;
    for (v, n) in l.iter_mut().zip(noise) {
        // Film grain shows most in the midtones.
        let mid = 1.0 - (2.0 * *v - 1.0).abs().min(1.0);
        *v += amount * n * (0.35 + 0.65 * mid);
    }
}

/// Deterministic noise in -1..1, the same for a pixel on every render.
fn hash_noise(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// A separable box blur with clamped edges.
pub fn box_blur(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 {
        return src.to_vec();
    }
    let pass = |src: &[f32], len: usize, count: usize, stride: usize, step: usize| -> Vec<f32> {
        let mut out = vec![0.0; src.len()];
        let r = radius as isize;
        let n = (2 * radius + 1) as f32;
        for line in 0..count {
            let at = |i: isize| src[line * stride + (i.clamp(0, len as isize - 1) as usize) * step];
            let mut sum: f32 = (-r..=r).map(at).sum();
            for i in 0..len as isize {
                out[line * stride + i as usize * step] = sum / n;
                sum += at(i + r + 1) - at(i - r);
            }
        }
        out
    };
    let rows = pass(src, w, h, w, 1);
    pass(&rows, h, w, 1, w)
}

/// An S-curve through 0, ½ and 1: positive `k` adds contrast, negative takes it away.
pub fn s_curve(x: f32, k: f32) -> f32 {
    let k = k.clamp(-0.9, 0.9);
    let inside = x.clamp(0.0, 1.0);
    x - k * (2.0 * std::f32::consts::PI * inside).sin() / (2.0 * std::f32::consts::PI)
}

pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Compresses light above 0.8 smoothly toward 1, as film and cameras roll off highlights.
fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    if x <= KNEE {
        x.max(0.0)
    } else {
        let over = x - KNEE;
        KNEE + (1.0 - KNEE) * (1.0 - (-over / (1.0 - KNEE)).exp())
    }
}

/// The OkLCh hues (degrees) the eight Lightroom colour bands centre on.
pub const BAND_HUES: [f32; 8] = [25.0, 55.0, 100.0, 140.0, 195.0, 255.0, 300.0, 340.0];

/// How much each colour band applies at a hue: a triangle between neighbouring band centres,
/// summing to 1.
pub fn band_weights(hue: f32) -> [f32; 8] {
    let h = hue.rem_euclid(360.0);
    let mut weights = [0.0; 8];
    for i in 0..8 {
        let from = BAND_HUES[i];
        let to = BAND_HUES[(i + 1) % 8] + if i == 7 { 360.0 } else { 0.0 };
        let hh = if h < from { h + 360.0 } else { h };
        if hh >= from && hh < to {
            let t = (hh - from) / (to - from);
            weights[i] = 1.0 - t;
            weights[(i + 1) % 8] = t;
            break;
        }
    }
    weights
}

pub fn ab_to_chroma_hue(a: f32, b: f32) -> (f32, f32) {
    (
        (a * a + b * b).sqrt(),
        b.atan2(a).to_degrees().rem_euclid(360.0),
    )
}

pub fn hue_chroma_to_ab(hue: f32, chroma: f32) -> [f32; 2] {
    let r = hue.to_radians();
    [chroma * r.cos(), chroma * r.sin()]
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Linear sRGB to OkLab (Björn Ottosson's matrices).
pub fn linear_to_oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

pub fn oklab_to_linear([l, a, b]: [f32; 3]) -> [f32; 3] {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::looks::Look;
    use crate::mapping::compute_develop_settings;
    use crate::recipe::{Recipe, Simulation, Strength};

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// A gradient of greys and a band of saturated colours.
    fn test_card() -> Image {
        let (w, h) = (64, 32);
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let t = x as f32 / (w - 1) as f32;
                pixels.push(if y < h / 2 {
                    [t, t, t]
                } else {
                    let hue = t * 360.0;
                    let [a, b] = hue_chroma_to_ab(hue, 0.12);
                    oklab_to_linear([0.65, a, b]).map(|c| linear_to_srgb(c.clamp(0.0, 1.0)))
                });
            }
        }
        Image::new(w, h, pixels)
    }

    fn mean_chroma(image: &Image) -> f32 {
        image
            .pixels
            .iter()
            .map(|p| {
                let [_, a, b] = linear_to_oklab(p.map(srgb_to_linear));
                (a * a + b * b).sqrt()
            })
            .sum::<f32>()
            / image.pixels.len() as f32
    }

    fn neutral() -> DevelopSettings {
        let mut recipe = Recipe::new("Neutral", Simulation::Provia);
        recipe.color = 0;
        for_rendered_photo(compute_develop_settings(&recipe))
    }

    #[test]
    fn opens_photos_and_raf_previews() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("photo.png");
        image::RgbImage::from_pixel(4, 2, image::Rgb([255, 128, 0]))
            .save(&png)
            .unwrap();
        let photo = Image::open(&png).unwrap();
        assert_eq!((photo.width, photo.height), (4, 2));
        assert!(close(photo.pixels[0][1], 128.0 / 255.0, 1e-6));

        // A RAF opens as its embedded JPEG.
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(6, 4, image::Rgb([20, 200, 90]))
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        let jpeg = jpeg.into_inner();
        let path = dir.path().join("DSCF0001.RAF");
        std::fs::write(&path, raf_with(&jpeg)).unwrap();
        let photo = Image::open(&path).unwrap();
        assert_eq!((photo.width, photo.height), (6, 4));

        assert!(Image::open(&dir.path().join("missing.jpg")).is_err());
    }

    /// A RAF holding `jpeg` as its embedded preview.
    fn raf_with(jpeg: &[u8]) -> Vec<u8> {
        let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
        raf.resize(100, 0);
        raf[84..88].copy_from_slice(&100u32.to_be_bytes());
        raf[88..92].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
        raf.extend(jpeg);
        raf
    }

    /// A 6×4 JPEG, red on the left and blue on the right, tagged with an EXIF orientation.
    fn oriented_jpeg(orientation: u16) -> Vec<u8> {
        let img = image::RgbImage::from_fn(6, 4, |x, _| {
            if x < 3 {
                image::Rgb([230, 20, 20])
            } else {
                image::Rgb([20, 20, 230])
            }
        });
        let mut plain = std::io::Cursor::new(Vec::new());
        img.write_to(&mut plain, image::ImageFormat::Jpeg).unwrap();
        let plain = plain.into_inner();
        // EXIF: little-endian TIFF with one IFD0 entry, Orientation (0x0112) as a SHORT.
        let mut tiff = b"II".to_vec();
        tiff.extend(42u16.to_le_bytes());
        tiff.extend(8u32.to_le_bytes());
        tiff.extend(1u16.to_le_bytes());
        tiff.extend(0x0112u16.to_le_bytes());
        tiff.extend(3u16.to_le_bytes());
        tiff.extend(1u32.to_le_bytes());
        tiff.extend(orientation.to_le_bytes());
        tiff.extend([0, 0]);
        tiff.extend(0u32.to_le_bytes());
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend(((tiff.len() + 8) as u16).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(tiff);
        jpeg.extend(&plain[2..]); // the rest, after the original SOI
        jpeg
    }

    #[test]
    fn photos_open_the_way_up_the_camera_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let jpeg = oriented_jpeg(6); // rotate 90° clockwise to view
        let direct = dir.path().join("portrait.jpg");
        std::fs::write(&direct, &jpeg).unwrap();
        let raf = dir.path().join("portrait.RAF");
        std::fs::write(&raf, raf_with(&jpeg)).unwrap();
        for path in [direct, raf] {
            let photo = Image::open(&path).unwrap();
            assert_eq!((photo.width, photo.height), (4, 6), "{}", path.display());
            // The left (red) side is now the top; the right (blue) side the bottom.
            let top = photo.pixels[0];
            let bottom = photo.pixels[5 * 4 + 3];
            assert!(top[0] > 0.6 && top[2] < 0.3, "top {top:?}");
            assert!(bottom[2] > 0.6 && bottom[0] < 0.3, "bottom {bottom:?}");
        }
        let upright = dir.path().join("upright.jpg");
        std::fs::write(&upright, oriented_jpeg(1)).unwrap();
        let photo = Image::open(&upright).unwrap();
        assert_eq!((photo.width, photo.height), (6, 4));
    }

    #[test]
    fn oklab_round_trips() {
        for rgb in [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [0.2, 0.5, 0.9],
            [0.9, 0.1, 0.05],
        ] {
            let back = oklab_to_linear(linear_to_oklab(rgb));
            for c in 0..3 {
                assert!(close(back[c], rgb[c], 1e-4), "{rgb:?} -> {back:?}");
            }
        }
        let grey = linear_to_oklab([0.18; 3]);
        assert!(
            close(grey[1], 0.0, 1e-4) && close(grey[2], 0.0, 1e-4),
            "grey has no chroma"
        );
    }

    #[test]
    fn an_identity_render_leaves_the_photo_alone() {
        let card = test_card();
        let out = render(&card, &neutral(), &Look::identity(), None);
        let worst = card
            .pixels
            .iter()
            .zip(&out.pixels)
            .flat_map(|(a, b)| (0..3).map(move |c| (a[c] - b[c]).abs()))
            .fold(0.0, f32::max);
        // Only the highlight roll-off above 80% linear changes anything.
        assert!(worst < 0.04, "worst channel change {worst}");
    }

    #[test]
    fn contrast_darkens_shadows_and_brightens_highlights() {
        assert!(s_curve(0.25, 0.4) < 0.25);
        assert!(s_curve(0.75, 0.4) > 0.75);
        assert!(close(s_curve(0.5, 0.4), 0.5, 1e-6));
        assert!(close(s_curve(0.0, 0.4), 0.0, 1e-6) && close(s_curve(1.0, 0.4), 1.0, 1e-6));
        assert!(s_curve(0.25, -0.4) > 0.25, "negative contrast flattens");
        // Monotonic at the strongest setting.
        let values: Vec<f32> = (0..=100).map(|i| s_curve(i as f32 / 100.0, 0.9)).collect();
        assert!(values.windows(2).all(|w| w[1] >= w[0]));
    }

    #[test]
    fn colour_raises_saturation_and_monochrome_removes_it() {
        let card = test_card();
        let base = mean_chroma(&render(&card, &neutral(), &Look::identity(), None));
        let mut vivid = Recipe::new("Vivid", Simulation::Provia);
        vivid.color = 4;
        let more = mean_chroma(&render(
            &card,
            &compute_develop_settings(&vivid),
            &Look::identity(),
            None,
        ));
        assert!(more > base * 1.1, "{more} vs {base}");

        let acros = Recipe::new("Acros", Simulation::Acros);
        let out = render(
            &card,
            &compute_develop_settings(&acros),
            &Look::for_simulation(Simulation::Acros),
            None,
        );
        assert!(mean_chroma(&out) < 0.002);
    }

    #[test]
    fn colour_chrome_effect_darkens_reds_not_greys() {
        let card = test_card();
        let mut plain = Recipe::new("Plain", Simulation::Provia);
        plain.color = 0;
        let mut chrome = plain.clone();
        chrome.color_chrome_effect = Strength::Strong;
        let a = render(
            &card,
            &for_rendered_photo(compute_develop_settings(&plain)),
            &Look::identity(),
            None,
        );
        let b = render(
            &card,
            &for_rendered_photo(compute_develop_settings(&chrome)),
            &Look::identity(),
            None,
        );
        let lum = |p: [f32; 3]| linear_to_oklab(p.map(srgb_to_linear))[0];
        // Red sits at hue ~25°, about 1/14 of the way along the colour band (row 24).
        let red = 24 * 64 + 4;
        let grey = 8 * 64 + 32;
        assert!(lum(b.pixels[red]) < lum(a.pixels[red]) - 0.01);
        assert!(close(lum(b.pixels[grey]), lum(a.pixels[grey]), 1e-3));
    }

    #[test]
    fn rendered_photos_skip_raw_only_settings() {
        let mut recipe = Recipe::new("DR400", Simulation::Provia);
        recipe.dynamic_range = crate::recipe::DynamicRange::Dr400;
        let raw = compute_develop_settings(&recipe);
        assert_eq!(raw.exposure, Some(2.0));
        let rendered = for_rendered_photo(raw.clone());
        assert_eq!(rendered.exposure, None);
        assert_eq!(rendered.sharpness, raw.sharpness - 40);
    }

    #[test]
    fn warmer_white_balance_raises_red_over_blue() {
        let warm = white_balance_gains(LrWhiteBalance::Custom {
            temperature: 7500,
            tint: 0,
        });
        assert!(warm[0] > 1.0 && warm[2] < 1.0, "{warm:?}");
        let cool = white_balance_gains(LrWhiteBalance::Custom {
            temperature: 4000,
            tint: 0,
        });
        assert!(cool[0] < 1.0 && cool[2] > 1.0, "{cool:?}");
        let same = white_balance_gains(LrWhiteBalance::Custom {
            temperature: AS_SHOT_KELVIN as i64,
            tint: 0,
        });
        assert!(same.iter().all(|g| close(*g, 1.0, 1e-4)), "{same:?}");
        let magenta = white_balance_gains(LrWhiteBalance::Custom {
            temperature: 5500,
            tint: 50,
        });
        assert!(magenta[1] < magenta[0] && magenta[1] < magenta[2]);
        assert_eq!(white_balance_gains(LrWhiteBalance::AsShot), [1.0; 3]);
    }

    #[test]
    fn grain_is_stable_and_centred() {
        let flat = Image::new(32, 32, vec![[0.5; 3]; 1024]);
        let mut recipe = Recipe::new("Grainy", Simulation::Provia);
        recipe.color = 0;
        recipe.grain_effect.roughness = Strength::Strong;
        let s = for_rendered_photo(compute_develop_settings(&recipe));
        let a = render(&flat, &s, &Look::identity(), None);
        assert_eq!(
            a,
            render(&flat, &s, &Look::identity(), None),
            "the same every time"
        );
        let mean = a.pixels.iter().map(|p| p[1]).sum::<f32>() / 1024.0;
        assert!(close(mean, 0.5, 0.01), "{mean}");
        assert!(
            a.pixels.iter().any(|p| (p[1] - 0.5).abs() > 0.01),
            "visible"
        );
    }

    #[test]
    fn out_of_gamut_colours_keep_their_hue() {
        // A blue far beyond sRGB: clipping channels would turn it violet.
        let [l, a, b] = linear_to_oklab([0.05, 0.08, 0.6]);
        let vivid = [l, a * 2.5, b * 2.5];
        let out = into_gamut(vivid);
        assert!(out.iter().all(|c| (0.0..=1.0).contains(c)));
        let (_, hue_in) = ab_to_chroma_hue(vivid[1], vivid[2]);
        let lab_out = linear_to_oklab(out);
        let (_, hue_out) = ab_to_chroma_hue(lab_out[1], lab_out[2]);
        assert!((hue_in - hue_out).abs() < 2.0, "{hue_in} -> {hue_out}");
        assert!((lab_out[0] - l).abs() < 0.01, "lightness kept");
    }

    #[test]
    fn colour_filters_change_black_and_white() {
        let card = test_card();
        let render_sim = |sim| {
            let r = Recipe::new("Mono", sim);
            render(
                &card,
                &for_rendered_photo(compute_develop_settings(&r)),
                &Look::for_simulation(sim),
                None,
            )
        };
        let plain = render_sim(Simulation::Acros);
        let red = render_sim(Simulation::AcrosR);
        let lum = |p: [f32; 3]| linear_to_oklab(p.map(srgb_to_linear))[0];
        // Blue (hue ~255°) sits about 71% along the colour band; a red filter darkens it.
        let blue = 24 * 64 + 45;
        assert!(
            lum(red.pixels[blue]) < lum(plain.pixels[blue]) - 0.02,
            "{} vs {}",
            lum(red.pixels[blue]),
            lum(plain.pixels[blue])
        );
        assert!(mean_chroma(&red) < 0.002, "still black and white");
    }

    #[test]
    fn band_weights_blend_between_neighbours() {
        assert_eq!(
            band_weights(BAND_HUES[2]),
            [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        );
        let between = band_weights((BAND_HUES[5] + BAND_HUES[6]) / 2.0);
        assert!(close(between[5], 0.5, 1e-4) && close(between[6], 0.5, 1e-4));
        for hue in (0..360).step_by(7) {
            let sum: f32 = band_weights(hue as f32).iter().sum();
            assert!(close(sum, 1.0, 1e-4), "hue {hue}");
        }
    }

    #[test]
    fn downscaling_keeps_the_aspect_and_average() {
        let card = test_card();
        let small = card.downscaled(16);
        assert_eq!((small.width, small.height), (16, 8));
        let mean = |i: &Image| {
            i.pixels.iter().map(|p| srgb_to_linear(p[0])).sum::<f32>() / i.pixels.len() as f32
        };
        assert!(close(mean(&small), mean(&card), 0.01));
        assert_eq!(card.downscaled(1000), card);
    }

    #[test]
    fn box_blur_preserves_flat_areas_and_softens_edges() {
        let (w, h) = (10, 1);
        let step: Vec<f32> = (0..10).map(|x| if x < 5 { 0.0 } else { 1.0 }).collect();
        let b = box_blur(&step, w, h, 1);
        assert!(close(b[0], 0.0, 1e-6) && close(b[9], 1.0, 1e-6));
        assert!(b[4] > 0.0 && b[5] < 1.0);
    }
}
