"""
fuji2lr CLI — Convert Fujifilm film simulation recipes to Lightroom XMP presets.

Usage
-----
Convert all recipes in a YAML file::

    python -m fuji2lr recipes/recipes.yaml -o output/

Convert a specific recipe by name::

    python -m fuji2lr recipes/recipes.yaml -o output/ --name "Kodachrome 64"

List available recipes without converting::

    python -m fuji2lr recipes/recipes.yaml --list
"""

from __future__ import annotations

import argparse
import re
import sys
import zipfile
from pathlib import Path

from fuji2lr import __version__
from fuji2lr.ingest import load_recipes
from fuji2lr.mapping import compute_develop_settings
from fuji2lr.profiles import resolve_profile
from fuji2lr.serializer import render_xmp, write_xmp


def _safe_filename(name: str) -> str:
    """Convert a preset name into a filesystem-safe filename."""
    return re.sub(r"[^\w\s\-]", "", name).strip().replace(" ", "_")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="fuji2lr",
        description="Convert Fujifilm film simulation recipes to Lightroom XMP presets.",
    )
    parser.add_argument(
        "recipe_file",
        type=Path,
        help="Path to a YAML file containing recipe definitions.",
    )
    parser.add_argument(
        "-o", "--output",
        type=Path,
        default=Path("output"),
        help="Output directory for generated .xmp files (default: ./output).",
    )
    parser.add_argument(
        "--name",
        type=str,
        default=None,
        help="Generate only the preset with this name.",
    )
    parser.add_argument(
        "--group",
        type=str,
        default="Fuji2LR",
        help="Lightroom preset group/folder name (default: Fuji2LR).",
    )
    parser.add_argument(
        "--list",
        action="store_true",
        dest="list_recipes",
        help="List available recipe names and exit.",
    )
    parser.add_argument(
        "-v", "--version",
        action="version",
        version=f"fuji2lr {__version__}",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    try:
        recipes = load_recipes(args.recipe_file)
    except (FileNotFoundError, ValueError) as exc:
        print(f"Error: {exc}", file=sys.stderr)
        return 1

    # ── List mode ───────────────────────────────────────────────────────
    if args.list_recipes:
        community = recipes[:5]
        baseline = recipes[5:]
        header = f"{'#':<4} {'Preset Name':<30} {'Base Simulation':<25} {'Sensor'}"
        separator = "-" * 80

        print(f"\nCommunity Recipes ({len(community)})")
        print(header)
        print(separator)
        for i, r in enumerate(community, 1):
            print(
                f"{i:<4} {r['preset_name']:<30} "
                f"{r['base_simulation']:<25} "
                f"{r.get('sensor_generation', 'X-Trans IV')}"
            )

        print(f"\nBaseline Simulations ({len(baseline)})")
        print(header)
        print(separator)
        for i, r in enumerate(baseline, len(community) + 1):
            print(
                f"{i:<4} {r['preset_name']:<30} "
                f"{r['base_simulation']:<25} "
                f"{r.get('sensor_generation', 'X-Trans IV')}"
            )
        return 0

    # ── Filter by name if requested ─────────────────────────────────────
    if args.name:
        recipes = [r for r in recipes if r["preset_name"] == args.name]
        if not recipes:
            print(f"Error: No recipe found with name '{args.name}'.", file=sys.stderr)
            return 1

    # ── Conversion pipeline ─────────────────────────────────────────────
    generated: list[Path] = []
    for recipe in recipes:
        name = recipe["preset_name"]
        sim = recipe["base_simulation"]

        try:
            profile = resolve_profile(sim)
        except ValueError as exc:
            print(f"Warning: {exc} — skipping '{name}'.", file=sys.stderr)
            continue

        crs = compute_develop_settings(recipe)

        group = recipe.get("group", args.group)

        xmp = render_xmp(
            preset_name=name,
            camera_profile=profile,
            crs=crs,
            group=group,
            version=__version__,
        )

        filename = f"{name}.xmp"
        out_path = write_xmp(xmp, args.output / filename)
        generated.append(out_path)
        print(f"  ✓ {name} → {out_path}")

    print(f"\nGenerated {len(generated)} preset(s) in {args.output.resolve()}")

    # ── Package into zip ───────────────────────────────────────────────
    zip_path = args.output / "Fuji2LR_Presets.zip"
    with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_DEFLATED) as zf:
        for xmp_path in generated:
            zf.write(xmp_path, xmp_path.name)
    print(f"  📦 {zip_path}")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
