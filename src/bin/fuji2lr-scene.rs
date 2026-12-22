//! Finds what grading nodes need to know about a photo: its subject and its depth.
//!
//! `fuji2lr-scene fetch` downloads the two small neural networks that do the looking.
//! `fuji2lr-scene look photo.jpg -o planes/` writes what they find as pictures, to look at or
//! to hand to `fuji2lr-preview --subject` and `--depth`. `fuji2lr-scene list` shows the
//! models and whether they are here.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use fuji2lr::render::Image;
use fuji2lr::tools::Plane;
use fuji2lr::tools::analyse::{Analyst, MODELS, models_dir};

#[derive(Parser, Debug)]
#[command(
    name = "fuji2lr-scene",
    version,
    about = "Find a photo's subject and depth for fuji2lr's grading nodes"
)]
struct Args {
    /// The folder the models are kept in; fuji2lr's own by default (or $FUJI2LR_MODELS).
    #[arg(long, global = true, value_name = "DIR")]
    models: Option<PathBuf>,
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand, Debug)]
enum Task {
    /// Download the models (about 71 MB) and check them.
    Fetch,
    /// Show the models and whether each is here.
    List,
    /// Write a photo's subject mask and depth map as PNGs.
    Look {
        /// The photo: JPEG, PNG, or a RAF (its embedded JPEG is used).
        photo: PathBuf,
        /// The folder to write `<photo>-subject.png` and `<photo>-depth.png` into.
        #[arg(short, long)]
        output: PathBuf,
        /// Replace the pictures if they already exist.
        #[arg(long)]
        force: bool,
    },
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

fn run(args: Args) -> Result<()> {
    let dir = args.models.unwrap_or_else(models_dir);
    match args.command {
        Task::List => {
            println!("Models in {}", dir.display());
            for model in MODELS {
                let state = match model.is_present(&dir) {
                    true => "here",
                    false => "not fetched",
                };
                println!(
                    "  {:<8} {} ({}, {}): {state}",
                    model.plane,
                    model.name,
                    megabytes(model.size),
                    model.licence
                );
            }
            Ok(())
        }
        Task::Fetch => {
            for model in MODELS {
                println!(
                    "{} ({}) from {}",
                    model.name,
                    megabytes(model.size),
                    model.url
                );
                let path = model.fetch(&dir)?;
                println!("  ✓ {}", path.display());
            }
            Ok(())
        }
        Task::Look {
            photo,
            output,
            force,
        } => look(&dir, &photo, &output, force),
    }
}

fn look(dir: &Path, photo: &Path, output: &Path, force: bool) -> Result<()> {
    let image = Image::open(photo)?;
    let mattes = Analyst::new(dir).look(&image, &["subject", "depth"])?;
    std::fs::create_dir_all(output).with_context(|| format!("creating {}", output.display()))?;
    let stem = photo
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "photo".into());
    // A depth map is drawn white for near, as fuji2lr-preview --depth reads it.
    let near = mattes.depth.map(|far| {
        let values = far.values.iter().map(|v| 1.0 - v).collect();
        Plane::new(far.width, far.height, values)
    });
    for (name, plane) in [("subject", mattes.subject), ("depth", near)] {
        let plane = plane.context("the plane was asked for")?;
        let path = output.join(format!("{stem}-{name}.png"));
        if !force && path.symlink_metadata().is_ok() {
            bail!(
                "{} already exists; use --force to replace it",
                path.display()
            );
        }
        let bytes: Vec<u8> = plane
            .values
            .iter()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect();
        image::GrayImage::from_raw(plane.width as u32, plane.height as u32, bytes)
            .context("the plane has a size")?
            .save(&path)
            .with_context(|| format!("writing {}", path.display()))?;
        println!("{} → {}", photo.display(), path.display());
    }
    Ok(())
}
