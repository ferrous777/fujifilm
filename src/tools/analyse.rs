//! Looks at a photo and finds its subject and its depth, for nodes that select by them.
//!
//! Two small neural networks do the looking, run here by tract, an inference engine in
//! plain Rust:
//!
//! - the subject, by **U²-Net** (the small `u2netp` model, 4.6 MB): salient-object
//!   detection, the same idea as a grading system's one-click subject mask;
//! - the depth, by **MiDaS** (the v2.1 small model, 67 MB): depth from a single picture,
//!   the idea behind a grading system's depth map.
//!
//! The models are not part of fuji2lr. [`Model::fetch`] downloads each from its makers'
//! release page and checks it against a known SHA-256 before it is used. Both networks see
//! a small copy of the photo (320 and 256 pixels square), so what they return is coarse;
//! it is then fitted to the photo's own edges ([`Plane::refined`]).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use tract_onnx::prelude::*;

use super::{Mattes, Plane};
use crate::render::Image;

/// A network fuji2lr can run, and where it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    /// The scene plane it makes: "subject" or "depth".
    pub plane: &'static str,
    /// What the network is, for people.
    pub name: &'static str,
    /// The file it is kept as.
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    /// Its size in bytes.
    pub size: u64,
    /// The side, in pixels, of the square picture it takes.
    side: usize,
    pub licence: &'static str,
}

/// Finds the subject.
pub const SUBJECT: Model = Model {
    plane: "subject",
    name: "U²-Net (u2netp), subject detection",
    file: "u2netp.onnx",
    url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx",
    sha256: "309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8",
    size: 4_574_861,
    side: 320,
    licence: "Apache-2.0 (Xuebin Qin and others)",
};

/// Finds the depth.
pub const DEPTH: Model = Model {
    plane: "depth",
    name: "MiDaS v2.1 small, depth from one picture",
    file: "midas-v21-small.onnx",
    url: "https://github.com/isl-org/MiDaS/releases/download/v2_1/model-small.onnx",
    sha256: "2d8c6cb8f415229daf1eb041024208e2608c9f98e17c81cc7c6ecb449c56fd58",
    size: 66_764_249,
    side: 256,
    licence: "MIT (Intel ISL)",
};

pub const MODELS: [Model; 2] = [SUBJECT, DEPTH];

/// Where the models are kept: `$FUJI2LR_MODELS` when set, otherwise fuji2lr's own folder
/// among the user's application data.
pub fn models_dir() -> PathBuf {
    models_dir_from(|name| std::env::var_os(name))
}

/// [`models_dir`], reading the environment through `var`.
fn models_dir_from(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> PathBuf {
    let var = |name: &str| var(name).filter(|v| !v.is_empty());
    if let Some(dir) = var("FUJI2LR_MODELS") {
        return PathBuf::from(dir);
    }
    let home = var("HOME").map(PathBuf::from).unwrap_or_default();
    let data = if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support")
    } else if cfg!(windows) {
        var("LOCALAPPDATA").map(PathBuf::from).unwrap_or(home)
    } else {
        var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"))
    };
    data.join("fuji2lr").join("models")
}

impl Model {
    pub fn path(&self, dir: &Path) -> PathBuf {
        dir.join(self.file)
    }

    /// Whether the model's file is in `dir`. Its contents are checked when it is loaded.
    pub fn is_present(&self, dir: &Path) -> bool {
        self.path(dir).is_file()
    }

    /// Downloads the model into `dir` with `curl`, checks it, and only then gives it its
    /// name, so a broken download is never taken for the model. Returns its path; a model
    /// already there and sound is left alone.
    pub fn fetch(&self, dir: &Path) -> Result<PathBuf> {
        let path = self.path(dir);
        if path.is_file() && self.check(&path).is_ok() {
            return Ok(path);
        }
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let partial = dir.join(format!("{}.part", self.file));
        let status = Command::new("curl")
            .args(["--fail", "--location", "--silent", "--show-error"])
            .args(["--proto", "=https", "--proto-redir", "=https", "--output"])
            .arg(&partial)
            .arg(self.url)
            .status()
            .context("running curl, which fuji2lr uses to download models")?;
        if !status.success() {
            let _ = std::fs::remove_file(&partial);
            bail!("downloading {} from {} failed", self.name, self.url);
        }
        if let Err(e) = self.check(&partial) {
            let _ = std::fs::remove_file(&partial);
            return Err(e);
        }
        std::fs::rename(&partial, &path).with_context(|| format!("saving {}", path.display()))?;
        Ok(path)
    }

