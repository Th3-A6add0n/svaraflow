"""Source contract checks for the UXP bridge host operations."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

MAIN = Path(__file__).resolve().parents[2] / "bridges" / "premiere-uxp" / "main.js"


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


if __name__ == "__main__":
    unittest.main()
