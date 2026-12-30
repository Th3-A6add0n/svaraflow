// SvaraFlow CEP ExtendScript operations. All host edits are driven by the
// typed protocol payloads; no case is taken here that the planner did not plan.

function svfCapabilities() {
    var caps = { qe: false, razor: false, addTransition: false, hostRender: false };
    try {
        app.enableQE();
        caps.qe = typeof qe !== "undefined" && qe !== null && !!qe.project;
        var active = app.project ? app.project.activeSequence : null;
        if (active) {
            try {
                caps.hostRender = typeof active.exportAsMediaDirect === "function";
            } catch (ignoredRender) {}
        } else if (app.project) {
            // A project may not have activated its timeline yet at hello; check
            // the first available sequence object or assume the built-in export.
            try {
                if (app.project.sequences.numSequences > 0) {
                    caps.hostRender = typeof app.project.sequences[0].exportAsMediaDirect === "function";
                } else {
                    caps.hostRender = true;
                }
            } catch (ignoredRender2) {
                caps.hostRender = true;
            }
        }
        if (caps.qe) {
            var qs = null;
            try {
                qs = qe.project.getActiveSequence();
            } catch (ignoredSeq) {}
            if (qs) {
                var razorOk = false;
                try {
                    razorOk = typeof qs.razor === "function";
                } catch (ignoredRazor) {}
                caps.razor = razorOk && typeof qs.getVideoTrackAt === "function" && typeof qs.getAudioTrackAt === "function";
                try {
                    caps.addTransition = typeof qe.project.getVideoTransitionByName === "function" && typeof qe.project.getAudioTransitionByName === "function";
                } catch (ignoredTransition) {}
            } else {
                // No sequence is open yet; Premiere QE is present.
                caps.razor = typeof qe.project.getActiveSequence === "function";
                try {
                    caps.addTransition = typeof qe.project.getVideoTransitionByName === "function" || typeof qe.project.getAudioTransitionByName === "function";
                } catch (ignoredTransition2) {}
            }
        }
    } catch (ignoredAll) {}
    return JSON.stringify(caps);
}

function svfHandle(type, payloadJson) {
    try {
        var payload = payloadJson ? JSON.parse(payloadJson) : {};
        if (type === "sequence.get") return svfSequenceGet();
        if (type === "scope.get") return svfScopeGet(payload);
        if (type === "audio.map") return svfAudioMap(payload);
        if (type === "audio.render") return svfAudioRender(payload);
        if (type === "backup.create") return svfBackupCreate(payload);
        if (type === "cut.batch") return svfCutBatch(payload);
        if (type === "restore.prepare") return svfRestorePrepare(payload);
        if (type === "restore.batch") return svfRestoreBatch(payload);
        if (type === "restore.swap") return svfRestoreSwap(payload);
        if (type === "transitions.apply") return svfTransitionsApply(payload);
        if (type === "transitions.read") return svfTransitionsRead(payload);
        if (type === "locks.restore") return svfLocksRestore(payload);
        if (type === "outputs.restore") return svfOutputsRestore(payload);
        if (type === "sequence.usage") return svfSequenceUsage(payload);
        if (type === "markers.apply") return svfMarkersApply(payload);
        if (type === "clips.read") return svfClipsRead(payload);
        return { __svfError: { code: "unsupported_message", message: "CEP bridge does not handle " + type } };
    } catch (error) {
        return {
            __svfError: {
                code: error.svfCode || "host_error",
                message: String(error.message || error) + (error.line ? " line " + error.line : "")
            }
        };
    }
}

function svfSequenceGet() {
    var seq = svfActiveSequence();
    var tpf = svfSequenceTicksPerFrame(seq);
    var videoTracks = [];
    var v;
    for (v = 0; v < seq.videoTracks.numTracks; v++) {
        var vt = seq.videoTracks[v];
        videoTracks.push({ id: "V" + (v + 1), name: String(vt.name), locked: svfIsLocked(vt), muted: svfIsMuted(vt) });
    }
    var audioTracks = [];
    var a;
    for (a = 0; a < seq.audioTracks.numTracks; a++) {
        var at = seq.audioTracks[a];
        audioTracks.push({ id: "A" + (a + 1), name: String(at.name), locked: svfIsLocked(at), muted: svfIsMuted(at) });
    }
    var width = svfNumber(seq.frameSizeHorizontal, 0);
    var height = svfNumber(seq.frameSizeVertical, 0);
    if (!width || !height) {
        try {
            var settings = seq.getSettings();
            if (!width) width = svfNumber(settings.videoFrameWidth, 1920);
            if (!height) height = svfNumber(settings.videoFrameHeight, 1080);
        } catch (ignoredSettings) {}
    }
    var fps = Math.round(svfTimebaseFps(tpf) * 1000) / 1000;
    return {
        id: String(seq.sequenceID),
        name: String(seq.name),
        fps: fps,
        width: Math.round(width),
        height: Math.round(height),
        tracks: audioTracks,
        videoTracks: videoTracks,
        ticksPerFrame: tpf
    };
}

function svfMaxSequenceEndSeconds(seq) {
    var end = 0;
    var i;
    var j;
    for (i = 0; i < seq.videoTracks.numTracks; i++) {
        var vtrack = seq.videoTracks[i];
        for (j = 0; j < vtrack.clips.numItems; j++) {
            var ve = Number(vtrack.clips[j].end.seconds);
            if (ve > end) end = ve;
        }
    }
    for (i = 0; i < seq.audioTracks.numTracks; i++) {
        var atrack = seq.audioTracks[i];
        for (j = 0; j < atrack.clips.numItems; j++) {
            var ae = Number(atrack.clips[j].end.seconds);
            if (ae > end) end = ae;
        }
    }
    return end;
}

function svfClipSelected(clip) {
    try {
        if (typeof clip.isSelected === "function") return !!clip.isSelected();
    } catch (ignoredOne) {}
    try {
        if (typeof clip.isSelected === "boolean") return clip.isSelected;
    } catch (ignoredTwo) {}
    try {
        if (typeof clip.selected === "boolean") return clip.selected;
    } catch (ignoredThree) {}
    return false;
}

function svfSelectedRanges(seq) {
    var ranges = [];
    var trackIds = [];
    var selectedIds = [];
    var seenTracks = {};
    function collect(kind, track, trackIndex) {
        for (var c = 0; c < track.clips.numItems; c++) {
            var clip = track.clips[c];
            if (!svfClipSelected(clip)) continue;
            var start = Number(clip.start.seconds);
            var end = Number(clip.end.seconds);
            if (end > start) {
                ranges.push([start, end]);
                selectedIds.push(kind + trackIndex + ":" + c + ":" + svfClipStartTicks(clip));
                if (kind === "A" && !seenTracks[trackIndex]) {
                    seenTracks[trackIndex] = true;
                    trackIds.push("A" + (trackIndex + 1));
                }
            }
        }
    }
    var i;
    for (i = 0; i < seq.videoTracks.numTracks; i++) collect("V", seq.videoTracks[i], i);
    for (i = 0; i < seq.audioTracks.numTracks; i++) collect("A", seq.audioTracks[i], i);
    return { ranges: ranges, trackIds: trackIds, selectedIds: selectedIds };
}

function svfScopeGet(payload) {
    var seq = svfActiveSequence();
    var mode = String(payload.mode || "entire");
    var ranges = [];
    var tickRanges = [];
    var trackIds = [];
    var selectedClipIds = [];
    var i;
    for (i = 0; i < seq.audioTracks.numTracks; i++) trackIds.push("A" + (i + 1));
    function addRange(startSeconds, endSeconds) {
        if (!(endSeconds > startSeconds)) return;
        var startTicks = svfTicks(startSeconds);
        var endTicks = svfTicks(endSeconds);
        ranges.push({ startMs: svfMs(startSeconds), endMs: svfMs(endSeconds) });
        tickRanges.push({ start: startTicks, end: endTicks });
    }
    if (mode === "entire") {
        var end = Number(seq.end.seconds);
        if (!(end > 0)) end = svfMaxSequenceEndSeconds(seq);
        addRange(0, end);
    } else if (mode === "inout") {
        var inPoint = Number(seq.getInPoint());
        var outPoint = Number(seq.getOutPoint());
        addRange(inPoint, outPoint);
    } else if (mode === "selected") {
        var selection = svfSelectedRanges(seq);
        trackIds = selection.trackIds;
        selectedClipIds = selection.selectedIds;
        for (i = 0; i < selection.ranges.length; i++) {
            addRange(selection.ranges[i][0], selection.ranges[i][1]);
        }
    } else {
        svfErr("invalid_scope", "unknown scope mode " + mode);
    }
    return {
        mode: mode,
        ranges: ranges,
        tickRanges: tickRanges,
        trackIds: trackIds,
        selectedClipIds: selectedClipIds
    };
}

function svfClipGainDb(clip, qeTrack, clipIndex) {
    var gainDb = 0;
    try {
        if (qeTrack && typeof qeTrack.getItemAt === "function") {
            var qeClip = qeTrack.getItemAt(clipIndex);
            if (qeClip && typeof qeClip.staticClipGain === "number") gainDb = qeClip.staticClipGain;
        }
        for (var gi = 0; gi < clip.components.numItems; gi++) {
            var component = clip.components[gi];
            if (String(component.displayName) !== "Volume") continue;
            for (var gp = 0; gp < component.properties.numItems; gp++) {
                var property = component.properties[gp];
                if (String(property.displayName) !== "Level") continue;
                var level = Number(property.getValue());
                if (level > 0) {
                    gainDb = (20 * Math.log(level / 0.17782793939114)) / Math.LN10;
                } else {
                    gainDb = -120;
                }
            }
        }
    } catch (ignoredGain) {}
    return Math.round(gainDb * 1000000) / 1000000;
}

function svfAudioMap(payload) {
    var seq = svfActiveSequence();
    var trackIds = payload.trackIds || [];
    var clips = [];
    app.enableQE();
    var qeSeq = null;
    try {
        qeSeq = qe.project.getActiveSequence();
    } catch (ignoredQe) {}
    for (var ti = 0; ti < trackIds.length; ti++) {
        var match = /^A([0-9]+)$/.exec(String(trackIds[ti]));
        if (!match) continue;
        var trackIndex = Number(match[1]) - 1;
        var track = svfTrackByRef(seq, "audio", trackIndex);
        var qeTrack = null;
        try {
            qeTrack = qeSeq ? qeSeq.getAudioTrackAt(trackIndex) : null;
        } catch (ignoredTrack) {}
        for (var c = 0; c < track.clips.numItems; c++) {
            var clip = track.clips[c];
            var item = svfProjectItemInfo(clip.projectItem);
            var speed = 1;
            try {
                speed = Number(clip.getSpeed());
            } catch (ignoredSpeed) {}
            var timeRemapping = false;
            try {
                for (var ci = 0; ci < clip.components.numItems; ci++) {
                    var component = clip.components[ci];
                    var matchName = String(component.matchName || "").toLowerCase();
                    var displayName = String(component.displayName || "").toLowerCase();
                    if (matchName.indexOf("time remap") >= 0 || displayName.indexOf("time remap") >= 0) {
                        timeRemapping = true;
                    }
                }
            } catch (ignoredRemap) {}
            var hostRender = item.nested || !item.exists || timeRemapping || Math.abs(speed - 1) > 0.001;
            var startTicks = svfClipStartTicks(clip);
            clips.push({
                id: "A" + (trackIndex + 1) + "-" + c + "-" + startTicks,
                path: item.exists ? item.path : "",
                srcInMs: svfMs(clip.inPoint.seconds),
                srcOutMs: svfMs(clip.outPoint.seconds),
                timelineStartMs: svfMs(clip.start.seconds),
                speed: speed,
                enabled: !clip.disabled,
                gainDb: svfClipGainDb(clip, qeTrack, c),
                hostRender: hostRender
            });
        }
    }
    var end = Number(seq.end.seconds);
    if (!(end > 0)) end = svfMaxSequenceEndSeconds(seq);
    return { durationMs: Math.round(end * 1000), clips: clips };
}

function svfAudioRender(payload) {
    var seq = svfRequireTargetSequence(payload.sequenceId, payload.sequenceName);
    var started = new Date().getTime();
    var preset = String(SVF_WAV_PRESET || "");
    if (!preset || !new File(preset).exists) {
        svfErr("render_preset_missing", "Premiere Wave48mono16.epr render preset was not found");
    }
    var startSeconds = Number(payload.start) / SVF_TPS;
    var endSeconds = Number(payload.end) / SVF_TPS;
    var outputPath = String(payload.outputPath || "");
    if (!outputPath) svfErr("render_path_missing", "no output path was given for the host render");
    var outFile = new File(outputPath);
    if (outFile.exists) outFile.remove();
    var oldIn = null;
    var oldOut = null;
    try {
        oldIn = seq.getInPoint();
        oldOut = seq.getOutPoint();
    } catch (ignoredPoints) {}
    var resultText = "";
    try {
        seq.setInPoint(startSeconds);
        seq.setOutPoint(endSeconds);
        resultText = String(seq.exportAsMediaDirect(outputPath, preset, 1));
    } finally {
        try {
            if (oldIn !== null && oldOut !== null) {
                seq.setInPoint(Number(oldIn));
                seq.setOutPoint(Number(oldOut));
            }
        } catch (ignoredRestore) {}
    }
    if (!outFile.exists || outFile.length <= 0) {
        svfErr("host_render_failed", "host render did not write the WAV: " + resultText);
    }
    return {
        requestId: String(payload.requestId || ""),
        batchIndex: Number(payload.batchIndex || 0),
        applied: 1,
        counts: {},
        path: outputPath,
        elapsedMs: new Date().getTime() - started
    };
}

function svfBackupCreate(payload) {
    var seq = svfActiveSequence();
    var started = new Date().getTime();
    var sourceId = String(seq.sequenceID);
    var sourceName = String(seq.name);
    var sourceItem = null;
    try {
        sourceItem = seq.projectItem || null;
    } catch (ignoredSourceItem) {}
    var sourceNode = sourceItem ? String(sourceItem.nodeId || "") : "";
    var sequenceBinPath = sourceItem ? svfRestoreSwapBinPathForItem(sourceItem) : "";
    if (!sequenceBinPath && sourceNode) sequenceBinPath = svfRestoreSwapBinPath(sourceNode);
    if (!sequenceBinPath) {
        svfErr("sequence_bin_missing", "could not determine the working sequence bin path");
    }
    var root = app.project.rootItem;
    var svaraMatches = svfChildBinsNamed(root, "SvaraFlow");
    if (svaraMatches.length > 1) {
        svfErr("backup_bin_duplicate", "multiple SvaraFlow bins exist");
    }
    var existingBackups = svaraMatches.length ? svfChildBinsNamed(svaraMatches[0], "Backups") : [];
    if (existingBackups.length > 1) {
        svfErr("backup_bin_duplicate", "multiple SvaraFlow/Backups bins exist");
    }
    var stamp = new Date();
    var stampText =
        stamp.getFullYear() +
        svfPad(stamp.getMonth() + 1) +
        svfPad(stamp.getDate()) +
        "-" +
        svfPad(stamp.getHours()) +
        svfPad(stamp.getMinutes()) +
        svfPad(stamp.getSeconds()) +
        "-" +
        String(stamp.getTime() % 100000);
    var backupName = sourceName + " SvaraFlow backup " + stampText;
    var suffix = 1;
    while (svfSequenceNameExists(backupName)) {
        suffix += 1;
        backupName = sourceName + " SvaraFlow backup " + stampText + "-" + suffix;
    }
    var before = {};
    var i;
    for (i = 0; i < app.project.sequences.numSequences; i++) {
        before[String(app.project.sequences[i].sequenceID)] = true;
    }
    var cloneStarted = new Date().getTime();
    seq.clone();
    var copy = null;
    for (i = 0; i < app.project.sequences.numSequences; i++) {
        var candidate = app.project.sequences[i];
        if (!before[String(candidate.sequenceID)]) {
            copy = candidate;
            break;
        }
    }
    if (!copy) svfErr("backup_clone_failed", "sequence clone did not create a new sequence");
    var cloneMs = new Date().getTime() - cloneStarted;
    var moveStarted = new Date().getTime();
    var saveMs = 0;
    var moved = false;
    var svara = null;
    var backups = null;
    var createdSvara = false;
    var createdBackups = false;
    try {
        copy.name = backupName;
        svaraMatches = svfChildBinsNamed(root, "SvaraFlow");
        if (svaraMatches.length > 1) {
            svfErr("backup_bin_duplicate", "multiple SvaraFlow bins exist");
        }
        if (svaraMatches.length === 1) {
            svara = svaraMatches[0];
        } else {
            svara = root.createBin("SvaraFlow");
            createdSvara = true;
        }
        if (!svfIsBinItem(svara)) {
            svfErr("backup_bin_create_failed", "SvaraFlow bin was not created");
        }
        var backupMatches = svfChildBinsNamed(svara, "Backups");
        if (backupMatches.length > 1) {
            svfErr("backup_bin_duplicate", "multiple SvaraFlow/Backups bins exist");
        }
        if (backupMatches.length === 1) {
            backups = backupMatches[0];
        } else {
            backups = svara.createBin("Backups");
            createdBackups = true;
        }
        if (!svfIsBinItem(backups)) {
            svfErr("backup_bin_create_failed", "SvaraFlow/Backups bin was not created");
        }
        moved = copy.projectItem.moveBin(backups);
        if (moved === false) svfErr("backup_move_failed", "backup sequence could not be moved into SvaraFlow/Backups");
        var movedPath = svfRestoreSwapBinPathForItem(copy.projectItem);
        if (movedPath) {
            if (movedPath !== "SvaraFlow/Backups") {
                svfErr("backup_move_failed", "backup sequence is not inside SvaraFlow/Backups after move");
            }
        } else {
            var movedParent = svfRestoreSwapFindBinForItem(svfRestoreSwapItemNodeId(copy.projectItem));
            if (!movedParent || svfRestoreSwapBinKey(movedParent) !== svfRestoreSwapBinKey(backups)) {
                svfErr("backup_move_failed", "backup sequence is not inside SvaraFlow/Backups after move");
            }
        }
        if (svfChildBinsNamed(root, "SvaraFlow").length !== 1 || svfChildBinsNamed(svara, "Backups").length !== 1) {
            svfErr("backup_bin_duplicate", "SvaraFlow/Backups hierarchy is not unique after backup create");
        }
        app.project.openSequence(sourceId);
        var active = app.project.activeSequence;
        if (!active || String(active.sequenceID) !== sourceId) {
            svfErr("active_sequence_mismatch", "source sequence was not restored as active after backup");
        }
        var moveMs = new Date().getTime() - moveStarted;
        if (app.project.path) {
            var saveStarted = new Date().getTime();
            app.project.save();
            saveMs = new Date().getTime() - saveStarted;
        }
        return {
            backupId: backupName,
            backupSequenceId: String(copy.sequenceID),
            sequenceName: sourceName,
            sequenceBinPath: sequenceBinPath,
            cloneMs: cloneMs,
            moveMs: moveMs,
            saveMs: saveMs,
            elapsedMs: new Date().getTime() - started
        };
    } catch (backupError) {
        try {
            if (copy) {
                copy.projectItem.deleteBin();
            }
        } catch (ignoredCleanup) {}
        try {
            if (createdBackups && backups && svfIsBinItem(backups) && backups.children.numItems === 0) {
                backups.deleteBin();
            }
        } catch (ignoredBackupsCleanup) {}
        try {
            if (createdSvara && svara && svfIsBinItem(svara) && svara.children.numItems === 0) {
                svara.deleteBin();
            }
        } catch (ignoredSvaraCleanup) {}
        throw backupError;
    }
}

