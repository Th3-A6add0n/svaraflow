"""Release-shell configuration checks that do not need a webview."""

from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def test_tauri_config_has_a_csp_and_asset_scope() -> None:
    config = json.loads((ROOT / "app/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    security = config["app"]["security"]
    csp = security["csp"]
    assert isinstance(csp, str) and csp
    assert "default-src 'self'" in csp
    assert "script-src 'self'" in csp
    assert "object-src 'none'" in csp
    assert "base-uri 'self'" in csp
    assert "frame-ancestors 'none'" in csp
    assert "connect-src" in csp and "ipc:" in csp
    assert "unsafe-eval" not in csp
    assert security["assetProtocol"]["enable"] is True
    scopes = security["assetProtocol"]["scope"]
    assert any("DATA" in scope for scope in scopes)
    window = config["app"]["windows"][0]
    assert window["minWidth"] == 960
    assert window["minHeight"] == 640


def test_notice_lists_fonts_icons_and_the_crypto_notice() -> None:
    notice = (ROOT / "NOTICE.md").read_text(encoding="utf-8")
    assert "Inter and Poppins" in notice
    assert "SIL Open Font License 1.1" in notice
    assert "Lucide" in notice and "ISC" in notice
    assert "aws-lc-sys" in notice and "OpenSSL-style" in notice
    assert "No model file is included" in notice
