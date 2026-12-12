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

#[derive(Debug, PartialEq)]
enum Pairing {
    Matched {
        result: PathBuf,
        reference: PathBuf,
        name: String,
    },
    Missing(PathBuf),
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Pairs each result with its reference: the file with the same name, or failing that the
/// only one with the same name before the extension. Two candidates for one result is an
/// error, not a guess. Reports are named after the result's stem, or its whole file name
/// when two results share a stem, so no report overwrites another.
fn pair_up(results: &[PathBuf], refs: &[PathBuf]) -> Result<Vec<Pairing>> {
    let mut pairs = Vec::new();
    for result in results {
        let exact: Vec<&PathBuf> = refs
            .iter()
            .filter(|r| file_name(r) == file_name(result))
            .collect();
        let by_stem: Vec<&PathBuf> = refs.iter().filter(|r| stem(r) == stem(result)).collect();
        let reference = match (exact.as_slice(), by_stem.as_slice()) {
            ([one], _) => Some(*one),
            (_, [one]) => Some(*one),
            (_, []) => None,
            (_, many) => bail!(
                "{} could match more than one reference ({}). Give the reference the same file name.",
                result.display(),
                many.iter()
                    .map(|p| file_name(p))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        let shares_stem = results.iter().filter(|r| stem(r) == stem(result)).count() > 1;
        let name = if shares_stem {
            file_name(result)
        } else {
            stem(result)
        };
        pairs.push(match reference {
            Some(reference) => Pairing::Matched {
                result: result.clone(),
                reference: reference.clone(),
                name,
            },
            None => Pairing::Missing(result.clone()),
        });
    }
    Ok(pairs)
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
            let pairs = pair_up(&images_in(results)?, &refs)?;
            let mut compared = 0;
            for pair in &pairs {
                match pair {
                    Pairing::Matched {
                        result,
                        reference,
                        name,
                    } => {
                        run_one(result, reference, name, args)?;
                        println!();
                        compared += 1;
                    }
                    Pairing::Missing(result) => {
                        eprintln!("No reference for {}; skipped.", result.display())
                    }
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    fn matched(result: &str, reference: &str, name: &str) -> Pairing {
        Pairing::Matched {
            result: result.into(),
            reference: reference.into(),
            name: name.into(),
        }
    }

    #[test]
    fn same_file_name_wins_over_same_stem() {
        let refs = paths(&["r/scene.jpg", "r/scene.png"]);
        let pairs = pair_up(&paths(&["o/scene.jpg", "o/scene.png"]), &refs).unwrap();
        assert_eq!(
            pairs,
            vec![
                matched("o/scene.jpg", "r/scene.jpg", "scene.jpg"),
                matched("o/scene.png", "r/scene.png", "scene.png"),
            ],
            "each result gets its own reference and its own report name"
        );
    }

    #[test]
    fn a_unique_stem_matches_across_extensions() {
        let pairs = pair_up(&paths(&["o/a.jpg", "o/b.jpg"]), &paths(&["r/a.png"])).unwrap();
        assert_eq!(
            pairs,
            vec![
                matched("o/a.jpg", "r/a.png", "a"),
                Pairing::Missing("o/b.jpg".into())
            ]
        );
    }

    #[test]
    fn two_possible_references_are_an_error() {
        let err = pair_up(
            &paths(&["o/scene.tif.jpg"]),
            &paths(&["r/scene.tif.png", "r/scene.tif.jpeg"]),
        );
        assert!(err.is_err());
        let err = pair_up(&paths(&["o/x.JPG"]), &paths(&["r/x.jpg", "r/x.png"])).unwrap_err();
        assert!(err.to_string().contains("more than one reference"), "{err}");
    }
}