function svfStateMatches(sequence, expectedBefore) {
    // R2 guard: clip count plus first-clip start and last-clip end on every
    // touched track (a count-preserving move or trim is caught here).
    for (var i = 0; i < expectedBefore.length; i++) {
        var expected = expectedBefore[i];
        var track = expected.track || {};
        var actualTrack = svfTrackByRef(sequence, track.kind, track.index);
        var actualCount = actualTrack.clips.numItems;
        if (actualCount !== Number(expected.clipCount)) {
            svfErr("state_mismatch", "clip count changed on " + track.kind + " " + track.index + ": expected " + expected.clipCount + ", found " + actualCount);
        }
        if (actualCount > 0) {
            var first = svfClipStartTicks(actualTrack.clips[0]);
            var last = svfClipEndTicks(actualTrack.clips[actualCount - 1]);
            if (expected.firstStart !== undefined && expected.firstStart !== null && String(first) !== String(expected.firstStart)) {
                svfErr("state_mismatch", "first clip start changed on " + track.kind + " " + track.index + ": expected " + expected.firstStart + ", found " + first);
            }
            if (expected.lastEnd !== undefined && expected.lastEnd !== null && String(last) !== String(expected.lastEnd)) {
                svfErr("state_mismatch", "last clip end changed on " + track.kind + " " + track.index + ": expected " + expected.lastEnd + ", found " + last);
            }
        }
    }
}

function svfFindClipByTicks(track, wantStart, wantEnd, wantIn, requireIn) {
    var best = null;
    var bestDist = null;
    for (var i = 0; i < track.clips.numItems; i++) {
        var clip = track.clips[i];
        var start = Number(svfClipStartTicks(clip));
        var end = Number(svfClipEndTicks(clip));
        if (Math.abs(start - wantStart) > 1 || Math.abs(end - wantEnd) > 1) continue;
        if (requireIn) {
            var inPoint = Number(svfClipInTicks(clip));
            if (Math.abs(inPoint - wantIn) > 1) continue;
        }
        var dist = Math.abs(start - wantStart) + Math.abs(end - wantEnd);
        if (best === null || dist < bestDist) {
            best = clip;
            bestDist = dist;
        }
    }
    return best;
}

function svfReadTrackMuteStates(sequence) {
    var rows = [];
    var kinds = ["video", "audio"];
    for (var k = 0; k < kinds.length; k++) {
        var tracks = kinds[k] === "video" ? sequence.videoTracks : sequence.audioTracks;
        for (var ti = 0; ti < tracks.numTracks; ti++) {
            rows.push({
                track: { kind: kinds[k], index: ti },
                muted: svfIsMuted(tracks[ti])
            });
        }
    }
    return rows;
}

function svfResolveDisableOutputTracks(sequence, payload) {
    var allRows = svfReadTrackMuteStates(sequence);
    var chosen = [];
    if (payload.disableOutputTracks === undefined || payload.disableOutputTracks === null) {
        for (var legacy = 0; legacy < allRows.length; legacy++) {
            chosen.push({ kind: String(allRows[legacy].track.kind), index: Number(allRows[legacy].track.index) });
        }
        return chosen;
    }
    if (Object.prototype.toString.call(payload.disableOutputTracks) !== "[object Array]") {
        svfErr("disable_output_tracks_invalid", "disableOutputTracks must be an array of track references");
    }
    if (payload.disableOutputTracks.length > 256) {
        svfErr("too_many_tracks", "too many disabled track outputs were supplied");
    }
    var seen = {};
    for (var i = 0; i < payload.disableOutputTracks.length; i++) {
        var row = payload.disableOutputTracks[i] || {};
        var ref = row.track ? row.track : row;
        var kind = String(ref.kind || "");
        var index = Number(ref.index);
        if (kind !== "video" && kind !== "audio") svfErr("track_kind_invalid", "invalid track kind " + kind);
        if (!(index >= 0) || Math.floor(index) !== index) svfErr("track_index_invalid", "invalid track index " + ref.index);
        svfTrackByRef(sequence, kind, index);
        var key = kind + ":" + String(index);
        if (seen[key]) svfErr("duplicate_track", "duplicate track reference " + key);
        seen[key] = true;
        chosen.push({ kind: kind, index: Number(index) });
    }
    return chosen;
}

function svfRestoreRunOutputs(sequence, state) {
    var failed = [];
    if (!state || !state.tracks) return failed;
    for (var ti = 0; ti < state.tracks.length; ti++) {
        var row = state.tracks[ti];
        var ref = row.track || {};
        var track = null;
        try {
            track = svfTrackByRef(sequence, ref.kind, Number(ref.index));
        } catch (ignoredTrack) {
            failed.push(String(ref.kind) + ":" + String(ref.index));
            continue;
        }
        var want = !!row.muted;
        if (svfIsMuted(track) !== want) {
            try {
                svfSetMute(track, want);
            } catch (ignoredMute) {}
            if (svfIsMuted(track) !== want) {
                failed.push(String(ref.kind) + ":" + String(ref.index));
            }
        }
    }
    if (state.inPoint !== null && typeof state.inPoint === "number" && !isNaN(state.inPoint)) {
        try {
            sequence.setInPoint(Number(state.inPoint));
            if (Math.abs(Number(sequence.getInPoint()) - Number(state.inPoint)) > 0.0001) {
                failed.push("inPoint");
            }
        } catch (ignoredIn) {
            failed.push("inPoint");
        }
    }
    if (state.outPoint !== null && typeof state.outPoint === "number" && !isNaN(state.outPoint)) {
        try {
            sequence.setOutPoint(Number(state.outPoint));
            if (Math.abs(Number(sequence.getOutPoint()) - Number(state.outPoint)) > 0.0001) {
                failed.push("outPoint");
            }
        } catch (ignoredOut) {
            failed.push("outPoint");
        }
    }
    if (state.playerSeconds !== null && typeof state.playerSeconds === "number" && !isNaN(state.playerSeconds)) {
        try {
            svfRestoreSwapSetPlayer(sequence, Number(state.playerSeconds));
        } catch (ignoredPlayer) {
            failed.push("player");
        }
    }
    state.tracks = [];
    return failed;
}

