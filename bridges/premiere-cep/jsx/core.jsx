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

function svfIsMuted(track) {
    try {
        return typeof track.isMuted === "function" ? !!track.isMuted() : false;
    } catch (ignored) {
        return false;
    }
}

function svfSetMute(track, muted) {
    if (typeof track.setMute !== "function") {
        svfErr("track_mute_api_missing", "track does not expose setMute");
    }
    track.setMute(muted ? 1 : 0);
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

function svfSequenceNameExists(name) {
    for (var i = 0; i < app.project.sequences.numSequences; i++) {
        if (String(app.project.sequences[i].name) === String(name)) {
            return true;
        }
    }
    return false;
}

// Name lookup is only safe when exactly one sequence has the name. Callers
// with a sequence id must use svfFindSequenceById and never fall back to a
// same-name sequence (P10).
function svfFindSequenceUniqueByName(name) {
    var found = null;
    var matches = 0;
    for (var i = 0; i < app.project.sequences.numSequences; i++) {
        if (String(app.project.sequences[i].name) === String(name)) {
            matches += 1;
            found = app.project.sequences[i];
        }
    }
    return matches === 1 ? found : null;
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
    var target = null;
    if (id) {
        target = svfFindSequenceById(id);
        if (!target) {
            svfErr("sequence_missing", "sequence " + id + " is missing");
        }
    } else if (name) {
        var matches = 0;
        for (var i = 0; i < app.project.sequences.numSequences; i++) {
            if (String(app.project.sequences[i].name) === String(name)) {
                matches += 1;
                target = app.project.sequences[i];
            }
        }
        if (matches === 0) {
            svfErr("sequence_missing", "sequence " + name + " is missing");
        }
        if (matches > 1) {
            svfErr("sequence_ambiguous", "sequence name " + name + " is not unique");
        }
    } else {
        svfErr("sequence_missing", "no target sequence was supplied");
    }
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

function svfDropFrameTimecode(frames, nominalFps) {
    var fps = Math.max(1, Math.round(nominalFps));
    var total = Math.max(0, Math.round(frames));
    var drop = Math.max(1, Math.round(fps / 15));
    var framesPerMinute = fps * 60 - drop;
    var framesPerTenMinutes = fps * 600 - drop * 9;
    var tenMinuteBlocks = Math.floor(total / framesPerTenMinutes);
    var remainder = total % framesPerTenMinutes;
    var adjusted = total + drop * 9 * tenMinuteBlocks;
    if (remainder >= drop) {
        adjusted += drop * Math.floor((remainder - drop) / framesPerMinute);
    }
    return svfTimecodeFromFrames(adjusted, fps);
}

// QE extract at NTSC 29.97/59.94 sequences needs a display timecode string
// rather than DOM tick strings: on 26.5.2 tick in/out points can leave a
// one-frame gap after extract at those rates. Drop-frame timecode is chosen
// from the sequence display format (102 = 29.97 DF, 106 = 59.94 DF).
function svfExtractTimecodeMode(sequence, ticksPerFrame) {
    var tpf = Number(ticksPerFrame);
    var fps = SVF_TPS / tpf;
    var nominal = Math.max(1, Math.round(fps));
    var ntscFractional = (nominal === 30 || nominal === 60) && Math.abs(fps - nominal) > 0.005;
    var drop = false;
    if (ntscFractional) {
        try {
            var settings = sequence.getSettings();
            var format = Number(settings.videoDisplayFormat);
            drop = format === 102 || format === 106;
        } catch (ignoredFormat) {}
    }
    return { useTimecode: ntscFractional, nominal: nominal, drop: drop, tpf: tpf };
}

function svfExtractRangeTimecode(ms, mode) {
    if (!mode.useTimecode) return null;
    var ticks = Number(ms);
    var frames = Math.round(ticks / mode.tpf);
    if (Math.abs(frames * mode.tpf - ticks) > 1) return null;
    return mode.drop
        ? svfDropFrameTimecode(frames, mode.nominal)
        : svfTimecodeFromFrames(frames, mode.nominal);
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

// Premiere 26.5.2 exposes folder ProjectItems with type 2 and no isBin()
// method; number/type 2 is the reliable bin marker in ExtendScript.
function svfIsBinItem(item) {
    if (!item) return false;
    try {
        return Number(item.type) === 2;
    } catch (ignoredBinType) {
        return false;
    }
}

function svfChildBinsNamed(parent, name) {
    var out = [];
    if (!parent) return out;
    var wanted = String(name || "");
    try {
        var children = parent.children;
        if (!children) return out;
        for (var i = 0; i < children.numItems; i++) {
            var child = children[i];
            // Name check first: reading ProjectItem.type is slow in
            // ExtendScript, so only check type for matching names.
            if (String(child.name || "") !== wanted) continue;
            if (!svfIsBinItem(child)) continue;
            out.push(child);
        }
    } catch (ignoredChildBins) {}
    return out;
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
