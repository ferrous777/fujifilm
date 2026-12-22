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
    assert!(stdout.contains("Generated 64 preset(s)"), "{stdout}");

    let xmp = std::fs::read_to_string(out.path().join("Kodachrome 64.xmp")).unwrap();
    assert!(xmp.contains(r#"crs:CameraProfile="Camera CLASSIC CHROME""#));
    assert!(xmp.contains("xmp:CreatorTool=\"fuji2lr 1.0.0\""));

    let zip_file = std::fs::File::open(out.path().join("Fuji2LR_Presets.zip")).unwrap();
    let archive = zip::ZipArchive::new(zip_file).unwrap();
    assert_eq!(archive.len(), 64);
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
    assert!(stdout.contains("Graded Looks (23)"));
    assert!(
        stdout.contains("8 nodes"),
        "the studio grades list their nodes"
    );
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

#[test]
fn preview_never_writes_over_the_photo_or_other_files() {
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("photo.png");
    image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 150]))
        .save(&photo)
        .unwrap();
    let original = std::fs::read(&photo).unwrap();
    let preview = |out: &Path, extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fuji2lr-preview"))
            .arg(&photo)
            .arg("--recipes")
            .arg(recipes_file())
            .args(extra)
            .arg("-o")
            .arg(out)
            .output()
            .unwrap()
    };

    // The photo itself, even with --force.
    assert!(!preview(&photo, &[]).status.success());
    assert!(!preview(&photo, &["--force"]).status.success());
    #[cfg(unix)]
    {
        let link = dir.path().join("link.png");
        std::os::unix::fs::symlink(&photo, &link).unwrap();
        assert!(
            !preview(&link, &["--force"]).status.success(),
            "a link to the photo"
        );
    }
    assert_eq!(
        std::fs::read(&photo).unwrap(),
        original,
        "the photo is untouched"
    );

    // An existing file of a format we can't write is left alone.
    let tiff = dir.path().join("keep.tiff");
    std::fs::write(&tiff, b"precious").unwrap();
    assert!(!preview(&tiff, &["--force"]).status.success());
    assert_eq!(std::fs::read(&tiff).unwrap(), b"precious");

    // An existing JPEG needs --force.
    let jpg = dir.path().join("out.jpg");
    std::fs::write(&jpg, b"old").unwrap();
    let refused = preview(&jpg, &[]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--force"));
    assert_eq!(std::fs::read(&jpg).unwrap(), b"old");
    assert!(preview(&jpg, &["--force"]).status.success());
    assert!(image::open(&jpg).is_ok(), "replaced with a real JPEG");
}

#[test]
fn luts_lists_the_grades_and_writes_cube_files_without_replacing_any() {
    let luts = env!("CARGO_BIN_EXE_fuji2lr-luts");
    let listed = Command::new(luts).arg("--list").output().unwrap();
    let stdout = String::from_utf8_lossy(&listed.stdout);
    assert!(stdout.contains("Teal and Orange"), "{stdout}");

    let dir = tempfile::tempdir().unwrap();
    let write = |extra: &[&str]| {
        Command::new(luts)
            .arg("-o")
            .arg(dir.path())
            .args(["--name", "Bleach Bypass", "--size", "5"])
            .args(extra)
            .output()
            .unwrap()
    };
    assert!(write(&[]).status.success());
    let cube = std::fs::read_to_string(dir.path().join("Bleach Bypass.cube")).unwrap();
    let lut = fuji2lr::looks::Lut3d::parse(&cube).unwrap();
    assert_eq!((lut.size, lut.table.len()), (5, 125));

    let again = write(&[]);
    assert!(!again.status.success(), "a file in the way is not replaced");
    assert!(write(&["--force"]).status.success());
}

