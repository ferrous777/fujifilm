"""
Mapping Engine — transforms Fujifilm in-camera recipe parameters into
Adobe Camera Raw / Lightroom slider values.

All public functions accept a validated recipe dict and return a flat
dictionary of CRS tag names → numeric/string values.
"""

from __future__ import annotations

import math
from typing import Any

from fuji2lr.profiles import is_monochrome

# ── Tone Curve Mapping ──────────────────────────────────────────────────────
# Fujifilm H/S range: -2 … +4  →  Lightroom range: approx -100 … +100
# Each Fujifilm increment ≈ 18 Lightroom units (empirical midpoint of 15-20).
_TONE_SCALE = 18

_TONE_MAP: dict[int, int] = {
    -2: -36,
    -1: -18,
     0:   0,
     1:  18,
     2:  36,
     3:  55,
     4:  75,
}


def _map_tone(fuji_value: int) -> int:
    """Map a Fujifilm highlight/shadow value to a Lightroom slider value."""
    return _TONE_MAP.get(fuji_value, fuji_value * _TONE_SCALE)


# ── Dynamic Range ───────────────────────────────────────────────────────────
# DR200/DR400 underexpose by 1/2 stops; compensate in Lightroom via Exposure.

def _dr_exposure_offset(dr: int | str) -> float:
    """
    Exposure offset to compensate for Fujifilm's Dynamic Range setting.

    DR200 → +1.0 stop, DR400 → +2.0 stops, DR100/Auto → 0.
    Formula: log2(DR / 100)
    """
    if isinstance(dr, str):  # "Auto"
        return 0.0
    if dr <= 100:
        return 0.0
    return math.log2(dr / 100)


# ── White Balance Shift ─────────────────────────────────────────────────────
# Fujifilm (R, B) grid is rotated ~45° relative to Lightroom (Temp, Tint).
#
#   ΔTemp ≈ (R - B) × K1      (positive = warmer)
#   ΔTint ≈ (R + B) × K2      (positive = more magenta)
#
# Scaling constants derived from empirical ACR testing.

_K1_TEMP = 120   # Kelvin per Fuji shift unit
_K2_TINT = 2     # Lightroom tint units per Fuji shift unit


def _wb_shift_to_lr(shift_r: int, shift_b: int) -> tuple[int, int]:
    """Convert Fujifilm (R, B) shifts to Lightroom (ΔTemp, ΔTint)."""
    delta_temp = round((shift_r - shift_b) * _K1_TEMP)
    delta_tint = round((shift_r + shift_b) * _K2_TINT)
    return delta_temp, delta_tint


# ── Preset white-balance temperatures ──────────────────────────────────────
_WB_PRESETS: dict[str, int] = {
    "Auto":          0,       # Lightroom uses "As Shot"; no override.
    "Daylight":      5500,
    "Shade":         7500,
    "Fluorescent1":  4000,
    "Fluorescent2":  4500,
    "Fluorescent3":  5000,
    "Incandescent":  2850,
    "Underwater":    6500,
    "Kelvin":        0,       # Will use numeric temperature from recipe.
}


# ── Saturation / Vibrance ──────────────────────────────────────────────────
# Fujifilm Color -4…+4 maps to a combination of Vibrance and Saturation.
# Vibrance is weighted ~60 %, Saturation ~40 %, scaled ×6.

_COLOR_VIB_SCALE = 6
_COLOR_SAT_SCALE = 4


# ── Clarity ─────────────────────────────────────────────────────────────────
# Fujifilm Clarity is significantly more aggressive; scale ×0.5 for Lightroom.

_CLARITY_SCALE = 10  # maps ±5 → ±50 in LR, then we scale by 0.5 → ±25
_CLARITY_DAMPING = 0.5


# ── Sharpness ──────────────────────────────────────────────────────────────
# Fujifilm -4…+4 → LR Sharpening Amount. Base of 40, ±8 per step.

_SHARP_BASE = 40
_SHARP_STEP = 8


# ── Noise Reduction ────────────────────────────────────────────────────────
# Fujifilm -4…+4 → LR Luminance NR. Base of 0, each step ≈ +8.

_NR_BASE = 0
_NR_STEP = 8


# ── Grain ───────────────────────────────────────────────────────────────────

