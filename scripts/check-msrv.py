#!/usr/bin/env python3
"""Check declared MSRVs across the full lockfile graph, including Windows dependencies."""
import json
from pathlib import Path
import subprocess
import tomllib

root = Path(__file__).resolve().parent.parent
minimum = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["rust-version"]


def version(value):
    parts = tuple(map(int, value.split(".")))
    return parts + (0,) * (3 - len(parts))


data = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1"], cwd=root, text=True
))
for package in data["packages"]:
    required = package.get("rust_version")
    if required and version(required) > version(minimum):
        raise SystemExit(f"{package['name']} {package['version']} requires Rust {required}; workspace declares {minimum}")
print(f"Declared dependency MSRVs fit Rust {minimum} (all platforms).")
