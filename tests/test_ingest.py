"""Tests for fuji2lr.ingest — YAML loading and JSON schema validation."""

import pytest
import tempfile
from pathlib import Path

from fuji2lr.ingest import load_recipes, validate_recipe


_VALID_YAML = """\
recipes:
  - preset_name: "Test Preset"
    base_simulation: "Provia"
    sensor_generation: "X-Trans IV"
    dynamic_range: 100
"""


def _write_yaml(tmp_path: Path, content: str) -> Path:
    p = tmp_path / "test.yaml"
    p.write_text(content, encoding="utf-8")
    return p


# ── Happy path ───────────────────────────────────────────────────────────

def test_valid_recipes_load(tmp_path):
    recipes = load_recipes(_write_yaml(tmp_path, _VALID_YAML))
    assert len(recipes) == 1
    assert recipes[0]["preset_name"] == "Test Preset"


# ── Missing preset_name ─────────────────────────────────────────────────

def test_missing_preset_name(tmp_path):
    yaml_content = """\
recipes:
  - base_simulation: "Provia"
"""
    with pytest.raises(ValueError, match="preset_name"):
        load_recipes(_write_yaml(tmp_path, yaml_content))


# ── Invalid base_simulation ─────────────────────────────────────────────

def test_invalid_simulation(tmp_path):
    yaml_content = """\
recipes:
  - preset_name: "Bad"
    base_simulation: "FakeMode"
"""
    with pytest.raises(ValueError):
        load_recipes(_write_yaml(tmp_path, yaml_content))


# ── Highlights out of range ─────────────────────────────────────────────

def test_highlights_out_of_range(tmp_path):
    yaml_content = """\
recipes:
  - preset_name: "Bad"
    base_simulation: "Provia"
    tone_curve:
      highlights: 5
"""
    with pytest.raises(ValueError):
        load_recipes(_write_yaml(tmp_path, yaml_content))


# ── Invalid dynamic_range ───────────────────────────────────────────────

def test_invalid_dynamic_range(tmp_path):
    yaml_content = """\
recipes:
  - preset_name: "Bad"
    base_simulation: "Provia"
    dynamic_range: 50
"""
    with pytest.raises(ValueError):
        load_recipes(_write_yaml(tmp_path, yaml_content))


# ── Missing recipes key ─────────────────────────────────────────────────

def test_missing_recipes_key(tmp_path):
    yaml_content = """\
presets:
  - preset_name: "Oops"
    base_simulation: "Provia"
"""
    with pytest.raises(ValueError, match="recipes"):
        load_recipes(_write_yaml(tmp_path, yaml_content))


# ── File not found ──────────────────────────────────────────────────────

def test_file_not_found():
    with pytest.raises(FileNotFoundError):
        load_recipes("/nonexistent/path/recipes.yaml")


# ── validate_recipe returns errors ──────────────────────────────────────

def test_validate_recipe_returns_errors():
    errors = validate_recipe({"base_simulation": "FakeMode"})
    assert len(errors) > 0


def test_validate_recipe_valid():
    errors = validate_recipe({
        "preset_name": "OK",
        "base_simulation": "Provia",
    })
    assert errors == []
