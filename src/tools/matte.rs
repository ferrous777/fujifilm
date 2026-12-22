//! Mattes in space: windows, and planes such as a depth map or a subject mask.
//!
//! A qualifier selects pixels by their colour. These select by where a pixel is: inside a
//! soft-edged shape (a power window), on the subject or the background, near or far. A
//! [`Plane`] is a grey picture of the photo, one value for each place, 0 to 1; a [`Scene`]
//! holds the planes known for a photo.

use crate::render::{Image, box_blur, smoothstep};

/// One value, 0 to 1, for each place in a picture, row by row. It need not be the size of
/// the picture it describes: it is read by place, not by pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f32>,
}

impl Plane {
    pub fn new(width: usize, height: usize, values: Vec<f32>) -> Plane {
        assert!(width > 0 && height > 0, "a plane has a size");
        assert_eq!(values.len(), width * height, "one value for each place");
        Plane {
            width,
            height,
            values,
        }
    }

    pub fn filled(width: usize, height: usize, value: f32) -> Plane {
        Plane::new(width, height, vec![value; width * height])
    }

    /// A plane from a picture's brightness: white is 1 and black is 0, so a matte painted
    /// or exported elsewhere can be used.
    pub fn from_image(image: &Image) -> Plane {
        let values = image
            .pixels
            .iter()
            .map(|p| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2])
            .collect();
        Plane::new(image.width, image.height, values)
    }

    /// How much of the picture the plane covers: its mean value.
    pub fn coverage(&self) -> f32 {
        self.values.iter().sum::<f32>() / self.values.len() as f32
    }

    /// The value at a place: `u` across from 0 (left) to 1, `v` down from 0 (top) to 1.
    pub fn at(&self, u: f32, v: f32) -> f32 {
        let x = (u * self.width as f32 - 0.5).clamp(0.0, (self.width - 1) as f32);
        let y = (v * self.height as f32 - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let value = |x: usize, y: usize| self.values[y * self.width + x];
        let top = value(x0, y0) * (1.0 - fx) + value(x1, y0) * fx;
        let bottom = value(x0, y1) * (1.0 - fx) + value(x1, y1) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// The same plane at another size.
    pub fn resized(&self, width: usize, height: usize) -> Plane {
        let mut values = Vec::with_capacity(width * height);
        for y in 0..height {
            let v = (y as f32 + 0.5) / height as f32;
            for x in 0..width {
                values.push(self.at((x as f32 + 0.5) / width as f32, v));
            }
        }
        Plane::new(width, height, values)
    }

    /// Stretches the values to fill 0 to 1, ignoring the stray half percent at each end.
    pub fn normalised(&self) -> Plane {
        let mut sorted = self.values.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |share: f32| sorted[((sorted.len() - 1) as f32 * share) as usize];
        let (low, high) = (at(0.005), at(0.995));
        let span = (high - low).max(1e-6);
        let values = self
            .values
            .iter()
            .map(|v| ((v - low) / span).clamp(0.0, 1.0))
            .collect();
        Plane::new(self.width, self.height, values)
    }

    /// Fits a coarse plane to the edges of the picture it describes (He, Sun and Tang's
    /// guided filter): where the picture has an edge, the plane gets one in the same place;
    /// where the picture is smooth, the plane stays smooth. The result is the size of
    /// `guide`. `radius` is how far, in pixels, an edge may pull the plane.
    pub fn refined(&self, guide: &Image, radius: usize) -> Plane {
        let (w, h) = (guide.width, guide.height);
        let coarse = self.resized(w, h).values;
        let light: Vec<f32> = guide
            .pixels
            .iter()
            .map(|p| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2])
            .collect();
        let blur = |values: &[f32]| box_blur(values, w, h, radius.max(1));
        let times =
            |a: &[f32], b: &[f32]| -> Vec<f32> { a.iter().zip(b).map(|(a, b)| a * b).collect() };
        let (mean_light, mean_coarse) = (blur(&light), blur(&coarse));
        let (mean_square, mean_both) =
            (blur(&times(&light, &light)), blur(&times(&light, &coarse)));
        // How much the plane follows the picture's light in each neighbourhood.
        const SMOOTH: f32 = 2e-3;
        let mut slope = vec![0.0; w * h];
        let mut base = vec![0.0; w * h];
        for i in 0..w * h {
            let variance = mean_square[i] - mean_light[i] * mean_light[i];
            let together = mean_both[i] - mean_light[i] * mean_coarse[i];
            slope[i] = together / (variance + SMOOTH);
            base[i] = mean_coarse[i] - slope[i] * mean_light[i];
        }
        let (slope, base) = (blur(&slope), blur(&base));
        let values = (0..w * h)
            .map(|i| (slope[i] * light[i] + base[i]).clamp(0.0, 1.0))
            .collect();
        Plane::new(w, h, values)
    }
}