function svfCutBatch(payload) {
    var started = new Date().getTime();
    var seq = svfRequireTargetSequence(payload.sequenceId, payload.sequenceName);
    var tpf = svfSequenceTicksPerFrame(seq);
    if (payload.expectedBefore) svfStateMatches(seq, payload.expectedBefore);
    app.enableQE();
    var qeSeq = qe.project.getActiveSequence();
    if (!qeSeq) svfErr("qe_unavailable", "QE active sequence is unavailable");
    var qeSeqId = "";
    try {
        qeSeqId = qeSeq.sequenceID ? String(qeSeq.sequenceID) : "";
    } catch (ignoredQeId) {}
    if (qeSeqId) {
        if (qeSeqId !== String(seq.sequenceID)) {
            svfErr("active_sequence_mismatch", "QE active sequence id does not match " + seq.sequenceID);
        }
    } else if (String(qeSeq.name) !== String(seq.name)) {
        svfErr("active_sequence_mismatch", "QE active sequence does not match " + seq.name);
    }
    var counts = { razors: 0, removes: 0, moves: 0, extracts: 0, transitionsRemoved: 0, transitionsAdded: 0, markersMoved: 0, markersDeleted: 0, cleared: 0, cloned: 0, read: 0 };
    var operations = payload.operations || [];
    var extractRanges = payload.extractRanges || [];
    var extractMode = extractRanges.length > 0;
    var expectedTrackOutputs = payload.trackOutputs || [];
    if (typeof SVF_RUN_OUTPUTS === "undefined") SVF_RUN_OUTPUTS = null;
    var runOutputs = null;
    if (extractMode) {
        var outputSeqId = String(seq.sequenceID);
        if (Number(payload.batchIndex || 0) === 0) {
            if (SVF_RUN_OUTPUTS) {
                var staleOutSeq = SVF_RUN_OUTPUTS.seqId === outputSeqId ? seq : svfFindSequenceById(SVF_RUN_OUTPUTS.seqId);
                if (staleOutSeq) svfRestoreRunOutputs(staleOutSeq, SVF_RUN_OUTPUTS);
                SVF_RUN_OUTPUTS = null;
            }
            var currentOutputs = svfReadTrackMuteStates(seq);
            if (expectedTrackOutputs.length) {
                if (currentOutputs.length !== expectedTrackOutputs.length) {
                    svfErr("track_output_state_mismatch", "the sequence track count differs from the requested output states");
                }
                for (var eo = 0; eo < expectedTrackOutputs.length; eo++) {
                    var wantRow = expectedTrackOutputs[eo] || {};
                    var wantRef = wantRow.track || {};
                    var matched = false;
                    for (var co = 0; co < currentOutputs.length; co++) {
                        if (String(currentOutputs[co].track.kind) === String(wantRef.kind) && Number(currentOutputs[co].track.index) === Number(wantRef.index)) {
                            matched = currentOutputs[co].muted === !!wantRow.muted;
                            break;
                        }
                    }
                    if (!matched) {
                        svfErr("track_output_state_mismatch", "track output state differs on " + String(wantRef.kind) + " " + String(wantRef.index));
                    }
                }
            }
            var originalInPoint = null;
            var originalOutPoint = null;
            try {
                if (typeof seq.getInPoint === "function") {
                    originalInPoint = Number(seq.getInPoint());
                    if (isNaN(originalInPoint)) originalInPoint = null;
                }
            } catch (ignoredOriginalIn) {}
            try {
                if (typeof seq.getOutPoint === "function") {
                    originalOutPoint = Number(seq.getOutPoint());
                    if (isNaN(originalOutPoint)) originalOutPoint = null;
                }
            } catch (ignoredOriginalOut) {}
            var originalPlayerSeconds = null;
            try {
                if (typeof seq.getPlayerPosition === "function") {
                    var originalPlayer = seq.getPlayerPosition();
                    if (originalPlayer && typeof originalPlayer.seconds === "number" && !isNaN(originalPlayer.seconds)) {
                        originalPlayerSeconds = Number(originalPlayer.seconds);
                    }
                }
            } catch (ignoredOriginalPlayer) {}
            var disableTracks = svfResolveDisableOutputTracks(seq, payload);
            SVF_RUN_OUTPUTS = {
                seqId: outputSeqId,
                tracks: currentOutputs,
                disableTracks: disableTracks,
                inPoint: originalInPoint,
                outPoint: originalOutPoint,
                playerSeconds: originalPlayerSeconds
            };
            var disableLookup = {};
            for (var dt = 0; dt < disableTracks.length; dt++) {
                disableLookup[String(disableTracks[dt].kind) + ":" + String(disableTracks[dt].index)] = true;
            }
            for (var dk = 0; dk < disableTracks.length; dk++) {
                var disableRef = disableTracks[dk];
                var disableTrack = svfTrackByRef(seq, disableRef.kind, disableRef.index);
                if (svfIsMuted(disableTrack)) continue;
                try {
                    svfSetMute(disableTrack, true);
                } catch (disableError) {
                    svfRestoreRunOutputs(seq, SVF_RUN_OUTPUTS);
                    SVF_RUN_OUTPUTS = null;
                    svfErr("track_output_disable_failed", "could not disable " + disableRef.kind + " " + disableRef.index + ": " + String(disableError.message || disableError));
                }
            }
            var disabledRows = svfReadTrackMuteStates(seq);
            for (var dr = 0; dr < disabledRows.length; dr++) {
                var rowKey = String(disabledRows[dr].track.kind) + ":" + String(disabledRows[dr].track.index);
                if (disableLookup[rowKey]) {
                    if (!disabledRows[dr].muted) {
                        svfRestoreRunOutputs(seq, SVF_RUN_OUTPUTS);
                        SVF_RUN_OUTPUTS = null;
                        svfErr("track_output_disable_failed", "track output stayed enabled on " + String(disabledRows[dr].track.kind) + " " + String(disabledRows[dr].track.index));
                    }
                } else {
                    var originalMatched = false;
                    for (var co2 = 0; co2 < currentOutputs.length; co2++) {
                        if (String(currentOutputs[co2].track.kind) === String(disabledRows[dr].track.kind) && Number(currentOutputs[co2].track.index) === Number(disabledRows[dr].track.index)) {
                            originalMatched = currentOutputs[co2].muted === disabledRows[dr].muted;
                            break;
                        }
                    }
                    if (!originalMatched) {
                        svfRestoreRunOutputs(seq, SVF_RUN_OUTPUTS);
                        SVF_RUN_OUTPUTS = null;
                        svfErr("track_output_disable_failed", "unrequested track output changed on " + String(disabledRows[dr].track.kind) + " " + String(disabledRows[dr].track.index));
                    }
                }
            }
        } else if (!SVF_RUN_OUTPUTS || SVF_RUN_OUTPUTS.seqId !== outputSeqId) {
            svfErr("cut_output_state_missing", "the original track output state for this cut is missing");
        }
        runOutputs = SVF_RUN_OUTPUTS;
    }
    // Keep the clip map across batches of the same run. The globals persist
    // in the CEP ExtendScript engine; rebuilding the map on every batch made
    // long cuts quadratic. A sequence razor invalidates every track's map.
    if (typeof SVF_CLIP_CACHE === "undefined" || !SVF_CLIP_CACHE || Number(payload.batchIndex || 0) === 0) {
        SVF_CLIP_CACHE = {};
    }
    var seqKey = String(seq.sequenceID);
    var clipCaches = SVF_CLIP_CACHE[seqKey];
    if (!clipCaches) {
        clipCaches = {};
        SVF_CLIP_CACHE[seqKey] = clipCaches;
    }
    function clipCacheKey(kind, index) {
        return String(kind) + ":" + String(index);
    }
    function clipCacheFor(kind, index) {
        var name = clipCacheKey(kind, index);
        if (!clipCaches[name]) {
            clipCaches[name] = { track: svfTrackByRef(seq, kind, index), bySpan: null, byFull: null };
        }
        return clipCaches[name];
    }
    function rebuildClipCache(cache) {
        cache.bySpan = {};
        cache.byFull = {};
        var track = cache.track;
        for (var ci = 0; ci < track.clips.numItems; ci++) {
            var clip = track.clips[ci];
            var start = svfClipStartTicks(clip);
            var end = svfClipEndTicks(clip);
            var inPoint = svfClipInTicks(clip);
            cache.bySpan[start + "|" + end] = clip;
            cache.byFull[start + "|" + end + "|" + inPoint] = clip;
        }
    }
    function invalidateClipCache(kind, index) {
        var name = clipCacheKey(kind, index);
        if (clipCaches[name]) {
            clipCaches[name].bySpan = null;
            clipCaches[name].byFull = null;
        }
    }
    function lookupSpanClip(cache, start, end) {
        if (!cache.bySpan) rebuildClipCache(cache);
        return cache.bySpan[String(start) + "|" + String(end)] || null;
    }
    function lookupFullClip(cache, start, end, inPoint) {
        if (!cache.byFull) rebuildClipCache(cache);
        return cache.byFull[String(start) + "|" + String(end) + "|" + String(inPoint)] || null;
    }
    // One QE sequence razor per distinct boundary; non-target tracks are
    // temporarily locked once for the run and restored after the last batch
    // (or on error/abort). The lock list persists in the CEP ExtendScript
    // engine so later batches do not toggle locks.
    var activeTrackKeys = {};
    var expectedTracks = payload.expectedBefore || [];
    for (var eb = 0; eb < expectedTracks.length; eb++) {
        var et = expectedTracks[eb].track || {};
        activeTrackKeys[String(et.kind) + ":" + String(et.index)] = true;
    }
    var seqRazorTimes = {};
    var thisSeqId = String(seq.sequenceID);
    function runTrackKey(kind, index) {
        return String(kind) + ":" + String(index);
    }
    function runTrackFor(kind, index) {
        return kind === "video" ? seq.videoTracks[index] : seq.audioTracks[index];
    }
    function hasRunTempLock(state, kind, index) {
        if (!state) return false;
        var key = runTrackKey(kind, index);
        for (var i = 0; i < state.tracks.length; i++) {
            if (runTrackKey(state.tracks[i].kind, state.tracks[i].index) === key) return true;
        }
        return false;
    }
    function removeRunTempLock(state, kind, index) {
        if (!state) return;
        var key = runTrackKey(kind, index);
        var kept = [];
        for (var i = 0; i < state.tracks.length; i++) {
            if (runTrackKey(state.tracks[i].kind, state.tracks[i].index) !== key) kept.push(state.tracks[i]);
        }
        state.tracks = kept;
    }
    function restoreRunTempLocks(sequence, state) {
        var failed = [];
        if (!state || !state.tracks) return failed;
        for (var ti = state.tracks.length - 1; ti >= 0; ti--) {
            var item = state.tracks[ti];
            var track = item.kind === "video" ? sequence.videoTracks[item.index] : sequence.audioTracks[item.index];
            try {
                track.setLocked(0);
            } catch (ignoredUnlock) {}
            if (svfIsLocked(track)) failed.push(runTrackKey(item.kind, item.index));
        }
        state.tracks = [];
        return failed;
    }
    if (typeof SVF_RUN_TEMP_LOCKS === "undefined") SVF_RUN_TEMP_LOCKS = null;
    if (Number(payload.batchIndex || 0) === 0) {
        if (SVF_RUN_TEMP_LOCKS) {
            var staleSeq = SVF_RUN_TEMP_LOCKS.seqId === thisSeqId ? seq : svfFindSequenceById(SVF_RUN_TEMP_LOCKS.seqId);
            if (staleSeq) restoreRunTempLocks(staleSeq, SVF_RUN_TEMP_LOCKS);
            SVF_RUN_TEMP_LOCKS = null;
        }
        SVF_RUN_TEMP_LOCKS = { seqId: thisSeqId, tracks: [] };
    } else if (!SVF_RUN_TEMP_LOCKS || SVF_RUN_TEMP_LOCKS.seqId !== thisSeqId) {
        SVF_RUN_TEMP_LOCKS = { seqId: thisSeqId, tracks: [] };
    }
    var runTempLocks = SVF_RUN_TEMP_LOCKS;
    function updateTempLocks(tracks, kind) {
        var lt;
        for (lt = 0; lt < tracks.numTracks; lt++) {
            var key = runTrackKey(kind, lt);
            var tr = tracks[lt];
            var shouldLock = !!tr && tr.clips.numItems > 0 && !activeTrackKeys[key];
            if (hasRunTempLock(runTempLocks, kind, lt) && !shouldLock) {
                try {
                    tr.setLocked(0);
                } catch (ignoredRelease) {}
                if (svfIsLocked(tr)) {
                    svfErr("lock_restore_failed", "could not release temporary lock on " + key);
                }
                removeRunTempLock(runTempLocks, kind, lt);
            }
        }
        for (lt = 0; lt < tracks.numTracks; lt++) {
            key = runTrackKey(kind, lt);
            tr = tracks[lt];
            shouldLock = !!tr && tr.clips.numItems > 0 && !activeTrackKeys[key];
            if (!shouldLock || hasRunTempLock(runTempLocks, kind, lt)) continue;
            if (svfIsLocked(tr)) continue;
            tr.setLocked(1);
            runTempLocks.tracks.push({ kind: kind, index: lt });
            if (!svfIsLocked(tr)) {
                svfErr("temp_lock_failed", "could not lock non-target " + kind + " " + lt);
            }
        }
    }
    var operationError = null;
    try {
        updateTempLocks(seq.videoTracks, "video");
        updateTempLocks(seq.audioTracks, "audio");
        if (extractMode) {
            if (typeof qeSeq.extract !== "function") svfErr("qe_extract_missing", "QE sequence extract is unavailable");
            var tcMode = svfExtractTimecodeMode(seq, tpf);
            for (var er = 0; er < extractRanges.length; er++) {
                var range = extractRanges[er] || {};
                var rangeStart = String(range.start === undefined || range.start === null ? "" : range.start);
                var rangeEnd = String(range.end === undefined || range.end === null ? "" : range.end);
                if (!rangeStart || !rangeEnd) svfErr("extract_range_invalid", "extract range is missing start or end ticks");
                var startTc = svfExtractRangeTimecode(rangeStart, tcMode);
                var endTc = svfExtractRangeTimecode(rangeEnd, tcMode);
                if (startTc !== null && endTc !== null && typeof qeSeq.setInPoint === "function" && typeof qeSeq.setOutPoint === "function") {
                    qeSeq.setInPoint(startTc);
                    qeSeq.setOutPoint(endTc);
                } else {
                    seq.setInPoint(rangeStart);
                    seq.setOutPoint(rangeEnd);
                }
                var extracted = qeSeq.extract();
                if (extracted === false) {
                    svfErr("extract_failed", "QE extract returned false for [" + rangeStart + ", " + rangeEnd + ")");
                }
                counts.extracts += 1;
            }
        }
        for (var i = 0; i < operations.length; i++) {
            var op = operations[i];
            var kind = op.track.kind;
            var index = Number(op.track.index);
            if (op.op === "razor") {
                var atKey = String(op.at);
                if (seqRazorTimes[atKey]) continue;
                if (!qeSeq || typeof qeSeq.razor !== "function") svfErr("qe_sequence_razor_missing", "QE sequence razor is unavailable");
                var timecode = svfTimecodeFromTicks(Number(op.at), tpf);
                qeSeq.razor(timecode, false, false);
                seqRazorTimes[atKey] = true;
                for (var cacheKey in clipCaches) {
                    clipCaches[cacheKey].bySpan = null;
                    clipCaches[cacheKey].byFull = null;
                }
                counts.razors += 1;
            } else if (op.op === "remove") {
                var removeCache = clipCacheFor(kind, index);
                var removeStart = Number(op.start);
                var removeEnd = Number(op.end);
                var clip = lookupSpanClip(removeCache, removeStart, removeEnd);
                if (!clip) {
                    clip = svfFindClipByTicks(removeCache.track, removeStart, removeEnd, 0, false);
                    if (clip) {
                        invalidateClipCache(kind, index);
                        removeCache = clipCacheFor(kind, index);
                    }
                } else {
                    delete removeCache.bySpan[String(removeStart) + "|" + String(removeEnd)];
                }
                if (!clip) svfErr("remove_piece_missing", "remove piece not found on " + kind + " " + index + " [" + op.start + ", " + op.end + ")");
                clip.remove(false, false);
                counts.removes += 1;
            } else if (op.op === "move") {
                var moveCache = clipCacheFor(kind, index);
                var fromStart = Number(op.fromStart);
                var fromEnd = Number(op.fromEnd);
                var fromIn = Number(op.fromInPoint);
                var moveClip = lookupFullClip(moveCache, fromStart, fromEnd, fromIn);
                if (!moveClip) {
                    moveClip = svfFindClipByTicks(moveCache.track, fromStart, fromEnd, fromIn, true);
                    if (moveClip) invalidateClipCache(kind, index);
                } else {
                    delete moveCache.byFull[String(fromStart) + "|" + String(fromEnd) + "|" + String(fromIn)];
                    delete moveCache.bySpan[String(fromStart) + "|" + String(fromEnd)];
                }
                if (!moveClip) svfErr("move_piece_missing", "move piece not found on " + kind + " " + index + " [" + op.fromStart + ", " + op.fromEnd + ")");
                var moveOk = moveClip.move(String(op.delta));
                if (moveOk === false) svfErr("move_failed", "TrackItem.move returned false on " + kind + " " + index);
                counts.moves += 1;
            } else {
                svfErr("unknown_operation", "unknown cut operation " + String(op.op));
            }
        }
    } catch (operation) {
        operationError = operation;
    }
    if (operationError || payload.lastBatch) {
        if (extractMode && runOutputs) {
            var failedOutputs = svfRestoreRunOutputs(seq, runOutputs);
            SVF_RUN_OUTPUTS = null;
            if (failedOutputs.length) {
                svfErr("output_restore_failed", "could not restore track outputs: " + failedOutputs.join(", "));
            }
        }
        var failedLocks = restoreRunTempLocks(seq, runTempLocks);
        SVF_RUN_TEMP_LOCKS = null;
        if (failedLocks.length) {
            svfErr("lock_restore_failed", "could not restore temporary track locks: " + failedLocks.join(", "));
        }
        if (operationError) throw operationError;
    }
    var transitionsReadback = [];
    if (payload.lastBatch && ((payload.transitionRemove && payload.transitionRemove.length) || (payload.transitionAdd && payload.transitionAdd.length))) {
        transitionsReadback = svfApplyTransitions(seq, tpf, payload.transitionRemove || [], payload.transitionAdd || [], counts);
    }
    if (payload.lastBatch) {
        if (app.project.path) app.project.save();
        for (var cacheKey2 in clipCaches) {
            clipCaches[cacheKey2].bySpan = null;
            clipCaches[cacheKey2].byFull = null;
        }
        SVF_CLIP_CACHE = null;
    }
    return {
        requestId: String(payload.requestId || ""),
        batchIndex: Number(payload.batchIndex || 0),
        applied: counts.razors + counts.removes + counts.moves + counts.extracts + counts.transitionsRemoved + counts.transitionsAdded,
        counts: counts,
        elapsedMs: new Date().getTime() - started,
        transitions: transitionsReadback
    };
}

function svfLocksRestore(payload) {
    var started = new Date().getTime();
    var seq = svfRequireTargetSequence(payload.sequenceId, payload.sequenceName);
    var requested = payload.tracks || [];
    if (!requested.length) svfErr("lock_states_missing", "no track lock states were supplied");
    if (requested.length > 256) svfErr("too_many_tracks", "too many track lock states were supplied");
    var changed = 0;
    for (var i = 0; i < requested.length; i++) {
        var item = requested[i] || {};
        var ref = item.track || {};
        var kind = String(ref.kind || "");
        var index = Number(ref.index);
        if (kind !== "video" && kind !== "audio") svfErr("track_kind_invalid", "invalid track kind " + kind);
        if (!(index >= 0) || Math.floor(index) !== index) svfErr("track_index_invalid", "invalid track index " + ref.index);
        var track = svfTrackByRef(seq, kind, index);
        var want = !!item.locked;
        if (svfIsLocked(track) !== want) {
            track.setLocked(want ? 1 : 0);
            changed += 1;
            if (svfIsLocked(track) !== want) {
                svfErr("lock_restore_failed", "could not restore lock state on " + kind + " " + index);
            }
        }
    }
    var actual = [];
    var v;
    var a;
    for (v = 0; v < seq.videoTracks.numTracks; v++) {
        actual.push({ track: { kind: "video", index: v }, locked: svfIsLocked(seq.videoTracks[v]) });
    }
    for (a = 0; a < seq.audioTracks.numTracks; a++) {
        actual.push({ track: { kind: "audio", index: a }, locked: svfIsLocked(seq.audioTracks[a]) });
    }
    for (var k = 0; k < requested.length; k++) {
        var wantItem = requested[k] || {};
        var wantRef = wantItem.track || {};
        var found = false;
        for (var m = 0; m < actual.length; m++) {
            if (String(actual[m].track.kind) === String(wantRef.kind) && Number(actual[m].track.index) === Number(wantRef.index)) {
                found = actual[m].locked === !!wantItem.locked;
                break;
            }
        }
        if (!found) svfErr("lock_restore_failed", "lock state read-back mismatch on " + wantRef.kind + " " + wantRef.index);
    }
    if (typeof SVF_RUN_TEMP_LOCKS !== "undefined") SVF_RUN_TEMP_LOCKS = null;
    if (changed > 0 && app.project && app.project.path) app.project.save();
    return {
        requestId: String(payload.requestId || ""),
        sequenceId: String(seq.sequenceID),
        tracks: actual,
        changed: changed,
        elapsedMs: new Date().getTime() - started
    };
}

function svfOutputsRestore(payload) {
    var started = new Date().getTime();
    var seq = svfRequireTargetSequence(payload.sequenceId, payload.sequenceName);
    var requested = payload.tracks || [];
    if (!requested.length) svfErr("mute_states_missing", "no track output states were supplied");
    if (requested.length > 256) svfErr("too_many_tracks", "too many track output states were supplied");
    var changed = 0;
    for (var i = 0; i < requested.length; i++) {
        var item = requested[i] || {};
        var ref = item.track || {};
        var kind = String(ref.kind || "");
        var index = Number(ref.index);
        if (kind !== "video" && kind !== "audio") svfErr("track_kind_invalid", "invalid track kind " + kind);
        if (!(index >= 0) || Math.floor(index) !== index) svfErr("track_index_invalid", "invalid track index " + ref.index);
        var track = svfTrackByRef(seq, kind, index);
        var want = !!item.muted;
        if (svfIsMuted(track) !== want) {
            svfSetMute(track, want);
            changed += 1;
            if (svfIsMuted(track) !== want) {
                svfErr("output_restore_failed", "could not restore output state on " + kind + " " + index);
            }
        }
    }
    var actual = [];
    var v;
    var a;
    for (v = 0; v < seq.videoTracks.numTracks; v++) {
        actual.push({ track: { kind: "video", index: v }, muted: svfIsMuted(seq.videoTracks[v]) });
    }
    for (a = 0; a < seq.audioTracks.numTracks; a++) {
        actual.push({ track: { kind: "audio", index: a }, muted: svfIsMuted(seq.audioTracks[a]) });
    }
    for (var k = 0; k < requested.length; k++) {
        var wantItem = requested[k] || {};
        var wantRef = wantItem.track || {};
        var found = false;
        for (var m = 0; m < actual.length; m++) {
            if (String(actual[m].track.kind) === String(wantRef.kind) && Number(actual[m].track.index) === Number(wantRef.index)) {
                found = actual[m].muted === !!wantItem.muted;
                break;
            }
        }
        if (!found) svfErr("output_restore_failed", "output state read-back mismatch on " + wantRef.kind + " " + wantRef.index);
    }
    var hadRunOutputs = false;
    if (typeof SVF_RUN_OUTPUTS !== "undefined" && SVF_RUN_OUTPUTS && SVF_RUN_OUTPUTS.seqId === String(seq.sequenceID)) {
        hadRunOutputs = true;
        var failedRunOutputs = svfRestoreRunOutputs(seq, SVF_RUN_OUTPUTS);
        SVF_RUN_OUTPUTS = null;
        if (failedRunOutputs.length) {
            svfErr("output_restore_failed", "could not restore track outputs or in/out points: " + failedRunOutputs.join(", "));
        }
    }
    if ((changed > 0 || hadRunOutputs) && app.project && app.project.path) app.project.save();
    return {
        requestId: String(payload.requestId || ""),
        sequenceId: String(seq.sequenceID),
        tracks: actual,
        changed: changed,
        elapsedMs: new Date().getTime() - started
    };
}

function svfClipToInfo(trackKind, trackIndex, clip) {
    var item = svfProjectItemInfo(clip.projectItem);
    var speed = 1;
    try {
        speed = Number(clip.getSpeed());
    } catch (ignoredSpeed) {}
    return {
        track: { kind: trackKind, index: trackIndex },
        name: String(clip.name),
        start: svfClipStartTicks(clip),
        end: svfClipEndTicks(clip),
        inPoint: svfClipInTicks(clip),
        outPoint: svfClipOutTicks(clip),
        speed: String(speed),
        enabled: !clip.disabled,
        projectItem: item.name || null
    };
}

