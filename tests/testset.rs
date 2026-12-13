//! End-to-end tests of fuji2lr-testset.

use std::path::Path;
use std::process::{Command, Output};

/// A minimal JPEG whose EXIF holds a Fujifilm maker note with this FilmMode; `marker` bytes
/// make otherwise identical files tell apart.
fn fuji_jpeg(film_mode: u16, marker: &[u8]) -> Vec<u8> {
    let mut note = b"FUJIFILM".to_vec();
    note.extend(12u32.to_le_bytes());
    note.extend(1u16.to_le_bytes());
    note.extend(0x1401u16.to_le_bytes());
    note.extend(3u16.to_le_bytes());
    note.extend(1u32.to_le_bytes());
    note.extend(film_mode.to_le_bytes());
    note.extend([0, 0, 0, 0, 0, 0]);
    let mut tiff = b"II".to_vec();
    tiff.extend(42u16.to_le_bytes());
    tiff.extend(8u32.to_le_bytes());
    tiff.extend(1u16.to_le_bytes());
    tiff.extend(0x8769u16.to_le_bytes());
    tiff.extend(4u16.to_le_bytes());
    tiff.extend(1u32.to_le_bytes());
    tiff.extend(26u32.to_le_bytes());
    tiff.extend(0u32.to_le_bytes());
    tiff.extend(1u16.to_le_bytes());
    tiff.extend(0x927Cu16.to_le_bytes());
    tiff.extend(7u16.to_le_bytes());
    tiff.extend((note.len() as u32).to_le_bytes());
    tiff.extend(44u32.to_le_bytes());
    tiff.extend(0u32.to_le_bytes());
    tiff.extend(note);
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
    jpeg.extend(((tiff.len() + 8) as u16).to_be_bytes());
    jpeg.extend(b"Exif\0\0");
    jpeg.extend(tiff);
    jpeg.extend([0xFF, 0xFE]);
    jpeg.extend(((marker.len() + 2) as u16).to_be_bytes());
    jpeg.extend(marker);
    jpeg.extend([0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
    jpeg
}

fn raf_with(jpeg: &[u8]) -> Vec<u8> {
    let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
    raf.resize(100, 0);
    raf[84..88].copy_from_slice(&100u32.to_be_bytes());
    raf[88..92].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
    raf.extend(jpeg);
    raf
}

fn testset(args: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fuji2lr-testset"))
        .args(args)
        .output()
        .unwrap()
}

fn count(output: &Output, simulation: &str) -> usize {
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text
        .lines()
        .find(|l| l.starts_with(simulation) && l[simulation.len()..].starts_with(' '))
        .unwrap();
    line.split_whitespace().last().unwrap().parse().unwrap()
}

#[test]
fn pairs_count_once_names_stay_apart_and_nothing_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let photos = dir.path().join("photos");
    let (one, two) = (photos.join("shoot1"), photos.join("shoot2"));
    std::fs::create_dir_all(&one).unwrap();
    std::fs::create_dir_all(&two).unwrap();
    let full = fuji_jpeg(0x600, b"camera JPEG");
    let preview = fuji_jpeg(0x600, b"embedded preview");
    let other = fuji_jpeg(0x600, b"another shoot");
    std::fs::write(one.join("DSCF0001.JPG"), &full).unwrap();
    std::fs::write(one.join("DSCF0001.RAF"), raf_with(&preview)).unwrap();
    std::fs::write(two.join("DSCF0001.JPG"), &other).unwrap();
    let raf_bytes = std::fs::read(one.join("DSCF0001.RAF")).unwrap();

    // The output lives inside the scanned folder, as people often do.
    let out = photos.join("testset");
    let first = testset(&[&photos, Path::new("--extract"), &out]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(
        count(&first, "Classic Chrome"),
        2,
        "the FINE+RAW pair counts once"
    );
    let refs = out.join("Classic_Chrome");
    assert_eq!(
        std::fs::read(refs.join("shoot1_DSCF0001.jpg")).unwrap(),
        full,
        "the full-size JPEG, not the preview"
    );
    assert_eq!(
        std::fs::read(refs.join("shoot2_DSCF0001.jpg")).unwrap(),
        other,
        "the other shoot keeps its own file"
    );

    // Running again counts the same: the extracted copies aren't scanned.
    let again = testset(&[&photos, Path::new("--extract"), &out]);
    assert_eq!(count(&again, "Classic Chrome"), 2);
    // And refuses to replace what it wrote before.
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("already exists"));
    assert_eq!(
        std::fs::read(refs.join("shoot1_DSCF0001.jpg")).unwrap(),
        full
    );

    assert_eq!(
        std::fs::read(one.join("DSCF0001.JPG")).unwrap(),
        full,
        "sources are untouched"
    );
    assert_eq!(std::fs::read(one.join("DSCF0001.RAF")).unwrap(), raf_bytes);
}
