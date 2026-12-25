"""Source contract checks for the UXP bridge host operations."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

MAIN = Path(__file__).resolve().parents[2] / "bridges" / "premiere-uxp" / "main.js"
CEP_MAIN = (
    Path(__file__).resolve().parents[2] / "bridges" / "premiere-cep" / "main.js"
)
CEP_OPS = (
    Path(__file__).resolve().parents[2]
    / "bridges"
    / "premiere-cep"
    / "jsx"
    / "ops.jsx"
)


class UxpSequenceActivationTests(unittest.TestCase):
    def test_sequence_switch_awaits_and_falls_back_to_open_sequence(self) -> None:
        source = MAIN.read_text(encoding="utf-8")
        self.assertRegex(source, r"await project\.setActiveSequence\(target\)")
        self.assertRegex(source, r"await project\.openSequence\(target\)")
        for line in source.splitlines():
            if re.search(r"project\.(?:setActiveSequence|openSequence)\(", line):
                self.assertIn("await ", line, line.strip())


    def test_cut_actions_are_added_one_at_a_time_not_buffered(self) -> None:
        source = MAIN.read_text(encoding="utf-8")
        self.assertIn("compound.addAction(action);", source)
        self.assertNotIn("actions.push(action)", source)
        self.assertIn("throw constructionError;", source)

    def test_cut_batch_errors_are_structured(self) -> None:
        source = MAIN.read_text(encoding="utf-8")
        self.assertIn('errorCodeError("cut_transaction_failed"', source)
        self.assertIn('errorCodeError("item_handle_invalid", message)', source)
        self.assertNotIn("freshItems", source)
        self.assertIn("const matchedItem = items[target.index];", source)
        self.assertIn("Re-fetching by index after", source)

    def test_r2_guards_check_counts_and_first_last_item_times(self) -> None:
        uxp = MAIN.read_text(encoding="utf-8")
        self.assertIn("expected.firstStart", uxp)
        self.assertIn("expected.lastEnd", uxp)
        self.assertIn("first clip start changed on ", uxp)
        self.assertIn("last clip end changed on ", uxp)
        cep = CEP_OPS.read_text(encoding="utf-8")
        self.assertIn("expected.firstStart", cep)
        self.assertIn("expected.lastEnd", cep)
        self.assertIn("first clip start changed on ", cep)
        self.assertIn("last clip end changed on ", cep)

    def test_cep_has_fallback_clips_read_and_markers_apply(self) -> None:
        main = CEP_MAIN.read_text(encoding="utf-8")
        self.assertIn('"markers.apply": true', main)
        self.assertIn('"clips.read": true', main)
        ops = CEP_OPS.read_text(encoding="utf-8")
        self.assertIn('if (type === "markers.apply") return svfMarkersApply(payload);', ops)
        self.assertIn('if (type === "clips.read") return svfClipsRead(payload);', ops)
        self.assertIn("function svfClipsRead(payload)", ops)
        self.assertIn("function svfMarkersApply(payload)", ops)

    def test_cep_implements_stable_restore_batch(self) -> None:
        main = CEP_MAIN.read_text(encoding="utf-8")
        self.assertIn('"restore.batch": true', main)
        ops = CEP_OPS.read_text(encoding="utf-8")
        self.assertIn('if (type === "restore.batch") return svfRestoreBatch(payload);', ops)
        self.assertIn("function svfRestoreBatch(payload)", ops)
        self.assertIn("preserveUnsupported", ops)
        # Linked media is suppressed by zeroing the other media type's source marks.
        self.assertIn("item.setInPoint(0, otherMediaType);", ops)
        self.assertIn("item.setOutPoint(0, otherMediaType);", ops)
        # Timeline keyframes need addKey(Time) before setValueAtKey(Time, value).
        self.assertIn("newProp.addKey(keyTime);", ops)
        self.assertIn("newProp.setValueAtKey(keyTime,", ops)
        # Native graphics with no project item are retrimmed from a surviving piece.
        self.assertIn("function svfRestoreRetrimGraphic(", ops)
        self.assertIn("svfRestoreRemoveOtherTrackGhosts(", ops)


if __name__ == "__main__":
    unittest.main()
