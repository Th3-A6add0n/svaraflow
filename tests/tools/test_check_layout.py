"""Tests for tools/check_layout.py.

Each test builds a small temporary git repository, plants one violation and
runs the checker as a subprocess. Machine paths and key-like strings are
assembled at runtime so this file does not itself carry them.
"""

from __future__ import annotations

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

CHECKER = Path(__file__).resolve().parents[2] / "tools" / "check_layout.py"

CLEAN_LIB = "//! Demo crate.\n\npub fn demo() -> u8 {\n    0\n}\n"
WHITELIST_HEADER = """# Test hook whitelist

| File | Reason |
|---|---|
| _(none)_ | No hooks yet. |
"""


class CheckLayoutTests(unittest.TestCase):
    def setUp(self) -> None:
        self._temporary = tempfile.TemporaryDirectory()
        self.root = Path(self._temporary.name)
        self.git("init", "-q")
        self.write("README.md", "# Demo\n")
        self.write("crates/core-audio/src/lib.rs", CLEAN_LIB)
        self.write("tests/WHITELIST.md", WHITELIST_HEADER)
        self.git("add", "-A")

    def tearDown(self) -> None:
        self._temporary.cleanup()

    def git(self, *args: str) -> None:
        subprocess.run(
            ["git", "-C", str(self.root), *args],
            check=True,
            capture_output=True,
        )

    def write(self, relative: str, content: str | bytes) -> Path:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(content, bytes):
            path.write_bytes(content)
        else:
            path.write_text(content, encoding="utf-8")
        return path

    def run_checker(
        self, env: dict[str, str] | None = None
    ) -> subprocess.CompletedProcess[str]:
        environment = os.environ.copy()
        environment.pop("SVARA_FORBIDDEN_TERMS", None)
        if env:
            environment.update(env)
        return subprocess.run(
            [sys.executable, str(CHECKER), "--root", str(self.root)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            env=environment,
        )

    def test_clean_tree_passes(self) -> None:
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("layout check passed", result.stdout)

    def test_planted_test_folder_fails(self) -> None:
        self.write(
            "crates/core-audio/tests/smoke.rs",
            "#[test]\nfn it_works() {\n    assert_eq!(2 + 2, 4);\n}\n",
        )
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("test code", result.stderr)

    def test_unlisted_cfg_test_hook_fails(self) -> None:
        self.write(
            "crates/core-stt/src/lib.rs",
            "//! Demo.\n\n#[cfg(test)]\n"
            '#[path = "../../../tests/core-stt/guard.rs"]\n'
            "mod tests;\n",
        )
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("not listed", result.stderr)

    def test_whitelisted_cfg_test_hook_passes(self) -> None:
        self.write(
            "tests/WHITELIST.md",
            WHITELIST_HEADER.replace(
                "| _(none)_ | No hooks yet. |",
                "| `crates/core-stt/src/lib.rs` | private guard logic |",
            ),
        )
        self.write(
            "crates/core-stt/src/lib.rs",
            "//! Demo.\n\n#[cfg(test)]\n"
            '#[path = "../../../tests/core-stt/guard.rs"]\n'
            "mod tests;\n",
        )
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_planted_machine_path_fails(self) -> None:
        machine_path = "C" + ":" + "\\" + "Users" + "\\" + "alice" + "\\" + "project"
        self.write("NOTES.md", "# Notes\n" + machine_path + "\n")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("machine path", result.stderr)

    def test_planted_drive_path_fails(self) -> None:
        drive_path = "D" + ":" + "\\" + "project" + "\\" + "notes.txt"
        self.write("NOTES.md", "# Notes\n" + drive_path + "\n")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("drive or UNC path", result.stderr)

    def test_planted_unc_path_fails(self) -> None:
        unc = "\\\\" + "server" + "\\" + "share" + "\\" + "clip.txt"
        self.write("NOTES.md", "# Notes\n" + unc + "\n")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("drive or UNC path", result.stderr)

    def test_https_and_http_urls_pass(self) -> None:
        self.write(
            "NOTES.md",
            "https://example.com/a/b and http://127.0.0.1:1420/path\n",
        )
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_planted_posix_machine_path_fails(self) -> None:
        machine_path = "/home/" + "alice" + "/project"
        self.write("NOTES.md", "# Notes\n" + machine_path + "\n")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("machine path", result.stderr)

    def test_placeholder_machine_paths_pass(self) -> None:
        windows = "C:" + "\\Users\\" + "..." + "\\project"
        home = "/home/" + "<name>" + "/project"
        users = "/Users/" + "<name>" + "/project"
        self.write("NOTES.md", "\n".join((windows, home, users)) + "\n")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_planted_email_fails(self) -> None:
        email = "planted" + "." + "person" + "@" + "example" + "." + "invalid"
        self.write("CONTACT.md", "mail " + email + "\n")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("email address", result.stderr)
        self.assertNotIn(email, result.stderr)

    def test_planted_machine_marker_fails(self) -> None:
        marker = "One" + "Drive"
        mount = "/" + "mnt/" + "c/"
        self.write("NOTES.md", marker + " and " + mount + "project\n")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("machine path", result.stderr)

    def test_planted_forbidden_term_fails_without_echo(self) -> None:
        term = "planted" + "term"
        self.write("NOTES.md", "value " + term + "\n")
        self.git("add", "-A")
        result = self.run_checker(env={"SVARA_FORBIDDEN_TERMS": term})
        self.assertEqual(result.returncode, 1)
        self.assertIn("forbidden term", result.stderr)
        self.assertNotIn(term, result.stdout + result.stderr)

    def test_allowed_email_domains_pass(self) -> None:
        lines = [
            "a" + "@" + "users.noreply.github.com",
            "b" + "@" + "example.com",
            "c" + "@" + "example.org",
            "d" + "@" + "example.net",
        ]
        self.write("CONTACTS.md", "\n".join(lines) + "\n")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_lockfiles_are_skipped(self) -> None:
        email = "lock" + "@" + "example" + "." + "invalid"
        marker = "App" + "Data"
        self.write("Cargo.lock", "email " + email + "\n" + marker + "\n")
        self.write("package-lock.json", "email " + email + "\n")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_unset_forbidden_terms_skips_with_notice(self) -> None:
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("forbidden-term scan skipped", result.stdout)

    def test_planted_api_key_fails(self) -> None:
        key = "ghp_" + "a" * 36
        self.write("settings.txt", 'token = "' + key + '"\n')
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("API-key-like", result.stderr)
        self.assertNotIn(key, result.stderr)

    def test_forbidden_extension_fails(self) -> None:
        self.write("assets/clip.wav", b"RIFF")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("forbidden extension", result.stderr)

    def test_other_forbidden_extensions_fail(self) -> None:
        for extension in (
            ".flac",
            ".m4a",
            ".mp4",
            ".mov",
            ".aac",
            ".log",
            ".pem",
            ".key",
            ".p12",
            ".pfx",
            ".jks",
            ".tar",
            ".gz",
            ".rar",
        ):
            with self.subTest(extension=extension):
                self.write("assets/clip" + extension, b"data")
                self.git("add", "-A")
                result = self.run_checker()
                self.assertEqual(result.returncode, 1)
                self.assertIn("forbidden extension", result.stderr)
                self.git("rm", "--cached", "-q", "assets/clip" + extension)
                os.remove(self.root / "assets" / ("clip" + extension))

    def test_secret_shaped_file_names_fail(self) -> None:
        for relative in (".env", ".env.local", "app/.env.production", ".envrc", ".env-local"):
            with self.subTest(path=relative):
                self.write(relative, "TOKEN=value\n")
                self.git("add", "-A")
                result = self.run_checker()
                self.assertEqual(result.returncode, 1)
                self.assertIn("secret-shaped", result.stderr)
                self.git("rm", "--cached", "-q", relative)
                (self.root / relative).unlink()

    def test_planted_hugging_face_token_fails(self) -> None:
        token = "hf_" + "b" * 34
        self.write("settings.txt", 'token = "' + token + '"\n')
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("Hugging Face token", result.stderr)
        self.assertNotIn(token, result.stderr)

    def test_fixture_extension_passes(self) -> None:
        self.write("tests/fixtures/clip.wav", b"RIFF")
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_private_layout_paths_fail(self) -> None:
        paths = (
            "docs/PLAN/00_PRD.md",
            "research/notes.md",
            "bench/budgets.json",
            "bench-rs/Cargo.toml",
            "task-reports/T1-report.md",
            "AGENTS.md",
            "HANDOFF.md",
            "CONTEXT_PACK.md",
            "docs/CONTEXT/KIT-01_PROJECT.md",
            "dev/kept.rs",
            "svara-data/models/model.bin",
            "archive/old-git/config",
            "svaraflow - EXTRAS/notes.txt",
        )
        for relative in paths:
            with self.subTest(path=relative):
                self.write(relative, "x\n")
                self.git("add", "-A")
                result = self.run_checker()
                self.assertEqual(result.returncode, 1)
                self.assertIn("private-layout", result.stderr)
                self.git("rm", "--cached", "-q", relative)
                (self.root / relative).unlink()

    def test_oversized_file_fails(self) -> None:
        self.write("assets/big.txt", b"x" * (2 * 1024 * 1024 + 1))
        self.git("add", "-A")
        result = self.run_checker()
        self.assertEqual(result.returncode, 1)
        self.assertIn("2 MB", result.stderr)


if __name__ == "__main__":
    unittest.main()