function svfReadTransitions(sequence) {
    var rows = [];
    var t;
    var i;
    for (t = 0; t < sequence.videoTracks.numTracks; t++) {
        var vtrack = sequence.videoTracks[t];
        for (i = 0; i < vtrack.transitions.numItems; i++) {
            var vt = vtrack.transitions[i];
            rows.push({
                track: { kind: "video", index: t },
                name: String(vt.name),
                start: String(svfTicksNumber(vt.start.seconds)),
                end: String(svfTicksNumber(vt.end.seconds))
            });
        }
    }
    for (t = 0; t < sequence.audioTracks.numTracks; t++) {
        var atrack = sequence.audioTracks[t];
        for (i = 0; i < atrack.transitions.numItems; i++) {
            var at = atrack.transitions[i];
            rows.push({
                track: { kind: "audio", index: t },
                name: String(at.name),
                start: String(svfTicksNumber(at.start.seconds)),
                end: String(svfTicksNumber(at.end.seconds))
            });
        }
    }
    return rows;
}

function svfReadMarkers(sequence) {
    var rows = [];
    var marker = null;
    try {
        marker = sequence.markers.getFirstMarker();
    } catch (ignoredFirst) {}
    var guard = 0;
    while (marker && guard < 10000) {
        rows.push({
            name: String(marker.name),
            comments: String(marker.comments),
            start: String(svfTicksNumber(marker.start.seconds))
        });
        guard += 1;
        try {
            marker = sequence.markers.getNextMarker(marker);
        } catch (ignoredNext) {
            marker = null;
        }
    }
    return rows;
}

function svfReadMarkerObjects(sequence) {
    var rows = [];
    var marker = null;
    try {
        marker = sequence.markers.getFirstMarker();
    } catch (ignoredFirst) {}
    var guard = 0;
    while (marker && guard < 10000) {
        rows.push({
            marker: marker,
            name: String(marker.name),
            comments: String(marker.comments),
            start: String(svfTicksNumber(marker.start.seconds))
        });
        guard += 1;
        try {
            marker = sequence.markers.getNextMarker(marker);
        } catch (ignoredNext) {
            marker = null;
        }
    }
    return rows;
}

function svfClipsRead(payload) {
    var started = new Date().getTime();
    var seq = svfRequireTargetSequence(payload.sequenceId, payload.sequenceName);
    var tracks = payload.tracks || [];
    if (!tracks.length) {
        var v;
        var a;
        for (v = 0; v < seq.videoTracks.numTracks; v++) tracks.push({ kind: "video", index: v });
        for (a = 0; a < seq.audioTracks.numTracks; a++) tracks.push({ kind: "audio", index: a });
    }
    var clips = [];
    for (var i = 0; i < tracks.length; i++) {
        var ref = tracks[i];
        var track = svfTrackByRef(seq, ref.kind, ref.index);
        for (var c = 0; c < track.clips.numItems; c++) {
            clips.push(svfClipToInfo(ref.kind, ref.index, track.clips[c]));
        }
    }
    return {
        requestId: String(payload.requestId || ""),
        batchIndex: Number(payload.batchIndex || 0),
        clips: clips,
        markers: svfReadMarkers(seq),
        transitions: svfReadTransitions(seq),
        applied: clips.length,
        counts: { read: clips.length },
        elapsedMs: new Date().getTime() - started
    };
}

function svfMarkersApply(payload) {
    var started = new Date().getTime();
    var seq = svfRequireTargetSequence(payload.sequenceId, payload.sequenceName);
    var rows = svfReadMarkerObjects(seq);
    var moved = 0;
    var deleted = 0;
    var added = 0;
    function findMarker(name, comments, from) {
        var wantName = String(name);
        var wantComments = String(comments);
        var wantFrom = String(from);
        for (var i = 0; i < rows.length; i++) {
            if (rows[i].name === wantName && rows[i].comments === wantComments && rows[i].start === wantFrom) {
                return i;
            }
        }
        return -1;
    }
    function removeRow(index) {
        if (typeof seq.markers.deleteMarker !== "function") {
            svfErr("markers_apply_failed", "the host does not expose marker deletion");
        }
        seq.markers.deleteMarker(rows[index].marker);
        rows.splice(index, 1);
    }
    function addMarker(name, comments, ticks) {
        var marker = seq.markers.createMarker(Number(ticks) / SVF_TPS);
        if (!marker) svfErr("markers_apply_failed", "createMarker returned null");
        marker.name = String(name);
        marker.comments = String(comments);
        rows.push({
            marker: marker,
            name: String(marker.name),
            comments: String(marker.comments),
            start: String(svfTicksNumber(marker.start.seconds))
        });
    }
    var deletes = payload.deletes || [];
    for (var d = 0; d < deletes.length; d++) {
        var delIndex = findMarker(deletes[d].name, deletes[d].comments, deletes[d].from);
        if (delIndex >= 0) {
            removeRow(delIndex);
            deleted += 1;
        }
    }
    var moves = payload.moves || [];
    for (var m = 0; m < moves.length; m++) {
        var moveIndex = findMarker(moves[m].name, moves[m].comments, moves[m].from);
        if (moveIndex < 0) {
            svfErr("marker_missing", "marker " + moves[m].name + " at " + moves[m].from + " was not found");
        }
        var moveName = String(moves[m].name);
        var moveComments = String(moves[m].comments);
        removeRow(moveIndex);
        addMarker(moveName, moveComments, moves[m].to);
        moved += 1;
    }
    var adds = payload.adds || [];
    for (var a = 0; a < adds.length; a++) {
        addMarker(adds[a].name, adds[a].comments, adds[a].start);
        added += 1;
    }
    if (payload.lastBatch && app.project && app.project.path) {
        app.project.save();
    }
    return {
        requestId: String(payload.requestId || ""),
        batchIndex: Number(payload.batchIndex || 0),
        applied: moved + deleted + added,
        counts: { markersMoved: moved, markersDeleted: deleted, markersAdded: added },
        elapsedMs: new Date().getTime() - started
    };
}

function svfRestoreClipItem(clip) {
    try {
        return clip.projectItem || null;
    } catch (ignoredItem) {
        return null;
    }
}

function svfRestoreBackupMatch(track, backupClip) {
    var wantName = String(backupClip.name);
    var wantIn = Number(svfClipInTicks(backupClip));
    var wantOut = Number(svfClipOutTicks(backupClip));
    for (var i = 0; i < track.clips.numItems; i++) {
        var candidate = track.clips[i];
        if (svfRestoreClipItem(candidate)) continue;
        if (String(candidate.name) !== wantName) continue;
        var cIn = Number(svfClipInTicks(candidate));
        var cOut = Number(svfClipOutTicks(candidate));
        if (cOut <= wantIn || cIn >= wantOut) continue;
        return candidate;
    }
    return null;
}

function svfRestoreFindWorkingClip(track, startTicks, requireItem) {
    var want = String(startTicks);
    for (var i = 0; i < track.clips.numItems; i++) {
        var clip = track.clips[i];
        if (svfClipStartTicks(clip) !== want) continue;
        var item = svfRestoreClipItem(clip);
        if (requireItem && !item) continue;
        return clip;
    }
    return null;
}

function svfRestoreQeItem(kind, index, clip) {
    if (typeof qe === "undefined" || !qe || !qe.project) return null;
    var qeSeq = qe.project.getActiveSequence();
    if (!qeSeq) return null;
    var qeTrack = kind === "video" ? qeSeq.getVideoTrackAt(index) : qeSeq.getAudioTrackAt(index);
    if (!qeTrack) return null;
    var want = Number(svfClipStartTicks(clip));
    for (var i = 0; i < qeTrack.numItems; i++) {
        var item = qeTrack.getItemAt(i);
        if (!item) continue;
        try {
            if (String(item.type) === "Empty") continue;
        } catch (ignoredType) {}
        var start = null;
        try {
            start = Number(item.start.ticks);
        } catch (ignoredTicks) {
            try {
                start = Math.round(Number(item.start.secs) * SVF_TPS);
            } catch (ignoredSecs) {}
        }
        if (start !== null && Math.abs(start - want) <= 2) return item;
    }
    return null;
}

function svfRestoreValueCopy(value) {
    if (value === null || typeof value === "undefined") return null;
    var kind = typeof value;
    if (kind === "number" || kind === "string" || kind === "boolean") return value;
    if (kind !== "object") return null;
    var i;
    if (typeof value.length === "number" && typeof value !== "string") {
        var list = [];
        for (i = 0; i < value.length; i++) list.push(svfRestoreValueCopy(value[i]));
        return list;
    }
    var row = {};
    try {
        for (var key in value) {
            if (typeof value[key] !== "function") row[String(key)] = svfRestoreValueCopy(value[key]);
        }
    } catch (ignoredForIn) {}
    return row;
}

function svfRestoreValueEqual(left, right) {
    if (left === right) return true;
    if (left === null || right === null) return false;
    if (typeof left === "undefined" || typeof right === "undefined") return false;
    if (typeof left !== "object" || typeof right !== "object") return false;
    var i;
    var leftList = typeof left.length === "number";
    var rightList = typeof right.length === "number";
    if (leftList || rightList) {
        if (!leftList || !rightList || left.length !== right.length) return false;
        for (i = 0; i < left.length; i++) {
            if (!svfRestoreValueEqual(left[i], right[i])) return false;
        }
        return true;
    }
    var leftKeys = [];
    var rightKeys = [];
    for (var lk in left) leftKeys.push(String(lk));
    for (var rk in right) rightKeys.push(String(rk));
    if (leftKeys.length !== rightKeys.length) return false;
    leftKeys.sort();
    rightKeys.sort();
    for (i = 0; i < leftKeys.length; i++) {
        if (leftKeys[i] !== rightKeys[i]) return false;
        if (!svfRestoreValueEqual(left[leftKeys[i]], right[rightKeys[i]])) return false;
    }
    return true;
}

function svfRestoreComponentProps(comp) {
    var props = [];
    for (var p = 0; p < comp.properties.numItems; p++) {
        var prop = comp.properties[p];
        var entry = {
            timeVarying: false,
            keys: [],
            hasValue: false,
            value: null
        };
        try {
            entry.timeVarying = Boolean(prop.isTimeVarying());
        } catch (ignoredTv) {}
        if (entry.timeVarying) {
            try {
                var keys = prop.getKeys();
                for (var k = 0; k < keys.length; k++) {
                    var sec = Number(keys[k].seconds);
                    var val = prop.getValueAtKey(sec);
                    if (typeof val !== "undefined") {
                        entry.keys.push({ seconds: sec, value: svfRestoreValueCopy(val) });
                    }
                }
            } catch (ignoredKeys) {}
            if (!entry.keys.length) {
                try {
                    var keyval = prop.getValue();
                    if (typeof keyval !== "undefined") {
                        entry.value = svfRestoreValueCopy(keyval);
                        entry.hasValue = true;
                    }
                } catch (ignoredKeyValue) {}
            }
        } else {
            try {
                var staticVal = prop.getValue();
                if (typeof staticVal !== "undefined") {
                    entry.value = svfRestoreValueCopy(staticVal);
                    entry.hasValue = true;
                }
            } catch (ignoredValue) {}
        }
        props.push(entry);
    }
    return props;
}

function svfRestoreComponentSnapshot(clip) {
    var rows = [];
    for (var c = 0; c < clip.components.numItems; c++) {
        var comp = clip.components[c];
        rows.push({
            matchName: String(comp.matchName),
            displayName: String(comp.displayName),
            props: svfRestoreComponentProps(comp)
        });
    }
    return rows;
}

function svfRestorePropMatches(left, right) {
    if (!left || !right) return false;
    if (Boolean(left.timeVarying) !== Boolean(right.timeVarying)) return false;
    if (Boolean(left.hasValue) !== Boolean(right.hasValue)) return false;
    if (left.hasValue && !svfRestoreValueEqual(left.value, right.value)) return false;
    var lk = left.keys || [];
    var rk = right.keys || [];
    if (lk.length !== rk.length) return false;
    for (var k = 0; k < lk.length; k++) {
        if (lk[k].seconds !== rk[k].seconds) return false;
        if (!svfRestoreValueEqual(lk[k].value, rk[k].value)) return false;
    }
    return true;
}

function svfRestorePropsMatch(left, right) {
    if (!left || !right) return false;
    if (left.length !== right.length) return false;
    for (var p = 0; p < left.length; p++) {
        if (!svfRestorePropMatches(left[p], right[p])) return false;
    }
    return true;
}

function svfRestoreCopyComponents(srcClip, dstClip, kind, ref) {
    var snapshots = svfRestoreComponentSnapshot(srcClip);
    var s;
    var c;
    var desiredByMatch = {};
    for (s = 0; s < snapshots.length; s++) {
        var desiredKey = snapshots[s].matchName;
        desiredByMatch[desiredKey] = (desiredByMatch[desiredKey] || 0) + 1;
    }
    for (var matchName in desiredByMatch) {
        var have = 0;
        for (c = 0; c < dstClip.components.numItems; c++) {
            if (String(dstClip.components[c].matchName) === matchName) have += 1;
        }
        var missing = desiredByMatch[matchName] - have;
        for (var addIndex = 0; addIndex < missing; addIndex++) {
            var displayName = matchName;
            for (s = 0; s < snapshots.length; s++) {
                if (snapshots[s].matchName === matchName) {
                    displayName = snapshots[s].displayName;
                    break;
                }
            }
            var qitem = svfRestoreQeItem(kind, ref.index, dstClip);
            if (!qitem) {
                svfErr("restore_clone_failed", "QE item is missing for effect " + displayName + " on " + ref.kind + " " + ref.index);
            }
            var effect = kind === "video"
                ? qe.project.getVideoEffectByName(displayName)
                : qe.project.getAudioEffectByName(displayName);
            if (!effect || !effect.name) {
                svfErr("restore_clone_failed", "effect handle is missing: " + displayName);
            }
            var added = kind === "video" ? qitem.addVideoEffect(effect) : qitem.addAudioEffect(effect);
            if (!added) {
                svfErr("restore_clone_failed", "could not add effect " + displayName);
            }
        }
    }
    var usedTargets = [];
    for (s = 0; s < snapshots.length; s++) {
        var target = null;
        for (c = 0; c < dstClip.components.numItems; c++) {
            if (usedTargets[c]) continue;
            if (String(dstClip.components[c].matchName) === snapshots[s].matchName) {
                target = dstClip.components[c];
                usedTargets[c] = true;
                break;
            }
        }
        if (!target) continue;
        var props = snapshots[s].props;
        var currentProps = svfRestoreComponentProps(target);
        // Most restored clips already carry their project item's default
        // components; skip no-op setValue calls that force expensive host
        // refresh work while still copying every modified value/keyframe.
        if (svfRestorePropsMatch(props, currentProps)) continue;
        for (var p = 0; p < props.length && p < target.properties.numItems; p++) {
            var desc = props[p];
            if (currentProps[p] && svfRestorePropMatches(desc, currentProps[p])) continue;
            var newProp = target.properties[p];
            if (desc.timeVarying && desc.keys.length) {
                try {
                    newProp.setTimeVarying(true);
                    for (var k = 0; k < desc.keys.length; k++) {
                        var keyTime = new Time();
                        keyTime.seconds = desc.keys[k].seconds;
                        newProp.addKey(keyTime);
                        newProp.setValueAtKey(keyTime, desc.keys[k].value);
                    }
                } catch (ignoredKeyCopy) {}
            } else if (desc.hasValue) {
                try {
                    newProp.setValue(desc.value, true);
                } catch (ignoredValueCopy) {}
            }
        }
    }
}

function svfRestoreClipKey(kind, index, clip) {
    var item = svfRestoreClipItem(clip);
    var itemName = "";
    try {
        itemName = item ? String(item.name || "") : "";
    } catch (ignoredItemName) {}
    return kind + ":" + index + ":" + svfClipStartTicks(clip) + ":" + svfClipEndTicks(clip) + ":" + String(clip.name) + ":" + itemName;
}

function svfRestoreOtherTrackClips(working, skipKind, skipIndex) {
    var rows = {};
    var v;
    var a;
    var i;
    for (v = 0; v < working.videoTracks.numTracks; v++) {
        if (skipKind === "video" && skipIndex === v) continue;
        var vt = working.videoTracks[v];
        for (i = 0; i < vt.clips.numItems; i++) {
            rows[svfRestoreClipKey("video", v, vt.clips[i])] = true;
        }
    }
    for (a = 0; a < working.audioTracks.numTracks; a++) {
        if (skipKind === "audio" && skipIndex === a) continue;
        var at = working.audioTracks[a];
        for (i = 0; i < at.clips.numItems; i++) {
            rows[svfRestoreClipKey("audio", a, at.clips[i])] = true;
        }
    }
    return rows;
}

function svfRestoreRemoveOtherTrackGhosts(working, skipKind, skipIndex, beforeRows) {
    var v;
    var a;
    for (v = 0; v < working.videoTracks.numTracks; v++) {
        if (skipKind === "video" && skipIndex === v) continue;
        var vt = working.videoTracks[v];
        for (var i = vt.clips.numItems - 1; i >= 0; i--) {
            var key = svfRestoreClipKey("video", v, vt.clips[i]);
            if (!beforeRows[key]) vt.clips[i].remove(false, false);
        }
    }
    for (a = 0; a < working.audioTracks.numTracks; a++) {
        if (skipKind === "audio" && skipIndex === a) continue;
        var at = working.audioTracks[a];
        for (var j = at.clips.numItems - 1; j >= 0; j--) {
            var akey = svfRestoreClipKey("audio", a, at.clips[j]);
            if (!beforeRows[akey]) at.clips[j].remove(false, false);
        }
    }
}

