//! Renders develop settings into a Lightroom XMP preset.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use uuid::Uuid;

use crate::mapping::{DevelopSettings, HSL_COLORS, LrWhiteBalance};

/// The IDs every preset carries. Fresh random IDs by default.
#[derive(Debug, Clone)]
pub struct PresetIds {
    pub document_id: String,
    pub instance_id: String,
    pub preset_uuid: String,
}

impl PresetIds {
    pub fn random() -> Self {
        Self {
            document_id: format!("xmp.did:{}", Uuid::new_v4()),
            instance_id: format!("xmp.iid:{}", Uuid::new_v4()),
            preset_uuid: Uuid::new_v4().to_string().to_uppercase(),
        }
    }
}

/// Everything needed to render one preset.
pub struct PresetInfo<'a> {
    pub preset_name: &'a str,
    pub camera_profile: &'a str,
    pub group: &'a str,
    pub version: &'a str,
    pub ids: &'a PresetIds,
}

/// Escapes text for an XML attribute or element.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Formats a float the way the original tool did: always at least one decimal.
fn format_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

/// Renders a complete Lightroom XMP preset.
pub fn render_xmp(info: &PresetInfo<'_>, s: &DevelopSettings) -> String {
    let mut x = String::with_capacity(4096);
    let mut attr = |name: &str, value: &str| {
        let _ = write!(x, "\n   crs:{name}=\"{value}\"");
    };

    // The fixed header has no trailing newline; each attribute adds its own.
    let mut out = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/"
   xmpMM:DocumentID="{doc}"
   xmpMM:InstanceID="{inst}"
   xmp:CreatorTool="fuji2lr {version}"
   crs:PresetType="Normal"
   crs:Cluster=""
   crs:UUID="{uuid}"
   crs:SupportsAmount="False"
   crs:SupportsColor="True"
   crs:SupportsMonochrome="True"
   crs:SupportsHighDynamicRange="True"
   crs:SupportsNormalDynamicRange="True"
   crs:SupportsSceneReferred="True"
   crs:SupportsOutputReferred="True"
   crs:CameraModelRestriction=""
   crs:Copyright=""
   crs:ContactInfo=""
   crs:Version="15.4"
   crs:ProcessVersion="11.0"
   crs:CameraProfile="{profile}""#,
        doc = escape(&info.ids.document_id),
        inst = escape(&info.ids.instance_id),
        version = escape(info.version),
        uuid = escape(&info.ids.preset_uuid),
        profile = escape(info.camera_profile),
    );

    match s.white_balance {
        LrWhiteBalance::AsShot => attr("WhiteBalance", "As Shot"),
        LrWhiteBalance::Custom { temperature, tint } => {
            attr("WhiteBalance", "Custom");
            attr("Temperature", &temperature.to_string());
            attr("Tint", &tint.to_string());
        }
    }
    if let Some(exposure) = s.exposure {
        attr("Exposure2012", &format_float(exposure));
    }
    attr("Contrast2012", &s.contrast.to_string());
    attr("Highlights2012", &s.highlights.to_string());
    attr("Shadows2012", &s.shadows.to_string());
    attr("Whites2012", "0");
    attr("Blacks2012", "0");
    attr("Texture", "0");
    attr("Clarity2012", &s.clarity.to_string());
    attr("Dehaze", "0");
    attr("Vibrance", &s.vibrance.to_string());
    attr("Saturation", &s.saturation.to_string());
    attr("Sharpness", &s.sharpness.to_string());
    attr("LuminanceSmoothing", &s.luminance_smoothing.to_string());
    attr("GrainAmount", &s.grain_amount.to_string());
    if s.grain_amount != 0 {
        attr("GrainSize", &s.grain_size.to_string());
        attr("GrainFrequency", &s.grain_frequency.to_string());
    }

    if let Some(gray) = &s.grayscale {
        attr("ConvertToGrayscale", "True");
        for (color, value) in HSL_COLORS.iter().zip(gray.mixer) {
            attr(&format!("GrayMixer{color}"), &value.to_string());
        }
        if let Some(t) = gray.split_toning {
            attr("SplitToningShadowHue", &t.shadow_hue.to_string());
            attr(
                "SplitToningShadowSaturation",
                &t.shadow_saturation.to_string(),
            );
            attr("SplitToningHighlightHue", &t.highlight_hue.to_string());
            attr(
                "SplitToningHighlightSaturation",
                &t.highlight_saturation.to_string(),
            );
            attr("SplitToningBalance", &t.balance.to_string());
        }
    } else {
        let hsl = s.hsl.unwrap_or_default();
        for (color, adj) in HSL_COLORS.iter().zip(hsl) {
            attr(&format!("HueAdjustment{color}"), &adj.hue.to_string());
            attr(
                &format!("SaturationAdjustment{color}"),
                &adj.saturation.to_string(),
            );
            attr(
                &format!("LuminanceAdjustment{color}"),
                &adj.luminance.to_string(),
            );
        }
    }

    out.push_str(&x);
    let _ = write!(
        out,
        r#"
   crs:HasSettings="True">
   <crs:Name>
    <rdf:Alt>
     <rdf:li xml:lang="x-default">{name}</rdf:li>
    </rdf:Alt>
   </crs:Name>
   <crs:ShortName>
    <rdf:Alt>
     <rdf:li xml:lang="x-default"/>
    </rdf:Alt>
   </crs:ShortName>
   <crs:SortName>
    <rdf:Alt>
     <rdf:li xml:lang="x-default"/>
    </rdf:Alt>
   </crs:SortName>
   <crs:Group>
    <rdf:Alt>
     <rdf:li xml:lang="x-default">{group}</rdf:li>
    </rdf:Alt>
   </crs:Group>
   <crs:Description>
    <rdf:Alt>
     <rdf:li xml:lang="x-default"/>
    </rdf:Alt>
   </crs:Description>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#,
        name = escape(info.preset_name),
        group = escape(info.group),
    );
    out
}

