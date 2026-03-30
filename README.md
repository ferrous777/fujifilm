# fuji2lr

Convert Fujifilm in-camera film simulation recipes into Adobe Lightroom XMP presets. Define your settings in a YAML file and get import-ready `.xmp` files in seconds.

## What it does

Fujifilm cameras let you dial in a "recipe" — a combination of film simulation, tone curve, grain, color chrome, and other settings — to bake a specific look into JPEG output. **fuji2lr** translates those same settings into Lightroom develop parameters, so you can apply the identical look to your RAW files non-destructively.

The conversion handles:
- All 19 Fujifilm film simulations (including Reala Ace, Nostalgic Negative, Eterna Bleach Bypass)
- Monochrome simulations with color filter variants (Yellow, Red, Green)
- Dynamic Range compensation (DR200/DR400 → Exposure offset)
- White balance with Red/Blue shift grid → Lightroom Temperature/Tint
- Tone curve (Highlights/Shadows), Clarity, Sharpness, Noise Reduction
- Film grain (Roughness × Size → LR Amount/Size/Frequency)
- Color Chrome Effect and Color Chrome FX Blue → HSL luminance adjustments
- X-Trans III/IV/V sensor generation differences

## Installation

```bash
# Create and activate a virtual environment
python -m venv .venv
source .venv/bin/activate   # Windows: .venv\Scripts\activate

# Install dependencies
pip install -r requirements.txt

# (Optional) Install as a CLI command
pip install -e .
```

After `pip install -e .` the `fuji2lr` command is available globally in your venv. Without it, use `python -m fuji2lr` instead.

## Usage

### Convert all recipes in a file

```bash
python -m fuji2lr recipes/recipes.yaml -o output/
```

### Convert a single recipe by name

```bash
python -m fuji2lr recipes/recipes.yaml --name "Kodachrome 64" -o output/
```

### List available recipes

```bash
python -m fuji2lr recipes/recipes.yaml --list
```

### Set the Lightroom preset group name

```bash
python -m fuji2lr recipes/recipes.yaml -o output/ --group "My Film Looks"
```

### Full options

```
usage: fuji2lr [-h] [-o OUTPUT] [--name NAME] [--group GROUP] [--list] [-v]
               recipe_file

positional arguments:
  recipe_file     Path to a YAML file containing recipe definitions.

options:
  -o, --output    Output directory for .xmp files (default: ./output)
  --name          Generate only the preset with this name
  --group         Lightroom preset group/folder name (default: Fuji2LR)
  --list          List available recipe names and exit
  -v, --version   Show version and exit
```

## Recipe YAML format

Recipes live in a YAML file under a top-level `recipes` key. Only `preset_name` and `base_simulation` are required — everything else has a sensible default.

```yaml
recipes:
  - preset_name: "My Recipe"
    base_simulation: "Classic Chrome"
    sensor_generation: "X-Trans IV"   # X-Trans III | X-Trans IV | X-Trans V
    dynamic_range: 200                # 100 | 200 | 400 | "Auto"
    white_balance:
      mode: "Daylight"                # Auto | Daylight | Shade | Incandescent |
                                      # Fluorescent1/2/3 | Underwater | Kelvin
      shift_red: 2                    # -9 … +9
      shift_blue: -5                  # -9 … +9
    tone_curve:
      highlights: 0                   # -2 … +4
      shadows: 1                      # -2 … +4
    color: 2                          # -4 … +4
    sharpness: 0                      # -4 … +4
    noise_reduction: -2               # -4 … +4
    clarity: 1                        # -5 … +5  (X-Trans IV+ only)
    grain_effect:
      roughness: "Weak"               # Off | Weak | Strong
      size: "Small"                   # Small | Large
    color_chrome_effect: "Strong"     # Off | Weak | Strong
    color_chrome_fx_blue: "Off"       # Off | Weak | Strong
```

See `examples/custom_recipe.yaml` for a fully annotated template.

### Available film simulations

