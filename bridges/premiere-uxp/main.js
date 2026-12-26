/* SvaraFlow UXP companion bridge (development-loaded through UXP Developer
 * Tool; UPIA packaging is T7). Connects to the local app WebSocket server and
 * serves uxp.cut.batch, restore.batch, markers.apply and clips.read. No
 * third-party code. */
const TICKS_PER_SECOND = 254016000000;
const TICK_TOLERANCE = "508032000"; // 2 ms tolerance for matching host item starts

let ppro = null;
let uxp = null;
try {
  ppro = require("premierepro");
  uxp = require("uxp");
} catch (error) {
  const status = document.getElementById("status");
  if (status) status.textContent = "module error: " + String(error);
}

function setStatus(text, detail) {
  try {
    const status = document.getElementById("status");
    if (status) status.textContent = text;
    const detailEl = document.getElementById("detail");
    if (detailEl && detail !== undefined) detailEl.textContent = detail;
  } catch (ignored) {}
}

function ticksOf(time) {
  if (time === null || time === undefined) return "0";
  try {
    const rawTicks = time.ticks;
    if (rawTicks !== undefined && rawTicks !== null) {
      const text = String(rawTicks);
      if (/^-?[0-9]+$/.test(text)) return text;
    }
  } catch (ignoredTicks) {}
  try {
    const rawNumber = Number(time.ticksNumber);
    if (Number.isFinite(rawNumber)) return String(Math.round(rawNumber));
  } catch (ignoredTicksNumber) {}
  const seconds = Number(time.seconds);
  if (!Number.isFinite(seconds)) return "0";
  return String(Math.round(seconds * TICKS_PER_SECOND));
}

function ticksBig(value) {
  const text = String(value);
  try {
    if (typeof BigInt === "function") return BigInt(text);
  } catch (ignoredBigInt) {}
  return Number(text);
}

function tickAbsDiff(left, right) {
  const a = ticksBig(left);
  const b = ticksBig(right);
  try {
    if (typeof a === "bigint" && typeof b === "bigint") {
      const diff = a - b;
      const zero = BigInt(0);
      return diff < zero ? -diff : diff;
    }
  } catch (ignoredDiff) {}
  return Math.abs(Number(a) - Number(b));
}

function sameTicks(left, right) {
  return tickAbsDiff(left, right) <= ticksBig(TICK_TOLERANCE);
}

function subtractTicks(left, right) {
  try {
    if (typeof BigInt === "function") {
      return (BigInt(String(left)) - BigInt(String(right))).toString();
    }
  } catch (ignoredSubtract) {}
  return String(Number(left) - Number(right));
}

