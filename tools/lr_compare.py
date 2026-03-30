"""
Lightroom API Comparison Tool — Automates the workflow of:

1. Uploading a test photo to Lightroom CC (cloud)
2. Applying XMP develop settings (our generated presets)
3. Downloading the rendered result
4. Comparing it against a reference Kodak film photo using image metrics
5. Producing a visual side-by-side report

Requirements:
  pip install requests pillow numpy

Setup:
  1. Create a project at https://developer.adobe.com/console
  2. Add the Lightroom API
  3. Generate OAuth 2.0 credentials
  4. Set these environment variables:
       LR_API_KEY       — Your Client ID (API Key)
       LR_ACCESS_TOKEN  — OAuth 2.0 Bearer token
  Or pass them directly via CLI flags.

Usage:
  # Full pipeline: upload, apply preset, compare
  python tools/lr_compare.py \\
    --photo test_photo.jpg \\
    --preset output/Kodachrome_64.xmp \\
    --reference reference_photos/kodachrome_64_sample.jpg \\
    --output reports/

  # Local-only comparison (no Lightroom API needed):
  python tools/lr_compare.py \\
    --local \\
    --result edited_photo.jpg \\
    --reference reference_photos/kodachrome_64_sample.jpg \\
    --output reports/

  # Batch: run all Kodak presets against their references
  python tools/lr_compare.py \\
    --batch \\
    --photo test_photo.jpg \\
    --preset-dir output/ \\
    --reference-dir reference_photos/ \\
    --output reports/
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
import uuid
from pathlib import Path
from typing import Any

# Optional imports — gracefully degrade if not installed
try:
    import numpy as np
    from PIL import Image

    _HAS_IMAGING = True
except ImportError:
    _HAS_IMAGING = False

try:
    import requests

    _HAS_REQUESTS = True
except ImportError:
    _HAS_REQUESTS = False


# ── Lightroom Cloud API Client ──────────────────────────────────────────────

LR_BASE = "https://lr.adobe.io"


class LightroomClient:
    """Thin wrapper around the Adobe Lightroom Cloud API."""

    def __init__(self, api_key: str, access_token: str) -> None:
        if not _HAS_REQUESTS:
            raise RuntimeError("Install 'requests': pip install requests")
        self.session = requests.Session()
        self.session.headers.update(
            {
                "X-API-Key": api_key,
                "Authorization": f"Bearer {access_token}",
            }
        )
        self._catalog_id: str | None = None

    @property
    def catalog_id(self) -> str:
        if self._catalog_id is None:
            resp = self.session.get(f"{LR_BASE}/v2/catalog")
            resp.raise_for_status()
            self._catalog_id = resp.json()["id"]
        return self._catalog_id

    def upload_photo(self, photo_path: Path) -> str:
        """Upload a photo and return the asset ID."""
        asset_id = uuid.uuid4().hex
        cat = self.catalog_id

        # Create the asset metadata
        payload = {
            "subtype": "image",
            "payload": {
                "importSource": {"fileName": photo_path.name},
            },
        }
        resp = self.session.put(
            f"{LR_BASE}/v2/catalogs/{cat}/assets/{asset_id}",
            json=payload,
        )
        resp.raise_for_status()

        # Upload the original file
        content_type = "image/jpeg"
        if photo_path.suffix.lower() in (".cr2", ".cr3", ".nef", ".raf", ".arw", ".dng"):
            content_type = "application/octet-stream"

        with open(photo_path, "rb") as f:
            data = f.read()

        resp = self.session.put(
            f"{LR_BASE}/v2/catalogs/{cat}/assets/{asset_id}/master",
            data=data,
            headers={
                "Content-Type": content_type,
                "Content-Length": str(len(data)),
            },
        )
        resp.raise_for_status()
        return asset_id

    def apply_xmp(self, asset_id: str, xmp_path: Path) -> None:
        """Apply XMP develop settings to an asset."""
        cat = self.catalog_id
        xmp_content = xmp_path.read_text(encoding="utf-8")

        resp = self.session.put(
            f"{LR_BASE}/v2/catalogs/{cat}/assets/{asset_id}/xmp/develop",
            data=xmp_content.encode("utf-8"),
            headers={"Content-Type": "application/rdf+xml"},
        )
        resp.raise_for_status()

    def generate_rendition(self, asset_id: str, rendition_type: str = "2560") -> None:
        """Request rendition generation (async)."""
        cat = self.catalog_id
        resp = self.session.post(
            f"{LR_BASE}/v2/catalogs/{cat}/assets/{asset_id}/renditions",
            headers={"X-Generate-Renditions": rendition_type},
        )
        resp.raise_for_status()

    def download_rendition(
        self, asset_id: str, output_path: Path, rendition_type: str = "2560",
        max_wait: int = 60,
    ) -> Path:
        """Download a rendition, waiting for it to be ready."""
        cat = self.catalog_id
        url = f"{LR_BASE}/v2/catalogs/{cat}/assets/{asset_id}/renditions/{rendition_type}"

        for _ in range(max_wait // 2):
            resp = self.session.get(url)
            if resp.status_code == 200:
                output_path.parent.mkdir(parents=True, exist_ok=True)
                output_path.write_bytes(resp.content)
                return output_path
            time.sleep(2)

        raise TimeoutError(
            f"Rendition not ready after {max_wait}s for asset {asset_id}"
        )


# ── Image Comparison Metrics ────────────────────────────────────────────────


def _load_image(path: Path, size: tuple[int, int] = (512, 512)) -> np.ndarray:
    """Load and resize an image to a standard size for comparison."""
    img = Image.open(path).convert("RGB").resize(size, Image.LANCZOS)
    return np.array(img, dtype=np.float64) / 255.0


def color_histogram_similarity(img_a: np.ndarray, img_b: np.ndarray, bins: int = 64) -> float:
    """
    Compare color histograms using intersection (higher = more similar).
    Returns 0.0–1.0 where 1.0 is identical distribution.
    """
    score = 0.0
    for ch in range(3):
        hist_a, _ = np.histogram(img_a[:, :, ch], bins=bins, range=(0.0, 1.0))
        hist_b, _ = np.histogram(img_b[:, :, ch], bins=bins, range=(0.0, 1.0))
        # Normalize
        hist_a = hist_a.astype(np.float64) / hist_a.sum()
        hist_b = hist_b.astype(np.float64) / hist_b.sum()
        # Intersection
        score += np.minimum(hist_a, hist_b).sum()
    return score / 3.0


def mean_color_distance(img_a: np.ndarray, img_b: np.ndarray) -> dict[str, float]:
    """
    Compare mean color values per channel.
    Returns per-channel and total Euclidean distance.
    """
    mean_a = img_a.mean(axis=(0, 1))
    mean_b = img_b.mean(axis=(0, 1))
    diff = mean_a - mean_b
    return {
        "red_diff": float(diff[0]),
        "green_diff": float(diff[1]),
        "blue_diff": float(diff[2]),
        "euclidean": float(np.sqrt((diff**2).sum())),
    }


def contrast_comparison(img_a: np.ndarray, img_b: np.ndarray) -> dict[str, float]:
    """Compare contrast (std deviation of luminance)."""
    # Convert to luminance
    weights = np.array([0.2126, 0.7152, 0.0722])
    lum_a = (img_a * weights).sum(axis=2)
    lum_b = (img_b * weights).sum(axis=2)
    return {
        "contrast_a": float(lum_a.std()),
        "contrast_b": float(lum_b.std()),
        "contrast_diff": float(lum_a.std() - lum_b.std()),
    }


def saturation_comparison(img_a: np.ndarray, img_b: np.ndarray) -> dict[str, float]:
    """Compare average saturation."""
    def _mean_sat(img: np.ndarray) -> float:
        max_c = img.max(axis=2)
        min_c = img.min(axis=2)
        chroma = max_c - min_c
        return float(chroma.mean())

    sat_a = _mean_sat(img_a)
    sat_b = _mean_sat(img_b)
    return {
        "saturation_a": sat_a,
        "saturation_b": sat_b,
        "saturation_diff": sat_a - sat_b,
    }


def compare_images(result_path: Path, reference_path: Path) -> dict[str, Any]:
    """Run all comparison metrics between a result and reference image."""
    if not _HAS_IMAGING:
        raise RuntimeError("Install imaging deps: pip install pillow numpy")

    result = _load_image(result_path)
    reference = _load_image(reference_path)

    return {
        "histogram_similarity": color_histogram_similarity(result, reference),
        "mean_color": mean_color_distance(result, reference),
        "contrast": contrast_comparison(result, reference),
        "saturation": saturation_comparison(result, reference),
    }


def generate_report(
    preset_name: str,
    metrics: dict[str, Any],
    result_path: Path | None = None,
    reference_path: Path | None = None,
    output_dir: Path | None = None,
) -> str:
    """Generate a human-readable comparison report."""
    lines = [
        f"╔══════════════════════════════════════════════════╗",
        f"║  Film Preset Comparison Report                   ║",
        f"╠══════════════════════════════════════════════════╣",
        f"║  Preset: {preset_name:<40}║",
        f"╠══════════════════════════════════════════════════╣",
        f"║                                                  ║",
        f"║  Histogram Similarity:  {metrics['histogram_similarity']:.3f}  (1.0 = identical) ║",
        f"║                                                  ║",
        f"║  Mean Color Distance:                            ║",
        f"║    Red:    {metrics['mean_color']['red_diff']:+.4f}                            ║",
        f"║    Green:  {metrics['mean_color']['green_diff']:+.4f}                            ║",
        f"║    Blue:   {metrics['mean_color']['blue_diff']:+.4f}                            ║",
        f"║    Total:  {metrics['mean_color']['euclidean']:.4f}                             ║",
        f"║                                                  ║",
        f"║  Contrast:                                       ║",
        f"║    Result:     {metrics['contrast']['contrast_a']:.4f}                          ║",
        f"║    Reference:  {metrics['contrast']['contrast_b']:.4f}                          ║",
        f"║    Diff:       {metrics['contrast']['contrast_diff']:+.4f}                          ║",
        f"║                                                  ║",
        f"║  Saturation:                                     ║",
        f"║    Result:     {metrics['saturation']['saturation_a']:.4f}                          ║",
        f"║    Reference:  {metrics['saturation']['saturation_b']:.4f}                          ║",
        f"║    Diff:       {metrics['saturation']['saturation_diff']:+.4f}                          ║",
        f"║                                                  ║",
        f"╚══════════════════════════════════════════════════╝",
    ]

    # Quality rating
    hist_sim = metrics["histogram_similarity"]
    if hist_sim > 0.85:
        rating = "EXCELLENT"
    elif hist_sim > 0.70:
        rating = "GOOD"
    elif hist_sim > 0.55:
        rating = "FAIR"
    else:
        rating = "POOR"
    lines.append(f"\n  Overall Rating: {rating}")

    # Tuning suggestions
    suggestions = []
    mc = metrics["mean_color"]
    if abs(mc["red_diff"]) > 0.05:
        direction = "warmer" if mc["red_diff"] > 0 else "cooler"
        suggestions.append(f"  - Image is too {direction} (red channel off by {mc['red_diff']:+.3f})")
    if abs(mc["blue_diff"]) > 0.05:
        direction = "blue" if mc["blue_diff"] > 0 else "yellow"
        suggestions.append(f"  - Image is too {direction} (blue channel off by {mc['blue_diff']:+.3f})")
    if abs(metrics["contrast"]["contrast_diff"]) > 0.02:
        direction = "contrasty" if metrics["contrast"]["contrast_diff"] > 0 else "flat"
        suggestions.append(f"  - Image is too {direction} (contrast diff: {metrics['contrast']['contrast_diff']:+.3f})")
    if abs(metrics["saturation"]["saturation_diff"]) > 0.03:
        direction = "saturated" if metrics["saturation"]["saturation_diff"] > 0 else "desaturated"
        suggestions.append(f"  - Image is too {direction} (saturation diff: {metrics['saturation']['saturation_diff']:+.3f})")

    if suggestions:
        lines.append("\n  Tuning Suggestions:")
        lines.extend(suggestions)
    else:
        lines.append("\n  No significant adjustments needed.")

    report = "\n".join(lines)

    if output_dir:
        output_dir.mkdir(parents=True, exist_ok=True)
        safe_name = preset_name.replace(" ", "_").replace("/", "_")
        report_path = output_dir / f"{safe_name}_report.txt"
        report_path.write_text(report, encoding="utf-8")

        # Save metrics as JSON for programmatic use
        json_path = output_dir / f"{safe_name}_metrics.json"
        json_path.write_text(json.dumps(metrics, indent=2), encoding="utf-8")

    return report


def create_side_by_side(
    result_path: Path, reference_path: Path, output_path: Path,
    label_result: str = "Our Preset", label_reference: str = "Reference Film",
) -> None:
    """Create a side-by-side comparison image."""
    if not _HAS_IMAGING:
        raise RuntimeError("Install: pip install pillow")

    result = Image.open(result_path).convert("RGB")
    reference = Image.open(reference_path).convert("RGB")

    # Resize to same height
    height = min(result.height, reference.height, 1080)
    r_ratio = height / result.height
    f_ratio = height / reference.height
    result = result.resize(
        (int(result.width * r_ratio), height), Image.LANCZOS
    )
    reference = reference.resize(
        (int(reference.width * f_ratio), height), Image.LANCZOS
    )

    # Create side-by-side with labels
    gap = 20
    label_h = 40
    total_w = result.width + reference.width + gap
    total_h = height + label_h
    canvas = Image.new("RGB", (total_w, total_h), (30, 30, 30))
    canvas.paste(result, (0, label_h))
    canvas.paste(reference, (result.width + gap, label_h))

    output_path.parent.mkdir(parents=True, exist_ok=True)
    canvas.save(output_path, quality=95)


# ── CLI ─────────────────────────────────────────────────────────────────────


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="lr_compare",
        description="Compare Lightroom presets against reference Kodak film photos.",
    )
    parser.add_argument("--photo", type=Path, help="Test photo to apply preset to")
    parser.add_argument("--preset", type=Path, help="XMP preset file to apply")
    parser.add_argument("--reference", type=Path, help="Reference film photo to compare against")
    parser.add_argument("--result", type=Path, help="Pre-edited result photo (for local mode)")
    parser.add_argument("--output", type=Path, default=Path("reports"), help="Output directory")
    parser.add_argument("--local", action="store_true", help="Local-only mode (no LR API)")
    parser.add_argument("--batch", action="store_true", help="Batch comparison mode")
    parser.add_argument("--preset-dir", type=Path, help="Directory of XMP presets (batch mode)")
    parser.add_argument("--reference-dir", type=Path, help="Directory of reference photos (batch mode)")
    parser.add_argument("--api-key", type=str, default=os.environ.get("LR_API_KEY"))
    parser.add_argument("--access-token", type=str, default=os.environ.get("LR_ACCESS_TOKEN"))
    return parser


def run_single_comparison(
    *,
    photo_path: Path | None = None,
    preset_path: Path | None = None,
    reference_path: Path,
    result_path: Path | None = None,
    output_dir: Path,
    client: LightroomClient | None = None,
) -> dict[str, Any]:
    """Run a single preset comparison, return metrics."""
    preset_name = preset_path.stem if preset_path else (result_path.stem if result_path else "Unknown")

    if result_path and result_path.is_file():
        # Direct comparison — result already exists
        pass
    elif client and photo_path and preset_path:
        # Full API pipeline
        print(f"  Uploading {photo_path.name}...")
        asset_id = client.upload_photo(photo_path)

        print(f"  Applying {preset_path.name}...")
        client.apply_xmp(asset_id, preset_path)

        print(f"  Generating rendition...")
        client.generate_rendition(asset_id)

        result_path = output_dir / f"{preset_name}_result.jpg"
        print(f"  Downloading rendition...")
        client.download_rendition(asset_id, result_path)
    else:
        raise ValueError(
            "Provide either --result (local) or --photo + --preset + API credentials"
        )

    print(f"  Comparing against {reference_path.name}...")
    metrics = compare_images(result_path, reference_path)

    report = generate_report(preset_name, metrics, result_path, reference_path, output_dir)
    print(report)

    # Side-by-side
    sbs_path = output_dir / f"{preset_name}_comparison.jpg"
    create_side_by_side(result_path, reference_path, sbs_path, label_result=preset_name)
    print(f"  Side-by-side saved to {sbs_path}")

    return metrics


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    client = None
    if not args.local and args.api_key and args.access_token:
        client = LightroomClient(args.api_key, args.access_token)

    if args.batch:
        if not args.preset_dir or not args.reference_dir:
            print("Batch mode requires --preset-dir and --reference-dir", file=sys.stderr)
            return 1

        results = {}
        for preset_file in sorted(args.preset_dir.glob("Kodak*.xmp")):
            preset_name = preset_file.stem
            # Look for matching reference (flexible naming)
            ref_candidates = list(args.reference_dir.glob(f"{preset_name}*"))
            if not ref_candidates:
                # Try with underscores / spaces normalized
                safe = preset_name.replace(" ", "_").replace("-", "_").lower()
                ref_candidates = [
                    f for f in args.reference_dir.iterdir()
                    if safe in f.stem.replace(" ", "_").replace("-", "_").lower()
                ]
            if not ref_candidates:
                print(f"  ⚠ No reference found for {preset_name}, skipping")
                continue

            ref_path = ref_candidates[0]
            print(f"\n{'='*60}")
            print(f"  Testing: {preset_name}")
            print(f"  Reference: {ref_path.name}")
            print(f"{'='*60}")

            try:
                metrics = run_single_comparison(
                    photo_path=args.photo,
                    preset_path=preset_file,
                    reference_path=ref_path,
                    output_dir=args.output / preset_name,
                    client=client,
                )
                results[preset_name] = metrics
            except Exception as exc:
                print(f"  ✗ Error: {exc}")
                results[preset_name] = {"error": str(exc)}

        # Summary
        print(f"\n{'='*60}")
        print("  BATCH SUMMARY")
        print(f"{'='*60}")
        for name, m in results.items():
            if "error" in m:
                print(f"  ✗ {name}: ERROR - {m['error']}")
            else:
                sim = m["histogram_similarity"]
                rating = "★★★" if sim > 0.85 else ("★★" if sim > 0.70 else "★")
                print(f"  {rating} {name}: similarity={sim:.3f}")

        summary_path = args.output / "batch_summary.json"
        summary_path.parent.mkdir(parents=True, exist_ok=True)
        summary_path.write_text(json.dumps(results, indent=2), encoding="utf-8")
        return 0

    # Single comparison
    if args.local:
        if not args.result or not args.reference:
            print("Local mode requires --result and --reference", file=sys.stderr)
            return 1
        run_single_comparison(
            result_path=args.result,
            reference_path=args.reference,
            output_dir=args.output,
        )
    else:
        if not args.photo or not args.preset or not args.reference:
            print("API mode requires --photo, --preset, and --reference", file=sys.stderr)
            return 1
        if not client:
            print(
                "API credentials required. Set LR_API_KEY and LR_ACCESS_TOKEN "
                "or use --api-key and --access-token",
                file=sys.stderr,
            )
            return 1
        run_single_comparison(
            photo_path=args.photo,
            preset_path=args.preset,
            reference_path=args.reference,
            output_dir=args.output,
            client=client,
        )

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