_GRAIN_AMOUNT: dict[str, int] = {"Off": 0, "Weak": 25, "Strong": 50}
_GRAIN_SIZE: dict[str, int] = {"Small": 25, "Large": 60}
_GRAIN_FREQUENCY: dict[str, int] = {"Off": 0, "Weak": 40, "Strong": 70}


# ── Monochrome / Grayscale ─────────────────────────────────────────────────
# When LR can't apply Fuji camera-matching profiles (e.g. in LR CC or with
# non-Fuji files), we force grayscale conversion with appropriate mixer
# values to emulate the colour-filter behaviour.

_GRAYSCALE_MIX_DEFAULT = {
    "Red": 0, "Orange": 0, "Yellow": 0, "Green": 0,
    "Aqua": 0, "Blue": 0, "Purple": 0, "Magenta": 0,
}

_GRAYSCALE_MIX: dict[str, dict[str, int]] = {
    "Monochrome":      dict(_GRAYSCALE_MIX_DEFAULT),
    "Monochrome+Ye":   {**_GRAYSCALE_MIX_DEFAULT, "Yellow": 40, "Green": 20, "Blue": -30},
    "Monochrome+R":    {**_GRAYSCALE_MIX_DEFAULT, "Red": 50, "Orange": 30, "Green": -20, "Blue": -40},
    "Monochrome+G":    {**_GRAYSCALE_MIX_DEFAULT, "Green": 50, "Yellow": 20, "Red": -20, "Blue": -20},
    "Acros":           dict(_GRAYSCALE_MIX_DEFAULT),
    "Acros+Ye":        {**_GRAYSCALE_MIX_DEFAULT, "Yellow": 40, "Green": 20, "Blue": -30},
    "Acros+R":         {**_GRAYSCALE_MIX_DEFAULT, "Red": 50, "Orange": 30, "Green": -20, "Blue": -40},
    "Acros+G":         {**_GRAYSCALE_MIX_DEFAULT, "Green": 50, "Yellow": 20, "Red": -20, "Blue": -20},
    "Sepia":           dict(_GRAYSCALE_MIX_DEFAULT),
}

# Sepia toning via split toning.
_SEPIA_SHADOW_HUE = 47
_SEPIA_SHADOW_SAT = 40
_SEPIA_HIGHLIGHT_HUE = 40
_SEPIA_HIGHLIGHT_SAT = 25


# ── Color Chrome Effects (HSL) ─────────────────────────────────────────────

_CCE_LUMINANCE: dict[str, dict[str, int]] = {
    "Off":    {"Red": 0, "Orange": 0, "Yellow": 0},
    "Weak":   {"Red": -15, "Orange": -12, "Yellow": -10},
    "Strong": {"Red": -30, "Orange": -25, "Yellow": -20},
}

_CCFXB_LUMINANCE: dict[str, dict[str, int]] = {
    "Off":    {"Blue": 0, "Aqua": 0},
    "Weak":   {"Blue": -15, "Aqua": -10},
    "Strong": {"Blue": -35, "Aqua": -25},
}


# ── Sensor-generation adjustments ──────────────────────────────────────────

def _xtrans_v_blue_offset(sensor: str) -> int:
    """X-Trans V sensors render blues more deeply; compensate."""
    return 8 if sensor == "X-Trans V" else 0


# ── Public API ──────────────────────────────────────────────────────────────