    /// Checks that a file is this model, byte for byte.
    pub fn check(&self, path: &Path) -> Result<()> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let found: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if found != self.sha256 {
            bail!(
                "{} is not {} (its SHA-256 is {found}, not {}); delete it and fetch again",
                path.display(),
                self.name,
                self.sha256
            );
        }
        Ok(())
    }

    /// Loads the model from `dir`, ready to run.
    fn load(&self, dir: &Path) -> Result<Network> {
        let path = self.path(dir);
        if !path.is_file() {
            bail!(
                "the {} model is not in {}; run `fuji2lr-scene fetch`",
                self.plane,
                dir.display()
            );
        }
        self.check(&path)?;
        let mut proto = tract_onnx::onnx()
            .proto_model_for_path(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        // PyTorch's name for half-pixel resizing, which is what it is for the sizes here.
        if let Some(graph) = proto.graph.as_mut() {
            for node in graph.node.iter_mut().filter(|n| n.op_type == "Resize") {
                for attribute in &mut node.attribute {
                    if attribute.name == "coordinate_transformation_mode"
                        && attribute.s == b"pytorch_half_pixel"
                    {
                        attribute.s = b"half_pixel".to_vec();
                    }
                }
            }
        }
        let plan = tract_onnx::onnx()
            .model_for_proto_model(&proto)?
            .with_input_fact(0, f32::fact([1, 3, self.side, self.side]).into())?
            .into_optimized()?
            .into_runnable()
            .with_context(|| format!("preparing {}", self.name))?;
        let side = self.side;
        Ok(Box::new(move |input: Tensor| {
            let outputs = plan.run(tvec!(input.into()))?;
            let first = outputs[0].to_plain_array_view::<f32>()?;
            let values: Vec<f32> = first.iter().copied().collect();
            if values.len() != side * side {
                bail!(
                    "the network answered with {} values, not {side}×{side}",
                    values.len()
                );
            }
            Ok(values)
        }))
    }

    /// The photo as the network wants it: squeezed to a square, with the colour scaling
    /// the network was trained with.
    fn input(&self, image: &Image) -> Tensor {
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const SPREAD: [f32; 3] = [0.229, 0.224, 0.225];
        let side = self.side;
        let (w, h) = (image.width as f32, image.height as f32);
        // Each of the square's pixels is the average of the part of the photo it covers.
        let mut small = vec![[0.0_f32; 3]; side * side];
        for (i, pixel) in small.iter_mut().enumerate() {
            let (x, y) = (i % side, i / side);
            let x0 = (x as f32 * w / side as f32) as usize;
            let y0 = (y as f32 * h / side as f32) as usize;
            let x1 =
                (((x + 1) as f32 * w / side as f32).ceil() as usize).clamp(x0 + 1, image.width);
            let y1 =
                (((y + 1) as f32 * h / side as f32).ceil() as usize).clamp(y0 + 1, image.height);
            let count = ((x1 - x0) * (y1 - y0)) as f32;
            for yy in y0..y1 {
                for p in &image.pixels[yy * image.width + x0..yy * image.width + x1] {
                    for c in 0..3 {
                        pixel[c] += p[c] / count;
                    }
                }
            }
        }
        tract_ndarray::Array4::from_shape_fn((1, 3, side, side), |(_, c, y, x)| {
            (small[y * side + x][c] - MEAN[c]) / SPREAD[c]
        })
        .into()
    }
}

/// A loaded network: a square picture in, a square plane out.
type Network = Box<dyn Fn(Tensor) -> Result<Vec<f32>> + Send>;

/// The longest side of the planes an analyst returns. They are read by place, so they need
/// not be the photo's size, only fine enough for a soft-edged matte.
const PLANE_SIDE: usize = 1024;

/// Looks at photos. It loads each model the first time it is asked for its plane, and
/// keeps it for the next photo.
pub struct Analyst {
    dir: PathBuf,
    subject: Option<Network>,
    depth: Option<Network>,
}

