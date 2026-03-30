"""
Ingestion & Validation — loads recipe configurations from YAML files and
validates them against the JSON schema before handing them to the mapping
engine.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import yaml
from jsonschema import Draft7Validator, ValidationError

_SCHEMA_PATH = Path(__file__).resolve().parent.parent / "schema" / "recipe_schema.json"

_validator: Draft7Validator | None = None


def _get_validator() -> Draft7Validator:
    """Lazily load and cache the JSON schema validator."""
    global _validator
    if _validator is None:
        with open(_SCHEMA_PATH, encoding="utf-8") as fh:
            schema = json.load(fh)
        Draft7Validator.check_schema(schema)
        _validator = Draft7Validator(schema)
    return _validator


def validate_recipe(recipe: dict[str, Any]) -> list[str]:
    """
    Validate a single recipe dict against the canonical schema.

    Returns a list of human-readable error strings (empty if valid).
    """
    validator = _get_validator()
    errors: list[str] = []
    for error in sorted(validator.iter_errors(recipe), key=lambda e: list(e.path)):
        path = ".".join(str(p) for p in error.absolute_path) or "(root)"
        errors.append(f"[{path}] {error.message}")
    return errors


def load_recipes(yaml_path: str | Path) -> list[dict[str, Any]]:
    """
    Load and validate all recipes from a YAML file.

    The file must contain a top-level ``recipes`` key whose value is a
    list of recipe objects.

    Raises
    ------
    FileNotFoundError
        If *yaml_path* does not exist.
    ValueError
        If any recipe fails schema validation.
    """
    yaml_path = Path(yaml_path)
    if not yaml_path.is_file():
        raise FileNotFoundError(f"Recipe file not found: {yaml_path}")

    with open(yaml_path, encoding="utf-8") as fh:
        data = yaml.safe_load(fh)

    if not isinstance(data, dict) or "recipes" not in data:
        raise ValueError(
            f"Recipe file must contain a top-level 'recipes' key: {yaml_path}"
        )

    recipes: list[dict[str, Any]] = data["recipes"]
    all_errors: list[str] = []

    for idx, recipe in enumerate(recipes):
        errors = validate_recipe(recipe)
        if errors:
            name = recipe.get("preset_name", f"<index {idx}>")
            for err in errors:
                all_errors.append(f"Recipe '{name}': {err}")

    if all_errors:
        raise ValueError(
            "Recipe validation failed:\n" + "\n".join(all_errors)
        )

    return recipes


def load_single_recipe(yaml_path: str | Path) -> dict[str, Any]:
    """
    Load a YAML file containing a single recipe (no top-level ``recipes`` key).

    Validates and returns the recipe dict.
    """
    yaml_path = Path(yaml_path)
    if not yaml_path.is_file():
        raise FileNotFoundError(f"Recipe file not found: {yaml_path}")

    with open(yaml_path, encoding="utf-8") as fh:
        recipe = yaml.safe_load(fh)

    if not isinstance(recipe, dict):
        raise ValueError(f"Expected a mapping, got {type(recipe).__name__}")

    errors = validate_recipe(recipe)
    if errors:
        raise ValueError(
            "Recipe validation failed:\n" + "\n".join(errors)
        )

    return recipe
