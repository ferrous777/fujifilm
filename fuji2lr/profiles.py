"""
Profile Resolver — maps Fujifilm simulation names to Adobe Camera Matching
profile identifiers used in the crs:CameraProfile XMP tag.
"""

# Canonical mapping: Fujifilm UI name → Adobe Camera Raw profile string.
# These profile names must match exactly what ACR / Lightroom recognises.
PROFILE_MAP: dict[str, str] = {
    "Provia":               "Camera PROVIA/Standard",
    "Velvia":               "Camera Velvia/Vivid",
    "Astia":                "Camera ASTIA/Soft",
    "Classic Chrome":       "Camera CLASSIC CHROME",
    "Classic Negative":     "Camera CLASSIC Neg",
    "Pro Neg. Hi":          "Camera PRO Neg. Hi",
    "Pro Neg. Std":         "Camera PRO Neg. Std",
    "Eterna":               "Camera ETERNA/Cinema",
    "Eterna Bleach Bypass": "Camera BLEACH BYPASS",
    "Acros":                "Camera ACROS",
    "Acros+Ye":             "Camera ACROS+Ye FILTER",
    "Acros+R":              "Camera ACROS+R FILTER",
    "Acros+G":              "Camera ACROS+G FILTER",
    "Monochrome":           "Camera MONOCHROME",
    "Monochrome+Ye":        "Camera MONOCHROME+Ye FILTER",
    "Monochrome+R":         "Camera MONOCHROME+R FILTER",
    "Monochrome+G":         "Camera MONOCHROME+G FILTER",
    "Reala Ace":            "Camera REALA ACE",
    "Nostalgic Negative":   "Camera NOSTALGIC Neg",
    "Sepia":                "Camera Sepia",
}

# Simulations that are monochrome (used to skip colour-only adjustments).
MONOCHROME_SIMULATIONS: set[str] = {
    "Acros", "Acros+Ye", "Acros+R", "Acros+G",
    "Monochrome", "Monochrome+Ye", "Monochrome+R", "Monochrome+G",
    "Sepia",
}

# Features unavailable on earlier sensor generations.
SENSOR_FEATURE_SUPPORT: dict[str, set[str]] = {
    "X-Trans III": {"base_simulation", "dynamic_range", "white_balance",
                    "tone_curve", "color", "sharpness", "noise_reduction",
                    "grain_effect"},
    "X-Trans IV":  {"base_simulation", "dynamic_range", "white_balance",
                    "tone_curve", "color", "sharpness", "noise_reduction",
                    "grain_effect", "clarity", "color_chrome_effect",
                    "color_chrome_fx_blue"},
    "X-Trans V":   {"base_simulation", "dynamic_range", "white_balance",
                    "tone_curve", "color", "sharpness", "noise_reduction",
                    "grain_effect", "clarity", "color_chrome_effect",
                    "color_chrome_fx_blue"},
}


def resolve_profile(simulation_name: str) -> str:
    """Return the Adobe Camera Raw profile string for a Fujifilm simulation."""
    profile = PROFILE_MAP.get(simulation_name)
    if profile is None:
        raise ValueError(
            f"Unknown simulation '{simulation_name}'. "
            f"Valid options: {', '.join(sorted(PROFILE_MAP))}"
        )
    return profile


def is_monochrome(simulation_name: str) -> bool:
    """Return True if the simulation is a monochrome/B&W variant."""
    return simulation_name in MONOCHROME_SIMULATIONS


def supported_features(sensor: str) -> set[str]:
    """Return the set of recipe features supported by *sensor*."""
    features = SENSOR_FEATURE_SUPPORT.get(sensor)
    if features is None:
        raise ValueError(
            f"Unknown sensor generation '{sensor}'. "
            f"Valid options: {', '.join(sorted(SENSOR_FEATURE_SUPPORT))}"
        )
    return features
