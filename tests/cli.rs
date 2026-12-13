//! End-to-end tests of the fuji2lr binary.

use std::path::Path;
use std::process::Command;

fn fuji2lr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fuji2lr"))
}

fn recipes_file() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("recipes/recipes.yaml")
}

#[test]
fn converts_all_recipes_and_zips_them() {
    let out = tempfile::tempdir().unwrap();
    let status = fuji2lr()
        .arg(recipes_file())
        .arg("-o")
        .arg(out.path())
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    let stdout = String::from_utf8_lossy(&status.stdout);
    assert!(stdout.contains("Generated 41 preset(s)"), "{stdout}");

    let xmp = std::fs::read_to_string(out.path().join("Kodachrome 64.xmp")).unwrap();
    assert!(xmp.contains(r#"crs:CameraProfile="Camera CLASSIC CHROME""#));
    assert!(xmp.contains("xmp:CreatorTool=\"fuji2lr 1.0.0\""));

    let zip_file = std::fs::File::open(out.path().join("Fuji2LR_Presets.zip")).unwrap();
    let archive = zip::ZipArchive::new(zip_file).unwrap();
    assert_eq!(archive.len(), 41);
}

#[test]
fn single_recipe_by_name() {
    let out = tempfile::tempdir().unwrap();
    let status = fuji2lr()
        .arg(recipes_file())
        .args(["--name", "Kodachrome 64", "--group", "Ignored", "-o"])
        .arg(out.path())
        .output()
        .unwrap();
    assert!(status.status.success());
    let files: Vec<_> = std::fs::read_dir(out.path()).unwrap().collect();
    assert_eq!(files.len(), 2, "one preset plus the zip");
    // The recipe's own group wins over --group.
    let xmp = std::fs::read_to_string(out.path().join("Kodachrome 64.xmp")).unwrap();
    assert!(xmp.contains("Fuji2LR — Kodak"));
}

#[test]
fn group_flag_applies_when_recipe_has_none() {
    let out = tempfile::tempdir().unwrap();
    let recipes = out.path().join("r.yaml");
    std::fs::write(
        &recipes,
        "recipes:\n  - preset_name: Plain\n    base_simulation: Provia\n",
    )
    .unwrap();
    let status = fuji2lr()
        .arg(&recipes)
        .args(["--group", "My Looks", "-o"])
        .arg(out.path().join("out"))
        .output()
        .unwrap();
    assert!(status.status.success());
    let xmp = std::fs::read_to_string(out.path().join("out/Plain.xmp")).unwrap();
    assert!(xmp.contains(">My Looks</rdf:li>"));
}

#[test]
fn unknown_name_fails() {
    let out = tempfile::tempdir().unwrap();
    let status = fuji2lr()
        .arg(recipes_file())
        .args(["--name", "Nope", "-o"])
        .arg(out.path())
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&status.stderr).contains("No recipe found with name 'Nope'"));
}

#[test]
fn list_mode() {
    let status = fuji2lr()
        .arg(recipes_file())
        .arg("--list")
        .output()
        .unwrap();
    assert!(status.status.success());
    let stdout = String::from_utf8_lossy(&status.stdout);
    assert!(stdout.contains("Community Recipes (5)"));
    assert!(stdout.contains("Baseline Simulations (36)"));
    assert!(stdout.contains("Kodachrome 25"));
}

#[test]
fn missing_file_fails() {
    let status = fuji2lr().arg("/no/such.yaml").output().unwrap();
    assert_eq!(status.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&status.stderr).contains("Recipe file not found"));
}

#[test]
fn version_flag() {
    let status = fuji2lr().arg("--version").output().unwrap();
    assert!(String::from_utf8_lossy(&status.stdout).contains("fuji2lr 1.0.0"));
}

#[test]
fn preview_renders_a_photo_with_a_recipe() {
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("photo.png");
    image::RgbImage::from_fn(40, 20, |x, _| image::Rgb([200, (x * 6) as u8, 60]))
        .save(&photo)
        .unwrap();
    let out = dir.path().join("out.png");
    let status = Command::new(env!("CARGO_BIN_EXE_fuji2lr-preview"))
        .arg(&photo)
        .args(["--recipes"])
        .arg(recipes_file())
        .args(["--size", "20", "-o"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    let rendered = image::open(&out).unwrap();
    assert_eq!(
        (rendered.width(), rendered.height()),
        (20, 10),
        "downscaled to --size"
    );

    let missing = Command::new(env!("CARGO_BIN_EXE_fuji2lr-preview"))
        .arg(&photo)
        .arg("--recipes")
        .arg(recipes_file())
        .args(["--name", "No Such Recipe", "-o"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("No Such Recipe"));
}
