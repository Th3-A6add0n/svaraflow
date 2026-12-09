#!/usr/bin/env python3
"""Check the SvaraFlow repository layout rules on tracked files.

Rules enforced (04_REPO_LAYOUT section 3 and AGENTS.md):
  * shipping folders (crates/, app/, bridges/, assets/) hold no test code,
    unless a ``#[cfg(test)]`` hook is listed in ``tests/WHITELIST.md``;
  * the public tree contains no private-layout path (docs/, research/, bench/,
    bench-rs/, task-reports/, AGENTS.md, HANDOFF.md, CONTEXT_PACK.md, any
    ``KIT-*`` file, or any ``dev/`` folder);
  * tracked text files carry no machine path, API-key-like string, disallowed
    email address or forbidden term;
  * no tracked file exceeds 2 MB, and no forbidden model/audio/archive
    extension appears outside ``tests/fixtures``.

Only tracked files are checked, so build output and local data never matter.
Python standard library only.
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path, PurePosixPath

SHIPPING_DIRS = ("crates", "app", "bridges", "assets")
FORBIDDEN_EXTENSIONS = {
    ".bin",
    ".onnx",
    ".wav",
    ".mp3",
    ".ogg",
    ".flac",
    ".m4a",
    ".mp4",
    ".mov",
    ".aac",
    ".zip",
    ".7z",
    ".log",
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    ".jks",
    ".tar",
    ".gz",
    ".rar",
}
FORBIDDEN_NAMES = {".env"}
MAX_FILE_BYTES = 2 * 1024 * 1024
WHITELIST_REL = PurePosixPath("tests/WHITELIST.md")
PRIVATE_TOP_LEVEL = {
    "docs",
    "research",
    "bench",
    "bench-rs",
    "task-reports",
    "dev",
    "svara-data",
    "archive",
    "svaraflow - EXTRAS",
}
PRIVATE_TOP_FILES = {"AGENTS.md", "HANDOFF.md", "CONTEXT_PACK.md"}
PRIVATE_KIT_PREFIX = "KIT-"

TEST_FILENAME_RE = re.compile(r".*\.(?:test|spec)\.(?:ts|tsx|js|jsx|mjs|cjs)$", re.IGNORECASE)
RUST_TEST_ATTR_RE = re.compile(r"#\s*\[\s*test\s*\]")
RUST_CFG_TEST_RE = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")

# A real machine path has a concrete user segment. Placeholders such as
# "C:\Users\..." or "/home/<name>/" in documentation must not trip the check.
WINDOWS_MACHINE_PATH_RE = re.compile(
    r"(?i)(?<![A-Za-z0-9_])[A-Za-z]:[\\/]+Users[\\/]+([^\\/\s\"'`<>]+)"
)
POSIX_MACHINE_PATH_RE = re.compile(
    r"(?<![A-Za-z0-9_.-])/(?:home|Users)/([^/\s\"'`<>]+)"
)
# Any drive-rooted or UNC path. URLs are excluded because the scheme letter is
# preceded by another letter, and the UNC pattern excludes the `://` colon.
DRIVE_PATH_RE = re.compile(r"(?i)(?<![A-Za-z0-9+.-])[A-Za-z]:[\\/]")
UNC_PATH_RE = re.compile(r"(?<![A-Za-z0-9+.:])\\\\[A-Za-z0-9._-]+\\")

# Prefix-based signatures for common credentials. Plain prose that merely
# mentions "API key" must not match.
API_KEY_PATTERNS = (
    ("Anthropic key", re.compile(r"\bsk-ant-[A-Za-z0-9_-]{20,}\b")),
    ("OpenAI-style key", re.compile(r"\bsk-(?!ant-)[A-Za-z0-9_-]{20,}\b")),
    (
        "GitHub token",
        re.compile(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{36}\b"),
    ),
    ("GitHub fine-grained token", re.compile(r"\bgithub_pat_[A-Za-z0-9_]{20,}\b")),
    ("AWS access key", re.compile(r"\bAKIA[0-9A-Z]{16}\b")),
    ("Google API key", re.compile(r"\bAIza[0-9A-Za-z_-]{35}\b")),
    ("Slack token", re.compile(r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b")),
    ("Hugging Face token", re.compile(r"\bhf_[A-Za-z0-9]{30,}\b")),
    (
        "private key block",
        re.compile(r"-----BEGIN (?:RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----"),
    ),
)

# PII scan. These markers are assembled at runtime so this file does not
# itself contain the strings it looks for.
LOCKFILE_NAMES = {"Cargo.lock", "package-lock.json"}
ALLOWED_EMAIL_DOMAINS = {
    "users.noreply.github.com",
    "example.com",
    "example.org",
    "example.net",
}
EMAIL_RE = re.compile(
    r"(?<![A-Za-z0-9._%+-])([A-Za-z0-9._%+-]+)@"
    r"([A-Za-z0-9.-]+\.[A-Za-z]{2,})(?![A-Za-z0-9.-])"
)
MACHINE_MARKERS = (
    ("App" + "Data", False),
    ("One" + "Drive", False),
    (r"\\" + "Users" + r"\\", True),
    ("/" + "Users" + "/", True),
    ("/" + "home" + "/", True),
    ("/" + "mnt/" + "c/", False),
)
FORBIDDEN_TERMS_ENV = "SVARA_FORBIDDEN_TERMS"


def tracked_files(root: Path) -> list[str]:
    """Return repository-relative POSIX paths of tracked files."""
    try:
        result = subprocess.run(
            ["git", "-C", str(root), "ls-files", "-z"],
            check=True,
            capture_output=True,
        )
    except OSError as exc:
        raise SystemExit(f"check_layout: git is not available: {exc}") from exc
    except subprocess.CalledProcessError as exc:
        detail = exc.stderr.decode("utf-8", "replace").strip()
        raise SystemExit(f"check_layout: not a git repository: {detail}") from exc
    return sorted(os.fsdecode(item) for item in result.stdout.split(b"\0") if item)


def read_whitelist(root: Path) -> set[str]:
    """Read file paths listed in the hook whitelist table."""
    path = root / WHITELIST_REL
    if not path.is_file():
        return set()
    allowed: set[str] = set()
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if not line.lstrip().startswith("|"):
            continue
        cells = line.split("|")
        if len(cells) < 3:
            continue
        match = re.fullmatch(r"\s*`([^`]+)`\s*", cells[1])
        if match:
            allowed.add(PurePosixPath(match.group(1).replace("\\", "/")).as_posix())
    return allowed


def is_text_file(path: Path) -> bool:
    try:
        chunk = path.read_bytes()[:8192]
    except OSError:
        return False
    if b"\0" in chunk:
        return False
    try:
        chunk.decode("utf-8")
    except UnicodeDecodeError:
        return False
    return True


def is_placeholder_user(segment: str) -> bool:
    segment = segment.strip().rstrip(".,;:")
    if not segment:
        return True
    if set(segment) <= {".", "\u2026"}:
        return True
    return segment.startswith("<") or segment.startswith("$")


def find_machine_path(line: str) -> bool:
    for pattern in (WINDOWS_MACHINE_PATH_RE, POSIX_MACHINE_PATH_RE):
        for match in pattern.finditer(line):
            if not is_placeholder_user(match.group(1)):
                return True

    for marker, needs_user in MACHINE_MARKERS:
        for match in re.finditer(marker, line, re.IGNORECASE):
            if not needs_user:
                # A scope or environment token such as `$APPDATA` or
                # `%APPDATA%` is not a machine path.
                if match.start() > 0 and line[match.start() - 1] in "$%":
                    continue
                return True
            user = re.match(r"([^\\/\s\"'`<>]+)", line[match.end() :])
            if user and not is_placeholder_user(user.group(1)):
                return True
    return False


def find_drive_or_unc_path(line: str) -> bool:
    """Detect a drive-rooted or UNC path, allowing documented placeholders."""
    if "..." in line or "${" in line or "<" in line:
        return False
    return bool(DRIVE_PATH_RE.search(line) or UNC_PATH_RE.search(line))


def find_email(line: str) -> bool:
    for match in EMAIL_RE.finditer(line):
        if match.group(2).lower() not in ALLOWED_EMAIL_DOMAINS:
            return True
    return False


def parse_forbidden_terms(value: str | None) -> list[str]:
    if not value:
        return []
    return [term.strip() for term in value.split(",") if term.strip()]


def find_api_key(line: str) -> str | None:
    for label, pattern in API_KEY_PATTERNS:
        if pattern.search(line):
            return label
    return None


def relative(path: Path, root: Path) -> str:
    return path.relative_to(root).as_posix()


def check(
    root: Path, forbidden_terms: list[str] | None = None
) -> tuple[list[str], int]:
    """Return (violations, number of tracked files checked)."""
    files = tracked_files(root)
    whitelist = read_whitelist(root)
    terms = [term.casefold() for term in (forbidden_terms or [])]
    violations: list[str] = []

    for rel in files:
        path = root / rel
        rel_posix = PurePosixPath(rel)
        parts = rel_posix.parts

        if not path.is_file():
            continue

        if parts and parts[0] in PRIVATE_TOP_LEVEL:
            violations.append(f"{rel}: private-layout path in the public tree")
        if rel_posix.name in PRIVATE_TOP_FILES:
            violations.append(f"{rel}: private-layout file in the public tree")
        if rel_posix.name.startswith(PRIVATE_KIT_PREFIX):
            violations.append(f"{rel}: private-layout kit file in the public tree")

        if parts and parts[0] in SHIPPING_DIRS:
            if "tests" in parts[:-1]:
                violations.append(f"{rel}: test code: a tests/ folder inside a shipping folder")
            if TEST_FILENAME_RE.fullmatch(rel_posix.name):
                violations.append(f"{rel}: test code: test file name inside a shipping folder")

            if rel_posix.suffix.lower() == ".rs" and is_text_file(path):
                text = path.read_text(encoding="utf-8", errors="replace")
                if RUST_TEST_ATTR_RE.search(text):
                    violations.append(f"{rel}: test code: #[test] inside a shipping folder")
                if RUST_CFG_TEST_RE.search(text):
                    if rel not in whitelist:
                        violations.append(
                            f"{rel}: test code: #[cfg(test)] is not listed in "
                            f"{WHITELIST_REL}"
                        )
                    elif '#[path = "' not in text or "tests/" not in text:
                        violations.append(
                            f"{rel}: test code: a whitelisted hook must use "
                            '#[path = ".../tests/..."]'
                        )

        size = path.stat().st_size
        if size > MAX_FILE_BYTES:
            violations.append(
                f"{rel}: {size} bytes exceeds the 2 MB tracked-file limit"
            )

        extension = rel_posix.suffix.lower()
        if extension in FORBIDDEN_EXTENSIONS and not rel.startswith("tests/fixtures/"):
            violations.append(
                f"{rel}: forbidden extension {extension} outside tests/fixtures"
            )
        if (
            rel_posix.name in FORBIDDEN_NAMES
            or rel_posix.name.startswith(".env.")
        ) and not rel.startswith("tests/fixtures/"):
            violations.append(f"{rel}: secret-shaped file name in a tracked file")

        if not is_text_file(path) or rel_posix.name in LOCKFILE_NAMES:
            continue
        for lineno, line in enumerate(
            path.read_text(encoding="utf-8", errors="replace").splitlines(), start=1
        ):
            if find_machine_path(line):
                violations.append(f"{rel}:{lineno}: machine path in a tracked file")
            if find_drive_or_unc_path(line):
                violations.append(f"{rel}:{lineno}: drive or UNC path in a tracked file")
            key_label = find_api_key(line)
            if key_label is not None:
                violations.append(
                    f"{rel}:{lineno}: API-key-like string ({key_label}) in a tracked file"
                )
            if find_email(line):
                violations.append(f"{rel}:{lineno}: email address in a tracked file")
            folded = line.casefold()
            if any(term in folded for term in terms):
                # Never echo the term itself.
                violations.append(f"{rel}:{lineno}: forbidden term")

    return violations, len(files)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="repository root (default: the checkout containing this script)",
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()

    terms = parse_forbidden_terms(os.environ.get(FORBIDDEN_TERMS_ENV))
    if not terms:
        print(
            "forbidden-term scan skipped: "
            f"{FORBIDDEN_TERMS_ENV} is not set"
        )
    violations, count = check(root, terms)
    if violations:
        print(f"layout check failed: {len(violations)} violation(s)", file=sys.stderr)
        for violation in violations:
            print(f"  {violation}", file=sys.stderr)
        return 1

    print(f"layout check passed: {count} tracked files")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
