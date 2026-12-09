"""Release-shell configuration checks that do not need a webview."""

from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
EXPECTED_CSP = (
    "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; "
    "img-src 'self' asset: http://asset.localhost data:; "
    "media-src 'self' asset: http://asset.localhost blob:; "
    "font-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost; "
    "object-src 'none'; base-uri 'self'; frame-ancestors 'none'; "
    "form-action 'none'; frame-src 'none'"
)


def directives(csp: str) -> dict[str, list[str]]:
    parsed: dict[str, list[str]] = {}
    for part in csp.split(";"):
        tokens = part.strip().split()
        if tokens:
            parsed[tokens[0]] = tokens[1:]
    return parsed


def security() -> dict:
    config = json.loads((ROOT / "app/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    return config["app"]["security"]


def test_tauri_config_has_an_exact_csp() -> None:
    csp = security()["csp"]
    assert csp == EXPECTED_CSP
    parsed = directives(csp)
    assert parsed["default-src"] == ["'self'"]
    assert "asset:" in parsed["media-src"]
    assert "http://asset.localhost" in parsed["media-src"]
    assert "ipc:" in parsed["connect-src"]
    assert "http://ipc.localhost" in parsed["connect-src"]
    assert parsed["object-src"] == ["'none'"]
    assert parsed["base-uri"] == ["'self'"]
    assert parsed["frame-ancestors"] == ["'none'"]
    assert parsed["form-action"] == ["'none'"]
    assert parsed["frame-src"] == ["'none'"]
    assert "unsafe-eval" not in csp
    # Loopback HTTP/WS sources belong to the Vite development server only.
    assert "127.0.0.1" not in csp
    assert "ws://" not in csp
    dev = directives(security()["devCsp"])
    assert "http://localhost:1420" in dev["connect-src"]
    assert "ws://localhost:1420" in dev["connect-src"]


def test_asset_scope_is_the_playback_folder_only() -> None:
    asset = security()["assetProtocol"]
    assert asset["enable"] is True
    assert asset["scope"] == ["$APPDATA/playback/**"]
    joined = " ".join(asset["scope"])
    for forbidden in ("$DATA", "$LOCALDATA", "$HOME", "$APPCONFIG", "bridge.json"):
        assert forbidden not in joined


def test_custom_titlebar_matches_the_window_config() -> None:
    config = json.loads((ROOT / "app/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    window = config["app"]["windows"][0]
    assert window["decorations"] is False
    assert window["minWidth"] == 960
    assert window["minHeight"] == 640

    capabilities = json.loads(
        (ROOT / "app/src-tauri/capabilities/default.json").read_text(encoding="utf-8")
    )
    permissions = set(capabilities["permissions"])
    assert "core:default" in permissions
    for required in (
        "core:window:allow-close",
        "core:window:allow-minimize",
        "core:window:allow-set-always-on-top",
        "core:window:allow-start-dragging",
    ):
        assert required in permissions, required

    titlebar = (ROOT / "app/ui/src/App.tsx").read_text(encoding="utf-8")
    assert titlebar.count("data-tauri-drag-region") >= 4


def test_notice_lists_licences_and_real_files() -> None:
    notice = (ROOT / "NOTICE.md").read_text(encoding="utf-8")
    assert "Inter and Poppins" in notice
    assert "SIL Open Font License 1.1" in notice
    assert "Lucide" in notice and "ISC" in notice
    assert "Cole Bemis" in notice and "2013-2023" in notice
    assert "Feather" in notice and "MIT" in notice
    assert "ring" in notice and "Unicode-3.0" in notice
    assert "ONNX Runtime" in notice and "onnxruntime-LICENSE.txt" in notice
    assert "OpenAI Whisper large-v3-turbo" in notice
    assert "Copyright (c) 2022" in notice and "OpenAI" in notice
    assert "Symphonia 0.6.1" in notice and "source offer" in notice
    assert "aws-lc-sys" in notice and "OpenSSL-style" in notice
    assert "http-range" not in notice
    assert "No model file is included" in notice

    onnx = (ROOT / "assets/licenses/onnxruntime-LICENSE.txt").read_text(encoding="utf-8")
    assert onnx.startswith("ONNX Runtime")
    assert "Copyright (c) Microsoft Corporation" in onnx
    assert "MIT License" in onnx
    assert "Third-party notices" in onnx

    lucide = (ROOT / "assets/licenses/lucide-LICENSE.txt").read_text(encoding="utf-8")
    assert lucide.startswith("ISC License")
    assert "Cole Bemis 2013-2023" in lucide
    assert "The MIT License (MIT) (for portions derived from Feather)" in lucide
