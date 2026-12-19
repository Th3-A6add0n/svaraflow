"""Tests for tools/release_tree.py's UXP manifest release gate."""

from __future__ import annotations

import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "tools" / "release_tree.py"


def load_module():
    spec = importlib.util.spec_from_file_location("release_tree_gate", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    spec.loader.exec_module(module)
    return module


class ReleaseTreeGateTests(unittest.TestCase):
    def setUp(self) -> None:
        self._temporary = tempfile.TemporaryDirectory()
        self.root = Path(self._temporary.name)
        self.module = load_module()

    def tearDown(self) -> None:
        self._temporary.cleanup()

    def write_manifest(self, relative: str, document: dict) -> None:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(document), encoding="utf-8")

    @staticmethod
    def manifest(domains) -> dict:
        return {
            "manifestVersion": 5,
            "id": "com.svaraflow.bridge.uxp",
            "name": "SvaraFlow Bridge",
            "version": "0.1.0",
            "requiredPermissions": {
                "localFileSystem": "fullAccess",
                "network": {"domains": domains},
            },
        }

    def test_domains_all_string_is_refused(self) -> None:
        self.write_manifest("bridges/premiere-uxp/manifest.json", self.manifest("all"))
        with self.assertRaises(self.module.BuildError) as raised:
            self.module.check_uxp_manifests(self.root)
        self.assertIn("domains", str(raised.exception))
        self.assertIn("T7", str(raised.exception))

    def test_domains_all_in_list_is_refused(self) -> None:
        self.write_manifest(
            "bridges/premiere-uxp/manifest.json", self.manifest(["ws://127.0.0.1", "all"])
        )
        with self.assertRaises(self.module.BuildError):
            self.module.check_uxp_manifests(self.root)

    def test_any_manifest_under_bridges_is_checked(self) -> None:
        self.write_manifest("bridges/other/plugin/manifest.json", self.manifest("ALL"))
        with self.assertRaises(self.module.BuildError):
            self.module.check_uxp_manifests(self.root)

    def test_restricted_or_absent_permissions_pass(self) -> None:
        self.write_manifest(
            "bridges/premiere-uxp/manifest.json", self.manifest(["ws://127.0.0.1:41731"])
        )
        self.module.check_uxp_manifests(self.root)  # does not raise
        (self.root / "bridges/premiere-uxp/manifest.json").unlink()
        self.write_manifest(
            "bridges/premiere-uxp/manifest.json", {"manifestVersion": 5, "id": "x"}
        )
        self.module.check_uxp_manifests(self.root)  # does not raise

    def test_malformed_manifest_is_refused(self) -> None:
        path = self.root / "bridges/premiere-uxp/manifest.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("{not json", encoding="utf-8")
        with self.assertRaises(self.module.BuildError):
            self.module.check_uxp_manifests(self.root)

    def test_build_release_tree_refuses_before_running_any_tool(self) -> None:
        self.write_manifest("bridges/premiere-uxp/manifest.json", self.manifest("all"))
        with self.assertRaises(self.module.BuildError):
            self.module.build_release_tree(self.root)

    def test_development_manifest_is_refused_until_t7(self) -> None:
        manifest = ROOT / "bridges/premiere-uxp/manifest.json"
        document = json.loads(manifest.read_text(encoding="utf-8"))
        self.assertEqual(document["requiredPermissions"]["network"]["domains"], "all")
        self.assertIn("_comment", document)
        self.assertIn("T7", document["_comment"])
        with self.assertRaises(self.module.BuildError):
            self.module.check_uxp_manifests(ROOT)


if __name__ == "__main__":
    unittest.main()
