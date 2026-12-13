//! Renders a photo with a recipe, for a quick look without Lightroom.
//!
//! The photo should be a rendered image (a JPEG or PNG, ideally shot in Provia/Standard), or a
//! RAF, whose embedded camera JPEG is used. The film look is fuji2lr's own approximation, or a
//! `.cube` LUT you give it.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;
use fuji2lr::looks::{Look, Lut3d};
use fuji2lr::render::{Image, for_rendered_photo, render};
use fuji2lr::{compute_develop_settings, load_recipes};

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
    /// Longest side of the output, in pixels; 0 keeps the photo's size.
    #[arg(long, default_value_t = 2048)]
    size: usize,
    /// Where to write the result (JPEG or PNG, by extension).
    #[arg(short, long)]
    output: PathBuf,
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
    let settings = for_rendered_photo(compute_develop_settings(recipe));
    let look = Look::for_simulation(recipe.base_simulation);
    let out = render(&photo, &settings, &look, lut.as_ref());
    out.to_rgb_image()
        .save(&args.output)
        .with_context(|| format!("writing {}", args.output.display()))?;
    println!(
        "{} → {} ({})",
        args.photo.display(),
        args.output.display(),
        recipe.preset_name
    );
    Ok(())
}