| Name | Adobe Profile |
|---|---|
| `Provia` | Camera PROVIA/STANDARD |
| `Velvia` | Camera Velvia/VIVID |
| `Astia` | Camera ASTIA/SOFT |
| `Classic Chrome` | Camera CLASSIC CHROME |
| `Classic Negative` | Camera CLASSIC Neg. |
| `Pro Neg. Hi` | Camera PRO Neg. Hi |
| `Pro Neg. Std` | Camera PRO Neg. Std |
| `Eterna` | Camera ETERNA/CINEMA |
| `Eterna Bleach Bypass` | Camera ETERNA BLEACH BYPASS |
| `Reala Ace` | Camera REALA ACE |
| `Nostalgic Negative` | Camera NOSTALGIC Neg. |
| `Acros` | Camera ACROS |
| `Acros+Ye` / `Acros+R` / `Acros+G` | Camera ACROS+Ye/R/G FILTER |
| `Monochrome` | Camera MONOCHROME |
| `Monochrome+Ye` / `Monochrome+R` / `Monochrome+G` | Camera MONOCHROME+Ye/R/G FILTER |

## Included recipes

`recipes/recipes.yaml` ships with 13 ready-to-use recipes:

| Recipe | Base | Sensor |
|---|---|---|
| Kodachrome 64 | Classic Chrome | X-Trans IV |
| Kodak Portra 400 | Classic Chrome | X-Trans IV |
| Kodachrome II | Classic Chrome | X-Trans IV |
| Kodak Gold v2 | Classic Chrome | X-Trans IV |
| Classic Negative Street | Classic Negative | X-Trans IV |
| Velvia Landscape | Velvia | X-Trans IV |
| Astia Portrait | Astia | X-Trans IV |
| Eterna Cinematic | Eterna | X-Trans IV |
| Eterna Bleach Bypass Grit | Eterna Bleach Bypass | X-Trans IV |
| Acros Street Mono | Acros | X-Trans IV |
| Acros Red Dramatic | Acros+R | X-Trans IV |
| Nostalgic Negative Warm | Nostalgic Negative | X-Trans V |
| Reala Ace Clean | Reala Ace | X-Trans V |

## Importing into Lightroom

1. Generate your presets:
   ```bash
   python -m fuji2lr recipes/recipes.yaml -o output/
   ```
2. Open Lightroom Classic → **Edit → Preferences → Presets**
3. Click **Show Lightroom Develop Presets**
4. Copy the generated `.xmp` files into `Settings/` (or any subfolder)
5. Restart Lightroom — presets appear under **Develop → Presets → Fuji2LR**

## Parameter mapping reference

### Dynamic Range → Exposure

| Fujifilm DR | Lightroom Exposure |
|---|---|
| DR100 | 0.0 |
| DR200 | +1.0 |
| DR400 | +2.0 |

DR200/DR400 underexpose by 1–2 stops at capture to preserve highlights; the exposure offset compensates in post.

### Tone Curve

| Fujifilm | Lightroom |
|---|---|
| +4 | +75 |
| +2 | +36 |
| +1 | +18 |
| 0 | 0 |
| -1 | -18 |
| -2 | -36 |

### White Balance shift

The Fujifilm R/B shift grid is rotated ~45° relative to Lightroom's Temperature/Tint axes:

```
ΔTemp = (shift_red - shift_blue) × 120 K
ΔTint = (shift_red + shift_blue) × 2
```

### Color Chrome Effect → HSL

| CCE | Red Lum | Orange Lum | Yellow Lum |
|---|---|---|---|
| Off | 0 | 0 | 0 |
| Weak | -15 | -12 | -10 |
| Strong | -30 | -25 | -20 |

| CCFXB | Blue Lum | Aqua Lum |
|---|---|---|
| Off | 0 | 0 |
| Weak | -15 | -10 |
| Strong | -35 | -25 |

## Project structure

```
fujifilm/
├── fuji2lr/
│   ├── __init__.py        # Package version
│   ├── __main__.py        # CLI entry point (argparse)
│   ├── ingest.py          # YAML loading + JSON schema validation
│   ├── mapping.py         # Fujifilm → Lightroom value mapping engine
│   ├── profiles.py        # Simulation → Adobe profile name resolver
│   └── serializer.py      # Jinja2 XMP template renderer + file writer
├── schema/
│   └── recipe_schema.json # JSON Schema for recipe validation
├── recipes/
│   └── recipes.yaml       # Built-in community recipes
├── examples/
│   └── custom_recipe.yaml # Fully annotated recipe template
├── output/                # Generated .xmp files (git-ignored)
├── requirements.txt
└── pyproject.toml
```