impl Analyst {
    /// An analyst using the models in `dir` (see [`models_dir`]).
    pub fn new(dir: impl Into<PathBuf>) -> Analyst {
        Analyst {
            dir: dir.into(),
            subject: None,
            depth: None,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The planes this analyst can make: those whose model is in its folder.
    pub fn can_find(&self) -> Vec<&'static str> {
        MODELS
            .iter()
            .filter(|model| model.is_present(&self.dir))
            .map(|model| model.plane)
            .collect()
    }

    /// Finds the planes named in `planes` ("subject", "depth") for a photo. A plane whose
    /// model is missing or fails is an error; a plane not asked for stays `None`.
    pub fn look(&mut self, photo: &Image, planes: &[&str]) -> Result<Mattes> {
        let guide = photo.downscaled(PLANE_SIDE);
        let mut mattes = Mattes::default();
        if planes.contains(&SUBJECT.plane) {
            if self.subject.is_none() {
                self.subject = Some(SUBJECT.load(&self.dir)?);
            }
            let network = self.subject.as_ref().expect("just loaded");
            let found = network(SUBJECT.input(photo)).context("finding the subject")?;
            // The network's answer is already 0 to 1. It is not stretched to fill: on a
            // photo with no clear subject that would make a subject out of noise.
            let found = found.iter().map(|v| v.clamp(0.0, 1.0)).collect();
            let coarse = Plane::new(SUBJECT.side, SUBJECT.side, found);
            mattes.subject = Some(subject_matte(&coarse, &guide));
        }
        if planes.contains(&DEPTH.plane) {
            if self.depth.is_none() {
                self.depth = Some(DEPTH.load(&self.dir)?);
            }
            let network = self.depth.as_ref().expect("just loaded");
            let found = network(DEPTH.input(photo)).context("finding the depth")?;
            // The network answers with nearness (larger is nearer); a depth plane counts
            // up with distance.
            let near = Plane::new(DEPTH.side, DEPTH.side, found).normalised();
            let far = Plane::new(
                near.width,
                near.height,
                near.values.iter().map(|v| 1.0 - v).collect(),
            );
            let radius = (guide.width.max(guide.height) / 48).max(2);
            mattes.depth = Some(far.refined(&guide, radius));
        }
        Ok(mattes)
    }
}

/// Fits the network's coarse subject to the photo's edges, and firms it up: a matte that is
/// plainly on or off the subject except along its edge. The edge is drawn a little inside
/// the subject. A photo's own edges are a few soft pixels wide, and if those count as
/// subject they are lit with it while the background behind them darkens, which shows as a
/// bright outline; counted as background they only read as the edge's shading.
fn subject_matte(coarse: &Plane, guide: &Image) -> Plane {
    let radius = (guide.width.max(guide.height) / 96).max(2);
    let mut matte = coarse.refined(guide, radius);
    for value in &mut matte.values {
        *value = crate::render::smoothstep(0.5, 0.95, *value);
    }
    matte
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_models_are_kept_where_the_environment_says() {
        let set = |name: &str| (name == "FUJI2LR_MODELS").then(|| "/somewhere/models".into());
        assert_eq!(models_dir_from(set), PathBuf::from("/somewhere/models"));
        let home = |name: &str| (name == "HOME").then(|| "/home/me".into());
        let dir = models_dir_from(home);
        assert!(
            dir.starts_with("/home/me") && dir.ends_with("fuji2lr/models"),
            "{dir:?}"
        );
        // An empty setting counts as none.
        let empty = |name: &str| (name == "FUJI2LR_MODELS").then(Default::default);
        assert!(models_dir_from(empty).ends_with("fuji2lr/models"));
    }

    #[test]
    fn a_file_that_is_not_the_model_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!SUBJECT.is_present(dir.path()));
        assert!(Analyst::new(dir.path()).can_find().is_empty());
        std::fs::write(SUBJECT.path(dir.path()), b"not a network").unwrap();
        assert!(SUBJECT.is_present(dir.path()));
        let refused = SUBJECT.check(&SUBJECT.path(dir.path())).unwrap_err();
        assert!(
            format!("{refused:#}").contains("is not U²-Net"),
            "{refused:#}"
        );

        // Asked to look, the analyst says what is wrong and never runs the file.
        let photo = Image::new(4, 4, vec![[0.5; 3]; 16]);
        let mut analyst = Analyst::new(dir.path());
        assert_eq!(analyst.can_find(), vec!["subject"]);
        assert!(analyst.look(&photo, &["subject"]).is_err());
        let missing = analyst.look(&photo, &["depth"]).unwrap_err();
        assert!(
            format!("{missing:#}").contains("fuji2lr-scene fetch"),
            "{missing:#}"
        );
        // Nothing asked for, nothing needed.
        assert_eq!(analyst.look(&photo, &[]).unwrap(), Mattes::default());
    }

    #[test]
    fn a_photo_is_squeezed_to_the_networks_square() {
        // Left half black, right half white, on a wide photo.
        let photo = Image::new(
            8,
            2,
            (0..16)
                .map(|i| if i % 8 < 4 { [0.0; 3] } else { [1.0; 3] })
                .collect(),
        );
        let input = SUBJECT.input(&photo);
        assert_eq!(input.shape(), &[1, 3, 320, 320]);
        let values = input.to_plain_array_view::<f32>().unwrap();
        let black = (0.0 - 0.485) / 0.229;
        let white = (1.0 - 0.485) / 0.229;
        assert!((values[[0, 0, 10, 10]] - black).abs() < 1e-4);
        assert!((values[[0, 0, 300, 300]] - white).abs() < 1e-4);
    }

    /// The models themselves, when they have been fetched: `FUJI2LR_MODELS=... cargo test
    /// --features scene -- --ignored`.
    #[test]
    #[ignore = "needs the models: run fuji2lr-scene fetch"]
    fn the_networks_find_a_bright_thing_in_front_of_a_dark_wall() {
        let dir = models_dir();
        // A light disc low in the frame, larger and sharper than the gradient behind it.
        let (w, h) = (240, 160);
        let photo = Image::new(
            w,
            h,
            (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    let inside = ((x - 120.0).powi(2) + (y - 90.0).powi(2)).sqrt() < 45.0;
                    if inside {
                        [0.9, 0.6, 0.3]
                    } else {
                        [0.1 + 0.1 * y / h as f32; 3]
                    }
                })
                .collect(),
        );
        let mut analyst = Analyst::new(&dir);
        let mattes = analyst.look(&photo, &["subject", "depth"]).unwrap();
        let subject = mattes.subject.unwrap();
        assert!(subject.at(0.5, 0.56) > 0.8, "the disc is the subject");
        assert!(subject.at(0.05, 0.1) < 0.2, "the wall is not");
        let depth = mattes.depth.unwrap();
        assert!(depth.values.iter().all(|v| (0.0..=1.0).contains(v)));
    }
}