function svfRestoreRetrimGraphic(track, srcClip, workingClip) {
    var targetStart = Number(svfClipStartTicks(srcClip));
    var currentStart = Number(svfClipStartTicks(workingClip));
    if (currentStart !== targetStart) {
        var shift = new Time();
        shift.seconds = (targetStart - currentStart) / SVF_TPS;
        workingClip.move(shift);
    }
    workingClip.end = svfClipEndTicks(srcClip);
    workingClip.outPoint = svfClipOutTicks(srcClip);
    workingClip.inPoint = svfClipInTicks(srcClip);
    workingClip.end = svfClipEndTicks(srcClip);
    workingClip.name = String(srcClip.name);
    workingClip.disabled = Boolean(srcClip.disabled);
}

function svfRestoreNativeGraphicTemplate() {
    var appPath = String(app.path || "").replace(/\\/g, "/").replace(/\/$/, "");
    if (!appPath) return "";
    return appPath + "/Essential Graphics/Basic Title.mogrt";
}

function svfRestoreCreateGraphic(working, ref, wTrack, src) {
    if (ref.kind !== "video") {
        svfErr("restore_clone_failed", "non-insertable audio clip cannot be rebuilt: " + String(src.name));
    }
    var template = svfRestoreNativeGraphicTemplate();
    if (!template || !(new File(template)).exists) {
        svfErr("restore_clone_failed", "native graphic template Basic Title.mogrt is missing");
    }
    var otherBefore = svfRestoreOtherTrackClips(working, ref.kind, ref.index);
    var inserted = null;
    try {
        inserted = working.importMGT(template, "00:00:00:00", ref.index, 0);
    } catch (importError) {
        svfErr("restore_clone_failed", "could not import native graphic template on video " + ref.index + ": " + String(importError.message || importError));
    }
    if (!inserted) {
        svfErr("restore_clone_failed", "native graphic template did not insert on video " + ref.index);
    }
    svfRestoreRemoveOtherTrackGhosts(working, ref.kind, ref.index, otherBefore);
    var wantName = String(inserted.name || "");
    var created = null;
    for (var c = wTrack.clips.numItems - 1; c >= 0; c--) {
        var candidate = wTrack.clips[c];
        if (Number(svfClipStartTicks(candidate)) !== 0) continue;
        if (wantName && String(candidate.name) !== wantName) continue;
        created = candidate;
        break;
    }
    if (!created) {
        for (var c2 = 0; c2 < wTrack.clips.numItems; c2++) {
            if (Number(svfClipStartTicks(wTrack.clips[c2])) === 0) {
                created = wTrack.clips[c2];
                break;
            }
        }
    }
    if (!created) {
        svfErr("restore_clone_failed", "native graphic template clip not found after import on video " + ref.index);
    }
    svfRestoreRetrimGraphic(wTrack, src, created);
    var speed = 1;
    try {
        speed = Number(src.getSpeed());
    } catch (ignoredSpeed) {}
    if (speed !== 1) {
        var qGraphic = svfRestoreQeItem(ref.kind, ref.index, created);
        if (!qGraphic) svfErr("restore_clone_failed", "QE item missing for speed on " + String(src.name));
        var gDur = Number(created.duration.ticks);
        if (!qGraphic.setSpeed(speed, String(Math.round(gDur / speed)), false, true, false)) {
            svfErr("restore_clone_failed", "could not set speed on " + String(src.name));
        }
        created = svfRestoreFindWorkingClip(wTrack, svfClipStartTicks(src), false);
        if (!created) svfErr("restore_clone_failed", "native graphic missing after speed on " + String(src.name));
    }
    svfRestoreCopyComponents(src, created, ref.kind, ref);
    return created;
}


function svfRestoreComponentSignature(clip) {
    var parts = [];
    for (var c = 0; c < clip.components.numItems; c++) {
        var comp = clip.components[c];
        parts.push(String(comp.matchName));
    }
    return parts.join("|");
}

function svfRestoreGraphicMatchScore(record, srcClip) {
    if (!record || record.used) return -1;
    if (String(record.name) !== String(srcClip.name)) return -1;
    if (record.signature !== svfRestoreComponentSignature(srcClip)) return -1;
    var bIn = Number(svfClipInTicks(srcClip));
    var bOut = Number(svfClipOutTicks(srcClip));
    if (record.outTicks <= bIn || record.inTicks >= bOut) return -1;
    var backupStart = Number(svfClipStartTicks(srcClip));
    return Math.abs(record.originStart - backupStart);
}

function svfRestoreMoveGraphicsAway(working, tracks, locked, farSeconds) {
    var moved = {};
    for (var r = 0; r < tracks.length; r++) {
        var refRow = tracks[r];
        var key = refRow.kind + ":" + refRow.index;
        if (locked[key]) continue;
        var track = svfTrackByRef(working, refRow.kind, refRow.index);
        var preserved = [];
        var c;
        for (c = 0; c < track.clips.numItems; c++) {
            if (!svfRestoreClipItem(track.clips[c])) preserved.push(track.clips[c]);
        }
        var records = [];
        var cursor = farSeconds;
        for (var p = 0; p < preserved.length; p++) {
            var piece = preserved[p];
            var pieceStart = Number(piece.start.seconds);
            var pieceEnd = Number(piece.end.seconds);
            var originStart = Number(svfClipStartTicks(piece));
            var targetPosition = cursor;
            cursor += (pieceEnd - pieceStart) + 60;
            var moveTime = new Time();
            moveTime.seconds = targetPosition - pieceStart;
            piece.move(moveTime);
            records.push({
                start: Number(svfClipStartTicks(piece)),
                originStart: originStart,
                name: String(piece.name),
                signature: svfRestoreComponentSignature(piece),
                inTicks: Number(svfClipInTicks(piece)),
                outTicks: Number(svfClipOutTicks(piece)),
                used: false
            });
        }
        moved[key] = records;
    }
    return moved;
}

function svfRestoreSwapSafeNumber(value) {
    var number = Number(value);
    return isNaN(number) ? null : number;
}

function svfRestoreSwapBool(target, name) {
    try {
        return typeof target[name] === "function" ? Boolean(target[name]()) : null;
    } catch (ignored) {
        return null;
    }
}

function svfRestoreSwapBinPathForItem(item) {
    if (!item) return "";
    var raw = "";
    try {
        raw = String(item.treePath || "");
    } catch (ignoredTreePath) {}
    if (!raw) return "";
    var separator = raw.indexOf("\\") >= 0 ? "\\" : "/";
    var parts = raw.split(separator);
    var clean = [];
    for (var i = 0; i < parts.length; i++) {
        if (String(parts[i]) !== "") clean.push(String(parts[i]));
    }
    if (clean.length <= 1) return "";
    var bins = [];
    for (var j = 1; j < clean.length - 1; j++) bins.push(clean[j]);
    return bins.length ? bins.join("/") : "root";
}

function svfRestoreSwapFindBinForItem(targetNodeId) {
    var target = String(targetNodeId || "");
    if (!target) return null;
    var root = app.project.rootItem;
    function contains(children) {
        try {
            for (var i = 0; i < children.numItems; i++) {
                if (String(children[i].nodeId || "") === target) return true;
            }
        } catch (ignored) {}
        return false;
    }
    if (contains(root.children)) return root;
    function searchBin(bin) {
        var children = null;
        try {
            children = bin.children;
        } catch (ignoredChildren) {
            return null;
        }
        if (!children) return null;
        for (var c = 0; c < children.numItems; c++) {
            var child = children[c];
            if (!svfIsBinItem(child)) continue;
            if (contains(child.children)) return child;
            var nested = searchBin(child);
            if (nested) return nested;
        }
        return null;
    }
    return searchBin(root);
}

function svfRestoreSwapBinPath(targetNodeId) {
    var target = String(targetNodeId || "");
    if (!target) return "";
    var root = app.project.rootItem;
    function contains(children) {
        try {
            for (var i = 0; i < children.numItems; i++) {
                if (String(children[i].nodeId || "") === target) return true;
            }
        } catch (ignored) {}
        return false;
    }
    if (contains(root.children)) return "root";
    function search(bin, prefix) {
        var children = null;
        try {
            children = bin.children;
        } catch (ignored) {
            return "";
        }
        if (!children) return "";
        for (var c = 0; c < children.numItems; c++) {
            var child = children[c];
            if (!svfIsBinItem(child)) continue;
            var name = String(child.name || "");
            var next = prefix ? prefix + "/" + name : name;
            if (contains(child.children)) return next;
            var nested = search(child, next);
            if (nested) return nested;
        }
        return "";
    }
    return search(root, "");
}

function svfRestoreSwapFindBinByPath(pathValue) {
    var path = String(pathValue || "");
    if (!path) return null;
    var root = app.project.rootItem;
    if (path === "root") return root;
    var parts = path.split("/");
    var current = root;
    for (var p = 0; p < parts.length; p++) {
        var matches = svfChildBinsNamed(current, parts[p]);
        if (matches.length !== 1) return null;
        current = matches[0];
    }
    return current;
}

function svfRestoreSwapBinKey(bin) {
    if (!bin) return "";
    if (bin === app.project.rootItem) return "root";
    try {
        if (String(bin.nodeId || "")) return "node:" + String(bin.nodeId);
    } catch (ignoredBinNode) {}
    try {
        return "name:" + String(bin.name || "");
    } catch (ignoredBinName) {}
    return "";
}

function svfRestoreSwapClipItem(clip) {
    try {
        return clip.projectItem || null;
    } catch (ignoredItem) {
        return null;
    }
}

function svfRestoreSwapIsSequenceItem(item) {
    try {
        return !!item && typeof item.isSequence === "function" && item.isSequence();
    } catch (ignoredSeq) {
        return false;
    }
}

function svfRestoreSwapItemNodeId(item) {
    if (!item) return "";
    try {
        return String(item.nodeId || "");
    } catch (ignoredNode) {
        return "";
    }
}

function svfRestoreSwapSerialize(value, depth) {
    if (value === null || typeof value === "undefined") return "null";
    var kind = typeof value;
    if (kind === "string") return '"' + value + '"';
    if (kind === "number" || kind === "boolean") return String(value);
    if (kind === "function") return "";
    if (depth <= 0) return "[obj]";
    if (typeof value.length === "number" && typeof value !== "string") {
        var rows = [];
        for (var a = 0; a < value.length && a < 64; a++) {
            rows.push(svfRestoreSwapSerialize(value[a], depth - 1));
        }
        return "[" + rows.join(",") + "]";
    }
    var keys = [];
    try {
        for (var key in value) {
            if (typeof value[key] !== "function") keys.push(String(key));
        }
    } catch (ignoredKeys) {}
    keys.sort();
    var parts = [];
    for (var k = 0; k < keys.length; k++) {
        var item = null;
        try {
            item = value[keys[k]];
        } catch (ignoredGet) {
            continue;
        }
        parts.push(keys[k] + ":" + svfRestoreSwapSerialize(item, depth - 1));
    }
    return "{" + parts.join(",") + "}";
}

function svfRestoreSwapSettings(seq) {
    try {
        if (typeof seq.getSettings === "function") {
            return svfRestoreSwapSerialize(seq.getSettings(), 4);
        }
    } catch (ignoredSettings) {}
    return "";
}

function svfRestoreSwapTrackRows(seq) {
    var out = { video: [], audio: [] };
    var kinds = ["video", "audio"];
    for (var k = 0; k < kinds.length; k++) {
        var tracks = kinds[k] === "video" ? seq.videoTracks : seq.audioTracks;
        for (var i = 0; i < tracks.numTracks; i++) {
            var track = tracks[i];
            out[kinds[k]].push({
                index: i,
                name: String(track.name),
                locked: svfRestoreSwapBool(track, "isLocked"),
                targeted: svfRestoreSwapBool(track, "isTargeted"),
                muted: svfRestoreSwapBool(track, "isMuted")
            });
        }
    }
    return out;
}

function svfRestoreSwapCaptionRows(seq) {
    var list = null;
    try {
        if (seq.captionTracks) list = seq.captionTracks;
    } catch (ignoredProp) {}
    if (!list) {
        try {
            if (typeof seq.getCaptionTracks === "function") list = seq.getCaptionTracks();
        } catch (ignoredGetter) {}
    }
    if (!list) return { supported: false, rows: [] };
    var rows = [];
    var count = 0;
    try {
        count = Number(list.numTracks !== undefined ? list.numTracks : list.length);
    } catch (ignoredCount) {}
    if (isNaN(count)) count = 0;
    for (var i = 0; i < count; i++) {
        var track = null;
        try {
            track = list[i];
        } catch (ignoredTrack) {}
        if (!track) continue;
        var row = { index: i, name: "", locked: null, clips: null };
        try {
            row.name = String(track.name || "");
        } catch (ignoredName) {}
        row.locked = svfRestoreSwapBool(track, "isLocked");
        try {
            if (track.clips && typeof track.clips.numItems === "number") {
                row.clips = track.clips.numItems;
            }
        } catch (ignoredClips) {}
        rows.push(row);
    }
    return { supported: true, rows: rows };
}

function svfRestoreSwapSnapshot(seq) {
    if (!seq) return null;
    var item = null;
    try {
        item = seq.projectItem || null;
    } catch (ignoredItem) {}
    var itemNode = svfRestoreSwapItemNodeId(item);
    var snap = {
        sequenceId: String(seq.sequenceID),
        name: String(seq.name),
        itemNodeId: itemNode,
        binPath: svfRestoreSwapBinPathForItem(item),
        label: null,
        projectMetadata: null,
        editableColumns: "",
        xmpMetadata: null,
        settings: svfRestoreSwapSettings(seq),
        inPoint: null,
        outPoint: null,
        workAreaEnabled: null,
        workAreaIn: null,
        workAreaOut: null,
        playerSeconds: null,
        markers: [],
        captionSupported: false,
        captions: [],
        tracks: { video: [], audio: [] }
    };
    if (item) {
        try {
            if (typeof item.getColorLabel === "function") snap.label = Number(item.getColorLabel());
        } catch (ignoredLabel) {}
        try {
            if (typeof item.getProjectMetadata === "function") snap.projectMetadata = String(item.getProjectMetadata());
        } catch (ignoredMeta) {}
        snap.editableColumns = svfRestoreSwapEditableColumns(item);
        try {
            if (typeof item.getXMPMetadata === "function") snap.xmpMetadata = String(item.getXMPMetadata());
        } catch (ignoredXmp) {}
    }
    try {
        if (typeof seq.getInPoint === "function") snap.inPoint = svfRestoreSwapSafeNumber(seq.getInPoint());
    } catch (ignoredIn) {}
    try {
        if (typeof seq.getOutPoint === "function") snap.outPoint = svfRestoreSwapSafeNumber(seq.getOutPoint());
    } catch (ignoredOut) {}
    try {
        if (typeof seq.isWorkAreaEnabled === "function") snap.workAreaEnabled = Boolean(seq.isWorkAreaEnabled());
    } catch (ignoredWaEnabled) {}
    try {
        if (typeof seq.getWorkAreaInPoint === "function") snap.workAreaIn = svfRestoreSwapSafeNumber(seq.getWorkAreaInPoint());
    } catch (ignoredWaIn) {}
    try {
        if (typeof seq.getWorkAreaOutPoint === "function") snap.workAreaOut = svfRestoreSwapSafeNumber(seq.getWorkAreaOutPoint());
    } catch (ignoredWaOut) {}
    try {
        if (typeof seq.getPlayerPosition === "function") {
            var position = seq.getPlayerPosition();
            if (position) snap.playerSeconds = svfRestoreSwapSafeNumber(position.seconds);
        }
    } catch (ignoredPlayer) {}
    try {
        snap.markers = svfReadMarkers(seq);
    } catch (ignoredMarkers) {}
    var captions = svfRestoreSwapCaptionRows(seq);
    snap.captionSupported = captions.supported;
    snap.captions = captions.rows;
    snap.tracks = svfRestoreSwapTrackRows(seq);
    return snap;
}

function svfRestoreSwapNear(left, right, tolerance) {
    if (left === null || typeof left === "undefined") return right === null || typeof right === "undefined";
    if (right === null || typeof right === "undefined") return false;
    var limit = tolerance === undefined ? 0.001 : tolerance;
    return Math.abs(Number(left) - Number(right)) <= limit;
}

function svfRestoreSwapSameText(left, right) {
    return String(left === null || typeof left === "undefined" ? "" : left) === String(right === null || typeof right === "undefined" ? "" : right);
}

function svfRestoreSwapSameJson(left, right) {
    var a = "";
    var b = "";
    try {
        a = JSON.stringify(left);
    } catch (ignoredA) {
        a = String(left);
    }
    try {
        b = JSON.stringify(right);
    } catch (ignoredB) {
        b = String(right);
    }
    return a === b;
}

function svfRestoreSwapSetPlayer(seq, seconds) {
    // Premiere's Sequence.setPlayerPosition expects a tick count string
    // (not a timecode string and not a Time object).
    seq.setPlayerPosition(svfTicks(seconds));
}

