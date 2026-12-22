//! Lists fuji2lr's built-in colour grades, or writes them as `.cube` 3D LUTs for any program
//! that reads them.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;
use fuji2lr::grade::{Grade, LUT_SIZE};

#[derive(Parser, Debug)]
#[command(
    name = "fuji2lr-luts",
    version,
    about = "List fuji2lr's colour grades or write them as .cube LUTs"
)]
struct Args {
    /// List the grades and exit.
    #[arg(long)]
    list: bool,
    /// The folder to write the .cube files into.
    #[arg(short, long, default_value = "luts")]
    output: PathBuf,
    /// Write only the grade of this name.
    #[arg(long)]
    name: Option<String>,
    /// Points per axis of each table.
    #[arg(long, default_value_t = LUT_SIZE)]
    size: usize,
    /// Replace files that already exist.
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
    if args.list {
        for grade in &Grade::ALL {
            println!("{:<18} {}", grade.name, grade.about);
        }
        return Ok(());
    }
    if !(2..=129).contains(&args.size) {
        bail!("--size must be between 2 and 129, not {}", args.size);
    }
    let grades: Vec<&Grade> = match &args.name {
        Some(name) => vec![
            Grade::named(name).with_context(|| format!("no grade named \"{name}\"; see --list"))?,
        ],
        None => Grade::ALL.iter().collect(),
    };
    std::fs::create_dir_all(&args.output)
        .with_context(|| format!("creating {}", args.output.display()))?;
    // Every name is checked before anything is written, so a refusal leaves nothing half done.
    let files: Vec<PathBuf> = grades
        .iter()
        .map(|g| args.output.join(format!("{}.cube", g.name)))
        .collect();
    if !args.force
        && let Some(taken) = files.iter().find(|f| f.symlink_metadata().is_ok())
    {
        bail!(
            "{} already exists; use --force to replace it",
            taken.display()
        );
    }
    for (grade, file) in grades.iter().zip(&files) {
        let cube = grade.to_lut(args.size).to_cube(grade.name);
        std::fs::write(file, cube).with_context(|| format!("writing {}", file.display()))?;
        println!("  ✓ {} → {}", grade.name, file.display());
    }
    Ok(())
}
