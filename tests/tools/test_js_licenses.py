"""Tests for tools/check_js_licenses.py."""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

TOOL = Path(__file__).resolve().parents[2] / "tools" / "check_js_licenses.py"


class CheckJsLicencesTests(unittest.TestCase):
    def setUp(self) -> None:
        self._temporary = tempfile.TemporaryDirectory()
        self.root = Path(self._temporary.name)
        self.lock = self.root / "package-lock.json"

    def tearDown(self) -> None:
        self._temporary.cleanup()

    def write_lock(self, packages: dict) -> None:
        self.lock.write_text(
            json.dumps({"lockfileVersion": 3, "packages": packages}),
            encoding="utf-8",
        )

    def run_tool(self) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(TOOL), "--lock", str(self.lock)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )

    def test_allowed_production_package_passes(self) -> None:
        self.write_lock(
            {
                "": {"name": "demo"},
                "node_modules/react": {"version": "1.0.0", "license": "MIT"},
                "node_modules/ts": {"version": "1.0.0", "license": "Apache-2.0 OR MIT"},
            }
        )
        result = self.run_tool()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("2 production", result.stdout)

    def test_disallowed_production_licence_fails(self) -> None:
        self.write_lock(
            {"node_modules/bad": {"version": "1.0.0", "license": "GPL-3.0-only"}}
        )
        result = self.run_tool()
        self.assertEqual(result.returncode, 1)
        self.assertIn("GPL-3.0-only", result.stderr)
        self.assertIn("production", result.stderr)

    def test_dev_only_exception_passes_and_is_recorded(self) -> None:
        self.write_lock(
            {
                "node_modules/blue": {
                    "version": "1.0.0",
                    "dev": True,
                    "license": "BlueOak-1.0.0",
                }
            }
        )
        result = self.run_tool()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("BlueOak-1.0.0", result.stdout)

    def test_dev_exception_is_not_allowed_in_production(self) -> None:
        self.write_lock(
            {"node_modules/blue": {"version": "1.0.0", "license": "BlueOak-1.0.0"}}
        )
        result = self.run_tool()
        self.assertEqual(result.returncode, 1)
        self.assertIn("production", result.stderr)

    def test_missing_licence_fails(self) -> None:
        self.write_lock({"node_modules/unknown": {"version": "1.0.0"}})
        result = self.run_tool()
        self.assertEqual(result.returncode, 1)
        self.assertIn("no licence field", result.stderr)

    def test_workspace_link_is_skipped(self) -> None:
        self.write_lock(
            {
                "node_modules/@demo/ui": {"resolved": "app/ui", "link": True},
                "node_modules/react": {"version": "1.0.0", "license": "MIT"},
            }
        )
        result = self.run_tool()
        self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
