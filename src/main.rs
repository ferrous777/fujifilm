//! fuji2lr command-line tool.

use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;
use zip::write::SimpleFileOptions;

use fuji2lr::{PresetIds, Recipe, load_recipes, recipe_to_xmp, write_xmp};

/// Convert Fujifilm film simulation recipes to Lightroom XMP presets.
#[derive(Parser, Debug)]
#[command(name = "fuji2lr", version, disable_version_flag = true)]
struct Args {
    /// Path to a YAML file containing recipe definitions.
    recipe_file: PathBuf,

    /// Output directory for generated .xmp files.
    #[arg(short, long, default_value = "output")]
    output: PathBuf,

    /// Generate only the preset with this name.
    #[arg(long)]
    name: Option<String>,

    /// Lightroom preset group/folder name.
    #[arg(long, default_value = "Fuji2LR")]
    group: String,

    /// List available recipe names and exit.
    #[arg(long = "list")]
    list_recipes: bool,

    /// Show version and exit.
    #[arg(short = 'v', long = "version", action = clap::ArgAction::Version)]
    version: Option<bool>,
}

fn print_table(title: &str, recipes: &[Recipe], first_number: usize) {
    println!("\n{title} ({})", recipes.len());
    println!(
        "{:<4} {:<30} {:<25} Sensor",
        "#", "Preset Name", "Base Simulation"
    );
    println!("{}", "-".repeat(80));
    for (i, r) in recipes.iter().enumerate() {
        println!(
            "{:<4} {:<30} {:<25} {}",
            first_number + i,
            r.preset_name,
            r.base_simulation.name(),
            r.sensor_generation.name()
        );
    }
}

fn list(recipes: &[Recipe]) {
    // Recipes with a colour grade or grading nodes get a table of their own, naming them.
    let (graded, plain): (Vec<Recipe>, Vec<Recipe>) =
        recipes.iter().cloned().partition(Recipe::is_graded);
    let split = plain.len().min(5);
    print_table("Community Recipes", &plain[..split], 1);
    print_table("Baseline Simulations", &plain[split..], split + 1);
    if graded.is_empty() {
        return;
    }
    println!("\nGraded Looks ({})", graded.len());
    println!(
        "{:<4} {:<30} {:<25} Colour grade",
        "#", "Preset Name", "Base Simulation"
    );
    println!("{}", "-".repeat(80));
    for (i, r) in graded.iter().enumerate() {
        println!(
            "{:<4} {:<30} {:<25} {}",
            plain.len() + 1 + i,
            r.preset_name,
            r.base_simulation.name(),
            grade_summary(r)
        );
    }
}

/// What a graded recipe carries: its nodes, its colour grade, or both.
fn grade_summary(recipe: &Recipe) -> String {
    let nodes = match recipe.grade.nodes.len() {
        0 => None,
        1 => Some("1 node".to_owned()),
        n => Some(format!("{n} nodes")),
    };
    match (nodes, recipe.lut.as_deref()) {
        (Some(nodes), Some(lut)) => format!("{nodes}, then {lut}"),
        (Some(nodes), None) => nodes,
        (None, lut) => lut.unwrap_or_default().to_owned(),
    }
}

fn zip_presets(zip_path: &Path, files: &[PathBuf]) -> Result<()> {
    let file = File::create(zip_path)
        .with_context(|| format!("Could not create {}", zip_path.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for path in files {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        zip.start_file(name, options)?;
        zip.write_all(&std::fs::read(path)?)?;
    }
    zip.finish()?;
    Ok(())
}

fn run(args: Args) -> Result<()> {
    let mut recipes = load_recipes(&args.recipe_file)?;

    if args.list_recipes {
        list(&recipes);
        return Ok(());
    }

    if let Some(name) = &args.name {
        recipes.retain(|r| &r.preset_name == name);
        if recipes.is_empty() {
            anyhow::bail!("No recipe found with name '{name}'.");
        }
    }

    let mut generated = Vec::with_capacity(recipes.len());
    for recipe in &recipes {
        let xmp = recipe_to_xmp(recipe, &args.group, &PresetIds::random());
        let out_path = args.output.join(format!("{}.xmp", recipe.preset_name));
        write_xmp(&xmp, &out_path)?;
        println!("  ✓ {} → {}", recipe.preset_name, out_path.display());
        generated.push(out_path);
    }

    std::fs::create_dir_all(&args.output)
        .with_context(|| format!("Could not create {}", args.output.display()))?;
    let shown = std::fs::canonicalize(&args.output).unwrap_or_else(|_| args.output.clone());
    println!(
        "\nGenerated {} preset(s) in {}",
        generated.len(),
        shown.display()
    );

    let graded = recipes.iter().filter(|r| r.is_graded()).count();
    if graded > 0 {
        println!(
            "  Note: {graded} preset(s) carry a colour grade (lut) or grading nodes (grade). A \
             Lightroom preset can't carry either, so those were written without them; see \
             them in fuji2lr-preview or the studio."
        );
    }

    let zip_path = args.output.join("Fuji2LR_Presets.zip");
    zip_presets(&zip_path, &generated)?;
    println!("  📦 {}", zip_path.display());
    Ok(())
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
