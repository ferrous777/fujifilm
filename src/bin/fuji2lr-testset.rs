//! Builds a test set of camera references from a folder of Fujifilm JPEGs and RAFs.
//!
//! Each file records the simulation the camera used. This lists how many references each
//! simulation has, and with `--extract` copies each one's camera JPEG (a RAF's embedded JPEG
//! included) into `<out>/<Simulation>/`, ready for `fuji2lr-compare --reference-dir`.
//!
//! A FINE+RAW pair counts once, as its full-size JPEG. Frames from different folders that
//! share a name are told apart by their folder, and nothing already in the output is
//! replaced or scanned again.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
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
    /// Copy each camera JPEG into <OUT>/<Simulation>/. Existing files there are never replaced.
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
    // The output folder, if it exists, is skipped while scanning: its JPEGs keep their maker
    // notes and would otherwise be counted again on the next run.
    let skip = args
        .extract
        .as_deref()
        .and_then(|out| out.canonicalize().ok());
    let mut files = Vec::new();
    for folder in &args.folders {
        collect(folder, skip.as_deref(), &mut files)?;
    }
    files.sort();
    let files = prefer_jpeg_over_raf(files);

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
        // Plan every destination first, so a clash stops the run before anything is written.
        let mut plan = Vec::new();
        for (sim, files) in &by_sim {
            let dir = out.join(sim.replace(['.', ' ', '+'], "_"));
            for (file, name) in files.iter().zip(destination_names(files)) {
                let dest = dir.join(name);
                if dest.symlink_metadata().is_ok() {
                    bail!(
                        "{} already exists; extract into an empty folder",
                        dest.display()
                    );
                }
                plan.push((file.clone(), dest));
            }
        }
        for (file, dest) in &plan {
            let bytes = std::fs::read(file)?;
            let jpeg = if filmmode::is_raf(&bytes) {
                filmmode::raf_preview(&bytes)?
            } else {
                &bytes[..]
            };
            if let Some(dir) = dest.parent() {
                std::fs::create_dir_all(dir)
                    .with_context(|| format!("creating {}", dir.display()))?;
            }
            write_new(dest, jpeg)?;
        }
        println!("{} camera JPEGs written to {}.", plan.len(), out.display());
    }
    Ok(())
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn is_raf(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("raf"))
}

/// Drops a RAF when a JPEG of the same frame sits beside it (FINE+RAW): the camera's own JPEG
/// is full size, where the RAF's embedded one may be smaller.
fn prefer_jpeg_over_raf(files: Vec<PathBuf>) -> Vec<PathBuf> {
    let jpegs: HashSet<(Option<PathBuf>, String)> = files
        .iter()
        .filter(|f| !is_raf(f))
        .map(|f| (f.parent().map(Path::to_path_buf), stem(f).to_lowercase()))
        .collect();
    files
        .into_iter()
        .filter(|f| {
            !is_raf(f)
                || !jpegs.contains(&(f.parent().map(Path::to_path_buf), stem(f).to_lowercase()))
        })
        .collect()
}

/// A file name for each reference: its own name where that is unique, otherwise its folder's
/// name in front (`shoot2_DSCF0001.jpg`), with a number added if even that repeats.
fn destination_names(files: &[PathBuf]) -> Vec<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for f in files {
        *counts.entry(stem(f).to_lowercase()).or_default() += 1;
    }
    let mut used = HashSet::new();
    files
        .iter()
        .map(|f| {
            let own = stem(f);
            let base = if counts[&own.to_lowercase()] > 1 {
                let folder = f
                    .parent()
                    .and_then(Path::file_name)
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                format!("{folder}_{own}")
            } else {
                own
            };
            let mut name = format!("{base}.jpg");
            let mut n = 2;
            while !used.insert(name.to_lowercase()) {
                name = format!("{base}_{n}.jpg");
                n += 1;
            }
            name
        })
        .collect()
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?;
    file.write_all(bytes)
        .with_context(|| format!("writing {}", path.display()))
}

fn collect(dir: &Path, skip: Option<&Path>, files: &mut Vec<PathBuf>) -> Result<()> {
    if let (Some(skip), Ok(here)) = (skip, dir.canonicalize())
        && here.starts_with(skip)
    {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, skip, files)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_fine_raw_pair_counts_once_as_its_jpeg() {
        let kept = prefer_jpeg_over_raf(paths(&[
            "a/DSCF0001.JPG",
            "a/DSCF0001.RAF",
            "a/DSCF0002.RAF",
            "b/DSCF0001.RAF",
        ]));
        assert_eq!(
            kept,
            paths(&["a/DSCF0001.JPG", "a/DSCF0002.RAF", "b/DSCF0001.RAF"])
        );
    }

    #[test]
    fn repeated_names_are_told_apart_by_folder() {
        let names = destination_names(&paths(&[
            "shoot1/DSCF0001.JPG",
            "shoot2/DSCF0001.RAF",
            "shoot2/DSCF0002.JPG",
        ]));
        assert_eq!(
            names,
            ["shoot1_DSCF0001.jpg", "shoot2_DSCF0001.jpg", "DSCF0002.jpg"]
        );
        let same_folder_name =
            destination_names(&paths(&["x/day/DSCF0001.JPG", "y/day/DSCF0001.JPG"]));
        assert_eq!(same_folder_name, ["day_DSCF0001.jpg", "day_DSCF0001_2.jpg"]);
    }
}
