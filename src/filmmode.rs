//! Reads which film simulation a Fujifilm camera used, from a JPEG's EXIF or a RAF's
//! embedded JPEG, so camera output can serve as the reference for each look.
//!
//! The camera records it in its maker note: `FilmMode` (0x1401) for colour simulations, and
//! `Saturation` (0x1003) for black and white, whose values name the monochrome mode and filter.

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::recipe::Simulation;

const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_MAKER_NOTE: u16 = 0x927C;
const TAG_SATURATION: u16 = 0x1003;
const TAG_FILM_MODE: u16 = 0x1401;

/// The simulation recorded for a colour `FilmMode` value.
pub fn simulation_for_film_mode(value: u16) -> Option<Simulation> {
    Some(match value {
        0x000 => Simulation::Provia,
        0x120 => Simulation::Astia, // F1b: Studio Portrait Smooth Skin Tone (Astia)
        0x200 | 0x400 => Simulation::Velvia,
        0x500 => Simulation::ProNegStd,
        0x501 => Simulation::ProNegHi,
        0x600 => Simulation::ClassicChrome,
        0x700 => Simulation::Eterna,
        0x800 => Simulation::ClassicNegative,
        0x900 => Simulation::EternaBleachBypass,
        0xA00 => Simulation::NostalgicNegative,
        0xB00 => Simulation::RealaAce,
        _ => return None,
    })
}

/// The simulation recorded for a black-and-white `Saturation` value; `None` for colour.
pub fn simulation_for_saturation(value: u16) -> Option<Simulation> {
    Some(match value {
        0x300 => Simulation::Monochrome,
        0x301 => Simulation::MonochromeR,
        0x302 => Simulation::MonochromeYe,
        0x303 => Simulation::MonochromeG,
        0x310 => Simulation::Sepia,
        0x500 => Simulation::Acros,
        0x501 => Simulation::AcrosR,
        0x502 => Simulation::AcrosYe,
        0x503 => Simulation::AcrosG,
        _ => return None,
    })
}

/// The simulation a Fujifilm JPEG or RAF was shot with, if it records one.
pub fn read_file(path: &Path) -> Result<Option<Simulation>> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let jpeg = if is_raf(&bytes) {
        raf_preview(&bytes)?
    } else {
        &bytes[..]
    };
    from_jpeg(jpeg)
}

pub fn is_raf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"FUJIFILMCCD-RAW")
}

/// The JPEG a RAF embeds, rendered in camera with the shot's simulation.
pub fn raf_preview(bytes: &[u8]) -> Result<&[u8]> {
    if !is_raf(bytes) {
        bail!("not a RAF file");
    }
    let be32 = |at: usize| -> Result<usize> {
        let b = bytes.get(at..at + 4).context("RAF header is cut short")?;
        Ok(u32::from_be_bytes(b.try_into().unwrap()) as usize)
    };
    let (offset, length) = (be32(84)?, be32(88)?);
    bytes
        .get(offset..offset.saturating_add(length))
        .context("RAF preview lies outside the file")
}

/// The simulation recorded in a JPEG's EXIF maker note.
pub fn from_jpeg(jpeg: &[u8]) -> Result<Option<Simulation>> {
    let Some(tiff) = exif_segment(jpeg) else {
        return Ok(None);
    };
    let Some(note) = maker_note(tiff)? else {
        return Ok(None);
    };
    if !note.starts_with(b"FUJIFILM") {
        return Ok(None);
    }
    // Fujifilm maker notes are little-endian, with offsets from the note's start.
    let ifd = Tiff {
        data: note,
        little: true,
    };
    let start = ifd.u32(8)? as usize;
    let mut film_mode = None;
    let mut saturation = None;
    for (tag, value) in ifd.entries(start)? {
        match tag {
            TAG_FILM_MODE => film_mode = Some(ifd.u16(value)?),
            TAG_SATURATION => saturation = Some(ifd.u16(value)?),
            _ => {}
        }
    }
    if let Some(mono) = saturation.and_then(simulation_for_saturation) {
        return Ok(Some(mono));
    }
    Ok(film_mode.and_then(simulation_for_film_mode))
}