/// What is known about a photo besides its pixels. A plane that isn't known is `None`, and
/// a node that needs it is left out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene<'a> {
    /// The subject: 1 on it, 0 on the background. A plane that is all but empty means the
    /// photo has no subject to speak of (a street, a landscape).
    pub subject: Option<&'a Plane>,
    /// Distance from the camera: 0 for the nearest thing in the picture, 1 for the farthest.
    pub depth: Option<&'a Plane>,
}

/// The least of a picture a subject covers. Below it the photo is taken to have no subject,
/// and nodes that select the subject or the background are left out: a look built on
/// setting a subject off from its background has nothing to work with, and darkening or
/// blurring a whole landscape as "background" is not what it meant.
pub const LEAST_SUBJECT: f32 = 0.004;

impl Scene<'_> {
    /// Whether the photo has a subject: a subject plane that covers enough of it.
    pub fn has_subject(&self) -> bool {
        self.subject
            .is_some_and(|plane| plane.coverage() >= LEAST_SUBJECT)
    }
}

/// The planes of a photo, owned: what a [`Scene`] borrows from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mattes {
    pub subject: Option<Plane>,
    pub depth: Option<Plane>,
}

impl Mattes {
    pub fn scene(&self) -> Scene<'_> {
        Scene {
            subject: self.subject.as_ref(),
            depth: self.depth.as_ref(),
        }
    }
}

/// A soft-edged shape on the picture: the colourist's power window. Places are given as
/// shares of the picture, `[across, down]` from the top left, so a window fits any size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Window {
    /// An ellipse: `size` is its full width and height, `angle` turns it (degrees), and
    /// `soft` is how much of its radius the edge fades over, half inside and half outside.
    Radial {
        center: [f32; 2],
        size: [f32; 2],
        angle: f32,
        soft: f32,
    },
    /// A gradient: full at `from` and behind it, fading to nothing at `to` and beyond.
    Linear { from: [f32; 2], to: [f32; 2] },
}

impl Window {
    /// How far inside the window a place is, 0 to 1. `aspect` is the picture's width over
    /// its height, so a round window is round and an angle is the angle seen.
    pub fn at(&self, u: f32, v: f32, aspect: f32) -> f32 {
        match *self {
            Window::Radial {
                center,
                size,
                angle,
                soft,
            } => {
                // Work in units of the picture's height, where distances are true.
                let (dx, dy) = ((u - center[0]) * aspect, v - center[1]);
                let (sin, cos) = angle.to_radians().sin_cos();
                let (along, across) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                let (rx, ry) = (
                    (size[0] * aspect / 2.0).max(1e-4),
                    (size[1] / 2.0).max(1e-4),
                );
                let distance = ((along / rx).powi(2) + (across / ry).powi(2)).sqrt();
                if soft <= 0.0 {
                    return if distance <= 1.0 { 1.0 } else { 0.0 };
                }
                1.0 - smoothstep(1.0 - soft, 1.0 + soft, distance)
            }
            Window::Linear { from, to } => {
                let (dx, dy) = ((to[0] - from[0]) * aspect, to[1] - from[1]);
                let length = dx * dx + dy * dy;
                if length <= 1e-9 {
                    return 1.0;
                }
                let along = ((u - from[0]) * aspect * dx + (v - from[1]) * dy) / length;
                1.0 - smoothstep(0.0, 1.0, along)
            }
        }
    }
}

