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

fuji2lr is a single Rust command-line tool. With [Rust](https://rustup.rs) installed:

```bash
# Install the fuji2lr command from GitHub
cargo install --git https://github.com/ferrous777/fujifilm

# Or download a build for macOS or Linux from the Releases page
# https://github.com/ferrous777/fujifilm/releases

# Or build from a clone
git clone https://github.com/ferrous777/fujifilm
cd fujifilm
cargo build --release   # binary at target/release/fuji2lr
```

## Usage

### Convert all recipes in a file

```bash
fuji2lr recipes/recipes.yaml -o output/
```

### Convert a single recipe by name

```bash
fuji2lr recipes/recipes.yaml --name "Kodachrome 64" -o output/
```

### List available recipes

```bash
fuji2lr recipes/recipes.yaml --list
```

### Set the Lightroom preset group name

```bash
fuji2lr recipes/recipes.yaml -o output/ --group "My Film Looks"
```

A recipe's own `group` setting takes priority over `--group`.

### Full options

```
Usage: fuji2lr [OPTIONS] <RECIPE_FILE>

Arguments:
  <RECIPE_FILE>  Path to a YAML file containing recipe definitions

Options:
  -o, --output <OUTPUT>  Output directory for generated .xmp files [default: output]
      --name <NAME>      Generate only the preset with this name
      --group <GROUP>    Lightroom preset group/folder name [default: Fuji2LR]
      --list             List available recipe names and exit
  -v, --version          Show version and exit
  -h, --help             Print help
```

Every run also writes `Fuji2LR_Presets.zip` with all generated presets into the output directory.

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
| `Provia` | Camera PROVIA/Standard |
| `Velvia` | Camera Velvia/Vivid |
| `Astia` | Camera ASTIA/Soft |
| `Classic Chrome` | Camera CLASSIC CHROME |
| `Classic Negative` | Camera CLASSIC Neg |
| `Pro Neg. Hi` | Camera PRO Neg. Hi |
| `Pro Neg. Std` | Camera PRO Neg. Std |
| `Eterna` | Camera ETERNA/Cinema |
| `Eterna Bleach Bypass` | Camera BLEACH BYPASS |
| `Reala Ace` | Camera REALA ACE |
| `Nostalgic Negative` | Camera NOSTALGIC Neg |
| `Acros` | Camera ACROS |
| `Acros+Ye` / `Acros+R` / `Acros+G` | Camera ACROS+Ye/R/G FILTER |
| `Monochrome` | Camera MONOCHROME |
| `Monochrome+Ye` / `Monochrome+R` / `Monochrome+G` | Camera MONOCHROME+Ye/R/G FILTER |
| `Sepia` | Camera Sepia |

## Included recipes

`recipes/recipes.yaml` ships with 64 ready-to-use recipes: Kodachrome, Ektachrome, Portra, Ektar, Gold, UltraMax, ColorPlus, ProImage, Vision3, Tri-X, T-Max and Double-X emulations, a baseline preset for every Fujifilm film simulation, ten graded looks (see [Colour grades](#colour-grades)) and thirteen studio grades built from grading nodes (see [Studio grades](#studio-grades)). Run `fuji2lr recipes/recipes.yaml --list` to see them all.

## Importing into Lightroom

1. Generate your presets:
   ```bash
   fuji2lr recipes/recipes.yaml -o output/
   ```
2. Open Lightroom Classic → **Edit → Preferences → Presets**
3. Click **Show Lightroom Develop Presets**
4. Copy the generated `.xmp` files into `Settings/` (or any subfolder)
5. Restart Lightroom — presets appear under **Develop → Presets → Fuji2LR**

## Checking a preset against real film

`fuji2lr-compare` measures how close a preset gets to the film it imitates. Edit a test photo with the preset in Lightroom, export it, then compare the export with a reference photo shot on that film:

```bash
fuji2lr-compare --result exports/Kodachrome_64.jpg --reference film/Kodachrome_64.jpg

# Or a folder of exports against a folder of references, matched by file name
fuji2lr-compare --result-dir exports/ --reference-dir film/ --output reports/
```

It reports histogram similarity (1.0 is identical), the mean color difference per channel, contrast and saturation, an overall rating and tuning suggestions such as "Image is too warm". It also writes a `_metrics.json` file and a side-by-side image for each pair to `reports/`.

Both images are scaled to 512×512 before measuring, so compare scenes that match in content and framing. The same metrics and thresholds as the earlier Python tool are used. Its Lightroom cloud upload step is not ported; export from Lightroom instead.

## Previewing a recipe on a photo

`fuji2lr-preview` renders a photo with a recipe, without Lightroom:

```bash
fuji2lr-preview photo.jpg --recipes recipes/recipes.yaml --name "Kodachrome 64" -o preview.jpg
```

Use a JPEG or PNG, ideally shot in Provia/Standard, or a RAF (its embedded camera JPEG is
used). The film looks are fuji2lr's own approximations of each simulation, since Adobe's
Camera Matching profiles only exist inside Adobe's apps; give `--lut look.cube` to use a 3D
LUT instead. The preview shows a recipe's character, not a pixel match with Lightroom.
It never writes over the photo, and won't replace another file unless you add `--force`.

## Colour grades

A film simulation says which film is in the camera. A colour grade is what happens to the
finished picture afterwards: the print stock, the toning, the lab process. fuji2lr has ten
built in, each a real 3D LUT built from the moves a colourist uses: a tone curve with a toe and
a shoulder, hue-against-hue and hue-against-saturation bands, skin-tone protection, colour that
thins toward white and black, density (saturated colours get darker, as film dyes do), split
toning, and a contrast mismatch between the channels.

| Grade | What it is |
| --- | --- |
| Print Film | Cinema print stock in the 2383 manner: dense blacks, a soft shoulder, warm highlights over cool shadows |
| Print Film Cool | A cooler print stock: gentler contrast, green-cyan shadows, clean whites |
| Teal and Orange | Cool hues gather on teal, warm ones on orange, and skin stays skin |
| Bleach Bypass | Silver left in the print: hard contrast, thin colour, dense blacks |
| Faded Matte | Lifted blacks, soft whites, blue-green shadows under cream highlights |
| Cross Process | Slide film through negative chemistry: yellow-green highlights, blue shadows |
| Golden Hour | Amber highlights, warm shadows, quieter blues |
| Moonlight | Day for night: a darker middle, thin colour, blue throughout |
| Selenium | Black and white with cool purple shadows |
| Sepia Split | Black and white with brown shadows and cream highlights |

A recipe names its grade with the `lut` key, either one of the names above or a `.cube` file
beside the recipe file:

```yaml
  - preset_name: "Cinema Print"
    base_simulation: "Eterna"
    lut: "Print Film"
```

`recipes/recipes.yaml` ends with ten graded presets (the "Fuji2LR — Graded" group), one for
each grade. The grade goes on last, over the simulation and the recipe's other settings, in
`fuji2lr-preview` and the studio. A Lightroom preset can't carry a LUT, so `fuji2lr` writes a
graded recipe's preset without the grade and says so.

`fuji2lr-luts` writes the grades as 33-point `.cube` files (sRGB in, sRGB out) for any
program that reads them:

```bash
fuji2lr-luts --list
fuji2lr-luts -o luts/          # all ten
fuji2lr-luts -o luts/ --name "Teal and Orange" --size 65
```

The grades are fuji2lr's own, made from published descriptions of each look, not measured
from film or copied from another product.

## Grading nodes

A colour grade is one look for the whole picture. Grading nodes are the tools a colourist
builds a look with, and a recipe can carry a list of them under `grade`. Each node is one
idea: a **selection** (which pixels) and a **correction** (what happens to them). They run
in order on the rendered picture, each on what the one before it left, and the recipe's
`lut` goes on last, over them.

```yaml
  - preset_name: "Late Summer"
    base_simulation: "Classic Negative"
    grade:
      # A primary: no selection, so the whole picture.
      - name: "Print contrast"
        contrast: 0.15
        lum_vs_sat: [[0.6, 1.0], [1.0, 0.5]]     # colour thins toward white

      # Select all the yellows and draw them toward orange.
      - name: "Yellows toward orange"
        select:
          hue: { center: yellow, width: 50, soft: 20 }
        hue_shift: -15
        hue_squeeze: { toward: 80, amount: 0.4 }

      # Only the shadows, pushed toward teal.
      - name: "Teal shadows"
        select:
          luminance: { low: 0.0, high: 0.3, soft: 0.2 }
        lift: { hue: teal, amount: 0.03 }

      # A pool of light: mark the middle, then darken everything outside it.
      - name: "Middle"
        select:
          window: { shape: radial, size: [0.8, 0.9], soft: 0.6 }
      - name: "Edges"
        select: { outside: true }
        exposure: -0.6
```

**Selecting** (`select`). Every part given narrows the selection; with none, the node works
on the whole picture.

| Key | What it selects |
| --- | --- |
| `hue` | A range of hues: a hue (`yellow`, 40° wide), `[from, to]` going up the wheel, or `{ center, width, soft }` |
| `saturation` | `[low, high]` or `{ low, high, soft }`; 0 is grey, 1 the most vivid colours |
| `luminance` | The same, by level: 0 is black, 1 is white, as on the histogram |
| `from` | `photo` makes those three read the photo as it was, before the film simulation and the grade, so a key finds the same pixels whatever was done since (the blue sky of a black-and-white film, say). The default, `picture`, reads the picture as the node finds it |
| `window` | A soft-edged shape: `{ shape: radial, center, size, angle, soft }` (an ellipse) or `{ shape: linear, from, to }` (a gradient, full at `from`, gone by `to`). Places are `[across, down]` shares of the picture, `[0.5, 0.5]` the middle |
| `subject`, `background` | `true` selects what the photo is of, or everything else |
| `depth` | Distance from the camera: `near`, `middle`, `far`, or a range from 0 (nearest) to 1 |
| `outside` | `true` starts from everything the node before left out: mark a place with one node, treat the rest with the next |
| `invert` | `true` works on everything the selection leaves out |
| `clean` | `[black, white]`: strengths at or below the first become nothing, at or above the second full. Closes holes in a key |
| `feather` | Softens the selection's edge, as a share of the picture's longer side (0.005 is a light touch). Colourists soften every key; a key on a JPEG's blocky colour needs it |

`subject`, `background` and `depth` need to know the photo; see [Subject and
depth](#subject-and-depth). A node that selects by something not known for a photo is left
out, with a note.

A hue is a name (`red`, `orange`, `yellow`, `green`, `aqua`, `blue`, `purple`, `magenta`,
and `cyan`, `teal`, `skin`, `foliage`, `sky`) or an angle in degrees on the OkLCh wheel,
where red is 25, yellow 100, green 140, aqua 195 and blue 255.

**Correcting.** Everything is neutral unless set.

| Key | What it does |
| --- | --- |
| `exposure` | Stops of light. Added light rolls off into white instead of clipping |
| `printer_lights` | `[red, green, blue]` in the film lab's points: twelve to a stop |
| `temperature`, `tint` | Warmer or cooler, magenta or green, -100 to 100 |
| `flare` | Stray light: positive veils the blacks, negative deepens them without clipping |
| `offset`, `lift`, `gamma`, `gain` | The colour wheels: `{ hue, amount, level }`. Lift works on the shadows, gain on the highlights, gamma between, offset on everything |
| `contrast`, `pivot` | An S-curve of contrast (-1 to 1) about a level that stays put (0.45) |
| `tone_curve` | A custom curve of `[level, level]` points |
| `hue_shift` | Turns the selected hues, in degrees |
| `hue_squeeze` | `{ toward, amount }`: draws hues toward one hue (1 makes them all that hue), or apart (negative) |
| `saturation`, `vibrance` | A multiplier (0 is black and white); vibrance favours muted colours |
| `density` | Saturated colours get darker, as film dyes do |
| `hue_vs_hue`, `hue_vs_sat`, `hue_vs_lum` | Curves over the hues, as `[hue, value]` points: degrees of shift, a saturation multiplier, a lightness change |
| `lum_vs_sat`, `sat_vs_sat`, `sat_vs_lum` | Curves over level or saturation (0 to 1), as `[x, value]` points |
| `glow` | `{ amount, size, threshold }`: bright areas spread a soft light round them, as a diffusion filter does |
| `halation` | The same keys: film's red-orange halo round strong highlights |
| `blur` | Soft focus over the selection, as a share of the picture's longer side. On a `background` or a far `depth` it is a shallower depth of field; only what is selected is mixed in, so the subject's colour doesn't bleed into it |
| `mix` | How much of the node is kept, 0 to 1 |

A curve passes smoothly through every point it is given and holds flat beyond them, so to
change one range and leave the rest, fence it: `hue_vs_sat: [[yellow, 1], [green, 0.6],
[aqua, 1]]` mutes the greens only.

The tools are modelled on what a grading suite does (printer lights from the film lab, the
wheels from the telecine, keys and curves from DaVinci Resolve, Baselight and Lustre).
[docs/colour-grading.md](docs/colour-grading.md) is the research: which machines, what each
control does, and where colourists say to use it. Like a colour grade, nodes show in
`fuji2lr-preview` and the studio, and a Lightroom preset is written without them.

### Studio grades

`recipes/recipes.yaml` ends with thirteen presets built from nodes (the "Fuji2LR — Studio
Grades" group). Each is a short node tree of the kind a colourist builds, and each node is
named in the file for what it does, so they are also worked examples to copy from.

| Preset | What it does | Selects by |
| --- | --- | --- |
| Big Screen | Teal and orange done with keys: cool hues gathered on teal, warm on orange, the subject lifted off a cooler background | hue, tone, subject |
| Portrait Light | Skin drawn onto the skin-tone line, subject up, background down and cooler, a pool of light | skin key, subject, window |
| Fast Fifty | What is behind the subject and far away goes out of focus | subject, depth |
| Deep Field | The far distance cooler, paler and veiled; the near ground warmer and harder | depth |
| Autumn | Selects all the greens and gathers them on amber | hue |
| Emerald | Every green drawn to one deep emerald and printed down | hue |
| Polarised Sky | The blue of the sky deepened, with a gradient from the top | hue from the photo, window |
| Red Thread | Everything but strong red in black and white | hue and saturation, cleaned |
| Noir | Acros with the sky darkened and skin lifted by their colour in the photo, edges burned in | hue from the photo, window |
| Golden Halation | Timed warm with printer lights, red halation, then the Print Film grade | whole picture |
| Neon Night | Warm hues to magenta and cool to cyan, with skin marked first and kept out | hue, outside, tone |
| Moonrise | Day for night, the sky printed deeper, the subject left a little light | hue from the photo, tone, subject |
| Pastel Matte | A matte curve, mint greens, powder blues, lavender shadows | hue, tone |

Presets that select the subject or a depth need the scene models (below). Without them
those nodes are left out and the rest of the look still shows, and the same holds on a
photo with no subject.

## Subject and depth

Grading systems find a subject or a depth map for the colourist (Resolve's Magic Mask and
Depth Map). fuji2lr does the same with two small neural networks, so a node can say
`subject: true`, `background: true` or `depth: far`:

| What | Network | Size | Licence |
| --- | --- | --- | --- |
| The subject | U²-Net (`u2netp`), salient-object detection | 4.6 MB | Apache-2.0 |
| Depth | MiDaS v2.1 small, depth from a single picture | 67 MB | MIT |

They run on your machine, in plain Rust ([tract](https://github.com/sonos/tract)), behind
the `scene` feature. The models aren't part of fuji2lr: fetch them once, from their makers'
release pages, and each is checked against a known SHA-256 before it is used.

```bash
cargo install --git https://github.com/ferrous777/fujifilm --features scene
fuji2lr-scene fetch              # downloads both, about 71 MB (uses curl)
fuji2lr-scene list               # what is here, and where
```

With the models in, `fuji2lr-preview` and the studio look at each photo themselves (a second
or two per photo). The networks see a small copy of the photo, so their answer is coarse; it
is then fitted to the photo's own edges, and the subject's edge is drawn a little inside it
so that no bright outline is left when a background is darkened.

To see what they find, or to use your own masks:

```bash
fuji2lr-scene look photo.jpg -o planes/     # photo-subject.png and photo-depth.png
fuji2lr-preview photo.jpg --recipes recipes/recipes.yaml --name "…" -o out.jpg \
    --subject planes/photo-subject.png --depth planes/photo-depth.png
```

A subject mask is white on the subject; a depth map is white where things are near. Any
picture will do, so a mask painted by hand or a phone's portrait depth map works too, in any
build. Models are kept in fuji2lr's folder among your application data (`fuji2lr-scene list`
says where); set `FUJI2LR_MODELS` to keep them elsewhere.

A photo with no clear subject (a street, a landscape) has an empty subject mask, and nodes
that select its `subject` or `background` are left out: a look that sets a subject off from
its background has nothing to work with there, and shouldn't darken or blur the whole
picture as "background". Depth from one picture is a good guess, not a measurement; it is
best used with soft ranges.

## fuji2lr studio: adjust a recipe on your own photo

A window for building recipes by eye. Drop a photo on it, pick or tweak a recipe, and see the
result as you change it; drag across the photo to compare with the original. Drop a recipe
file to choose from its recipes, or a `.cube` LUT to use in place of the built-in look.
**Export Lightroom preset** writes the recipe on screen as an `.xmp` in a `Fuji2LR Presets`
folder beside the photo, never replacing a file. A LUT is for the preview only: a Lightroom
preset can't carry one, so the export uses the simulation's profile.

```bash
cargo install --git https://github.com/ferrous777/fujifilm --features studio --bin fuji2lr-studio
fuji2lr-studio recipes/recipes.yaml ~/Pictures/DSCF0001.JPG   # files to open are optional
```

The studio is built with the `scene` feature, so it finds each photo's subject and depth for
grading nodes that select by them. If the models aren't there yet, the controls say so under
the recipe's nodes and offer to fetch them.

A recipe's grading nodes are listed in the controls, in order. Untick a node to see the
picture without it; **Show** puts what the node selects on screen in place of the picture,
white where it works and black where it doesn't (a colourist's highlight view), and clicking
it again brings the picture back. Neither changes the recipe.

**Export photo** renders the photo itself (up to 6000 px on its long side) with the recipe,
its nodes and its colour grade, and writes it as a JPEG in a `Fuji2LR Photos` folder beside
the photo, named for the photo and the recipe, never replacing a file. This is how a look
that a Lightroom preset can't carry leaves the studio.

The preview uses the same renderer and looks as `fuji2lr-preview`, so the same caveats apply.
A histogram at the bottom left shows red, green, blue and luminance on a black ground. Drag
across it, or across the photo, to compare: left of the line is the original, right of it the
recipe (and the LUT, if one is loaded).

The right side holds what you can put on the photo with a click, two to a row, each with a small
preview of the open photo. **Film simulations** lists every one: clicking it changes the film
and keeps your other settings. **Colour grades** lists the ten built-in grades: clicking one
puts it on the recipe, and clicking it again takes it off. **Presets** lists the recipes of
the file you opened: clicking one loads the whole recipe. Untick **Previews** to see plain lists of names instead.

The command-line tools build with Rust 1.88; the `scene` feature needs Rust 1.91, as tract
requires, and the studio window Rust 1.95 or later, as egui requires.

## Building a test set from camera files

Fujifilm cameras record which film simulation they used, and every RAF carries a JPEG the
camera rendered with it. `fuji2lr-testset` sorts a folder of camera JPEGs and RAFs by
simulation, so camera output can be the reference for each look:

```bash
# How many references each simulation has
fuji2lr-testset ~/Pictures/Fuji

# Copy each camera JPEG (a RAF's embedded JPEG included) into testset/<Simulation>/
fuji2lr-testset ~/Pictures/Fuji --extract testset
```

Shoot FINE+RAW, or keep the RAFs: a few frames per simulation, of varied scenes, is enough.
A FINE+RAW pair counts once, as its full-size JPEG; frames with the same name from different
folders are kept apart (`shoot2_DSCF0001.jpg`). The output folder is skipped when scanning,
and files already in it are never replaced, so extract into a new folder each time. Folders
it writes are marked (`.fuji2lr-testset`) and skipped by later scans, whatever their name.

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
├── src/
│   ├── main.rs            # Command-line interface
│   ├── bin/fuji2lr-compare.rs  # Compare an edited photo with a reference film photo
│   ├── bin/fuji2lr-luts.rs     # List the colour grades or write them as .cube LUTs
│   ├── bin/fuji2lr-scene.rs    # Fetch the models; write a photo's subject mask and depth map
│   ├── grade.rs           # Colour grades and the LUTs baked from them
│   ├── tools/             # Grading nodes: qualifier, wheels, curves, and their recipe form
│   ├── compare.rs         # Image comparison metrics
│   ├── lib.rs             # Library entry point
│   ├── recipe.rs          # YAML loading and validation
│   ├── mapping.rs         # Fujifilm → Lightroom value mapping
│   ├── profiles.rs        # Simulation → Adobe profile names
│   └── xmp.rs             # XMP preset rendering and writing
├── tests/
│   ├── parity.rs          # Byte-for-byte check against the original Python output
│   ├── validation.rs      # Recipe validation
│   ├── cli.rs             # End-to-end command-line tests
│   └── fixtures/
├── schema/
│   └── recipe_schema.json # JSON Schema for editor validation of recipe files
├── docs/
│   └── colour-grading.md  # How films are graded, and what fuji2lr takes from it
├── recipes/
│   └── recipes.yaml       # Built-in recipes
├── examples/
│   └── custom_recipe.yaml # Fully annotated recipe template
├── output/                # Generated .xmp files and Fuji2LR_Presets.zip
└── Cargo.toml
```

## Development

```bash
cargo test                                 # all tests
cargo clippy --all-targets -- -D warnings  # lints
cargo fmt                                  # formatting
```

`tests/parity.rs` checks that every bundled recipe, plus the edge cases in `tests/fixtures/edge_cases.yaml`, renders exactly the XMP the original Python version produced (`tests/fixtures/python_output/`).
