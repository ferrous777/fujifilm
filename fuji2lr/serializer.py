"""
XMP Serializer — renders computed CRS develop settings into a valid
Adobe Lightroom XMP preset file using Jinja2 templating.
"""

from __future__ import annotations

import uuid
from pathlib import Path
from typing import Any

from jinja2 import Environment, BaseLoader

# ── XMP Template ────────────────────────────────────────────────────────────
# This is the canonical Lightroom preset XMP structure.  Jinja2 placeholders
# are filled by the serializer.

_XMP_TEMPLATE = """\
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/"
   xmpMM:DocumentID="{{ doc_id }}"
   xmpMM:InstanceID="{{ instance_id }}"
   xmp:CreatorTool="fuji2lr {{ version }}"
   crs:PresetType="Normal"
   crs:Cluster=""
   crs:UUID="{{ preset_uuid }}"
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
   crs:CameraProfile="{{ camera_profile }}"
{%- if white_balance is defined %}
   crs:WhiteBalance="{{ white_balance }}"
{%- endif %}
{%- if temperature is defined %}
   crs:Temperature="{{ temperature }}"
{%- endif %}
{%- if tint is defined %}
   crs:Tint="{{ tint }}"
{%- endif %}
{%- if exposure is defined %}
   crs:Exposure2012="{{ exposure }}"
{%- endif %}
   crs:Contrast2012="{{ contrast }}"
   crs:Highlights2012="{{ highlights }}"
   crs:Shadows2012="{{ shadows }}"
   crs:Whites2012="0"
   crs:Blacks2012="0"
   crs:Texture="0"
   crs:Clarity2012="{{ clarity }}"
   crs:Dehaze="0"
   crs:Vibrance="{{ vibrance }}"
   crs:Saturation="{{ saturation }}"
   crs:Sharpness="{{ sharpness }}"
   crs:LuminanceSmoothing="{{ luminance_smoothing }}"
   crs:GrainAmount="{{ grain_amount }}"
{%- if grain_amount != 0 %}
   crs:GrainSize="{{ grain_size }}"
   crs:GrainFrequency="{{ grain_frequency }}"
{%- endif %}
{%- if convert_to_grayscale %}
   crs:ConvertToGrayscale="True"
{%- for color in hsl_colors %}
   crs:GrayMixer{{ color }}="{{ gray_mixer[color] }}"
{%- endfor %}
{%- if split_toning %}
   crs:SplitToningShadowHue="{{ split_toning.ShadowHue }}"
   crs:SplitToningShadowSaturation="{{ split_toning.ShadowSaturation }}"
   crs:SplitToningHighlightHue="{{ split_toning.HighlightHue }}"
   crs:SplitToningHighlightSaturation="{{ split_toning.HighlightSaturation }}"
   crs:SplitToningBalance="{{ split_toning.Balance }}"
{%- endif %}
{%- else %}
{%- for color in hsl_colors %}
   crs:HueAdjustment{{ color }}="{{ hsl['HueAdjustment' + color] }}"
   crs:SaturationAdjustment{{ color }}="{{ hsl['SaturationAdjustment' + color] }}"
   crs:LuminanceAdjustment{{ color }}="{{ hsl['LuminanceAdjustment' + color] }}"
{%- endfor %}
{%- endif %}
   crs:HasSettings="True">
   <crs:Name>
    <rdf:Alt>
     <rdf:li xml:lang="x-default">{{ preset_name }}</rdf:li>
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
     <rdf:li xml:lang="x-default">{{ group }}</rdf:li>
    </rdf:Alt>
   </crs:Group>
   <crs:Description>
    <rdf:Alt>
     <rdf:li xml:lang="x-default"/>
    </rdf:Alt>
   </crs:Description>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"""

_HSL_COLORS = ("Red", "Orange", "Yellow", "Green", "Aqua",
               "Blue", "Purple", "Magenta")

_jinja_env = Environment(loader=BaseLoader(), autoescape=True)


def generate_ids() -> tuple[str, str, str]:
    """Generate unique XMP document ID, instance ID, and preset UUID."""
    doc_id = f"xmp.did:{uuid.uuid4()}"
    instance_id = f"xmp.iid:{uuid.uuid4()}"
    preset_uuid = str(uuid.uuid4()).upper()
    return doc_id, instance_id, preset_uuid


def render_xmp(
    preset_name: str,
    camera_profile: str,
    crs: dict[str, Any],
    *,
    group: str = "Fuji2LR",
    version: str = "1.0.0",
) -> str:
    """
    Render a complete Lightroom XMP preset string from computed CRS values.

    Parameters
    ----------
    preset_name:
        Human-readable name shown in Lightroom's preset panel.
    camera_profile:
        Adobe Camera Matching profile string (e.g. "Camera CLASSIC CHROME").
    crs:
        Flat dict of CRS tag names → values produced by the mapping engine.
    group:
        Lightroom preset group / folder name.
    version:
        fuji2lr version string embedded in xmp:CreatorTool.
    """
    doc_id, instance_id, preset_uuid = generate_ids()

    # Build HSL dict — default everything to 0 if not provided.
    hsl: dict[str, int] = {}
    for color in _HSL_COLORS:
        for prefix in ("HueAdjustment", "SaturationAdjustment",
                        "LuminanceAdjustment"):
            key = f"{prefix}{color}"
            hsl[key] = crs.get(key, 0)

    template = _jinja_env.from_string(_XMP_TEMPLATE)

    context: dict[str, Any] = {
        "doc_id": doc_id,
        "instance_id": instance_id,
        "preset_uuid": preset_uuid,
        "version": version,
        "preset_name": preset_name,
        "group": group,
        "camera_profile": camera_profile,
        "highlights": crs.get("Highlights2012", 0),
        "shadows": crs.get("Shadows2012", 0),
        "contrast": crs.get("Contrast2012", 0),
        "clarity": crs.get("Clarity2012", 0),
        "vibrance": crs.get("Vibrance", 0),
        "saturation": crs.get("Saturation", 0),
        "sharpness": crs.get("Sharpness", 40),
        "luminance_smoothing": crs.get("LuminanceSmoothing", 0),
        "grain_amount": crs.get("GrainAmount", 0),
        "grain_size": crs.get("GrainSize", 25),
        "grain_frequency": crs.get("GrainFrequency", 0),
        "hsl_colors": _HSL_COLORS,
        "hsl": hsl,
        "convert_to_grayscale": crs.get("ConvertToGrayscale") == "True",
        "gray_mixer": {color: crs.get(f"GrayMixer{color}", 0)
                       for color in _HSL_COLORS},
        "split_toning": None,
    }

    # Split toning (Sepia).
    if "SplitToningShadowHue" in crs:
        context["split_toning"] = {
            "ShadowHue": crs["SplitToningShadowHue"],
            "ShadowSaturation": crs["SplitToningShadowSaturation"],
            "HighlightHue": crs["SplitToningHighlightHue"],
            "HighlightSaturation": crs["SplitToningHighlightSaturation"],
            "Balance": crs.get("SplitToningBalance", 0),
        }

    # Optional tags — only include if present.
    if "WhiteBalance" in crs:
        context["white_balance"] = crs["WhiteBalance"]
    if "Temperature" in crs:
        context["temperature"] = crs["Temperature"]
    if "Tint" in crs:
        context["tint"] = crs["Tint"]
    if "Exposure2012" in crs:
        context["exposure"] = crs["Exposure2012"]

    return template.render(context)


def write_xmp(xmp_content: str, output_path: Path) -> Path:
    """Write XMP content to a file, creating parent directories as needed."""
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(xmp_content, encoding="utf-8")
    return output_path
