"""Tests for fuji2lr.mapping — Fujifilm→Lightroom parameter transforms."""

import math

from fuji2lr.mapping import compute_develop_settings


def _recipe(**overrides):
    """Build a minimal valid recipe dict with overrides."""
    base = {
        "preset_name": "Test",
        "base_simulation": "Provia",
        "sensor_generation": "X-Trans IV",
        "dynamic_range": 100,
    }
    base.update(overrides)
    return base


# ── Dynamic Range ────────────────────────────────────────────────────────

def test_dr100_no_exposure():
    crs = compute_develop_settings(_recipe(dynamic_range=100))
    assert "Exposure2012" not in crs


def test_dr200_exposure_1():
    crs = compute_develop_settings(_recipe(dynamic_range=200))
    assert crs["Exposure2012"] == 1.0


def test_dr400_exposure_2():
    crs = compute_develop_settings(_recipe(dynamic_range=400))
    assert crs["Exposure2012"] == 2.0


# ── Tone Curve ───────────────────────────────────────────────────────────

def test_highlights_plus4():
    crs = compute_develop_settings(_recipe(tone_curve={"highlights": 4, "shadows": 0}))
    assert crs["Highlights2012"] == 75


def test_highlights_minus2():
    crs = compute_develop_settings(_recipe(tone_curve={"highlights": -2, "shadows": 0}))
    assert crs["Highlights2012"] == -36


def test_shadows_zero():
    crs = compute_develop_settings(_recipe(tone_curve={"highlights": 0, "shadows": 0}))
    assert crs["Shadows2012"] == 0


# ── Noise Reduction ──────────────────────────────────────────────────────

def test_nr_minus4_clamped():
    crs = compute_develop_settings(_recipe(noise_reduction=-4))
    assert crs["LuminanceSmoothing"] == 0


# ── Monochrome Color Zeroing ────────────────────────────────────────────

def test_monochrome_zeroes_color():
    crs = compute_develop_settings(_recipe(base_simulation="Acros", color=3))
    assert crs["Vibrance"] == 0
    assert crs["Saturation"] == 0


# ── Grain ────────────────────────────────────────────────────────────────

def test_grain_off():
    crs = compute_develop_settings(_recipe(grain_effect={"roughness": "Off", "size": "Small"}))
    assert crs["GrainAmount"] == 0
    assert crs["GrainSize"] == 0


def test_grain_strong_large():
    crs = compute_develop_settings(_recipe(grain_effect={"roughness": "Strong", "size": "Large"}))
    assert crs["GrainAmount"] == 50
    assert crs["GrainSize"] == 60


# ── Color Chrome Effect (HSL) ───────────────────────────────────────────

def test_cce_strong():
    crs = compute_develop_settings(_recipe(color_chrome_effect="Strong"))
    assert crs["LuminanceAdjustmentRed"] == -30
    assert crs["LuminanceAdjustmentOrange"] == -25


# ── White Balance ────────────────────────────────────────────────────────

def test_wb_daylight_with_shift():
    crs = compute_develop_settings(_recipe(
        white_balance={"mode": "Daylight", "shift_red": 2, "shift_blue": -5},
    ))
    assert crs["WhiteBalance"] == "Custom"
    assert crs["Temperature"] == 5500 + (2 - (-5)) * 120  # 6340
    assert crs["Tint"] == (2 + (-5)) * 2  # -6


# ── X-Trans V Blue Offset ───────────────────────────────────────────────

def test_xtrans_v_ccfxb_blue_offset():
    crs = compute_develop_settings(_recipe(
        sensor_generation="X-Trans V",
        color_chrome_fx_blue="Weak",
    ))
    # Weak Blue = -15, X-Trans V offset = +8 → -7
    assert crs["LuminanceAdjustmentBlue"] == -7
