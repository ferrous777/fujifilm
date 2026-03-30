"""Tests for fuji2lr.serializer — XMP rendering and UUID generation."""

import xml.etree.ElementTree as ET

from fuji2lr.serializer import render_xmp, generate_ids


def _minimal_crs(**overrides):
    base = {
        "Highlights2012": 0,
        "Shadows2012": 0,
        "Contrast2012": 0,
        "Clarity2012": 0,
        "Vibrance": 0,
        "Saturation": 0,
        "Sharpness": 40,
        "LuminanceSmoothing": 0,
        "GrainAmount": 0,
        "WhiteBalance": "As Shot",
    }
    base.update(overrides)
    return base


# ── Well-formed XML ──────────────────────────────────────────────────────

def test_output_is_valid_xml():
    xmp = render_xmp("Test", "Camera PROVIA/Standard", _minimal_crs())
    ET.fromstring(xmp)  # raises if not well-formed


# ── Preset name and camera profile ──────────────────────────────────────

def test_preset_name_in_output():
    xmp = render_xmp("My Preset", "Camera PROVIA/Standard", _minimal_crs())
    assert '<rdf:li xml:lang="x-default">My Preset</rdf:li>' in xmp


def test_camera_profile_in_output():
    xmp = render_xmp("Test", "Camera CLASSIC CHROME", _minimal_crs())
    assert 'crs:CameraProfile="Camera CLASSIC CHROME"' in xmp


# ── Grain fields ────────────────────────────────────────────────────────

def test_grain_size_absent_when_zero():
    xmp = render_xmp("Test", "Camera PROVIA/Standard", _minimal_crs(GrainAmount=0))
    assert "GrainSize" not in xmp
    assert "GrainFrequency" not in xmp


def test_grain_size_present_when_nonzero():
    crs = _minimal_crs(GrainAmount=25, GrainSize=25, GrainFrequency=40)
    xmp = render_xmp("Test", "Camera PROVIA/Standard", crs)
    assert "GrainSize" in xmp
    assert "GrainFrequency" in xmp


# ── White balance fields ────────────────────────────────────────────────

def test_temperature_present_for_custom_wb():
    crs = _minimal_crs(WhiteBalance="Custom", Temperature=5500, Tint=0)
    xmp = render_xmp("Test", "Camera PROVIA/Standard", crs)
    assert 'crs:Temperature="5500"' in xmp
    assert 'crs:Tint="0"' in xmp


def test_temperature_absent_for_as_shot():
    xmp = render_xmp("Test", "Camera PROVIA/Standard", _minimal_crs())
    assert "crs:Temperature" not in xmp
    assert "crs:Tint" not in xmp


# ── UUID uniqueness ─────────────────────────────────────────────────────

def test_generate_ids_format():
    doc_id, instance_id, preset_uuid = generate_ids()
    assert doc_id.startswith("xmp.did:")
    assert instance_id.startswith("xmp.iid:")
    assert len(preset_uuid) == 36  # UUID format


def test_two_renders_different_uuids():
    xmp1 = render_xmp("A", "Camera PROVIA/Standard", _minimal_crs())
    xmp2 = render_xmp("B", "Camera PROVIA/Standard", _minimal_crs())
    # Extract DocumentID values — they should differ
    import re
    ids1 = re.findall(r'xmpMM:DocumentID="([^"]+)"', xmp1)
    ids2 = re.findall(r'xmpMM:DocumentID="([^"]+)"', xmp2)
    assert ids1 != ids2