/// The TIFF data in a JPEG's `Exif` APP1 segment.
fn exif_segment(jpeg: &[u8]) -> Option<&[u8]> {
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    while at + 4 <= jpeg.len() && jpeg[at] == 0xFF {
        let marker = jpeg[at + 1];
        if marker == 0xDA || marker == 0xD9 {
            break; // Image data: no more metadata.
        }
        let length = u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]) as usize;
        let body = jpeg.get(at + 4..at + 2 + length)?;
        if marker == 0xE1 && body.starts_with(b"Exif\0\0") {
            return Some(&body[6..]);
        }
        at += 2 + length;
    }
    None
}

/// The maker note's bytes, found through IFD0's pointer to the Exif IFD.
fn maker_note(tiff: &[u8]) -> Result<Option<&[u8]>> {
    let little = match tiff.get(0..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => bail!("EXIF has no byte-order mark"),
    };
    let t = Tiff { data: tiff, little };
    let ifd0 = t.u32(4)? as usize;
    let Some(exif) = t
        .entries(ifd0)?
        .into_iter()
        .find(|(tag, _)| *tag == TAG_EXIF_IFD)
    else {
        return Ok(None);
    };
    let exif_ifd = t.u32(exif.1)? as usize;
    let Some((_, entry)) = t
        .entries(exif_ifd)?
        .into_iter()
        .find(|(tag, _)| *tag == TAG_MAKER_NOTE)
    else {
        return Ok(None);
    };
    // An UNDEFINED value longer than four bytes: count, then offset.
    let count = t.u32(entry - 4)? as usize;
    let offset = t.u32(entry)? as usize;
    Ok(tiff.get(offset..offset.saturating_add(count)))
}

/// Reads TIFF-style IFDs.
struct Tiff<'a> {
    data: &'a [u8],
    little: bool,
}