#[test]
fn a_graded_recipe_is_previewed_with_its_grade_and_exported_with_a_note() {
    let dir = tempfile::tempdir().unwrap();
    let recipes = dir.path().join("r.yaml");
    let recipe =
        |lut: &str| format!("recipes:\n  - preset_name: A\n    base_simulation: Provia\n{lut}");
    let photo = dir.path().join("grey.png");
    image::RgbImage::from_pixel(4, 4, image::Rgb([128, 128, 128]))
        .save(&photo)
        .unwrap();
    let preview = |name: &str| {
        let out = dir.path().join(name);
        let run = Command::new(env!("CARGO_BIN_EXE_fuji2lr-preview"))
            .arg(&photo)
            .arg("--recipes")
            .arg(&recipes)
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        *image::open(&out).unwrap().to_rgb8().get_pixel(1, 1)
    };

    std::fs::write(&recipes, recipe("")).unwrap();
    let plain = preview("plain.png");
    std::fs::write(&recipes, recipe("    lut: \"Sepia Split\"\n")).unwrap();
    let graded = preview("graded.png");
    assert!(
        plain[0].abs_diff(plain[2]) <= 1,
        "grey stays grey: {plain:?}"
    );
    assert!(graded[0] > graded[2] + 5, "the grade warms it: {graded:?}");

    let out = dir.path().join("out");
    let run = Command::new(env!("CARGO_BIN_EXE_fuji2lr"))
        .arg(&recipes)
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success() && stdout.contains("colour grade"),
        "{stdout}"
    );

    // Grading nodes are previewed too: this one takes the colour out of a red photo.
    let red = dir.path().join("red.png");
    image::RgbImage::from_pixel(4, 4, image::Rgb([200, 60, 50]))
        .save(&red)
        .unwrap();
    let preview_red = |name: &str| {
        let out = dir.path().join(name);
        let run = Command::new(env!("CARGO_BIN_EXE_fuji2lr-preview"))
            .arg(&red)
            .arg("--recipes")
            .arg(&recipes)
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        *image::open(&out).unwrap().to_rgb8().get_pixel(1, 1)
    };
    std::fs::write(&recipes, recipe("")).unwrap();
    let coloured = preview_red("red-plain.png");
    let nodes = "    grade:\n      - name: Reds to grey\n        select: { hue: red }\n        saturation: 0\n";
    std::fs::write(&recipes, recipe(nodes)).unwrap();
    let muted = preview_red("red-muted.png");
    assert!(coloured[0] > coloured[2] + 60, "{coloured:?}");
    assert!(muted[0].abs_diff(muted[2]) < 12, "{muted:?}");
    let run = Command::new(env!("CARGO_BIN_EXE_fuji2lr"))
        .arg(&recipes)
        .arg("-o")
        .arg(dir.path().join("out-nodes"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success() && stdout.contains("grading nodes"),
        "{stdout}"
    );
    let listed = Command::new(env!("CARGO_BIN_EXE_fuji2lr"))
        .arg(&recipes)
        .arg("--list")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&listed.stdout).contains("1 node"));

    // A node setting out of range is refused with its place.
    std::fs::write(&recipes, recipe("    grade:\n      - contrast: 7\n")).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_fuji2lr"))
        .arg(&recipes)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        !run.status.success() && stderr.contains("[grade.1.contrast]"),
        "{stderr}"
    );

    // A grade that is neither built in nor a file beside the recipes is refused by name.
    std::fs::write(&recipes, recipe("    lut: \"Nope\"\n")).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_fuji2lr"))
        .arg(&recipes)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        !run.status.success() && stderr.contains("'Nope'"),
        "{stderr}"
    );
}

#[cfg(feature = "scene")]
#[test]
fn scene_lists_its_models_and_says_when_they_are_not_fetched() {
    let dir = tempfile::tempdir().unwrap();
    let scene = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fuji2lr-scene"))
            .arg("--models")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let listed = scene(&["list"]);
    let stdout = String::from_utf8_lossy(&listed.stdout);
    assert!(listed.status.success(), "{stdout}");
    assert!(
        stdout.contains("subject") && stdout.contains("depth"),
        "{stdout}"
    );
    assert_eq!(stdout.matches("not fetched").count(), 2, "{stdout}");

    // Without the models a photo can't be looked at, and nothing is written.
    let photo = dir.path().join("grey.png");
    image::RgbImage::from_pixel(8, 8, image::Rgb([128, 128, 128]))
        .save(&photo)
        .unwrap();
    let out = dir.path().join("planes");
    let looked = scene(&["look", photo.to_str().unwrap(), "-o", out.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&looked.stderr);
    assert!(
        !looked.status.success() && stderr.contains("fuji2lr-scene fetch"),
        "{stderr}"
    );
    assert!(!out.join("grey-subject.png").exists());
}
