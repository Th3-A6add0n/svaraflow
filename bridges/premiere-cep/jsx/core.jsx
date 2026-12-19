// SvaraFlow CEP ExtendScript core: ticks, sequences, tracks and errors.
var SVF_TPS = 254016000000;
var SVF_TICKS_PER_MS = 254016000;
var SVF_WAV_PRESET = "";

function svfErr(code, message) {
    var error = new Error(message);
    error.svfCode = code;
    throw error;
}

function svfPad(value) {
    return value < 10 ? "0" + value : String(value);
}

function svfTicks(seconds) {
    return String(Math.round(Number(seconds) * SVF_TPS));
}

function svfTicksNumber(seconds) {
    return Math.round(Number(seconds) * SVF_TPS);
}

function svfMs(seconds) {
    return Math.round(Number(seconds) * 1000);
}

function svfNumber(value, fallback) {
    var parsed = Number(value);
    return isNaN(parsed) ? fallback : parsed;
}

function svfIsLocked(track) {
    try {
        return typeof track.isLocked === "function" ? !!track.isLocked() : false;
    } catch (ignored) {
        return false;
    }
}

function svfTrackByRef(sequence, kind, index) {
    var tracks = kind === "video" ? sequence.videoTracks : sequence.audioTracks;
    if (!tracks || index < 0 || index >= tracks.numTracks) {
        svfErr("track_missing", "track " + kind + " " + index + " is missing");
    }
    return tracks[index];
}

function svfFindSequenceById(id) {
    for (var i = 0; i < app.project.sequences.numSequences; i++) {
        if (String(app.project.sequences[i].sequenceID) === String(id)) {
            return app.project.sequences[i];
        }
    }
    return null;
}

function svfFindSequenceByName(name) {
    for (var i = 0; i < app.project.sequences.numSequences; i++) {
        if (String(app.project.sequences[i].name) === String(name)) {
            return app.project.sequences[i];
        }
    }
    return null;
}

function svfActiveSequence() {
    if (!app.project) svfErr("no_project", "no project is open");
    var sequence = app.project.activeSequence;
    if (!sequence) svfErr("no_sequence", "no sequence is open");
    return sequence;
}

function svfRequireTargetSequence(id, name) {
    if (!app.project) svfErr("no_project", "no project is open");
    var active = app.project.activeSequence;
    var target = id ? svfFindSequenceById(id) : null;
    if (!target && name) target = svfFindSequenceByName(name);
    if (!target) svfErr("sequence_missing", "sequence " + (name || id) + " is missing");
    if (!active || String(active.sequenceID) !== String(target.sequenceID)) {
        app.project.openSequence(target.sequenceID);
        active = app.project.activeSequence;
    }
    if (!active || String(active.sequenceID) !== String(target.sequenceID)) {
        svfErr("active_sequence_mismatch", "could not activate sequence " + target.name);
    }
    return active;
}

function svfSequenceTicksPerFrame(sequence) {
    var raw = String(sequence.timebase);
    if (!/^[0-9]+$/.test(raw) || Number(raw) <= 0) {
        svfErr("sequence_timebase_missing", "sequence did not report a numeric timebase");
    }
    return raw;
}

function svfTimebaseFps(ticksPerFrame) {
    var tpf = Number(ticksPerFrame);
    return SVF_TPS / tpf;
}

function svfTimecodeFromFrames(frames, nominalFps) {
    var fps = Math.max(1, Math.round(nominalFps));
    var total = Math.max(0, Math.round(frames));
    var ff = total % fps;
    var totalSeconds = (total - ff) / fps;
    var ss = totalSeconds % 60;
    var mm = Math.floor(totalSeconds / 60) % 60;
    var hh = Math.floor(totalSeconds / 3600);
    return svfPad(hh) + ":" + svfPad(mm) + ":" + svfPad(ss) + ":" + svfPad(ff);
}

function svfTimecodeFromTicks(ticks, ticksPerFrame) {
    var tpf = Number(ticksPerFrame);
    var frames = Number(ticks) / tpf;
    if (Math.abs(frames - Math.round(frames)) > 0.001) {
        svfErr("timecode_not_aligned", "tick " + ticks + " is not on a frame boundary");
    }
    return svfTimecodeFromFrames(Math.round(frames), svfTimebaseFps(ticksPerFrame));
}

function svfClipStartTicks(clip) {
    return String(svfTicksNumber(clip.start.seconds));
}

function svfClipEndTicks(clip) {
    return String(svfTicksNumber(clip.end.seconds));
}

function svfClipInTicks(clip) {
    return String(svfTicksNumber(clip.inPoint.seconds));
}

function svfClipOutTicks(clip) {
    return String(svfTicksNumber(clip.outPoint.seconds));
}

function svfTrackState(sequence, kind, index) {
    var track = svfTrackByRef(sequence, kind, index);
    var count = 0;
    var firstStart = null;
    var lastEnd = null;
    for (var i = 0; i < track.clips.numItems; i++) {
        var clip = track.clips[i];
        var start = svfTicksNumber(clip.start.seconds);
        var end = svfTicksNumber(clip.end.seconds);
        count += 1;
        if (firstStart === null || start < firstStart) firstStart = start;
        if (lastEnd === null || end > lastEnd) lastEnd = end;
    }
    return {
        clipCount: count,
        firstStart: firstStart === null ? null : String(firstStart),
        lastEnd: lastEnd === null ? null : String(lastEnd)
    };
}

function svfProjectItemInfo(projectItem) {
    var info = { name: "", path: "", exists: false, nested: false };
    if (!projectItem) return info;
    try {
        info.name = String(projectItem.name || "");
    } catch (ignoredName) {}
    try {
        if (typeof projectItem.getMediaPath === "function") {
            info.path = String(projectItem.getMediaPath() || "");
        } else if (projectItem.path) {
            info.path = String(projectItem.path || "");
        }
    } catch (ignoredPath) {}
    if (info.path) {
        try {
            info.exists = new File(info.path).exists;
        } catch (ignoredExists) {}
    } else if (info.name) {
        for (var i = 0; i < app.project.sequences.numSequences; i++) {
            if (String(app.project.sequences[i].name) === info.name) {
                info.nested = true;
                break;
            }
        }
    }
    return info;
}