impl Tiff<'_> {
    fn bytes<const N: usize>(&self, at: usize) -> Result<[u8; N]> {
        let b = self.data.get(at..at + N).context("EXIF is cut short")?;
        Ok(b.try_into().unwrap())
    }
    fn u16(&self, at: usize) -> Result<u16> {
        let b = self.bytes::<2>(at)?;
        Ok(if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }
    fn u32(&self, at: usize) -> Result<u32> {
        let b = self.bytes::<4>(at)?;
        Ok(if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }
    /// Each entry's tag and where its value field starts.
    fn entries(&self, at: usize) -> Result<Vec<(u16, usize)>> {
        let count = self.u16(at)? as usize;
        if count > 1000 {
            bail!("an IFD claims {count} entries");
        }
        (0..count)
            .map(|i| {
                let entry = at + 2 + i * 12;
                Ok((self.u16(entry)?, entry + 8))
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal JPEG whose EXIF holds a Fujifilm maker note with these SHORT tags.
    pub(crate) fn fuji_jpeg(tags: &[(u16, u16)], big_endian: bool) -> Vec<u8> {
        // Maker note: "FUJIFILM", offset 12 to its IFD, then the IFD (always little-endian).
        let mut note = b"FUJIFILM".to_vec();
        note.extend(12u32.to_le_bytes());
        note.extend((tags.len() as u16).to_le_bytes());
        for (tag, value) in tags {
            note.extend(tag.to_le_bytes());
            note.extend(3u16.to_le_bytes()); // SHORT
            note.extend(1u32.to_le_bytes());
            note.extend(value.to_le_bytes());
            note.extend([0, 0]);
        }
        note.extend(0u32.to_le_bytes());

        let w16 = |v: u16| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let w32 = |v: u32| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        // TIFF: header (8), IFD0 with one entry (2+12+4=18) at 8, Exif IFD at 26 (18), note at 44.
        let mut tiff = if big_endian {
            b"MM".to_vec()
        } else {
            b"II".to_vec()
        };
        tiff.extend(w16(42));
        tiff.extend(w32(8));
        tiff.extend(w16(1));
        tiff.extend(w16(TAG_EXIF_IFD));
        tiff.extend(w16(4));
        tiff.extend(w32(1));
        tiff.extend(w32(26));
        tiff.extend(w32(0));
        tiff.extend(w16(1));
        tiff.extend(w16(TAG_MAKER_NOTE));
        tiff.extend(w16(7));
        tiff.extend(w32(note.len() as u32));
        tiff.extend(w32(44));
        tiff.extend(w32(0));
        tiff.extend(note);

        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend(((tiff.len() + 8) as u16).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(tiff);
        jpeg.extend([0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
        jpeg
    }

    #[test]
    fn reads_colour_simulations() {
        let jpeg = fuji_jpeg(&[(TAG_FILM_MODE, 0x600)], false);
        assert_eq!(from_jpeg(&jpeg).unwrap(), Some(Simulation::ClassicChrome));
        let jpeg = fuji_jpeg(&[(0x1000, 7), (TAG_FILM_MODE, 0x800)], true);
        assert_eq!(
            from_jpeg(&jpeg).unwrap(),
            Some(Simulation::ClassicNegative),
            "big-endian EXIF too"
        );
    }

    #[test]
    fn black_and_white_comes_from_saturation() {
        let jpeg = fuji_jpeg(&[(TAG_SATURATION, 0x502), (TAG_FILM_MODE, 0x000)], false);
        assert_eq!(from_jpeg(&jpeg).unwrap(), Some(Simulation::AcrosYe));
        let colour = fuji_jpeg(&[(TAG_SATURATION, 0x000), (TAG_FILM_MODE, 0xB00)], false);
        assert_eq!(
            from_jpeg(&colour).unwrap(),
            Some(Simulation::RealaAce),
            "an ordinary saturation value is ignored"
        );
    }

    #[test]
    fn reads_through_a_raf() {
        let jpeg = fuji_jpeg(&[(TAG_FILM_MODE, 0x700)], false);
        let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
        raf.resize(100, 0);
        raf[84..88].copy_from_slice(&100u32.to_be_bytes());
        raf[88..92].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
        raf.extend(&jpeg);
        assert_eq!(raf_preview(&raf).unwrap(), &jpeg[..]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("DSCF0001.RAF");
        std::fs::write(&path, &raf).unwrap();
        assert_eq!(read_file(&path).unwrap(), Some(Simulation::Eterna));
    }

    #[test]
    fn other_files_have_no_simulation() {
        assert_eq!(from_jpeg(b"not a jpeg").unwrap(), None);
        assert_eq!(from_jpeg(&[0xFF, 0xD8, 0xFF, 0xD9]).unwrap(), None);
        let mut other = fuji_jpeg(&[(TAG_FILM_MODE, 0x600)], false);
        let at = other.windows(8).position(|w| w == b"FUJIFILM").unwrap();
        other[at..at + 8].copy_from_slice(b"OLYMPUS\0");
        assert_eq!(from_jpeg(&other).unwrap(), None, "another maker's note");
        assert!(raf_preview(b"FUJIFILMCCD-RAW short").is_err());
    }

    #[test]
    fn every_known_code_maps_to_a_simulation() {
        for code in [
            0x000, 0x120, 0x200, 0x400, 0x500, 0x501, 0x600, 0x700, 0x800, 0x900, 0xA00, 0xB00,
        ] {
            assert!(simulation_for_film_mode(code).is_some(), "{code:#x}");
        }
        assert_eq!(
            simulation_for_film_mode(0x130),
            None,
            "studio portrait variants have no recipe simulation"
        );
    }
}