def compute_develop_settings(recipe: dict[str, Any]) -> dict[str, Any]:
    """
    Transform a validated Fujifilm recipe dict into a flat mapping of
    Adobe Camera Raw CRS tag names to their computed values.
    """
    crs: dict[str, Any] = {}
    sensor = recipe.get("sensor_generation", "X-Trans IV")
    mono = is_monochrome(recipe["base_simulation"])

    # ── Dynamic Range / Exposure ────────────────────────────────────────
    dr = recipe.get("dynamic_range", 100)
    exposure_offset = _dr_exposure_offset(dr)
    if exposure_offset:
        crs["Exposure2012"] = round(exposure_offset, 2)

    # ── Tone Curve ──────────────────────────────────────────────────────
    tc = recipe.get("tone_curve", {})
    crs["Highlights2012"] = _map_tone(tc.get("highlights", 0))
    crs["Shadows2012"] = _map_tone(tc.get("shadows", 0))

    # ── White Balance ───────────────────────────────────────────────────
    wb = recipe.get("white_balance", {})
    mode = wb.get("mode", "Auto")
    shift_r = wb.get("shift_red", 0)
    shift_b = wb.get("shift_blue", 0)

    if mode == "Auto":
        crs["WhiteBalance"] = "As Shot"
    else:
        crs["WhiteBalance"] = "Custom"
        base_temp = wb.get("temperature", _WB_PRESETS.get(mode, 5500))
        delta_temp, delta_tint = _wb_shift_to_lr(shift_r, shift_b)
        crs["Temperature"] = base_temp + delta_temp
        crs["Tint"] = delta_tint

    # ── Saturation / Vibrance ──────────────────────────────────────────
    if not mono:
        color_val = recipe.get("color", 0)
        crs["Vibrance"] = color_val * _COLOR_VIB_SCALE
        crs["Saturation"] = color_val * _COLOR_SAT_SCALE
    else:
        crs["Vibrance"] = 0
        crs["Saturation"] = 0

    # ── Monochrome conversion ─────────────────────────────────────────
    sim = recipe["base_simulation"]
    if mono:
        crs["ConvertToGrayscale"] = "True"
        mix = _GRAYSCALE_MIX.get(sim, _GRAYSCALE_MIX_DEFAULT)
        for color, val in mix.items():
            crs[f"GrayMixer{color}"] = val
        # Sepia split toning.
        if sim == "Sepia":
            crs["SplitToningShadowHue"] = _SEPIA_SHADOW_HUE
            crs["SplitToningShadowSaturation"] = _SEPIA_SHADOW_SAT
            crs["SplitToningHighlightHue"] = _SEPIA_HIGHLIGHT_HUE
            crs["SplitToningHighlightSaturation"] = _SEPIA_HIGHLIGHT_SAT
            crs["SplitToningBalance"] = 0

    # ── Clarity ─────────────────────────────────────────────────────────
    clarity_raw = recipe.get("clarity", 0)
    crs["Clarity2012"] = round(clarity_raw * _CLARITY_SCALE * _CLARITY_DAMPING)

    # X-Trans III fallback: substitute Clarity with Contrast bump.
    if sensor == "X-Trans III" and clarity_raw != 0:
        crs["Clarity2012"] = 0
        crs["Contrast2012"] = clarity_raw * 5

    # ── Sharpness ──────────────────────────────────────────────────────
    sharpness_val = recipe.get("sharpness", 0)
    crs["Sharpness"] = max(0, _SHARP_BASE + sharpness_val * _SHARP_STEP)

    # ── Noise Reduction ────────────────────────────────────────────────
    nr_val = recipe.get("noise_reduction", 0)
    crs["LuminanceSmoothing"] = max(0, _NR_BASE + nr_val * _NR_STEP)

    # ── Grain ──────────────────────────────────────────────────────────
    grain = recipe.get("grain_effect", {})
    roughness = grain.get("roughness", "Off")
    size = grain.get("size", "Small")
    crs["GrainAmount"] = _GRAIN_AMOUNT.get(roughness, 0)
    crs["GrainSize"] = _GRAIN_SIZE.get(size, 25) if roughness != "Off" else 0
    crs["GrainFrequency"] = _GRAIN_FREQUENCY.get(roughness, 0)

    # ── Color Chrome Effect (HSL luminance adjustments) ────────────────
    if not mono:
        cce = recipe.get("color_chrome_effect", "Off")
        ccfxb = recipe.get("color_chrome_fx_blue", "Off")

        hsl_lum = {}
        for color, val in _CCE_LUMINANCE.get(cce, {}).items():
            hsl_lum[color] = val
        for color, val in _CCFXB_LUMINANCE.get(ccfxb, {}).items():
            hsl_lum[color] = val

        # Sensor V blue luminance compensation.
        blue_offset = _xtrans_v_blue_offset(sensor)
        if blue_offset and "Blue" in hsl_lum:
            hsl_lum["Blue"] = hsl_lum["Blue"] + blue_offset

        # Write HSL tags.
        for color in ("Red", "Orange", "Yellow", "Green", "Aqua",
                       "Blue", "Purple", "Magenta"):
            crs[f"HueAdjustment{color}"] = 0
            crs[f"SaturationAdjustment{color}"] = 0
            crs[f"LuminanceAdjustment{color}"] = hsl_lum.get(color, 0)

    return crs
