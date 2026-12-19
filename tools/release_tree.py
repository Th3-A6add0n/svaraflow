#!/usr/bin/env python3
"""Build from a clean release tree with private development files removed.

The copy excludes ``tests/``, ``tools/`` and ``.github/`` from the public repo
as well as generated folders (``.git``, ``target``, ``node_modules``, ``dist``,
``gen``). It then installs the UI, builds the UI, builds the Rust workspace and
builds the Tauri shell from the copy. On failure the temporary tree is kept
and its path is printed for inspection. Python standard library only.
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXCLUDED_TOP = {"tests", "tools", ".github"}
EXCLUDED_FILES = set()
EXCLUDED_DIRS = {
    ".git",
    ".venv",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    "dist",
    "gen",
    "node_modules",
    "target",
}


class BuildError(RuntimeError):
    """A release-tree build step failed."""


def copy_ignore(directory: str, names: list[str]) -> set[str]:
    current = Path(directory).resolve()
    ignored: set[str] = set()
    for name in names:
        if name in EXCLUDED_DIRS:
            ignored.add(name)
        elif current == ROOT and (name in EXCLUDED_TOP or name in EXCLUDED_FILES):
            ignored.add(name)
    return ignored


def run(command: list[str], cwd: Path, label: str) -> None:
    print(f"==> {label}: {' '.join(command)}", flush=True)
    result = subprocess.run(command, cwd=cwd)
    if result.returncode != 0:
        raise BuildError(f"{label} failed with exit code {result.returncode}")


def require_tool(name: str) -> str:
    path = shutil.which(name)
    if path is None:
        raise BuildError(f"{name} is not available on PATH")
    return path


def check_uxp_manifests(root: Path) -> None:
    """Refuse a release tree whose UXP manifests use development-only domains.

    The development UXP manifest keeps ``requiredPermissions.network.domains:
    "all"`` (marked in its comment key and README) because exact localhost
    forms failed on 26.5.2; shipping that value is a security defect. The
    restricted mechanism or recorded host constraint is T7.
    """
    bridges = root / "bridges"
    if not bridges.is_dir():
        return
    for manifest in sorted(bridges.rglob("manifest.json")):
        relative = manifest.relative_to(root).as_posix()
        try:
            document = json.loads(manifest.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            raise BuildError(f"cannot parse UXP manifest {relative}: {exc}") from exc
        if not isinstance(document, dict):
            raise BuildError(f"UXP manifest {relative} is not a JSON object")
        domains = (
            document.get("requiredPermissions", {})
            .get("network", {})
            .get("domains")
            if isinstance(document.get("requiredPermissions"), dict)
            and isinstance(document.get("requiredPermissions", {}).get("network"), dict)
            else None
        )
        values = [domains] if isinstance(domains, str) else domains if isinstance(domains, list) else []
        if any(str(value).strip().lower() == "all" for value in values):
            raise BuildError(
                f"UXP manifest {relative} contains development-only "
                'requiredPermissions.network.domains "all" (T7 restricted manifest required)'
            )


def build_release_tree(tree: Path) -> None:
    check_uxp_manifests(tree)
    npm = require_tool("npm")
    cargo = require_tool("cargo")

    run([npm, "ci", "--no-fund", "--no-audit"], tree, "install UI dependencies")
    run([npm, "run", "build"], tree, "build UI")
    run([cargo, "build", "--workspace"], tree, "build Rust workspace")
    run(
        [cargo, "build", "--manifest-path", "app/src-tauri/Cargo.toml"],
        tree,
        "build Tauri shell",
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--keep",
        action="store_true",
        help="keep the release tree after a successful build",
    )
    args = parser.parse_args(argv)

    temporary = Path(tempfile.mkdtemp(prefix="svaraflow-release-"))
    tree = temporary / "svaraflow"
    print(f"release tree: {tree}", flush=True)

    succeeded = False
    try:
        shutil.copytree(ROOT, tree, ignore=copy_ignore)
        build_release_tree(tree)
        succeeded = True
    except BuildError as exc:
        print(f"release tree build failed: {exc}", file=sys.stderr)
    except OSError as exc:
        print(f"release tree copy failed: {exc}", file=sys.stderr)

    if succeeded:
        print("release tree build passed")
        if args.keep:
            print(f"release tree kept: {tree}")
        else:
            shutil.rmtree(temporary, ignore_errors=True)
        return 0

    print(f"release tree kept for inspection: {tree}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