function svfRestoreSwapEditableFieldIds(item) {
    var fallback = [
        "Column.PropertyText.Description",
        "Column.Intrinsic.LogNote",
        "Column.PropertyText.Status",
        "Column.PropertyText.Scene",
        "Column.PropertyText.Shot"
    ];
    if (!item || typeof item.getProjectColumnsMetadata !== "function") return fallback;
    try {
        var rows = JSON.parse(String(item.getProjectColumnsMetadata()));
        var ids = [];
        for (var i = 0; i < rows.length; i++) {
            var id = String(rows[i].ColumnID || "");
            if (!id || id.indexOf("Column.Intrinsic.") === 0 || id === "Column.PropertyText.Label") continue;
            ids.push(id);
        }
        return ids.length ? ids : fallback;
    } catch (ignoredColumns) {
        return fallback;
    }
}

function svfRestoreSwapEditableColumns(item) {
    if (!item || typeof item.getProjectColumnsMetadata !== "function") return "";
    try {
        var rows = JSON.parse(String(item.getProjectColumnsMetadata()));
        var out = [];
        for (var i = 0; i < rows.length; i++) {
            var id = String(rows[i].ColumnID || "");
            if (!id || id.indexOf("Column.Intrinsic.") === 0 || id === "Column.PropertyText.Label") continue;
            out.push(id + "=" + String(rows[i].ColumnValue || ""));
        }
        return out.join("|");
    } catch (ignoredColumns) {
        return "";
    }
}

function svfRestoreSwapStripIntrinsicMetadata(metadata) {
    var text = String(metadata || "");
    try {
        text = text.replace(
            /<premierePrivateProjectMetaData:Column\.Intrinsic\.[^>]*>[^<]*<\/premierePrivateProjectMetaData:Column\.Intrinsic\.[^>]*>/g,
            ""
        );
    } catch (ignoredStrip) {}
    return text;
}

function svfRestoreSwapCopyIdentity(oldSeq, backupSeq, details) {
    var oldSnap = svfRestoreSwapSnapshot(oldSeq);
    var oldItem = null;
    var backupItem = null;
    try {
        oldItem = oldSeq.projectItem || null;
    } catch (ignoredOldItem) {}
    try {
        backupItem = backupSeq.projectItem || null;
    } catch (ignoredBackupItem) {}
    if (oldItem && backupItem) {
        try {
            if (typeof oldItem.getColorLabel === "function" && typeof backupItem.setColorLabel === "function") {
                var oldLabel = Number(oldItem.getColorLabel());
                var backupLabel = Number(backupItem.getColorLabel());
                if (!isNaN(oldLabel) && !isNaN(backupLabel) && oldLabel !== backupLabel) {
                    backupItem.setColorLabel(oldLabel);
                }
            }
        } catch (labelError) {
            details.push("label copy: " + String(labelError.message || labelError));
        }
        try {
            if (typeof oldItem.getProjectMetadata === "function" && typeof backupItem.setProjectMetadata === "function") {
                var oldEditable = svfRestoreSwapEditableColumns(oldItem);
                var backupEditable = svfRestoreSwapEditableColumns(backupItem);
                if (oldEditable !== backupEditable) {
                    // setProjectMetadata(metadata, fieldNames): only the
                    // editable description/note columns are copied; intrinsic
                    // fields (name, media duration) follow the backup baseline
                    // and the rename.
                    backupItem.setProjectMetadata(
                        String(oldItem.getProjectMetadata()),
                        svfRestoreSwapEditableFieldIds(oldItem)
                    );
                }
            }
        } catch (metaError) {
            details.push("project metadata copy: " + String(metaError.message || metaError));
        }
        try {
            if (typeof oldItem.getXMPMetadata === "function" && typeof backupItem.setXMPMetadata === "function") {
                var oldXmp = String(oldItem.getXMPMetadata());
                var backupXmp = String(backupItem.getXMPMetadata());
                if (oldXmp !== backupXmp) backupItem.setXMPMetadata(oldXmp);
            }
        } catch (xmpError) {
            details.push("xmp metadata copy: " + String(xmpError.message || xmpError));
        }
    }
    var kinds = ["video", "audio"];
    for (var k = 0; k < kinds.length; k++) {
        var oldTracks = kinds[k] === "video" ? oldSeq.videoTracks : oldSeq.audioTracks;
        var backupTracks = kinds[k] === "video" ? backupSeq.videoTracks : backupSeq.audioTracks;
        var count = Math.min(oldTracks.numTracks, backupTracks.numTracks);
        for (var i = 0; i < count; i++) {
            var oldTrack = oldTracks[i];
            var backupTrack = backupTracks[i];
            var oldName = String(oldTrack.name);
            if (String(backupTrack.name) !== oldName) {
                try {
                    backupTrack.name = oldName;
                } catch (nameError) {
                    details.push(kinds[k] + " track " + i + " name copy: " + String(nameError.message || nameError));
                }
            }
            var oldLocked = svfRestoreSwapBool(oldTrack, "isLocked");
            if (oldLocked !== null && typeof backupTrack.setLocked === "function" && svfRestoreSwapBool(backupTrack, "isLocked") !== oldLocked) {
                try {
                    backupTrack.setLocked(oldLocked ? 1 : 0);
                } catch (lockError) {
                    details.push(kinds[k] + " track " + i + " lock copy: " + String(lockError.message || lockError));
                }
            }
            var oldTargeted = svfRestoreSwapBool(oldTrack, "isTargeted");
            if (oldTargeted !== null && typeof backupTrack.setTargeted === "function" && svfRestoreSwapBool(backupTrack, "isTargeted") !== oldTargeted) {
                try {
                    backupTrack.setTargeted(oldTargeted ? 1 : 0);
                } catch (targetError) {
                    details.push(kinds[k] + " track " + i + " targeting copy: " + String(targetError.message || targetError));
                }
            }
            var oldMuted = svfRestoreSwapBool(oldTrack, "isMuted");
            if (oldMuted !== null && typeof backupTrack.setMute === "function" && svfRestoreSwapBool(backupTrack, "isMuted") !== oldMuted) {
                try {
                    backupTrack.setMute(oldMuted ? 1 : 0);
                } catch (muteError) {
                    details.push(kinds[k] + " track " + i + " output copy: " + String(muteError.message || muteError));
                }
            }
        }
    }
    return oldSnap;
}

function svfRestoreSwapCompareIdentity(oldSnap, backupBaseline, backupSeq, details) {
    var backupSnap = svfRestoreSwapSnapshot(backupSeq);
    var editableSame = oldSnap.editableColumns === backupSnap.editableColumns;
    // The metadata document also carries timeline extents derived from the
    // restored content (backup baseline); the user-editable description and
    // note columns must match the working sequence.
    var metadataSame = editableSame;
    if (!metadataSame) {
        details.push("project metadata columns differ: " + oldSnap.editableColumns + " vs " + backupSnap.editableColumns);
    }
    var workAreaSame =
        backupBaseline.workAreaEnabled === backupSnap.workAreaEnabled &&
        svfRestoreSwapNear(backupBaseline.workAreaIn, backupSnap.workAreaIn) &&
        svfRestoreSwapNear(backupBaseline.workAreaOut, backupSnap.workAreaOut);
    if (!workAreaSame) {
        details.push(
            "work area changed from backup baseline: " +
                String(backupBaseline.workAreaEnabled) + "/" + String(backupBaseline.workAreaIn) + "/" + String(backupBaseline.workAreaOut) +
                " vs " +
                String(backupSnap.workAreaEnabled) + "/" + String(backupSnap.workAreaIn) + "/" + String(backupSnap.workAreaOut)
        );
    }
    var binSame = oldSnap.binPath === backupSnap.binPath;
    if (!binSame) {
        details.push("bin path changed: " + String(oldSnap.binPath) + " vs " + String(backupSnap.binPath));
    }
    return {
        compared: true,
        binSame: binSame,
        labelSame: oldSnap.label === backupSnap.label || (oldSnap.label === null && backupSnap.label === null),
        metadataSame: metadataSame,
        xmpSame: svfRestoreSwapSameText(oldSnap.xmpMetadata, backupSnap.xmpMetadata),
        settingsSame: backupBaseline.settings === backupSnap.settings,
        inOutSame: svfRestoreSwapNear(backupBaseline.inPoint, backupSnap.inPoint) && svfRestoreSwapNear(backupBaseline.outPoint, backupSnap.outPoint),
        workAreaSame: workAreaSame,
        captionTracksSame:
            backupBaseline.captionSupported === backupSnap.captionSupported &&
            svfRestoreSwapSameJson(backupBaseline.captions, backupSnap.captions),
        trackFlagsSame: svfRestoreSwapSameJson(oldSnap.tracks, backupSnap.tracks),
        playerSame: svfRestoreSwapNear(oldSnap.playerSeconds, backupSnap.playerSeconds, 0.05),
        details: details
    };
}

function svfRestoreSwapIdentityFailed(identity) {
    if (!identity || !identity.compared) return "";
    var rows = [];
    if (!identity.binSame) rows.push("bin");
    if (!identity.labelSame) rows.push("label");
    if (!identity.metadataSame) rows.push("projectMetadata");
    if (!identity.xmpSame) rows.push("xmpMetadata");
    if (!identity.settingsSame) rows.push("settings");
    if (!identity.inOutSame) rows.push("inOut");
    if (!identity.workAreaSame) rows.push("workArea");
    if (!identity.captionTracksSame) rows.push("captionTracks");
    if (!identity.trackFlagsSame) rows.push("trackFlags");
    if (!identity.playerSame) rows.push("playhead");
    return rows.join(", ");
}

function svfRestoreSwapMoveToOldBin(oldSeq, backupSeq, sequenceBinPath, details) {
    if (!backupSeq || !backupSeq.projectItem) return false;
    var recordedPath = String(sequenceBinPath || "");
    var currentPath = svfRestoreSwapBinPathForItem(backupSeq.projectItem);
    var oldPath = "";
    if (oldSeq && oldSeq.projectItem) {
        oldPath = svfRestoreSwapBinPathForItem(oldSeq.projectItem);
    }
    var targetPath = recordedPath || oldPath;
    if (!targetPath && oldSeq && oldSeq.projectItem && backupSeq && backupSeq.projectItem) {
        var oldBinFallback = svfRestoreSwapFindBinForItem(svfRestoreSwapItemNodeId(oldSeq.projectItem));
        if (oldBinFallback) {
            try {
                targetPath = oldBinFallback === app.project.rootItem ? "root" : String(oldBinFallback.name || "");
            } catch (ignoredFallbackPath) {}
        }
    }
    if (!targetPath) {
        details.push("bin target not found" + (recordedPath ? ": " + recordedPath : ""));
        return false;
    }
    if (currentPath && currentPath === targetPath) return true;
    var target = svfRestoreSwapFindBinByPath(targetPath);
    if (!target && oldSeq && oldSeq.projectItem) {
        target = svfRestoreSwapFindBinForItem(svfRestoreSwapItemNodeId(oldSeq.projectItem));
    }
    if (!target) {
        details.push("bin target not found: " + targetPath);
        return false;
    }
    try {
        if (backupSeq.projectItem.moveBin(target) === false) {
            details.push("bin move returned false");
            return false;
        }
    } catch (moveError) {
        details.push("bin move: " + String(moveError.message || moveError));
        return false;
    }
    var afterPath = svfRestoreSwapBinPathForItem(backupSeq.projectItem);
    if (afterPath) {
        if (afterPath !== targetPath) {
            details.push("bin move verification failed: " + targetPath + " vs " + afterPath);
            return false;
        }
    } else {
        var backupNode = svfRestoreSwapItemNodeId(backupSeq.projectItem);
        var afterBin = svfRestoreSwapFindBinForItem(backupNode);
        if (svfRestoreSwapBinKey(target) !== svfRestoreSwapBinKey(afterBin)) {
            details.push("bin move verification failed");
            return false;
        }
    }
    return true;
}

function svfRestoreSwapLocate(payload) {
    var oldId = String(payload.sequenceId || "");
    var workingName = String(payload.sequenceName || "");
    var backupName = String(payload.backupName || "");
    var backupSeqId = payload.backupSequenceId ? String(payload.backupSequenceId) : "";
    var oldSeq = oldId ? svfFindSequenceById(oldId) : null;
    var backupSeq = null;
    if (backupSeqId) {
        backupSeq = svfFindSequenceById(backupSeqId);
    } else {
        if (backupName) backupSeq = svfFindSequenceUniqueByName(backupName);
        if (!backupSeq && !oldSeq && workingName) backupSeq = svfFindSequenceUniqueByName(workingName);
    }
    return {
        oldSeq: oldSeq,
        backupSeq: backupSeq,
        oldId: oldId,
        backupSeqId: backupSeqId,
        workingName: workingName,
        backupName: backupName
    };
}

function svfRestoreSwapRepointAll(oldSeq, backupSeq) {
    var oldNode = oldSeq && oldSeq.projectItem ? svfRestoreSwapItemNodeId(oldSeq.projectItem) : "";
    var backupNode = backupSeq && backupSeq.projectItem ? svfRestoreSwapItemNodeId(backupSeq.projectItem) : "";
    if (!backupNode) svfErr("backup_missing", "backup sequence has no project item");
    var timed = new Date().getTime();
    var checked = 0;
    var repointed = 0;
    var existing = 0;
    var errors = [];
    var unresolved = [];
    var oldId = oldSeq ? String(oldSeq.sequenceID) : "";
    var backupId = backupSeq ? String(backupSeq.sequenceID) : "";
    for (var si = 0; si < app.project.sequences.numSequences; si++) {
        var seq = app.project.sequences[si];
        var sid = String(seq.sequenceID);
        if (sid === oldId || sid === backupId) continue;
        for (var kindIndex = 0; kindIndex < 2; kindIndex++) {
            var tracks = kindIndex === 0 ? seq.videoTracks : seq.audioTracks;
            var kind = kindIndex === 0 ? "video" : "audio";
            for (var ti = 0; ti < tracks.numTracks; ti++) {
                var track = tracks[ti];
                for (var ci = 0; ci < track.clips.numItems; ci++) {
                    var clip = track.clips[ci];
                    var item = svfRestoreSwapClipItem(clip);
                    if (!svfRestoreSwapIsSequenceItem(item)) continue;
                    var node = svfRestoreSwapItemNodeId(item);
                    if (oldNode && node === oldNode) {
                        checked += 1;
                        var originalName = String(clip.name);
                        var originalDisabled = Boolean(clip.disabled);
                        try {
                            clip.projectItem = backupSeq.projectItem;
                            if (String(clip.name) !== originalName) clip.name = originalName;
                            if (Boolean(clip.disabled) !== originalDisabled) clip.disabled = originalDisabled;
                            var afterItem = svfRestoreSwapClipItem(clip);
                            if (svfRestoreSwapItemNodeId(afterItem) === backupNode) {
                                repointed += 1;
                            } else {
                                unresolved.push(
                                    seq.name +
                                        " " +
                                        kind +
                                        " " +
                                        ti +
                                        " " +
                                        originalName +
                                        ": still points to old item"
                                );
                            }
                        } catch (repointError) {
                            errors.push(
                                seq.name +
                                    " " +
                                    kind +
                                    " " +
                                    ti +
                                    " " +
                                    originalName +
                                    ": " +
                                    String(repointError.message || repointError)
                            );
                            unresolved.push(originalName);
                        }
                    } else if (node === backupNode) {
                        checked += 1;
                        existing += 1;
                    }
                }
            }
        }
    }
    return {
        checked: checked,
        repointed: repointed,
        existing: existing,
        unresolved: unresolved,
        errors: errors,
        elapsedMs: new Date().getTime() - timed
    };
}

function svfRestoreSwapCleanupBins() {
    var cleanup = { backupsDeleted: false, svaraDeleted: false, errors: [] };
    try {
        var root = app.project.rootItem;
        var svaraBins = svfChildBinsNamed(root, "SvaraFlow");
        for (var s = 0; s < svaraBins.length; s++) {
            var svara = svaraBins[s];
            var backupBins = svfChildBinsNamed(svara, "Backups");
            for (var b = 0; b < backupBins.length; b++) {
                var backups = backupBins[b];
                var backupsEmpty = false;
                try {
                    backupsEmpty = backups.children.numItems === 0;
                } catch (ignoredBackupsChildren) {}
                if (!backupsEmpty) {
                    cleanup.errors.push("Backups bin is not empty");
                    continue;
                }
                try {
                    if (backups.deleteBin() !== false) {
                        cleanup.backupsDeleted = true;
                    } else {
                        cleanup.errors.push("Backups bin was not deleted");
                    }
                } catch (ignoredDeleteBackups) {
                    cleanup.errors.push("backups: " + String(ignoredDeleteBackups.message || ignoredDeleteBackups));
                }
            }
            var svaraEmpty = false;
            try {
                svaraEmpty = svara.children.numItems === 0;
            } catch (ignoredSvaraChildren) {}
            if (!svaraEmpty) {
                cleanup.errors.push("SvaraFlow bin is not empty");
                continue;
            }
            try {
                if (svara.deleteBin() !== false) {
                    cleanup.svaraDeleted = true;
                } else {
                    cleanup.errors.push("SvaraFlow bin was not deleted");
                }
            } catch (ignoredDeleteSvara) {
                cleanup.errors.push("svara: " + String(ignoredDeleteSvara.message || ignoredDeleteSvara));
            }
        }
    } catch (cleanupError) {
        cleanup.errors.push(String(cleanupError.message || cleanupError));
    }
    return cleanup;
}

