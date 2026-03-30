"""Integration tests for the fuji2lr CLI."""

import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

_RECIPES = Path(__file__).resolve().parent.parent / "recipes" / "recipes.yaml"
_PYTHON = sys.executable


def _run(*args: str, expect_ok: bool = True) -> subprocess.CompletedProcess:
    result = subprocess.run(
        [_PYTHON, "-m", "fuji2lr", *args],
        capture_output=True,
        text=True,
    )
    if expect_ok:
        assert result.returncode == 0, f"stderr: {result.stderr}"
    return result


# ── --list ───────────────────────────────────────────────────────────────

def test_list_exits_zero():
    result = _run(str(_RECIPES), "--list")
    assert result.returncode == 0


def test_list_contains_recipe_name():
    result = _run(str(_RECIPES), "--list")
    assert "Kodachrome 64" in result.stdout


def test_list_has_section_headers():
    result = _run(str(_RECIPES), "--list")
    assert "Community" in result.stdout
    assert "Baseline" in result.stdout or "Simulation" in result.stdout


# ── Generate single recipe ──────────────────────────────────────────────

def test_generate_single_recipe():
    with tempfile.TemporaryDirectory() as tmpdir:
        _run(str(_RECIPES), "--name", "Kodachrome 64", "-o", tmpdir)
        files = list(Path(tmpdir).glob("*.xmp"))
        assert len(files) == 1
        assert "Kodachrome" in files[0].name


# ── Unknown name ────────────────────────────────────────────────────────

def test_unknown_name_exits_nonzero():
    with tempfile.TemporaryDirectory() as tmpdir:
        result = _run(
            str(_RECIPES), "--name", "NonexistentPreset", "-o", tmpdir,
            expect_ok=False,
        )
        assert result.returncode == 1


# ── Generate all recipes ────────────────────────────────────────────────

def test_generate_all_recipes():
    with tempfile.TemporaryDirectory() as tmpdir:
        _run(str(_RECIPES), "-o", tmpdir)
        files = list(Path(tmpdir).glob("*.xmp"))
        # 5 community + 18 baseline (including Sepia) = 23
        assert len(files) >= 20


# ── All XMP files are valid XML ─────────────────────────────────────────

def test_all_xmp_are_valid_xml():
    with tempfile.TemporaryDirectory() as tmpdir:
        _run(str(_RECIPES), "-o", tmpdir)
        for xmp_file in Path(tmpdir).glob("*.xmp"):
            ET.parse(xmp_file)  # raises if not well-formed
