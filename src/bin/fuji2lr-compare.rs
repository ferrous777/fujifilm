//! fuji2lr-compare: checks a preset against real film. Edit a test photo with the preset
//! in Lightroom, export it, and compare the export with a reference photo shot on that film.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;

use fuji2lr::compare::{compare_files, side_by_side};

/// Compare photos edited with Fuji2LR presets against reference film photos.
#[derive(Parser, Debug)]
#[command(name = "fuji2lr-compare", version)]
struct Args {
    /// The photo exported from Lightroom with the preset applied.
    #[arg(long, conflicts_with = "result_dir", requires = "reference")]
    result: Option<PathBuf>,

    /// The reference photo shot on the film the preset imitates.
    #[arg(long, requires = "result")]
    reference: Option<PathBuf>,

    /// Compare every image in this folder with the image of the same name in --reference-dir.
    #[arg(long, requires = "reference_dir")]
    result_dir: Option<PathBuf>,

    #[arg(long, requires = "result_dir")]
    reference_dir: Option<PathBuf>,

    /// Name for the report; defaults to the result file's name.
    #[arg(long)]
    name: Option<String>,

    /// Where reports, metrics and side-by-side images go.
    #[arg(short, long, default_value = "reports")]
    output: PathBuf,

    /// Skip the side-by-side image.
    #[arg(long)]
    no_image: bool,
}

const IMAGE_EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "JPG"];

fn run_one(result: &Path, reference: &Path, name: &str, args: &Args) -> Result<f64> {
    let metrics = compare_files(result, reference)?;
    let report = metrics.report(name);
    print!("{report}");
    std::fs::create_dir_all(&args.output)
        .with_context(|| format!("Could not create {}", args.output.display()))?;
    let safe = name.replace([' ', '/'], "_");
    std::fs::write(args.output.join(format!("{safe}_report.txt")), &report)?;
    std::fs::write(
        args.output.join(format!("{safe}_metrics.json")),
        serde_json::to_string_pretty(&metrics)? + "\n",
    )?;
    if !args.no_image {
        let (a, b) = (image::open(result)?, image::open(reference)?);
        side_by_side(&a, &b).save(args.output.join(format!("{safe}_side_by_side.jpg")))?;
    }
    Ok(metrics.histogram_similarity)
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn images_in(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("Could not read {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_string_lossy().as_ref()))
        })
        .collect();
    found.sort();
    Ok(found)
}

fn run(args: &Args) -> Result<()> {
    match (
        &args.result,
        &args.reference,
        &args.result_dir,
        &args.reference_dir,
    ) {
        (Some(result), Some(reference), _, _) => {
            let name = args.name.clone().unwrap_or_else(|| stem(result));
            run_one(result, reference, &name, args)?;
        }
        (_, _, Some(results), Some(references)) => {
            let refs = images_in(references)?;
            let mut compared = 0;
            for result in images_in(results)? {
                let Some(reference) = refs.iter().find(|r| stem(r) == stem(&result)) else {
                    eprintln!("No reference for {}; skipped.", result.display());
                    continue;
                };
                run_one(&result, reference, &stem(&result), args)?;
                println!();
                compared += 1;
            }
            if compared == 0 {
                bail!(
                    "No result in {} has a reference of the same name in {}.",
                    results.display(),
                    references.display()
                );
            }
            println!(
                "Compared {compared}. Reports are in {}.",
                args.output.display()
            );
        }
        _ => bail!("Give --result and --reference, or --result-dir and --reference-dir."),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e:#}");
            ExitCode::FAILURE
        }
    }
}