/// Writes a preset file, creating parent folders as needed.
pub fn write_xmp(content: &str, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Could not create {}", parent.display()))?;
    }
    std::fs::write(path, content).with_context(|| format!("Could not write {}", path.display()))
}

/// Writes a preset into `dir` as `<name>.xmp` without replacing anything: if that file
/// exists, it becomes `<name> 2.xmp`, `<name> 3.xmp` and so on. Characters that can't be in
/// a file name become `_`. Returns the path written.
pub fn write_new_xmp(content: &str, dir: &Path, name: &str) -> Result<std::path::PathBuf> {
    write_new_file(content.as_bytes(), dir, name, "xmp")
}

/// Writes `bytes` into `dir` as a new file named after `name` with `extension`, never
/// replacing one: a name already taken gets a number after it. Characters that don't belong
/// in a file name become `_`. Returns the path written.
pub fn write_new_file(
    bytes: &[u8],
    dir: &Path,
    name: &str,
    extension: &str,
) -> Result<std::path::PathBuf> {
    use std::io::Write;
    std::fs::create_dir_all(dir).with_context(|| format!("Could not create {}", dir.display()))?;
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '.' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let base = match safe.trim().trim_start_matches('.') {
        "" => "Preset",
        trimmed => trimmed,
    };
    for n in 1.. {
        let file = if n == 1 {
            format!("{base}.{extension}")
        } else {
            format!("{base} {n}.{extension}")
        };
        let path = dir.join(file);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                f.write_all(bytes)
                    .with_context(|| format!("Could not write {}", path.display()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(e).with_context(|| format!("Could not create {}", path.display()));
            }
        }
    }
    unreachable!("the loop returns or errors")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup() {
        assert_eq!(
            escape(r#"A & B <c> "d" 'e'"#),
            "A &amp; B &lt;c&gt; &#34;d&#34; &#39;e&#39;"
        );
    }

    #[test]
    fn float_format() {
        assert_eq!(format_float(1.0), "1.0");
        assert_eq!(format_float(0.58), "0.58");
    }

    #[test]
    fn random_ids_differ() {
        let a = PresetIds::random();
        let b = PresetIds::random();
        assert_ne!(a.preset_uuid, b.preset_uuid);
        assert!(a.document_id.starts_with("xmp.did:"));
        assert_eq!(a.preset_uuid, a.preset_uuid.to_uppercase());
    }

    #[test]
    fn new_presets_never_replace_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("DSCF0001.xmp"), "sidecar with edits").unwrap();
        let path = write_new_xmp("<preset/>", dir.path(), "DSCF0001").unwrap();
        assert_eq!(path, dir.path().join("DSCF0001 2.xmp"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("DSCF0001.xmp")).unwrap(),
            "sidecar with edits"
        );

        // Two names that clean up to the same file both survive.
        let a = write_new_xmp("a", dir.path(), "My/Recipe").unwrap();
        let b = write_new_xmp("b", dir.path(), "My:Recipe").unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b");
        assert_eq!(
            write_new_xmp("c", dir.path(), "  ").unwrap(),
            dir.path().join("Preset.xmp")
        );
        assert_eq!(
            write_new_xmp("d", dir.path(), "../escape")
                .unwrap()
                .parent()
                .unwrap(),
            dir.path()
        );
    }
}
