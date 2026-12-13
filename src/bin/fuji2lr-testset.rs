//! Builds a test set of camera references from a folder of Fujifilm JPEGs and RAFs.
//!
//! Each file records the simulation the camera used. This lists how many references each
//! simulation has, and with `--extract` copies each one's camera JPEG (a RAF's embedded JPEG
//! included) into `<out>/<Simulation>/`, ready for `fuji2lr-compare --reference-dir`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;
use fuji2lr::Simulation;
use fuji2lr::filmmode;

#[derive(Parser, Debug)]
#[command(
    name = "fuji2lr-testset",
    version,
    about = "Sort Fujifilm camera files by film simulation"
)]
struct Args {
    /// Folders of .JPG and .RAF files from Fujifilm cameras (searched recursively).
    folders: Vec<PathBuf>,
    /// Copy each camera JPEG into <OUT>/<Simulation>/.
    #[arg(long, value_name = "OUT")]
    extract: Option<PathBuf>,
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
    let mut files = Vec::new();
    for folder in &args.folders {
        collect(folder, &mut files)?;
    }
    files.sort();
    let mut by_sim: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut unknown = 0;
    for file in &files {
        match filmmode::read_file(file) {
            Ok(Some(sim)) => by_sim
                .entry(sim.name().to_string())
                .or_default()
                .push(file.clone()),
            Ok(None) => unknown += 1,
            Err(e) => {
                eprintln!("Skipping {}: {e:#}", file.display());
                unknown += 1;
            }
        }
    }

    println!("{:<22} references", "Simulation");
    for sim in Simulation::ALL {
        let n = by_sim.get(sim.name()).map_or(0, Vec::len);
        println!("{:<22} {n}", sim.name());
    }
    if unknown > 0 {
        println!("{unknown} file(s) record no simulation fuji2lr knows.");
    }

    if let Some(out) = &args.extract {
        for (sim, files) in &by_sim {
            let dir = out.join(sim.replace(['.', ' ', '+'], "_"));
            std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
            for file in files {
                let bytes = std::fs::read(file)?;
                let jpeg = if filmmode::is_raf(&bytes) {
                    filmmode::raf_preview(&bytes)?
                } else {
                    &bytes[..]
                };
                let stem = file
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                std::fs::write(dir.join(format!("{stem}.jpg")), jpeg)?;
            }
        }
        println!("Camera JPEGs written to {}.", out.display());
    }
    Ok(())
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "raf"))
        {
            files.push(path);
        }
    }
    Ok(())
}