function svfRestoreSwap(payload) {
    var started = new Date().getTime();
    var phase = String(payload.phase || "");
    var sequenceBinPath = payload.sequenceBinPath ? String(payload.sequenceBinPath) : "";
    var timings = {
        findMs: 0,
        renameMs: 0,
        metadataMs: 0,
        moveMs: 0,
        repointMs: 0,
        deleteMs: 0,
        cleanupMs: 0,
        activateMs: 0,
        verifyMs: 0,
        saveMs: 0
    };
    var findStarted = new Date().getTime();
    var located = svfRestoreSwapLocate(payload);
    var oldSeq = located.oldSeq;
    var backupSeq = located.backupSeq;
    var oldId = located.oldId;
    var workingName = located.workingName;
    var backupName = located.backupName;
    var backupSeqId = located.backupSeqId;
    timings.findMs = new Date().getTime() - findStarted;

    if (phase !== "prepare" && !backupSeq) {
        svfErr(
            "backup_missing",
            "backup sequence " +
                (backupSeqId || backupName) +
                " is missing" +
                (oldSeq ? "" : " and the working sequence is also missing")
        );
    }
    var refs = {
        checked: 0,
        repointed: 0,
        existing: 0,
        unresolved: [],
        errors: [],
        elapsedMs: 0
    };
    var oldDeleted = false;
    var movedToBin = false;
    var projectSaved = false;
    var timelineOpen = false;
    var activeSequenceId = null;
    var playerRestored = null;
    var oldPlayerSeconds = null;
    var identity = null;
    var cleanup = { backupsDeleted: false, svaraDeleted: false, errors: [] };

    if (phase === "prepare") {
        if (!oldSeq && !backupSeq) {
            svfErr("backup_missing", "neither working nor backup sequence exists");
        }
        if (oldSeq && backupSeq && String(oldSeq.sequenceID) === String(backupSeq.sequenceID)) {
            svfErr("restore_swap_invalid", "working and backup are the same sequence");
        }
        var prepDetails = [];
        if (oldSeq) {
            var oldSnapPrep = svfRestoreSwapSnapshot(oldSeq);
            oldPlayerSeconds = oldSnapPrep.playerSeconds;
        }
        if (oldSeq && backupSeq) {
            var moveStarted = new Date().getTime();
            movedToBin = svfRestoreSwapMoveToOldBin(oldSeq, backupSeq, sequenceBinPath, prepDetails);
            timings.moveMs = new Date().getTime() - moveStarted;
            if (!movedToBin) {
                svfErr(
                    "restore_bin_move_failed",
                    "could not move the backup into the working bin: " +
                        (prepDetails.join("; ") || "target bin missing")
                );
            }
        }
    } else if (phase === "rename") {
        if (!backupSeq) svfErr("backup_missing", "backup sequence is missing");
        var oldWasName = oldSeq ? String(oldSeq.name) : "";
        var oldItemWasName = oldSeq && oldSeq.projectItem ? String(oldSeq.projectItem.name) : "";
        var backupWasName = String(backupSeq.name);
        var backupItemWasName = backupSeq.projectItem ? String(backupSeq.projectItem.name) : "";
        var renameDetails = [];
        var oldSnap = null;
        var backupBaseline = svfRestoreSwapSnapshot(backupSeq);
        if (oldSeq) {
            var metadataStarted = new Date().getTime();
            oldSnap = svfRestoreSwapCopyIdentity(oldSeq, backupSeq, renameDetails);
            oldPlayerSeconds = oldSnap.playerSeconds;
            timings.metadataMs = new Date().getTime() - metadataStarted;
            var moveStart = new Date().getTime();
            movedToBin = svfRestoreSwapMoveToOldBin(oldSeq, backupSeq, sequenceBinPath, renameDetails);
            timings.moveMs = timings.moveMs + (new Date().getTime() - moveStart);
        }
        var renameStarted = new Date().getTime();
        if (oldSeq && String(oldSeq.name) === workingName) {
            var stamp = new Date().getTime();
            var tempName = workingName + " SvaraFlow restore old " + stamp;
            var suffix = 1;
            while (svfSequenceNameExists(tempName)) {
                suffix += 1;
                tempName = workingName + " SvaraFlow restore old " + stamp + "-" + suffix;
            }
            oldSeq.name = tempName;
            try {
                if (oldSeq.projectItem) oldSeq.projectItem.name = tempName;
            } catch (ignoredOldItemRename) {}
        }
        if (String(backupSeq.name) !== workingName) {
            backupSeq.name = workingName;
        }
        try {
            if (backupSeq.projectItem && String(backupSeq.projectItem.name) !== workingName) {
                backupSeq.projectItem.name = workingName;
            }
        } catch (ignoredBackupItemRename) {}
        if (String(backupSeq.name) !== workingName) {
            svfErr("restore_swap_rename_failed", "restored sequence could not take the working name");
        }
        timings.renameMs = new Date().getTime() - renameStarted;
        if (oldSeq && oldSnap) {
            var activateStarted = new Date().getTime();
            try {
                if (oldSnap.playerSeconds !== null) {
                    svfRestoreSwapSetPlayer(backupSeq, oldSnap.playerSeconds);
                }
            } catch (playerCopyError) {
                renameDetails.push("playhead copy: " + String(playerCopyError.message || playerCopyError));
            }
            timings.activateMs = new Date().getTime() - activateStarted;
            var verifyStarted = new Date().getTime();
            identity = svfRestoreSwapCompareIdentity(oldSnap, backupBaseline, backupSeq, renameDetails);
            timings.verifyMs = new Date().getTime() - verifyStarted;
            var failedFields = svfRestoreSwapIdentityFailed(identity);
            if (failedFields) {
                // Roll the rename back so a failed identity check leaves the
                // working sequence exactly as it was before the restore.
                try {
                    oldSeq.name = oldWasName;
                    if (oldSeq.projectItem && oldItemWasName) oldSeq.projectItem.name = oldItemWasName;
                    backupSeq.name = backupWasName;
                    if (backupSeq.projectItem && backupItemWasName) backupSeq.projectItem.name = backupItemWasName;
                    app.project.openSequence(oldSeq.sequenceID);
                } catch (ignoredRollback) {}
                svfErr(
                    "restore_identity_mismatch",
                    "identity fields did not match after copy: " +
                        failedFields +
                        (renameDetails.length ? " (" + renameDetails.join("; ") + ")" : "")
                );
            }
            movedToBin = movedToBin || String(svfRestoreSwapBinPath(svfRestoreSwapItemNodeId(backupSeq.projectItem))) === String(svfRestoreSwapBinPath(svfRestoreSwapItemNodeId(oldSeq.projectItem)));
            if (!movedToBin) {
                svfErr("restore_bin_move_failed", "backup sequence was not moved to the working bin");
            }
        }
    } else if (phase === "repoint") {
        if (!backupSeq) svfErr("backup_missing", "backup sequence is missing");
        refs = svfRestoreSwapRepointAll(oldSeq, backupSeq);
        timings.repointMs = refs.elapsedMs;
        if (refs.errors.length || refs.unresolved.length) {
            svfErr(
                "restore_reference_repoint_failed",
                "could not re-point all nested clips: " +
                    String(refs.errors.join("; ") || refs.unresolved.join("; "))
            );
        }
    } else if (phase === "delete") {
        if (!backupSeq) svfErr("backup_missing", "backup sequence is missing");
        if (oldSeq) {
            // The repoint phase verified every nested reference it re-pointed;
            // the project was not edited between that host call and this one.
            var deleteStarted = new Date().getTime();
            try {
                app.project.openSequence(backupSeq.sequenceID);
            } catch (ignoredOpenBeforeDelete) {}
            try {
                $.sleep(250);
            } catch (ignoredSleep) {}
            try {
                app.project.deleteSequence(oldSeq);
                oldDeleted = true;
                oldSeq = null;
            } catch (deleteError) {
                svfErr(
                    "restore_swap_delete_failed",
                    "could not delete the old working sequence: " +
                        String(deleteError.message || deleteError)
                );
            }
            timings.deleteMs = new Date().getTime() - deleteStarted;
        }
        var cleanupStarted = new Date().getTime();
        cleanup = svfRestoreSwapCleanupBins();
        timings.cleanupMs = new Date().getTime() - cleanupStarted;
    } else if (phase === "finalize") {
        if (oldSeq && !backupSeq) {
            svfErr("backup_missing", "backup sequence is missing at finalize");
        }
        if (oldSeq && backupSeq) {
            refs = svfRestoreSwapRepointAll(oldSeq, backupSeq);
            timings.repointMs = refs.elapsedMs;
            if (refs.errors.length || refs.unresolved.length) {
                svfErr(
                    "restore_reference_repoint_failed",
                    "could not re-point all nested clips before finalize: " +
                        String(refs.errors.join("; ") || refs.unresolved.join("; "))
                );
            }
            var deleteStarted2 = new Date().getTime();
            try {
                app.project.openSequence(backupSeq.sequenceID);
            } catch (ignoredOpen2) {}
            try {
                $.sleep(250);
            } catch (ignoredSleep2) {}
            try {
                app.project.deleteSequence(oldSeq);
                oldDeleted = true;
                oldSeq = null;
            } catch (deleteError2) {
                svfErr(
                    "restore_swap_delete_failed",
                    "could not delete the old working sequence: " +
                        String(deleteError2.message || deleteError2)
                );
            }
            timings.deleteMs = new Date().getTime() - deleteStarted2;
            var cleanupStarted2 = new Date().getTime();
            cleanup = svfRestoreSwapCleanupBins();
            timings.cleanupMs = new Date().getTime() - cleanupStarted2;
        }
        if (backupSeq) {
            var activateStarted = new Date().getTime();
            try {
                app.project.openSequence(backupSeq.sequenceID);
            } catch (openError) {
                svfErr(
                    "restore_swap_activate_failed",
                    "could not open the restored sequence: " + String(openError.message || openError)
                );
            }
            var active = app.project.activeSequence;
            activeSequenceId = active ? String(active.sequenceID) : null;
            if (activeSequenceId !== String(backupSeq.sequenceID)) {
                svfErr("restore_swap_activate_failed", "restored sequence is not active after swap");
            }
            var targetPlayer = oldPlayerSeconds;
            if (payload.playerSeconds !== null && typeof payload.playerSeconds !== "undefined" && !isNaN(Number(payload.playerSeconds))) {
                targetPlayer = Number(payload.playerSeconds);
            }
            if (targetPlayer === null) {
                try {
                    var currentPosition = backupSeq.getPlayerPosition();
                    if (currentPosition) targetPlayer = Number(currentPosition.seconds);
                } catch (ignoredCurrentPlayer) {}
            }
            if (targetPlayer !== null && !isNaN(targetPlayer)) {
                try {
                    svfRestoreSwapSetPlayer(backupSeq, targetPlayer);
                } catch (setPlayerError) {
                    svfErr(
                        "restore_swap_player_failed",
                        "could not restore the playhead: " + String(setPlayerError.message || setPlayerError)
                    );
                }
                try {
                    playerRestored = Number(backupSeq.getPlayerPosition().seconds);
                } catch (ignoredPlayerRead) {}
            }
            timelineOpen = Boolean(app.project.activeSequence) && String(app.project.activeSequence.sequenceID) === String(backupSeq.sequenceID);
            timings.activateMs = new Date().getTime() - activateStarted;
            timings.verifyMs = 0;
            if (app.project.path) {
                var saveStarted = new Date().getTime();
                try {
                    app.project.save();
                    projectSaved = true;
                } catch (saveError) {
                    svfErr(
                        "project_save_failed",
                        "could not save the project after restore: " + String(saveError.message || saveError)
                    );
                }
                timings.saveMs = new Date().getTime() - saveStarted;
            } else {
                projectSaved = true;
            }
            if (!oldSeq) oldDeleted = true;
        }
    } else {
        svfErr("restore_swap_phase_invalid", "unknown restore swap phase " + phase);
    }

    return {
        requestId: String(payload.requestId || ""),
        phase: phase,
        oldSequenceId: oldId,
        oldSequencePresent: Boolean(oldSeq),
        oldSequenceName: oldSeq ? String(oldSeq.name) : null,
        backupSequenceId: backupSeq ? String(backupSeq.sequenceID) : backupSeqId,
        backupPresent: Boolean(backupSeq),
        backupName: backupSeq ? String(backupSeq.name) : backupName,
        workingName: workingName,
        workingItemNodeId: backupSeq ? svfRestoreSwapItemNodeId(backupSeq.projectItem) : null,
        referencesChecked: refs.checked,
        referencesRepointed: refs.repointed,
        referencesAlreadyPointing: refs.existing,
        unresolvedReferences: refs.unresolved,
        movedToBin: movedToBin,
        oldDeleted: oldDeleted,
        swapped: Boolean(backupSeq) && !oldSeq,
        binCleanup: cleanup,
        activeSequenceId: activeSequenceId,
        playerRestoredSeconds: playerRestored,
        oldPlayerSeconds: oldPlayerSeconds,
        projectSaved: projectSaved,
        timelineOpen: timelineOpen,
        identity: identity,
        timings: timings,
        elapsedMs: new Date().getTime() - started
    };
}

