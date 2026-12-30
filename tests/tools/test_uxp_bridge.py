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
        self.assertIn('"cut_verify_failed"', source)
        self.assertIn("const expectedAfter =", source)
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

    def test_uxp_restore_uses_fresh_handles_per_action_and_settle_readback(self) -> None:
        source = MAIN.read_text(encoding="utf-8")
        self.assertNotIn("tryCloneBatch", source)
        self.assertIn("async function cloneRestoreTrack(", source)
        self.assertIn("async function settleRestoreTrack(", source)
        self.assertIn("async function handleRestoreBatch(payload)", source)
        self.assertIn("restoreClipListMatches(actual, expectedRows)", source)
        self.assertIn('"restore_clone_failed"', source)
        self.assertIn('"project_save_failed"', source)
        # cloneRestoreTrack re-fetches backupContext and fresh source items
        # inside its bounded per-track attempt loop (one transaction per track,
        # fresh handles every attempt, no handle reused across edits).
        start = source.index("async function cloneRestoreTrack(")
        body = source[start : source.index("async function handleRestoreBatch(", start)]
        self.assertIn("const context = await backupContext(", body)
        self.assertIn("getTrackItems(ppro.Constants.TrackItemType.CLIP, false)", body)
        self.assertIn("createCloneTrackItemAction(", body)
        self.assertIn("for (let attempt = 1; attempt <= 10", body)
        self.assertIn("await sleep(150);", body)
        self.assertIn("for (const sourceItem of items)", body)
        # settleRestoreTrack re-fetches fresh context before every read-back.
        settle_start = source.index("async function settleRestoreTrack(")
        settle_body = source[settle_start:start]
        self.assertIn("const check = await backupContext(", settle_body)
        self.assertIn("await readRestoreTrack(check", settle_body)

    def test_both_executors_define_read_markers_and_restore(self) -> None:
        uxp = MAIN.read_text(encoding="utf-8")
        for operation in ('"restore.batch"', '"markers.apply"', '"clips.read"', '"uxp.cut.batch"'):
            self.assertIn(f"{operation}:", uxp, operation)
        main = CEP_MAIN.read_text(encoding="utf-8")
        ops = CEP_OPS.read_text(encoding="utf-8")
        for operation in ('"restore.batch"', '"markers.apply"', '"clips.read"', '"cut.batch"'):
            self.assertIn(f"{operation}: true", main, operation)
            self.assertIn(f'if (type === "{operation[1:-1]}") return svf', ops, operation)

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
        # Native graphics with no project item are rebuilt from the backup.
        self.assertIn("function svfRestoreRetrimGraphic(", ops)
        self.assertIn("svfRestoreRemoveOtherTrackGhosts(", ops)

    def test_cep_route_b_swap_contract(self) -> None:
        main = CEP_MAIN.read_text(encoding="utf-8")
        self.assertIn('"restore.swap": true', main)
        ops = CEP_OPS.read_text(encoding="utf-8")
        self.assertIn('if (type === "restore.swap") return svfRestoreSwap(payload);', ops)
        self.assertIn("function svfRestoreSwap(payload)", ops)
        for phase in ('"prepare"', '"rename"', '"repoint"', '"delete"', '"finalize"'):
            self.assertIn(f"phase === {phase}", ops)
        self.assertIn("clip.projectItem = backupSeq.projectItem;", ops)
        for api in (
            "setColorLabel(",
            "setProjectMetadata(",
            "setXMPMetadata(",
            "setPlayerPosition(",
            "setInPoint(",
            "setOutPoint(",
            "setLocked(",
            "setTargeted(",
            "setMute(",
        ):
            self.assertIn(api, ops, api)
        copy = ops[
            ops.index("function svfRestoreSwapCopyIdentity(") : ops.index("function svfRestoreSwapCompareIdentity(")
        ]
        self.assertIn("backupTrack.setMute(", copy)
        self.assertNotIn("setMuted(", copy)
        # setSettings is unsafe from ExtendScript on Premiere 26.5.2 (it can
        # terminate the script) and work-area setters are no-ops; the clone
        # keeps those baseline fields and route B verifies them unchanged.
        self.assertIn("svfRestoreSwapSetPlayer(seq, seconds)", ops)
        self.assertIn("seq.setPlayerPosition(svfTicks(seconds));", ops)
        self.assertIn("svfRestoreSwapEditableColumns(item)", ops)
        copy_block = ops[
            ops.index("function svfRestoreSwapCopyIdentity(") : ops.index("function svfRestoreSwapCompareIdentity(")
        ]
        self.assertNotIn("setSettings(", copy_block)
        self.assertNotIn("setWorkArea", copy_block)
        self.assertIn("svfRestoreSwapIdentityFailed(identity)", ops)
        self.assertIn("restore_identity_mismatch", ops)
        self.assertIn("timelineOpen", ops)
        # Repoint runs before the old sequence can be deleted, and the backup id
        # locates the backup without a same-name fallback.
        self.assertLess(
            ops.index("function svfRestoreSwapRepointAll("),
            ops.index("app.project.deleteSequence(oldSeq);"),
        )
        self.assertIn("backupSeq = svfFindSequenceById(backupSeqId);", ops)
        self.assertIn("svfFindSequenceUniqueByName", ops)

    def test_cep_bin_helpers_use_project_item_type_2_and_preserve_bins(self) -> None:
        core = (
            Path(__file__).resolve().parents[2]
            / "bridges"
            / "premiere-cep"
            / "jsx"
            / "core.jsx"
        ).read_text(encoding="utf-8")
        ops = CEP_OPS.read_text(encoding="utf-8")
        self.assertIn("function svfIsBinItem(item)", core)
        self.assertIn("return Number(item.type) === 2;", core)
        self.assertIn("function svfChildBinsNamed(parent, name)", core)
        self.assertNotIn("isBin()", ops)
        self.assertIn('if (!svfIsBinItem(child)) continue;', ops)
        self.assertIn("function svfRestoreSwapFindBinByPath(pathValue)", ops)
        # Backup create records the full working bin path and refuses a
        # pre-existing duplicate SvaraFlow/Backups hierarchy.
        self.assertIn("sequenceBinPath: sequenceBinPath", ops)
        self.assertIn('svfChildBinsNamed(root, "SvaraFlow")', ops)
        self.assertIn('svfChildBinsNamed(svara, "Backups")', ops)
        self.assertIn('svfErr("backup_bin_duplicate"', ops)
        self.assertIn('svfErr("backup_bin_create_failed"', ops)
        # Restore consumes the recorded bin path, verifies the move and makes
        # cleanup use the supported type-2 bin check.
        self.assertIn("svfRestoreSwapMoveToOldBin(oldSeq, backupSeq, sequenceBinPath", ops)
        self.assertIn('var sequenceBinPath = payload.sequenceBinPath ? String(payload.sequenceBinPath) : "";', ops)
        self.assertIn('svfErr("restore_bin_move_failed"', ops)
        cleanup = ops[
            ops.index("function svfRestoreSwapCleanupBins(") : ops.index("function svfRestoreSwap(")
        ]
        self.assertIn('svfChildBinsNamed(root, "SvaraFlow")', cleanup)
        self.assertIn('svfChildBinsNamed(svara, "Backups")', cleanup)
        self.assertIn("backups.deleteBin()", cleanup)
        self.assertIn("svara.deleteBin()", cleanup)

    def test_target_sequence_lookup_never_falls_back_to_a_same_name_sequence(self) -> None:
        core = (
            Path(__file__).resolve().parents[2]
            / "bridges"
            / "premiere-cep"
            / "jsx"
            / "core.jsx"
        ).read_text(encoding="utf-8")
        self.assertNotIn("if (!target && name) target = svfFindSequenceByName(name);", core)
        self.assertNotIn("function svfFindSequenceByName(", core)
        self.assertIn('svfErr("sequence_ambiguous"', core)
        self.assertIn("if (id) {", core)
        self.assertIn("target = svfFindSequenceById(id);", core)
        self.assertIn("matches === 1 ? found : null", core)
        ops = CEP_OPS.read_text(encoding="utf-8")
        self.assertNotIn("svfFindSequenceByName(", ops)
        self.assertIn("backupSequenceId: String(copy.sequenceID)", ops)
        usage = ops[ops.index("function svfSequenceUsage(") :]
        usage = usage[: usage.index("function ", 10)] if "function " in usage[10:] else usage
        self.assertNotIn("svfFindSequenceUniqueByName", usage)
        self.assertIn("svfFindSequenceById(payload.sequenceId)", usage)

    def test_cep_restore_keeps_native_graphic_and_rebuilds_only_when_missing(self) -> None:
        ops = CEP_OPS.read_text(encoding="utf-8")
        self.assertIn("function svfRestoreNativeGraphicTemplate(", ops)
        self.assertIn("Essential Graphics/Basic Title.mogrt", ops)
        self.assertIn("working.importMGT(", ops)
        self.assertIn("function svfRestoreCreateGraphic(", ops)
        self.assertNotIn("no surviving piece", ops)
        self.assertNotIn("if (!insertable && preserveUnsupported)", ops)
        self.assertIn(
            "var preserveUnsupported = Boolean(payload.preserveUnsupported);", ops
        )
        self.assertIn("function svfRestoreComponentSignature(", ops)
        prepare = ops[ops.index("function svfRestorePrepare(") : ops.index("function svfRemoveTransitionItem(")]
        self.assertIn("workingClip.remove(false, false);", prepare)
        self.assertIn("svfRestoreWorkingMatchScore(", prepare)
        self.assertIn("keep[bestWorking] = true;", prepare)
        self.assertIn("if (keep[ci]) {", prepare)
        batch = ops[ops.index("function svfRestoreBatch(") : ops.index("function svfRestoreWorkingMatchScore(")]
        self.assertIn("svfRestoreRetrimGraphic(wTrack, srcGraphic, chosen);", batch)
        self.assertIn("svfRestoreCopyComponents(srcGraphic, chosen, refRow.kind, refRow);", batch)
        self.assertIn("svfRestoreCreateGraphic(working, refRow, wTrack, srcGraphic);", batch)
        self.assertIn("rebuiltGraphics += 1;", batch)
        self.assertIn("counts: { cloned: cloned, rebuiltGraphics: rebuiltGraphics }", batch)
        self.assertIn("if (chosen) {", batch)

    def test_cep_track_output_restore_and_extract_contract(self) -> None:
        main = CEP_MAIN.read_text(encoding="utf-8")
        ops = CEP_OPS.read_text(encoding="utf-8")
        core = (
            Path(__file__).resolve().parents[2]
            / "bridges"
            / "premiere-cep"
            / "jsx"
            / "core.jsx"
        ).read_text(encoding="utf-8")
        self.assertIn('"outputs.restore": true', main)
        self.assertIn('if (type === "outputs.restore") return svfOutputsRestore(payload);', ops)
        self.assertIn("function svfOutputsRestore(payload)", ops)
        self.assertIn('svfErr("mute_states_missing"', ops)
        self.assertIn('svfErr("output_restore_failed"', ops)
        self.assertIn("function svfIsMuted(track)", core)
        self.assertIn("function svfSetMute(track, muted)", core)
        self.assertIn("track.setMute(muted ? 1 : 0);", core)
        self.assertIn("muted: svfIsMuted(vt)", ops)
        self.assertIn("muted: svfIsMuted(at)", ops)
        self.assertIn("payload.extractRanges", ops)
        self.assertIn("seq.setInPoint(rangeStart);", ops)
        self.assertIn("seq.setOutPoint(rangeEnd);", ops)
        self.assertIn("var extracted = qeSeq.extract();", ops)
        self.assertIn('svfErr("track_output_state_mismatch"', ops)
        self.assertIn('svfErr("track_output_disable_failed"', ops)
        self.assertIn('svfErr("cut_output_state_missing"', ops)
        self.assertIn("function svfResolveDisableOutputTracks(sequence, payload)", ops)
        self.assertIn("payload.disableOutputTracks", ops)
        self.assertIn('svfErr("disable_output_tracks_invalid"', ops)
        self.assertIn('svfErr("duplicate_track"', ops)
        self.assertIn("unrequested track output changed on", ops)
        self.assertIn("disableTracks: disableTracks", ops)
        self.assertIn("SVF_RUN_OUTPUTS", ops)
        self.assertIn("counts.extracts += 1;", ops)
        self.assertIn("function svfReadTrackMuteStates(sequence)", ops)
        self.assertIn("function svfRestoreRunOutputs(sequence, state)", ops)
        self.assertIn("originalInPoint", ops)
        self.assertIn("originalOutPoint", ops)
        self.assertIn("sequence.setInPoint(Number(state.inPoint));", ops)
        self.assertIn("sequence.setOutPoint(Number(state.outPoint));", ops)
        self.assertIn("var originalPlayerSeconds = null;", ops)
        self.assertIn("svfRestoreSwapSetPlayer(sequence, Number(state.playerSeconds));", ops)
        self.assertIn("function svfDropFrameTimecode(frames, nominalFps)", core)
        self.assertIn("function svfExtractTimecodeMode(sequence, ticksPerFrame)", core)
        self.assertIn("function svfExtractRangeTimecode(ms, mode)", core)
        self.assertIn("format === 102 || format === 106", core)
        self.assertIn("var tcMode = svfExtractTimecodeMode(seq, tpf);", ops)
        self.assertIn("qeSeq.setInPoint(startTc);", ops)
        self.assertIn("qeSeq.setOutPoint(endTc);", ops)


if __name__ == "__main__":
    unittest.main()
