#!/usr/bin/env python3
"""Check JavaScript dependency licences against the T1 allow-list.

Production packages (everything a built UI can load) must use a licence from
the card's allow-list. Development-only packages may additionally use the
recorded exceptions (BlueOak-1.0.0, MIT-0, CC-BY-4.0); a production package may
not. Python standard library only.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

# T1 "How to work" item 5, plus the compound forms npm publishes.
ALLOWED = {
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "CDLA-Permissive-2.0",
    "ISC",
    "MIT",
    "MPL-2.0",
    "Unlicense",
    "Unicode-3.0",
    "Zlib",
}

# Recorded dev-only exceptions. These never apply to a production package.
DEV_ONLY_EXCEPTIONS = {"BlueOak-1.0.0", "MIT-0", "CC-BY-4.0"}

TOKEN_RE = re.compile(r"[A-Za-z0-9.+-]+")
SPDX_OPERATORS = {"AND", "OR", "WITH"}


def licence_tokens(expression: str) -> list[str]:
    """Split a simple SPDX expression into licence identifiers."""
    return [token for token in TOKEN_RE.findall(expression) if token not in SPDX_OPERATORS]


def check(
    lock_path: Path,
) -> tuple[list[str], int, int, set[str]]:
    """Return (violations, production count, dev count, dev exceptions used)."""
    document = json.loads(lock_path.read_text(encoding="utf-8"))
    packages = document.get("packages", {})
    violations: list[str] = []
    production = 0
    development = 0
    exceptions_used: set[str] = set()

    for name, metadata in sorted(packages.items()):
        if not name.startswith("node_modules/"):
            continue
        if metadata.get("link") or metadata.get("extraneous"):
            continue
        is_dev = bool(metadata.get("dev"))
        if is_dev:
            development += 1
        else:
            production += 1
        expression = metadata.get("license")
        if not expression:
            violations.append(f"{name}: no licence field")
            continue
        for licence in licence_tokens(expression):
            if licence in ALLOWED:
                continue
            if is_dev and licence in DEV_ONLY_EXCEPTIONS:
                exceptions_used.add(licence)
                continue
            scope = "dev" if is_dev else "production"
            violations.append(f"{name}: {licence} is not allowed for {scope}")
    return violations, production, development, exceptions_used


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--lock",
        type=Path,
        default=Path("package-lock.json"),
        help="package-lock.json to check (default: ./package-lock.json)",
    )
    args = parser.parse_args(argv)
    try:
        violations, production, development, exceptions = check(args.lock)
    except (OSError, json.JSONDecodeError) as error:
        print(f"JS licence check failed: {error}", file=sys.stderr)
        return 1
    if violations:
        print(f"JS licence check failed: {len(violations)} violation(s)", file=sys.stderr)
        for violation in violations:
            print(f"  {violation}", file=sys.stderr)
        return 1
    used = ", ".join(sorted(exceptions)) if exceptions else "none"
    print(
        f"JS licence check passed: {production} production, {development} development "
        f"packages; dev-only exceptions used: {used}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