function svfRestoreBatch(payload) {
    var started = new Date().getTime();
    var working = svfRequireTargetSequence(payload.sequenceId, payload.workingName);
    var backupName = String(payload.backupName || "");
    var backup = svfFindSequenceUniqueByName(backupName);
    if (!backup) svfErr("backup_missing", "backup sequence " + backupName + " is missing or not unique");
    if (typeof qe === "undefined" || !qe || !qe.project) {
        svfErr("restore_clone_failed", "Quick Edit is required to restore timeline items");
    }
    app.enableQE();
    var qeSeq = qe.project.getActiveSequence();
    if (!qeSeq || String(qeSeq.name) !== String(working.name)) {
        svfErr("active_sequence_mismatch", "working sequence is not active for restore");
    }
    var tracks = payload.tracks || [];
    if (!tracks.length) {
        var v;
        var a;
        for (v = 0; v < working.videoTracks.numTracks; v++) tracks.push({ kind: "video", index: v });
        for (a = 0; a < working.audioTracks.numTracks; a++) tracks.push({ kind: "audio", index: a });
    }
    var locked = {};
    var lockedRows = payload.locked || [];
    for (var l = 0; l < lockedRows.length; l++) {
        locked[lockedRows[l].kind + ":" + lockedRows[l].index] = true;
    }
    var farSeconds = 0;
    for (var fi = 0; fi < tracks.length; fi++) {
        var farRef = tracks[fi];
        if (locked[farRef.kind + ":" + farRef.index]) continue;
        var farTrack = svfTrackByRef(working, farRef.kind, farRef.index);
        for (var fc = 0; fc < farTrack.clips.numItems; fc++) {
            var farEnd = Number(farTrack.clips[fc].end.seconds);
            if (farEnd > farSeconds) farSeconds = farEnd;
        }
    }
    farSeconds += 3600;
    // Surviving native graphics are moved out of the way while the selected
    // backup clips are restored, then retrimmed back to their backup timing.
    var movedGraphics = svfRestoreMoveGraphicsAway(working, tracks, locked, farSeconds);
    var cloned = 0;
    var rebuiltGraphics = 0;
    for (var r = 0; r < tracks.length; r++) {
        var refRow = tracks[r];
        var trackKey = refRow.kind + ":" + refRow.index;
        if (locked[trackKey]) continue;
        var wTrack = svfTrackByRef(working, refRow.kind, refRow.index);
        var bTrack = svfTrackByRef(backup, refRow.kind, refRow.index);
        var backupCount = bTrack.clips.numItems;
        // Native graphics with a surviving original piece are retrimmed and
        // keep their original layers/styling. Only a graphic with no piece
        // left is rebuilt from the built-in stock Basic Title template.
        // Process later-starting graphics first because importMGT inserts at 0.
        var graphics = [];
        for (var g = 0; g < backupCount; g++) {
            var gsrc = bTrack.clips[g];
            if (!svfRestoreClipItem(gsrc)) graphics.push(gsrc);
        }
        for (var gi = 1; gi < graphics.length; gi++) {
            var keyClip = graphics[gi];
            var keyStart = Number(svfClipStartTicks(keyClip));
            var gj = gi - 1;
            while (gj >= 0 && Number(svfClipStartTicks(graphics[gj])) < keyStart) {
                graphics[gj + 1] = graphics[gj];
                gj -= 1;
            }
            graphics[gj + 1] = keyClip;
        }
        var records = movedGraphics[trackKey] || [];
        for (var gr = 0; gr < graphics.length; gr++) {
            var srcGraphic = graphics[gr];
            var chosen = null;
            var bestIndex = -1;
            var bestScore = -1;
            for (var rr = 0; rr < records.length; rr++) {
                var score = svfRestoreGraphicMatchScore(records[rr], srcGraphic);
                if (score < 0) continue;
                if (bestIndex < 0 || score < bestScore) {
                    bestIndex = rr;
                    bestScore = score;
                }
            }
            if (bestIndex >= 0) {
                chosen = svfRestoreFindWorkingClip(wTrack, String(records[bestIndex].start), false);
                if (chosen && svfRestoreClipItem(chosen)) chosen = null;
                if (chosen) records[bestIndex].used = true;
            }
            if (chosen) {
                svfRestoreRetrimGraphic(wTrack, srcGraphic, chosen);
                var gSpeed = 1;
                try {
                    gSpeed = Number(srcGraphic.getSpeed());
                } catch (ignoredGraphicSpeed) {}
                if (gSpeed !== 1) {
                    var qGraphic = svfRestoreQeItem(refRow.kind, refRow.index, chosen);
                    if (!qGraphic) svfErr("restore_clone_failed", "QE item missing for speed on " + String(srcGraphic.name));
                    var gDur = Number(chosen.duration.ticks);
                    if (!qGraphic.setSpeed(gSpeed, String(Math.round(gDur / gSpeed)), false, true, false)) {
                        svfErr("restore_clone_failed", "could not set speed on " + String(srcGraphic.name));
                    }
                    chosen = svfRestoreFindWorkingClip(wTrack, svfClipStartTicks(srcGraphic), false);
                    if (!chosen) svfErr("restore_clone_failed", "native graphic missing after speed on " + String(srcGraphic.name));
                }
                // No-op when the surviving graphic already matches the
                // backup; this preserves all original layers and styling
                // while repairing a partially rebuilt template piece.
                svfRestoreCopyComponents(srcGraphic, chosen, refRow.kind, refRow);
            } else {
                svfRestoreCreateGraphic(working, refRow, wTrack, srcGraphic);
                rebuiltGraphics += 1;
            }
            cloned += 1;
        }
        for (var ru = 0; ru < records.length; ru++) {
            if (records[ru].used) continue;
            var unusedClip = svfRestoreFindWorkingClip(wTrack, String(records[ru].start), false);
            if (unusedClip) {
                try {
                    unusedClip.remove(false, false);
                } catch (ignoredUnused) {}
            }
        }
        for (var b = 0; b < backupCount; b++) {
            var src = bTrack.clips[b];
            var item = svfRestoreClipItem(src);
            if (!item) continue;
            var startTicks = svfClipStartTicks(src);
            var speed = 1;
            try {
                speed = Number(src.getSpeed());
            } catch (ignoredSpeed) {}
            if (speed !== 1) {
                try {
                    item.clearInPoint();
                    item.clearOutPoint();
                } catch (ignoredClearA) {}
            } else {
                var sourceMediaType = refRow.kind === "audio" ? 2 : 1;
                var otherMediaType = refRow.kind === "audio" ? 1 : 2;
                // Zero the other media type's source marks so Premiere does
                // not insert a linked audio/video clip on another track.
                item.setInPoint(0, otherMediaType);
                item.setOutPoint(0, otherMediaType);
                item.setInPoint(Number(src.inPoint.seconds), sourceMediaType);
                item.setOutPoint(Number(src.outPoint.seconds), sourceMediaType);
            }
            var otherBefore = svfRestoreOtherTrackClips(working, refRow.kind, refRow.index);
            var inserted = wTrack.overwriteClip(item, startTicks);
            try {
                item.clearInPoint();
                item.clearOutPoint();
            } catch (ignoredClearB) {}
            svfRestoreRemoveOtherTrackGhosts(working, refRow.kind, refRow.index, otherBefore);
            if (!inserted) {
                svfErr("restore_clone_failed", "could not insert " + String(src.name) + " on " + refRow.kind + " " + refRow.index);
            }
            var dst = svfRestoreFindWorkingClip(wTrack, startTicks, true);
            if (!dst) {
                svfErr("restore_clone_failed", "inserted clip not found for " + String(src.name) + " at " + startTicks);
            }
            if (speed !== 1) {
                var qitem = svfRestoreQeItem(refRow.kind, refRow.index, dst);
                if (!qitem) svfErr("restore_clone_failed", "QE item missing for speed on " + String(src.name));
                var durTicks = Number(dst.duration.ticks);
                if (!qitem.setSpeed(speed, String(Math.round(durTicks / speed)), false, true, false)) {
                    svfErr("restore_clone_failed", "could not set speed on " + String(src.name));
                }
                dst = svfRestoreFindWorkingClip(wTrack, startTicks, true);
                if (!dst) svfErr("restore_clone_failed", "clip missing after speed on " + String(src.name));
            }
            dst.name = String(src.name);
            dst.disabled = Boolean(src.disabled);
            svfRestoreCopyComponents(src, dst, refRow.kind, refRow);
            cloned += 1;
        }
    }
    if (payload.lastBatch && app.project.path) {
        app.project.save();
    }
    return {
        requestId: String(payload.requestId || ""),
        batchIndex: Number(payload.batchIndex || 0),
        applied: cloned,
        counts: { cloned: cloned, rebuiltGraphics: rebuiltGraphics },
        elapsedMs: new Date().getTime() - started
    };
}

function svfRestoreWorkingMatchScore(workingClip, backupClip) {
    if (svfRestoreClipItem(workingClip)) return -1;
    if (String(workingClip.name) !== String(backupClip.name)) return -1;
    if (svfRestoreComponentSignature(workingClip) !== svfRestoreComponentSignature(backupClip)) return -1;
    var wIn = Number(svfClipInTicks(workingClip));
    var wOut = Number(svfClipOutTicks(workingClip));
    var bIn = Number(svfClipInTicks(backupClip));
    var bOut = Number(svfClipOutTicks(backupClip));
    if (wOut <= bIn || wIn >= bOut) return -1;
    var wStart = Number(svfClipStartTicks(workingClip));
    var bStart = Number(svfClipStartTicks(backupClip));
    return Math.abs(wStart - bStart);
}

function svfRestorePrepare(payload) {
    var started = new Date().getTime();
    var working = svfRequireTargetSequence(payload.sequenceId, payload.sequenceName);
    var backupName = String(payload.backupName || "");
    var backup = svfFindSequenceUniqueByName(backupName);
    if (!backup) svfErr("backup_missing", "backup sequence " + backupName + " is missing or not unique");
    // Restore is an idempotent rebuild from the backup regardless of the
    // current working-sequence contents. When preserveUnsupported is true
    // (the stable CEP path), one surviving original piece per backup native
    // graphic is kept so restore.batch can retrim it; any graphic with no
    // surviving piece is rebuilt by restore.batch and reported there.
    var preserveUnsupported = Boolean(payload.preserveUnsupported);
    var tracks = payload.tracks || [];
    if (!tracks.length) {
        var v;
        var a;
        for (v = 0; v < working.videoTracks.numTracks; v++) tracks.push({ kind: "video", index: v });
        for (a = 0; a < working.audioTracks.numTracks; a++) tracks.push({ kind: "audio", index: a });
    }
    var clips = [];
    var cleared = 0;
    var locked = [];
    for (var i = 0; i < tracks.length; i++) {
        var ref = tracks[i];
        var workingTrack = svfTrackByRef(working, ref.kind, ref.index);
        var backupTrack = svfTrackByRef(backup, ref.kind, ref.index);
        var c;
        for (c = 0; c < backupTrack.clips.numItems; c++) {
            clips.push(svfClipToInfo(ref.kind, ref.index, backupTrack.clips[c]));
        }
        if (svfIsLocked(workingTrack)) {
            locked.push(ref);
            continue;
        }
        var keep = [];
        var expectedRemaining = 0;
        if (preserveUnsupported) {
            for (var bg = 0; bg < backupTrack.clips.numItems; bg++) {
                var backupGraphic = backupTrack.clips[bg];
                if (svfRestoreClipItem(backupGraphic)) continue;
                var bestWorking = -1;
                var bestWorkingScore = -1;
                for (var wi = 0; wi < workingTrack.clips.numItems; wi++) {
                    if (keep[wi]) continue;
                    var workingScore = svfRestoreWorkingMatchScore(workingTrack.clips[wi], backupGraphic);
                    if (workingScore < 0) continue;
                    if (bestWorking < 0 || workingScore < bestWorkingScore) {
                        bestWorking = wi;
                        bestWorkingScore = workingScore;
                    }
                }
                if (bestWorking >= 0) {
                    keep[bestWorking] = true;
                    expectedRemaining += 1;
                }
            }
        }
        var guard = 0;
        for (var ci = workingTrack.clips.numItems - 1; ci >= 0 && guard < 100000; ci--) {
            if (keep[ci]) {
                guard += 1;
                continue;
            }
            var workingClip = workingTrack.clips[ci];
            try {
                workingClip.remove(false, false);
            } catch (ignoredRemove) {
                break;
            }
            guard += 1;
            cleared += 1;
        }
        if (workingTrack.clips.numItems !== expectedRemaining) {
            svfErr("clear_failed", "could not clear " + ref.kind + " " + ref.index + " on the working sequence");
        }
    }
    var transitions = [];
    var markers = [];
    if (payload.lastBatch) {
        transitions = svfReadTransitions(backup);
        markers = svfReadMarkers(backup);
    }
    return {
        requestId: String(payload.requestId || ""),
        batchIndex: Number(payload.batchIndex || 0),
        applied: cleared,
        counts: { cleared: cleared },
        clips: clips,
        transitions: transitions,
        markers: markers,
        tracks: tracks,
        locked: locked,
        elapsedMs: new Date().getTime() - started
    };
}

function svfRemoveTransitionItem(track, index) {
    var transition = null;
    try {
        transition = track.transitions[index];
    } catch (ignoredIndex) {}
    if (!transition) return false;
    try {
        if (typeof transition.remove === "function") {
            transition.remove(false, false);
            return true;
        }
    } catch (ignoredRemoveA) {
        try {
            transition.remove(false);
            return true;
        } catch (ignoredRemoveB) {
            try {
                transition.remove();
                return true;
            } catch (ignoredRemoveC) {}
        }
    }
    return false;
}

function svfSequenceUsage(payload) {
    var started = new Date().getTime();
    var target = payload.sequenceId ? svfFindSequenceById(payload.sequenceId) : null;
    if (!target) {
        svfErr("sequence_missing", "sequence " + (payload.sequenceId || payload.sequenceName) + " is missing");
    }
    var targetId = String(target.sequenceID);
    var targetName = String(target.name);
    var counted = {};
    var containing = 0;
    var scanned = 0;
    var capped = false;
    for (var s = 0; s < app.project.sequences.numSequences; s++) {
        if (new Date().getTime() - started >= 2000) {
            capped = true;
            break;
        }
        var seq = app.project.sequences[s];
        if (String(seq.sequenceID) === targetId) continue;
        scanned += 1;
        var found = false;
        var kind;
        for (kind = 0; kind < 2 && !found; kind++) {
            var tracks = kind === 0 ? seq.videoTracks : seq.audioTracks;
            for (var t = 0; t < tracks.numTracks && !found; t++) {
                var clips = tracks[t].clips;
                for (var c = 0; c < clips.numItems; c++) {
                    var item = null;
                    try {
                        item = clips[c].projectItem;
                    } catch (ignoredItem) {}
                    if (!item) continue;
                    try {
                        if (typeof item.isSequence === "function" && !item.isSequence()) continue;
                    } catch (ignoredSeqFlag) {}
                    var itemName = "";
                    try {
                        itemName = String(item.name);
                    } catch (ignoredName) {}
                    if (itemName === targetName) {
                        found = true;
                        break;
                    }
                }
            }
        }
        if (found) {
            counted[String(seq.sequenceID)] = true;
            containing += 1;
        }
    }
    return {
        requestId: String(payload.requestId || ""),
        containingCount: containing,
        scannedCount: scanned,
        capped: capped,
        elapsedMs: new Date().getTime() - started
    };
}

function svfTransitionsRead(payload) {
    var seq = svfRequireTargetSequence(payload.sequenceId, payload.sequenceName);
    var started = new Date().getTime();
    return {
        requestId: String(payload.requestId || ""),
        transitions: svfReadTransitions(seq),
        elapsedMs: new Date().getTime() - started
    };
}

function svfApplyTransitions(seq, tpf, removeList, addList, counts) {
    var nominalFps = svfTimebaseFps(tpf);
    removeList = removeList || [];
    addList = addList || [];
    for (var r = 0; r < removeList.length; r++) {
        var want = removeList[r];
        var kind = want.track.kind;
        var index = Number(want.track.index);
        var track = svfTrackByRef(seq, kind, index);
        var wantStart = Number(want.start);
        var wantEnd = Number(want.end);
        var found = false;
        for (var ti = track.transitions.numItems - 1; ti >= 0; ti--) {
            var transition = track.transitions[ti];
            if (String(transition.name) !== String(want.name)) continue;
            var start = Number(svfTicksNumber(transition.start.seconds));
            var end = Number(svfTicksNumber(transition.end.seconds));
            if (Math.abs(start - wantStart) > 1 || Math.abs(end - wantEnd) > 1) continue;
            if (!svfRemoveTransitionItem(track, ti)) {
                svfErr("transition_remove_failed", "could not remove " + want.name + " on " + kind + " " + index);
            }
            counts.transitionsRemoved += 1;
            found = true;
            break;
        }
        if (!found) {
            // A transition inside a removed range may already have been removed
            // with the clip content; removal is idempotent.
        }
    }
    if (addList.length > 0) {
        app.enableQE();
        var qeSeq = qe.project.getActiveSequence();
        if (!qeSeq) svfErr("qe_unavailable", "QE active sequence is unavailable");
        for (var ai = 0; ai < addList.length; ai++) {
            var add = addList[ai];
            var addKind = add.track.kind;
            var addIndex = Number(add.track.index);
            var handle = addKind === "audio" ? qe.project.getAudioTransitionByName(String(add.name)) : qe.project.getVideoTransitionByName(String(add.name));
            if (!handle) svfErr("transition_handle_missing", "transition handle " + add.name + " is missing");
            var targetStart = Number(add.targetStart);
            svfTrackByRef(seq, addKind, addIndex);
            var qeTrack = addKind === "audio" ? qeSeq.getAudioTrackAt(addIndex) : qeSeq.getVideoTrackAt(addIndex);
            if (!qeTrack) svfErr("track_missing", "QE track " + addKind + " " + addIndex + " is missing");
            // QE item lists may contain Empty entries (for example after
            // moves); scan non-empty items and match the clip nearest the
            // mapped boundary instead of indexing the DOM clip order.
            var bestItem = null;
            var bestDist = null;
            var qeCount = Number(qeTrack.numItems || 0);
            for (var qi = 0; qi < qeCount; qi++) {
                var qitem = null;
                try {
                    qitem = qeTrack.getItemAt(qi);
                } catch (ignoredQeItem) {
                    qitem = null;
                }
                if (!qitem) continue;
                var qtype = "";
                try {
                    qtype = String(qitem.type || "");
                } catch (ignoredQeType) {}
                if (qtype === "Empty") continue;
                var qstart = null;
                try {
                    if (qitem.start !== undefined && qitem.start !== null) {
                        qstart = Number(qitem.start.secs) * SVF_TPS;
                    }
                } catch (ignoredQeStart) {
                    qstart = null;
                }
                if (qstart === null || isNaN(qstart)) continue;
                var qdist = Math.abs(qstart - targetStart);
                if (bestDist === null || qdist < bestDist) {
                    bestDist = qdist;
                    bestItem = qitem;
                }
            }
            if (!bestItem || bestDist > Number(tpf) * 2) {
                svfErr("transition_target_missing", "no QE clip starts at the mapped transition boundary " + add.targetStart);
            }
            var durationFrames = Math.round((Number(add.end) - Number(add.start)) / Number(tpf));
            var durationTc = svfTimecodeFromFrames(durationFrames, nominalFps);
            var ok = bestItem.addTransition(handle, true, durationTc, "00:00:00:00", 0.5, true, true);
            if (!ok) svfErr("transition_add_failed", "addTransition returned false for " + add.name);
            counts.transitionsAdded += 1;
        }
    }
    return svfReadTransitions(seq);
}

function svfTransitionsApply(payload) {
    var started = new Date().getTime();
    var seq = svfRequireTargetSequence(payload.sequenceId, payload.sequenceName);
    var tpf = svfSequenceTicksPerFrame(seq);
    var counts = { razors: 0, removes: 0, moves: 0, transitionsRemoved: 0, transitionsAdded: 0, markersMoved: 0, markersDeleted: 0, cleared: 0, cloned: 0, read: 0 };
    var readback = svfApplyTransitions(seq, tpf, payload.remove || [], payload.add || [], counts);
    counts.read = readback.length;
    if (app.project.path) app.project.save();
    return {
        requestId: String(payload.requestId || ""),
        batchIndex: Number(payload.batchIndex || 0),
        applied: counts.transitionsRemoved + counts.transitionsAdded,
        counts: counts,
        elapsedMs: new Date().getTime() - started,
        transitions: readback
    };
}