/// Runs `work` over the rows of a picture, on as many threads as the machine offers. Each
/// call gets a row's number and its pixels.
pub fn each_row<T: Send>(pixels: &mut [T], width: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let width = width.max(1);
    let rows = pixels.len() / width;
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8)
        .min(rows.max(1));
    if threads <= 1 {
        for (y, row) in pixels.chunks_mut(width).enumerate() {
            work(y, row);
        }
        return;
    }
    let share = rows.div_ceil(threads);
    std::thread::scope(|scope| {
        for (part, band) in pixels.chunks_mut(share * width).enumerate() {
            let work = &work;
            scope.spawn(move || {
                for (y, row) in band.chunks_mut(width).enumerate() {
                    work(part * share + y, row);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn a_plane_is_read_by_place_and_blends_between_its_values() {
        let plane = Plane::new(2, 1, vec![0.0, 1.0]);
        assert!(
            close(plane.at(0.25, 0.5), 0.0),
            "the middle of the left value"
        );
        assert!(close(plane.at(0.75, 0.5), 1.0));
        assert!(close(plane.at(0.5, 0.5), 0.5), "half way between");
        assert!(close(plane.at(-3.0, 9.0), 0.0), "held at the edges");
        assert_eq!(Plane::filled(3, 2, 0.4).at(0.9, 0.1), 0.4);
    }

    #[test]
    fn resizing_keeps_the_picture() {
        let ramp = Plane::new(4, 1, vec![0.0, 0.25, 0.5, 0.75]);
        let wide = ramp.resized(8, 2);
        assert_eq!((wide.width, wide.height), (8, 2));
        assert!(wide.values.windows(2).take(7).all(|w| w[1] >= w[0]));
        let back = wide.resized(4, 1);
        for (a, b) in back.values.iter().zip(&ramp.values) {
            assert!((a - b).abs() < 0.07, "{a} vs {b}");
        }
    }

    #[test]
    fn a_plane_comes_from_a_pictures_brightness_and_stretches_to_fill() {
        let image = Image::new(2, 1, vec![[0.0; 3], [1.0; 3]]);
        assert_eq!(Plane::from_image(&image).values, vec![0.0, 1.0]);
        let narrow = Plane::new(4, 1, vec![0.2, 0.3, 0.4, 0.5]).normalised();
        assert!(close(narrow.values[0], 0.0) && close(narrow.values[3], 1.0));
        assert_eq!(
            Plane::filled(2, 2, 0.3).normalised().values,
            vec![0.0; 4],
            "flat"
        );
    }

    #[test]
    fn refining_moves_a_soft_matte_onto_the_pictures_edge() {
        // A picture with a hard edge at the middle, and a matte whose edge is soft and a
        // few pixels off.
        let (w, h) = (64, 16);
        let picture = Image::new(
            w,
            h,
            (0..w * h)
                .map(|i| if i % w < w / 2 { [0.15; 3] } else { [0.85; 3] })
                .collect(),
        );
        let matte = Plane::new(
            w,
            h,
            (0..w * h)
                .map(|i| smoothstep(22.0, 36.0, (i % w) as f32))
                .collect(),
        );
        let refined = matte.refined(&picture, 8);
        assert_eq!((refined.width, refined.height), (w, h));
        let row = &refined.values[8 * w..9 * w];
        let step = row[w / 2] - row[w / 2 - 1];
        let before = matte.values[8 * w + w / 2] - matte.values[8 * w + w / 2 - 1];
        assert!(step > 0.4 && step > before * 3.0, "{step} from {before}");
        assert!(row[4] < 0.1 && row[w - 5] > 0.9, "the ends are kept");
    }

    #[test]
    fn a_radial_window_is_round_whatever_the_pictures_shape() {
        let window = Window::Radial {
            center: [0.5, 0.5],
            size: [0.25, 0.5],
            angle: 0.0,
            soft: 0.2,
        };
        // On a 2:1 picture a quarter of the width is half the height: a circle.
        let aspect = 2.0;
        assert_eq!(window.at(0.5, 0.5, aspect), 1.0);
        let right = window.at(0.5 + 0.125, 0.5, aspect);
        let below = window.at(0.5, 0.75, aspect);
        assert!(close(right, 0.5) && close(below, 0.5), "{right} {below}");
        assert_eq!(window.at(0.9, 0.5, aspect), 0.0);
        let hard = Window::Radial {
            center: [0.5, 0.5],
            size: [0.5, 0.5],
            angle: 0.0,
            soft: 0.0,
        };
        assert_eq!((hard.at(0.7, 0.5, 1.0), hard.at(0.8, 0.5, 1.0)), (1.0, 0.0));
    }

    #[test]
    fn turning_a_window_turns_it_as_seen() {
        let wide = |angle| Window::Radial {
            center: [0.5, 0.5],
            size: [0.8, 0.2],
            angle,
            soft: 0.1,
        };
        assert_eq!(wide(0.0).at(0.8, 0.5, 1.0), 1.0);
        assert_eq!(wide(0.0).at(0.5, 0.8, 1.0), 0.0);
        assert_eq!(wide(90.0).at(0.5, 0.8, 1.0), 1.0, "now it stands upright");
        assert_eq!(wide(90.0).at(0.8, 0.5, 1.0), 0.0);
    }

    #[test]
    fn a_linear_window_fades_from_one_place_to_another() {
        // A sky gradient: full at the top, gone by the middle.
        let sky = Window::Linear {
            from: [0.5, 0.0],
            to: [0.5, 0.5],
        };
        assert_eq!(sky.at(0.1, 0.0, 1.5), 1.0);
        assert!(close(sky.at(0.9, 0.25, 1.5), 0.5));
        assert_eq!(sky.at(0.5, 0.5, 1.5), 0.0);
        assert_eq!(sky.at(0.5, 0.9, 1.5), 0.0);
    }

    #[test]
    fn every_row_is_worked_once_whatever_the_thread_count() {
        let (w, h) = (7, 37);
        let mut pixels = vec![0u32; w * h];
        each_row(&mut pixels, w, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                *p += (y * w + x) as u32 + 1;
            }
        });
        for (i, p) in pixels.iter().enumerate() {
            assert_eq!(*p, i as u32 + 1);
        }
        let mut none: Vec<u32> = Vec::new();
        each_row(&mut none, 4, |_, _| panic!("no rows"));
    }
}