function tick(value) {
  const text = String(value);
  if (!ppro || !ppro.TickTime) {
    throw errorCodeError("tick_time_missing", "TickTime is unavailable");
  }
  const TT = ppro.TickTime;
  if (typeof TT.createWithTicks === "function") {
    try {
      return TT.createWithTicks(text);
    } catch (error) {
      if (text.charAt(0) === "-" && text.length > 1) {
        try {
          const positive = TT.createWithTicks(text.slice(1));
          if (positive && typeof positive.multiply === "function") {
            return positive.multiply(-1);
          }
        } catch (ignoredNegative) {}
      }
      throw errorCodeError(
        "tick_time_invalid",
        "could not create TickTime for ticks " + text + ": " +
          String(error && error.message ? error.message : error)
      );
    }
  }
  if (typeof TT.createWithSeconds === "function") {
    return TT.createWithSeconds(Number(text) / TICKS_PER_SECOND);
  }
  throw errorCodeError("tick_time_missing", "TickTime factory is unavailable");
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function errorCodeError(code, message) {
  const error = new Error(message);
  error.svfCode = code;
  return error;
}

function errorPayload(error) {
  let code = "host_error";
  try {
    if (error && typeof error.svfCode === "string" && error.svfCode) code = error.svfCode;
    else if (error && typeof error.code === "string" && error.code) code = error.code;
  } catch (ignoredCode) {}
  let message;
  try {
    message = String(error && error.message ? error.message : error);
  } catch (ignoredMessage) {
    message = "unknown host error";
  }
  return { code, message };
}

async function bridgeFilePath() {
  try {
    const lfs = uxp.storage.localFileSystem;
    const folder = await lfs.getDataFolder();
    const nativePath = String((folder && folder.nativePath) || "");
    const profileFolderName = "App" + "Data";
    let roamingRoot = null;
    let macHome = null;
    const win = nativePath.match(new RegExp("^(.*?)[\\\\/]" + profileFolderName + "[\\\\/]Roaming[\\\\/]", "i"));
    if (win) roamingRoot = win[1];
    const mac = nativePath.match(/^(.*?)[\\\/]Library[\\\/]Application Support[\\\/]/i);
    if (mac) macHome = mac[1];
    if (roamingRoot) {
      return roamingRoot + "/" + profileFolderName + "/Roaming/app.svaraflow.desktop/bridge.json";
    }
    if (macHome) {
      return macHome + "/Library/Application Support/app.svaraflow.desktop/bridge.json";
    }
  } catch (ignoredPath) {}
  try {
    const os = require("os");
    const path = require("path");
    return path.join(os.homedir(), "App" + "Data", "Roaming", "app.svaraflow.desktop", "bridge.json");
  } catch (ignoredFallback) {}
  return null;
}

async function readBridgeFile() {
  const path = await bridgeFilePath();
  if (!path) return null;
  try {
    const lfs = uxp.storage.localFileSystem;
    if (typeof lfs.getEntryWithUrl === "function") {
      const url = "file:///" + path.replace(/\\/g, "/").replace(/^\/+/, "");
      const entry = await lfs.getEntryWithUrl(url);
      const text = await entry.read();
      const doc = JSON.parse(text);
      if (doc && typeof doc.port === "number" && doc.token) {
        return { port: doc.port, token: String(doc.token) };
      }
    }
  } catch (ignoredUrl) {}
  return null;
}

async function switchActiveSequence(project, target) {
  let active = null;
  try {
    await project.setActiveSequence(target);
  } catch (ignoredSet) {}
  active = await project.getActiveSequence();
  if (!active || String(active.guid) !== String(target.guid)) {
    try {
      await project.openSequence(target);
    } catch (ignoredOpen) {}
    active = await project.getActiveSequence();
  }
  return active;
}

async function activateSequenceById(project, sequenceId) {
  const wanted = String(sequenceId || "");
  if (!wanted) {
    throw errorCodeError("sequence_id_missing", "target sequence id is missing");
  }
  let active = await project.getActiveSequence();
  if (active && String(active.guid) === wanted) return active;
  const sequences = await project.getSequences();
  const target = (sequences || []).find((item) => String(item.guid) === wanted);
  if (!target) {
    throw errorCodeError("sequence_missing", "sequence " + wanted + " is missing");
  }
  active = await switchActiveSequence(project, target);
  if (!active || String(active.guid) !== wanted) {
    throw errorCodeError(
      "active_sequence_mismatch",
      "could not activate sequence " + wanted
    );
  }
  return active;
}

async function activateWorkingSequence(project, sequenceId, sequenceName) {
  if (sequenceId) return await activateSequenceById(project, sequenceId);
  // Legacy callers without an id may still address a sequence by name.
  const active = await project.getActiveSequence();
  if (active && (!sequenceName || String(active.name) === String(sequenceName))) {
    return active;
  }
  const sequences = await project.getSequences();
  const target = (sequences || []).find(
    (item) => !sequenceName || String(item.name) === String(sequenceName)
  );
  if (!target) {
    throw errorCodeError("sequence_missing", "sequence " + sequenceName + " is missing");
  }
  const refreshed = await switchActiveSequence(project, target);
  if (!refreshed || String(refreshed.name) !== String(sequenceName)) {
    throw errorCodeError(
      "active_sequence_mismatch",
      "could not activate sequence " + sequenceName
    );
  }
  return refreshed;
}

async function findBackup(project, backupName) {
  const sequences = await project.getSequences();
  const backup = sequences.find((item) => String(item.name) === String(backupName));
  if (!backup) throw errorCodeError("backup_missing", "backup sequence " + backupName + " is missing");
  return backup;
}

async function readClips(sequence, tracks) {
  const rows = [];
  for (const ref of tracks || []) {
    const track =
      ref.kind === "video"
        ? await sequence.getVideoTrack(Number(ref.index))
        : await sequence.getAudioTrack(Number(ref.index));
    if (!track) throw errorCodeError("track_missing", "track " + ref.kind + " " + ref.index + " is missing");
    const items = await track.getTrackItems(ppro.Constants.TrackItemType.CLIP, false);
    for (const item of items || []) {
      const projectItem = await item.getProjectItem();
      const name = String(await item.getName());
      let projectItemName = name;
      try {
        if (projectItem && projectItem.name !== undefined) projectItemName = String(projectItem.name);
      } catch (ignoredProjectItem) {}
      let speed = 1;
      try {
        speed = Number(await item.getSpeed());
      } catch (ignoredSpeed) {}
      let disabled = false;
      try {
        disabled = Boolean(await item.isDisabled());
      } catch (ignoredDisabled) {}
      rows.push({
        track: { kind: ref.kind, index: Number(ref.index) },
        name,
        start: ticksOf(await item.getStartTime()),
        end: ticksOf(await item.getEndTime()),
        inPoint: ticksOf(await item.getInPoint()),
        outPoint: ticksOf(await item.getOutPoint()),
        speed: String(speed),
        enabled: !disabled,
        projectItem: projectItemName || null
      });
    }
  }
  return rows;
}

async function readMarkers(sequence) {
  const rows = [];
  try {
    const markers = await ppro.Markers.getMarkers(sequence);
    const list = await markers.getMarkers();
    for (const marker of list || []) {
      rows.push({
        name: String(await marker.getName()),
        comments: String(await marker.getComments()),
        start: ticksOf(await marker.getStart())
      });
    }
  } catch (ignoredMarkers) {}
  rows.sort((left, right) => Number(left.start) - Number(right.start));
  return rows;
}

async function handleClipsRead(payload) {
  const started = performance.now();
  const project = await ppro.Project.getActiveProject();
  if (!project) throw errorCodeError("no_project", "no active project");
  const sequence = await activateWorkingSequence(project, payload.sequenceId, payload.sequenceName);
  const clips = await readClips(sequence, payload.tracks || []);
  const markers = await readMarkers(sequence);
  return {
    requestId: String(payload.requestId || ""),
    batchIndex: Number(payload.batchIndex || 0),
    clips,
    markers,
    transitions: [],
    applied: clips.length,
    counts: { read: clips.length },
    elapsedMs: Math.round(performance.now() - started)
  };
}

async function handleMarkersApply(payload) {
  const started = performance.now();
  let moved = 0;
  let deleted = 0;
  let added = 0;
  const addCount = (payload.adds || []).length;
  let lastFailure = null;
  for (let attempt = 1; attempt <= 10; attempt += 1) {
    if (attempt > 1) await sleep(150);
    try {
      // Fresh project, sequence, markers collection and marker objects on
      // every attempt; the transaction uses the handles fetched immediately
      // before it and is retried whole on an Adobe invalid-object error.
      const project = await ppro.Project.getActiveProject();
      if (!project) throw errorCodeError("no_project", "no active project");
      // Re-read the target sequence from the project list and activate that
      // fresh handle; the cached getActiveSequence proxy can become stale
      // after a long restore edit sequence and invalidate marker actions.
      const sequences = await project.getSequences();
      const target = (sequences || []).find(
        (item) =>
          (payload.sequenceId && String(item.guid) === String(payload.sequenceId)) ||
          (!payload.sequenceId && payload.sequenceName && String(item.name) === String(payload.sequenceName))
      );
      if (!target) throw errorCodeError("sequence_missing", "sequence " + payload.sequenceId + " is missing");
      const sequence = await switchActiveSequence(project, target);
      if (!sequence) throw errorCodeError("active_sequence_mismatch", "could not activate target sequence");
      const markers = await ppro.Markers.getMarkers(sequence);
      const rows = await markers.getMarkers();
      const resolved = [];
      for (let index = 0; index < (rows || []).length; index += 1) {
        const marker = rows[index];
        resolved.push({
          index,
          name: String(await marker.getName()),
          comments: String(await marker.getComments()),
          start: ticksOf(await marker.getStart())
        });
      }
      // Match payload semantics against the resolved marker fields.
      const planned = [];
      let attemptMoved = 0;
      let attemptDeleted = 0;
      for (const del of payload.deletes || []) {
        const from = String(del.from === undefined ? "0" : del.from);
        const match = resolved.find(
          (row) => row.name === String(del.name) && row.comments === String(del.comments) && sameTicks(row.start, from)
        );
        if (match) {
          planned.push({ kind: "remove", index: match.index });
          resolved.splice(resolved.indexOf(match), 1);
          attemptDeleted += 1;
        }
      }
      for (const move of payload.moves || []) {
        const from = String(move.from === undefined ? "0" : move.from);
        const match = resolved.find(
          (row) => row.name === String(move.name) && row.comments === String(move.comments) && sameTicks(row.start, from)
        );
        if (!match) throw errorCodeError("marker_missing", "marker " + move.name + " at " + move.from + " was not found");
        planned.push({ kind: "remove", index: match.index });
        planned.push({
          kind: "add",
          name: String(move.name),
          comments: String(move.comments),
          ticks: String(move.to)
        });
        resolved.splice(resolved.indexOf(match), 1);
        attemptMoved += 1;
      }
      for (const item of payload.adds || []) {
        planned.push({
          kind: "add",
          name: String(item.name),
          comments: String(item.comments),
          ticks: String(item.start)
        });
      }
      if (planned.length > 0) {
        // Re-fetch the marker collection and marker objects after all field
        // awaits, then construct the actions without any further async calls.
        const freshMarkers = await ppro.Markers.getMarkers(sequence);
        const freshRows = (await freshMarkers.getMarkers()) || [];
        let ok = false;
        let constructionError = null;
        try {
          project.lockedAccess(() => {
            const nativeActions = [];
            let stage = "";
            try {
              for (const action of planned) {
                if (action.kind === "remove") {
                  stage = "remove index " + String(action.index);
                  const marker = freshRows[action.index];
                  if (!marker) throw new Error("marker missing at index " + action.index);
                  nativeActions.push(freshMarkers.createRemoveMarkerAction(marker));
                } else {
                  stage = "add " + String(action.name);
                  nativeActions.push(
                    freshMarkers.createAddMarkerAction(
                      action.name,
                      "Comment",
                      tick(action.ticks),
                      tick("0"),
                      action.comments
                    )
                  );
                }
              }
            } catch (error) {
              constructionError = new Error(
                stage + ": " + String(error && error.message ? error.message : error)
              );
              return;
            }
            ok = project.executeTransaction((compound) => {
              for (const nativeAction of nativeActions) compound.addAction(nativeAction);
            }, "SvaraFlow markers apply");
          });
        } catch (error) {
          lastFailure = String(error && error.message ? error.message : error);
          if (!/no longer valid|invalid parameter|illegal parameter|not valid/i.test(lastFailure)) {
            throw error;
          }
          continue;
        }
        if (constructionError) {
          lastFailure = String(
            constructionError && constructionError.message
              ? constructionError.message
              : constructionError
          );
          if (!/no longer valid|invalid parameter|illegal parameter|not valid/i.test(lastFailure)) {
            throw errorCodeError("markers_apply_failed", "could not build marker action: " + lastFailure);
          }
          continue;
        }
        if (!ok) {
          lastFailure = "marker transaction returned false";
          continue;
        }
        if (payload.lastBatch) {
          try {
            await project.save();
          } catch (ignoredSave) {}
        }
      }
      moved = attemptMoved;
      deleted = attemptDeleted;
      added = addCount;
      lastFailure = null;
      break;
    } catch (error) {
      if (error && (error.svfCode === "marker_missing" || error.svfCode === "no_project")) throw error;
      lastFailure = String(error && error.message ? error.message : error);
      if (!/no longer valid|invalid parameter|illegal parameter|not valid/i.test(lastFailure)) {
        throw error;
      }
    }
  }
  if (lastFailure) {
    throw errorCodeError(
      "markers_apply_failed",
      "markers apply failed after retries: " + lastFailure
    );
  }
  return {
    requestId: String(payload.requestId || ""),
    batchIndex: Number(payload.batchIndex || 0),
    applied: moved + deleted + added,
    counts: { markersMoved: moved, markersDeleted: deleted, markersAdded: added },
    elapsedMs: Math.round(performance.now() - started)
  };
}

async function activeProjectAndWorking(workingName, sequenceId) {
  const project = await ppro.Project.getActiveProject();
  if (!project) throw errorCodeError("no_project", "no active project");
  const working = await activateWorkingSequence(project, sequenceId, workingName);
  return { project, working };
}

async function backupContext(backupName, workingName, sequenceId) {
  const base = await activeProjectAndWorking(workingName, sequenceId);
  const backup = await findBackup(base.project, backupName);
  const editor = ppro.SequenceEditor.getEditor(base.working);
  return { project: base.project, working: base.working, backup, editor };
}

function restoreClipSignature(row) {
  return [
    String(row.track.kind),
    String(row.track.index),
    String(row.name),
    String(row.start),
    String(row.end),
    String(row.inPoint),
    String(row.outPoint),
    String(row.speed),
    row.enabled ? "1" : "0",
    String(row.projectItem || "")
  ].join("|");
}

function restoreClipListMatches(actual, expected) {
  if (actual.length !== expected.length) return false;
  for (let index = 0; index < expected.length; index += 1) {
    if (restoreClipSignature(actual[index]) !== restoreClipSignature(expected[index])) {
      return false;
    }
  }
  return true;
}

async function readRestoreTrack(context, kind, index) {
  return readClips(context.working, [{ kind, index: Number(index) }]);
}

async function readBackupTrack(context, kind, index) {
  return readClips(context.backup, [{ kind, index: Number(index) }]);
}

async function settleRestoreTrack(payload, ref, expectedRows) {
  // Bounded settle check: re-fetch every handle and wait until our read-back
  // equals the expected clip list for this track.
  for (let attempt = 1; attempt <= 12; attempt += 1) {
    try {
      const check = await backupContext(payload.backupName, payload.workingName, payload.sequenceId);
      const actual = await readRestoreTrack(check, ref.kind, ref.index);
      if (restoreClipListMatches(actual, expectedRows)) {
        return { settled: true, attempts: attempt, actual };
      }
      if (attempt === 12) {
        return { settled: false, attempts: attempt, actual };
      }
    } catch (ignoredSettle) {
      // Transient reconnect; retry the fresh read-back within the bound.
    }
    await sleep(25);
  }
  return { settled: false, attempts: 12, actual: [] };
}

async function cloneRestoreTrack(payload, ref, expectedRows, label) {
  let lastFailure = null;
  const videoOffset = ref.kind === "video" ? 0 : -1;
  const audioOffset = ref.kind === "audio" ? 0 : -1;
  for (let attempt = 1; attempt <= 10; attempt += 1) {
    if (attempt > 1) await sleep(150);
    try {
      // Fresh handles before every action: project, working sequence, backup
      // sequence, editor, source track and track items are all re-fetched per
      // track transaction; each transaction edits once and is retried whole.
      const context = await backupContext(payload.backupName, payload.workingName, payload.sequenceId);
      const sourceTrack =
        ref.kind === "video"
          ? await context.backup.getVideoTrack(Number(ref.index))
          : await context.backup.getAudioTrack(Number(ref.index));
      if (!sourceTrack) {
        throw errorCodeError("track_missing", "backup track " + ref.kind + " " + ref.index + " is missing");
      }
      const items = (await sourceTrack.getTrackItems(ppro.Constants.TrackItemType.CLIP, false)) || [];
      if (items.length !== expectedRows.length) {
        lastFailure = "source count changed on " + ref.kind + " " + ref.index + " (" + items.length + " vs " + expectedRows.length + ")";
        continue;
      }
      let ok = false;
      let failure = null;
      let constructionError = null;
      try {
        context.project.lockedAccess(() => {
          // Construct every action before the transaction so an Adobe
          // invalid-object exception cannot leave a partially applied edit.
          const nativeActions = [];
          try {
            for (const sourceItem of items) {
              nativeActions.push(
                context.editor.createCloneTrackItemAction(
                  sourceItem,
                  tick("0"),
                  videoOffset,
                  audioOffset,
                  true,
                  false
                )
              );
            }
          } catch (error) {
            constructionError = error;
            return;
          }
          ok = context.project.executeTransaction((compound) => {
            for (const nativeAction of nativeActions) compound.addAction(nativeAction);
          }, label + " attempt " + attempt);
        });
      } catch (error) {
        failure = String(error && error.message ? error.message : error);
      }
      if (constructionError) {
        failure = String(
          constructionError && constructionError.message
            ? constructionError.message
            : constructionError
        );
      }
      if (ok) {
        return { ok: true, attempts: attempt, cloned: items.length, failure: null };
      }
      lastFailure = failure || "clone transaction returned false";
      const retryable = /no longer valid|invalid parameter|illegal parameter|not valid/i.test(lastFailure);
      if (!retryable) {
        return { ok: false, attempts: attempt, failure: lastFailure };
      }
    } catch (error) {
      lastFailure = String(error && error.message ? error.message : error);
      if (error && error.svfCode === "backup_missing") throw error;
      if (!/no longer valid|invalid parameter|illegal parameter|not valid/i.test(lastFailure)) {
        return { ok: false, attempts: attempt, failure: lastFailure };
      }
    }
  }
  return { ok: false, attempts: 10, failure: lastFailure || "clone failed" };
}

async function handleRestoreBatch(payload) {
  const started = performance.now();
  const lockedSet = new Set(
    (payload.locked || []).map((ref) => String(ref.kind) + ":" + String(ref.index))
  );
  let cloned = 0;
  let retries = 0;
  const failures = [];
  for (const ref of payload.tracks || []) {
    if (lockedSet.has(String(ref.kind) + ":" + String(ref.index))) continue;
    let expectedRows = [];
    try {
      const initial = await backupContext(payload.backupName, payload.workingName, payload.sequenceId);
      expectedRows = await readBackupTrack(initial, ref.kind, ref.index);
    } catch (error) {
      throw error;
    }
    if (expectedRows.length === 0) continue;
    const label = "SvaraFlow restore " + ref.kind + " " + ref.index;
    const outcome = await cloneRestoreTrack(payload, ref, expectedRows, label);
    if (!outcome.ok) {
      failures.push(outcome.failure || "clone failed");
      throw errorCodeError(
        "restore_clone_failed",
        "could not clone " + ref.kind + " " + ref.index + ": " + (outcome.failure || "clone failed")
      );
    }
    retries += outcome.attempts - 1;
    cloned += outcome.cloned;
    // Settle check after the track action: wait (bounded) until our read-back
    // equals the backup clip list for this track before the next track action.
    const settled = await settleRestoreTrack(payload, ref, expectedRows);
    if (!settled.settled) {
      failures.push("settle check failed after " + ref.kind + " " + ref.index);
      throw errorCodeError(
        "restore_clone_failed",
        "settle check failed after cloning " + ref.kind + " " + ref.index +
          " (" + settled.actual.length + " of " + expectedRows.length + " clips read back)"
      );
    }
  }
  if (payload.lastBatch) {
    let saved = false;
    let saveError = null;
    for (let attempt = 1; attempt <= 3 && !saved; attempt += 1) {
      try {
        const context = await backupContext(payload.backupName, payload.workingName, payload.sequenceId);
        await context.project.save();
        saved = true;
      } catch (error) {
        saveError = error;
        if (attempt < 3) await sleep(30);
      }
    }
    if (!saved) {
      throw errorCodeError(
        "project_save_failed",
        "could not save project after restore: " +
          String(saveError && saveError.message ? saveError.message : saveError)
      );
    }
  }
  return {
    requestId: String(payload.requestId || ""),
    batchIndex: Number(payload.batchIndex || 0),
    applied: cloned,
    counts: { cloned },
    elapsedMs: Math.round(performance.now() - started),
    retries,
    failures
  };
}

async function handleUxpCutBatch(payload) {
  const started = performance.now();
  try {
    return await runUxpCutBatchAttempt(payload, started);
  } catch (error) {
    const message = String((error && error.message) || error);
    if (/no longer valid/i.test(message)) {
      throw errorCodeError("item_handle_invalid", message);
    }
    throw error;
  }
}

async function runUxpCutBatchAttempt(payload, started) {
  const project = await ppro.Project.getActiveProject();
  if (!project) throw errorCodeError("no_project", "no active project");
  const sequenceId = String(payload.sequenceId || "");
  if (!sequenceId) throw errorCodeError("sequence_id_missing", "sequence id is missing");
  const sequence = await activateSequenceById(project, sequenceId);
  const txn = payload.transaction || {};
  const phase = String(txn.phase || "");
  const trackRef = txn.track || {};
  const kind = String(trackRef.kind || "");
  const index = Number(trackRef.index);
  if (kind !== "video" && kind !== "audio") {
    throw errorCodeError("track_kind_invalid", "invalid track kind " + kind);
  }
  if (!Number.isInteger(index) || index < 0) {
    throw errorCodeError("track_index_invalid", "invalid track index " + trackRef.index);
  }
  const track =
    kind === "video" ? await sequence.getVideoTrack(index) : await sequence.getAudioTrack(index);
  if (!track) {
    throw errorCodeError("track_missing", "track " + kind + " " + index + " is missing");
  }
  let items = (await track.getTrackItems(ppro.Constants.TrackItemType.CLIP, false)) || [];
  const starts = [];
  const ends = phase === "removeOriginals" ? [] : null;
  for (const item of items) {
    starts.push(item ? ticksOf(await item.getStartTime()) : "");
    if (ends) ends.push(item ? ticksOf(await item.getEndTime()) : "");
  }
  for (const expected of payload.expectedBefore || []) {
    const ref = (expected && expected.track) || {};
    const ekind = String(ref.kind || "");
    const eindex = Number(ref.index);
    let spanItems;
    if (ekind === kind && eindex === index) {
      spanItems = items;
    } else if (ekind === "video" || ekind === "audio") {
      const otherTrack =
        ekind === "video" ? await sequence.getVideoTrack(eindex) : await sequence.getAudioTrack(eindex);
      if (!otherTrack) {
        throw errorCodeError("track_missing", "track " + ekind + " " + eindex + " is missing");
      }
      spanItems =
        (await otherTrack.getTrackItems(ppro.Constants.TrackItemType.CLIP, false)) || [];
    } else {
      throw errorCodeError("track_kind_invalid", "invalid expected track kind " + ekind);
    }
    const count = spanItems.length;
    if (count !== Number(expected.clipCount)) {
      throw errorCodeError(
        "state_mismatch",
        "clip count changed on " + ekind + " " + eindex + ": expected " + expected.clipCount + ", found " + count
      );
    }
    if (count > 0) {
      const firstStart = ticksOf(await spanItems[0].getStartTime());
      const lastEnd = ticksOf(await spanItems[count - 1].getEndTime());
      if (
        expected.firstStart !== undefined &&
        expected.firstStart !== null &&
        String(firstStart) !== String(expected.firstStart)
      ) {
        throw errorCodeError(
          "state_mismatch",
          "first clip start changed on " + ekind + " " + eindex + ": expected " + expected.firstStart + ", found " + firstStart
        );
      }
      if (
        expected.lastEnd !== undefined &&
        expected.lastEnd !== null &&
        String(lastEnd) !== String(expected.lastEnd)
      ) {
        throw errorCodeError(
          "state_mismatch",
          "last clip end changed on " + ekind + " " + eindex + ": expected " + expected.lastEnd + ", found " + lastEnd
        );
      }
    }
  }
  const phaseItems = Array.isArray(txn.items) ? txn.items : [];
  if (phaseItems.length === 0) {
    throw errorCodeError("empty_batch", "UXP cut batch has no operations");
  }
  if (phaseItems.length > 100) {
    throw errorCodeError("too_many_actions", "UXP cut batch has " + phaseItems.length + " actions (limit 100)");
  }
  if (
    phase !== "clone" &&
    phase !== "removeOriginals" &&
    phase !== "setEnd" &&
    phase !== "setOut" &&
    phase !== "setIn" &&
    phase !== "move"
  ) {
    throw errorCodeError("unknown_phase", "unknown UXP cut phase " + phase);
  }
  const targetField =
    phase === "clone"
      ? "sourceStart"
      : phase === "removeOriginals"
        ? "start"
        : "clipStart";
  const targets = phaseItems.map((item) => ({
    start: String(item[targetField]),
    end: phase === "removeOriginals" ? String(item.end) : null,
    index: -1
  }));
  let remaining = targets.length;
  for (let itemIndex = 0; itemIndex < starts.length && remaining > 0; itemIndex += 1) {
    if (!starts[itemIndex]) continue;
    for (let t = 0; t < targets.length; t += 1) {
      if (targets[t].index !== -1) continue;
      if (!sameTicks(starts[itemIndex], targets[t].start)) continue;
      if (phase === "removeOriginals" && !sameTicks(ends[itemIndex], targets[t].end)) continue;
      targets[t].index = itemIndex;
      remaining -= 1;
    }
  }
  const missingTarget = targets.findIndex((target) => target.index === -1);
  if (missingTarget !== -1) {
    const item = phaseItems[missingTarget];
    if (phase === "clone") {
      throw errorCodeError("source_missing", "source clip missing at " + item.sourceStart);
    }
    if (phase === "removeOriginals") {
      throw errorCodeError(
        "remove_piece_missing",
        "original clip missing [" + item.start + ", " + item.end + ")"
      );
    }
    throw errorCodeError("trim_item_missing", "item missing before " + phase + " at " + item.clipStart);
  }
  // Match targets to item objects from this single fetch and use those same
  // handles synchronously inside the lock below. Re-fetching by index after
  // the asynchronous start-time reads can return a different order.
  const prepared = phaseItems.map((item, position) => {
    const target = targets[position];
    const matchedItem = items[target.index];
    if (!matchedItem) {
      throw errorCodeError(
        "item_handle_invalid",
        "item missing for " + phase + " index " + target.index + " at " + target.start +
          " (len " + items.length + ", valueType " + typeof matchedItem + ")"
      );
    }
    const row = { item: matchedItem, start: target.start };
    if (phase === "clone") {
      return {
        kind: "clone",
        row,
        deltaTicks: subtractTicks(item.scratchStart, item.sourceStart)
      };
    }
    if (phase === "removeOriginals") {
      return { kind: "removeOriginals", row };
    }
    if (phase === "setEnd") {
      return { kind: "setEnd", row, end: String(item.end) };
    }
    if (phase === "setOut") {
      return { kind: "setOut", row, outPoint: String(item.outPoint) };
    }
    if (phase === "setIn") {
      return { kind: "setIn", row, inPoint: String(item.inPoint) };
    }
    return { kind: "move", row, delta: String(item.delta) };
  });
  const editor = ppro.SequenceEditor.getEditor(sequence);
  if (!editor) throw errorCodeError("editor_missing", "sequence editor is unavailable");
  const media =
    kind === "video" ? ppro.Constants.MediaType.VIDEO : ppro.Constants.MediaType.AUDIO;
  const buildAction = (entry) => {
    if (entry.kind === "clone") {
      return editor.createCloneTrackItemAction(
        entry.row.item,
        tick(entry.deltaTicks),
        kind === "video" ? 0 : -1,
        kind === "audio" ? 0 : -1,
        true,
        false
      );
    }
    if (entry.kind === "removeOriginals") {
      return editor.createRemoveItemsAction(entry.selection, false, media, false);
    }
    if (entry.kind === "setEnd") {
      return entry.row.item.createSetEndAction(tick(entry.end));
    }
    if (entry.kind === "setOut") {
      return entry.row.item.createSetOutPointAction(tick(entry.outPoint));
    }
    if (entry.kind === "setIn") {
      return entry.row.item.createSetInPointAction(tick(entry.inPoint));
    }
    return entry.row.item.createMoveAction(tick(entry.delta));
  };
  let ok = false;
  let constructionError = null;
  project.lockedAccess(() => {
    for (const entry of prepared) {
      if (entry.kind === "removeOriginals") {
        let selection = null;
        ppro.TrackItemSelection.createEmptySelection((candidate) => {
          candidate.addItem(entry.row.item, true);
          selection = candidate;
        });
        if (!selection) {
          constructionError = errorCodeError(
            "selection_failed",
            "could not select original clip for removal"
          );
          return;
        }
        entry.selection = selection;
      }
    }
    // Construct and add each action inside the transaction callback; a
    // failed constructor throws so Premiere aborts the transaction before it
    // commits. Holding 100 native action objects in an array before addAction
    // caused intermittent libdynamic-napi crash/exception failures on 26.5.2.
    ok = project.executeTransaction((compound) => {
      for (let actionIndex = 0; actionIndex < prepared.length; actionIndex += 1) {
        const entry = prepared[actionIndex];
        let action = null;
        let lastMessage = "";
        for (let tryIndex = 1; tryIndex <= 4 && !action; tryIndex += 1) {
          try {
            action = buildAction(entry);
          } catch (error) {
            lastMessage = String((error && error.message) || error);
          }
        }
        if (!action) {
          constructionError = errorCodeError(
            /no longer valid|invalid parameter|illegal parameter/i.test(lastMessage)
              ? "item_handle_invalid"
              : "cut_action_failed",
            "UXP cut " + phase + " on " + kind + " " + index + " action " + actionIndex +
              " at " + entry.row.start +
              (entry.deltaTicks !== undefined ? " (delta " + entry.deltaTicks + ")" : "") +
              ": " + lastMessage
          );
          throw constructionError;
        }
        compound.addAction(action);
      }
    }, "SvaraFlow UXP cut " + phase);
  });
  if (constructionError) {
    throw constructionError;
  }
  if (!ok) {
    throw errorCodeError("cut_transaction_failed", "UXP cut transaction returned false for " + phase);
  }
  // Settle check after the transaction: re-fetch the sequence/track and wait
  // (bounded) until the clip count matches the expected post-action count.
  const expectedAfter =
    starts.length +
    (phase === "clone" ? prepared.length : phase === "removeOriginals" ? -prepared.length : 0);
  let settled = false;
  for (let settleAttempt = 1; settleAttempt <= 20 && !settled; settleAttempt += 1) {
    await sleep(25);
    try {
      const freshSequence = await activateSequenceById(project, sequenceId);
      const freshTrack =
        kind === "video"
          ? await freshSequence.getVideoTrack(index)
          : await freshSequence.getAudioTrack(index);
      const settledItems =
        (await freshTrack.getTrackItems(ppro.Constants.TrackItemType.CLIP, false)) || [];
      if (settledItems.length === expectedAfter) settled = true;
    } catch (ignoredSettle) {
      // Transient reconnect: retry the fresh read-back within the bound.
    }
  }
  if (!settled) {
    throw errorCodeError(
      "cut_verify_failed",
      "UXP cut " + phase + " on " + kind + " " + index +
        " did not settle to " + expectedAfter + " clips"
    );
  }
  const counts = {};
  if (phase === "clone") {
    counts.cloned = prepared.length;
  } else if (phase === "removeOriginals") {
    counts.removes = prepared.length;
  } else if (phase === "setEnd" || phase === "setOut" || phase === "setIn") {
    counts.trimmed = prepared.length;
  } else if (phase === "move") {
    counts.moves = prepared.length;
  }
  if (payload.lastBatch) {
    let saved = false;
    let saveError = null;
    for (let attempt = 1; attempt <= 3 && !saved; attempt += 1) {
      try {
        await project.save();
        saved = true;
      } catch (error) {
        saveError = error;
        if (attempt < 3) await sleep(30);
      }
    }
    if (!saved) {
      throw errorCodeError(
        "project_save_failed",
        "could not save project: " + String(saveError && saveError.message ? saveError.message : saveError)
      );
    }
  }
  return {
    requestId: String(payload.requestId || ""),
    batchIndex: Number(payload.batchIndex || 0),
    applied: prepared.length,
    counts,
    elapsedMs: Math.round(performance.now() - started)
  };
}

const ALLOWED_TYPES = {
  "uxp.cut.batch": handleUxpCutBatch,
  "restore.batch": handleRestoreBatch,
  "markers.apply": handleMarkersApply,
  "clips.read": handleClipsRead
};

async function handleRequest(message) {
  try {
    const type = String((message && message.type) || "");
    const handler = ALLOWED_TYPES[type];
    if (!handler) {
      return { error: { code: "unsupported_message", message: "UXP bridge does not handle " + type } };
    }
    const payload = await handler((message && message.payload) || {});
    return { payload };
  } catch (error) {
    return { error: errorPayload(error) };
  }
}

let socket = null;
let connectTimer = null;
let busy = false;
let queue = [];

function scheduleConnect(delay) {
  if (connectTimer) return;
  connectTimer = setTimeout(() => {
    connectTimer = null;
    try {
      connect().catch((error) => {
        setStatus("SvaraFlow UXP bridge: reconnect failed " + String(error));
        scheduleConnect(1000);
      });
    } catch (error) {
      setStatus("SvaraFlow UXP bridge: reconnect failed " + String(error));
      scheduleConnect(1000);
    }
  }, delay);
}

async function connect() {
  try {
    if (socket && (socket.readyState === 0 || socket.readyState === 1)) return;
    const info = await readBridgeFile();
    if (!info) {
      setStatus("SvaraFlow UXP bridge: waiting for app bridge file");
      scheduleConnect(500);
      return;
    }
    let nextSocket;
    try {
      nextSocket = new WebSocket("ws://127.0.0.1:" + info.port);
    } catch (error) {
      scheduleConnect(500);
      return;
    }
    socket = nextSocket;
    nextSocket.onopen = () => {
      try {
        if (socket !== nextSocket) return;
        setStatus("SvaraFlow UXP bridge: connected");
        let hostVersion = "";
        try {
          hostVersion = String((uxp && uxp.host && uxp.host.version) || "");
        } catch (ignoredHost) {}
        try {
          nextSocket.send(
            JSON.stringify({
              protocolVersion: "1.1",
              id: "hello-uxp",
              type: "hello",
              payload: {
                token: info.token,
                host: "Premiere Pro",
                hostVersion,
                bridgeVersion: "0.1.0",
                component: "uxp"
              }
            })
          );
        } catch (ignoredSend) {}
      } catch (ignoredOpen) {}
    };
    nextSocket.onmessage = (event) => {
      try {
        if (socket !== nextSocket) return;
        let message;
        try {
          message = JSON.parse(String(event.data));
        } catch (ignoredParse) {
          return;
        }
        if (!message || !message.id) return;
        if (message.type === "error") {
          if (message.id === "hello-uxp") {
            try { nextSocket.close(); } catch (ignoredClose) {}
          }
          return;
        }
        queue.push(message);
        pump(nextSocket);
      } catch (ignoredMessage) {}
    };
    nextSocket.onclose = () => {
      try {
        if (socket === nextSocket) socket = null;
        queue = [];
        busy = false;
        setStatus("SvaraFlow UXP bridge: reconnecting");
        scheduleConnect(500);
      } catch (ignoredOnClose) {}
    };
    nextSocket.onerror = () => {
      try { nextSocket.close(); } catch (ignoredError) {}
    };
  } catch (error) {
    setStatus("SvaraFlow UXP bridge: reconnect failed " + String(error));
    scheduleConnect(1000);
  }
}

function sendOutcome(activeSocket, message, outcome) {
  try {
    if (!socket || socket !== activeSocket || activeSocket.readyState !== 1) return;
    let envelope;
    if (outcome && outcome.error) {
      envelope = {
        protocolVersion: "1.1",
        id: message.id,
        type: "error",
        payload: errorPayload(outcome.error)
      };
    } else {
      envelope = {
        protocolVersion: "1.1",
        id: message.id,
        type: message.type,
        payload: outcome ? outcome.payload : null
      };
    }
    activeSocket.send(JSON.stringify(envelope));
  } catch (ignoredRespond) {}
}

function sendUnhandled(activeSocket, message, error) {
  const code = error && error.code ? String(error.code) : "unhandled_error";
  const text = error && error.message ? String(error.message) : String(error);
  sendOutcome(activeSocket, message, { error: { code, message: text } });
}

async function drain(activeSocket, message) {
  try {
    let outcome;
    try {
      outcome = await handleRequest(message);
    } catch (error) {
      outcome = { error: errorPayload(error) };
    }
    sendOutcome(activeSocket, message, outcome);
  } catch (error) {
    sendUnhandled(activeSocket, message, { code: "unhandled_error", message: String(error) });
  } finally {
    busy = false;
    try {
      pump(activeSocket);
    } catch (ignoredPump) {}
  }
}

function pump(activeSocket) {
  if (busy || queue.length === 0) return;
  busy = true;
  let message = null;
  try {
    message = queue.shift();
  } catch (ignoredShift) {
    busy = false;
    return;
  }
  if (!message) {
    busy = false;
    return;
  }
  try {
    drain(activeSocket, message).catch((error) => {
      busy = false;
      sendUnhandled(activeSocket, message, { code: "unhandled_error", message: String(error) });
      try {
        pump(activeSocket);
      } catch (ignoredPump) {}
    });
  } catch (error) {
    busy = false;
    sendUnhandled(activeSocket, message, { code: "unhandled_error", message: String(error) });
    try {
      pump(activeSocket);
    } catch (ignoredPump) {}
  }
}

try {
  if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
    window.addEventListener("unhandledrejection", (event) => {
      try {
        if (event && typeof event.preventDefault === "function") event.preventDefault();
      } catch (ignoredPrevent) {}
      setStatus("SvaraFlow UXP bridge: internal error handled");
    });
  }
} catch (ignoredListener) {}

scheduleConnect(300);
