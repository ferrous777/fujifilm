//! Renders a photo with a recipe, for a quick look without Lightroom.
//!
//! The photo should be a rendered image (a JPEG or PNG, ideally shot in Provia/Standard), or a
//! RAF, whose embedded camera JPEG is used. The film look is fuji2lr's own approximation, or a
//! `.cube` LUT you give it. A recipe's grading nodes and its own colour grade (its `grade` and
//! `lut` keys) go on afterwards. Nodes that select the subject, the background or a depth
//! need to know the photo: give a subject mask and a depth map as pictures.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;
use fuji2lr::grade::Luts;
use fuji2lr::load_recipes;
use fuji2lr::looks::Lut3d;
use fuji2lr::render::{Image, render_recipe};
use fuji2lr::tools::{Mattes, Plane};

#[derive(Parser, Debug)]
#[command(
    name = "fuji2lr-preview",
    version,
    about = "Render a photo with a fuji2lr recipe"
)]
struct Args {
    /// The photo: JPEG, PNG, or a RAF (its embedded JPEG is used).
    photo: PathBuf,
    /// The recipe file.
    #[arg(short, long)]
    recipes: PathBuf,
    /// Which recipe in the file; the first when not given.
    #[arg(long)]
    name: Option<String>,
    /// A 3D LUT (.cube) to use in place of the built-in film look.
    #[arg(long)]
    lut: Option<PathBuf>,
    /// A mask of the photo's subject, for nodes that select the subject or the background:
    /// a picture that is white on the subject and black elsewhere.
    #[arg(long, value_name = "IMAGE")]
    subject: Option<PathBuf>,
    /// A depth map of the photo, for nodes that select by depth: a picture that is white
    /// where things are near and black where they are far.
    #[arg(long, value_name = "IMAGE")]
    depth: Option<PathBuf>,
    /// Longest side of the output, in pixels; 0 keeps the photo's size.
    #[arg(long, default_value_t = 2048)]
    size: usize,
    /// Where to write the result: a new .jpg or .png file.
    #[arg(short, long)]
    output: PathBuf,
    /// Replace the output file if it already exists (never the photo itself).
    #[arg(long)]
    force: bool,
}

fn main() -> ExitCode {
    match run(&Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &Args) -> Result<()> {
    let recipes = load_recipes(&args.recipes)?;
    let recipe = match &args.name {
        Some(name) => recipes
            .iter()
            .find(|r| &r.preset_name == name)
            .with_context(|| format!("no recipe named \"{name}\" in {}", args.recipes.display()))?,
        None => recipes.first().context("the recipe file is empty")?,
    };
    let photo = Image::open(&args.photo)?.downscaled(args.size);
    let lut = args.lut.as_deref().map(Lut3d::load).transpose()?;
    let grade = recipe
        .lut
        .as_deref()
        .map(|name| Luts::new().get(name, args.recipes.parent()))
        .transpose()?;
    let given = Mattes {
        subject: args.subject.as_deref().map(open_plane).transpose()?,
        // A depth map is drawn white for near; a depth plane counts up with distance.
        depth: args
            .depth
            .as_deref()
            .map(open_plane)
            .transpose()?
            .map(|near| {
                let far = near.values.iter().map(|v| 1.0 - v).collect();
                Plane::new(near.width, near.height, far)
            }),
    };
    let wanted = recipe.grade.missing(&given.scene());
    let mattes = find_planes(&photo, given, &wanted)?;
    let scene = mattes.scene();
    let missing = recipe.grade.missing(&scene);
    if !missing.is_empty() {
        let pictures: Vec<String> = missing
            .iter()
            .map(|plane| format!("--{plane} <image>"))
            .collect();
        let models = if cfg!(feature = "scene") {
            "run `fuji2lr-scene fetch` once to get the models that find them, or "
        } else {
            "build fuji2lr with `--features scene` to have them found, or "
        };
        eprintln!(
            "Note: \"{}\" has nodes that select by {}, which isn't known for this photo. \
             Those nodes were left out: {models}give {}.",
            recipe.preset_name,
            missing.join(" and "),
            pictures.join(" and ")
        );
    }
    let out = render_recipe(&photo, recipe, lut.as_ref(), grade.as_deref(), &scene);
    let format = output_format(&args.output)?;
    check_output(&args.photo, &args.output, args.force)?;
    let mut encoded = std::io::Cursor::new(Vec::new());
    out.to_rgb_image().write_to(&mut encoded, format)?;
    write_new(&args.output, &encoded.into_inner(), args.force)?;
    println!(
        "{} → {} ({})",
        args.photo.display(),
        args.output.display(),
        recipe.preset_name
    );
    Ok(())
}

/// Works out the planes in `wanted` from the photo itself, when the models that find them
/// have been fetched, and adds them to those given as pictures.
#[cfg(feature = "scene")]
fn find_planes(photo: &Image, given: Mattes, wanted: &[&str]) -> Result<Mattes> {
    use fuji2lr::tools::analyse::{Analyst, models_dir};
    let mut analyst = Analyst::new(models_dir());
    let findable = analyst.can_find();
    let wanted: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|plane| findable.contains(plane))
        .collect();
    let found = analyst.look(photo, &wanted)?;
    Ok(Mattes {
        subject: given.subject.or(found.subject),
        depth: given.depth.or(found.depth),
    })
}

/// This build can't look at photos: only the planes given as pictures are known.
#[cfg(not(feature = "scene"))]
fn find_planes(_photo: &Image, given: Mattes, _wanted: &[&str]) -> Result<Mattes> {
    Ok(given)
}

/// Opens a mask or depth map: any picture, read by its brightness.
fn open_plane(path: &Path) -> Result<Plane> {
    Ok(Plane::from_image(&Image::open(path)?.downscaled(2048)))
}

/// JPEG or PNG, from the output's extension; anything else is refused before writing.
fn output_format(path: &Path) -> Result<image::ImageFormat> {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("jpg" | "jpeg") => Ok(image::ImageFormat::Jpeg),
        Some("png") => Ok(image::ImageFormat::Png),
        _ => bail!("{} must end in .jpg or .png", path.display()),
    }
}

/// Refuses to write over the photo (by any path to it) or, without --force, any file.
fn check_output(photo: &Path, output: &Path, force: bool) -> Result<()> {
    // Written without a let chain, kept simple for older toolchains.
    let same_file = match (photo.canonicalize(), output.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if same_file {
        bail!(
            "{} is the photo being previewed; choose another output",
            output.display()
        );
    }
    if !force && output.symlink_metadata().is_ok() {
        bail!(
            "{} already exists; use --force to replace it",
            output.display()
        );
    }
    Ok(())
}

/// Writes the whole file at once: a new file without --force, otherwise through a temporary
/// file renamed into place, so a failure never leaves the destination cut short.
fn write_new(path: &Path, bytes: &[u8], force: bool) -> Result<()> {
    use std::io::Write;
    if !force {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .with_context(|| format!("creating {}", path.display()))?;
        return file
            .write_all(bytes)
            .with_context(|| format!("writing {}", path.display()));
    }
    let temp = path.with_extension("fuji2lr-tmp");
    std::fs::write(&temp, bytes).with_context(|| format!("writing {}", temp.display()))?;
    std::fs::rename(&temp, path).with_context(|| format!("replacing {}", path.display()))
}
