/* SvaraFlow UXP companion bridge (development-loaded through UXP Developer
 * Tool; UPIA packaging is T7). Connects to the local app WebSocket server and
 * serves restore.batch, markers.apply and clips.read. No third-party code. */
const TICKS_PER_SECOND = 254016000000;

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
    const ticks = Number(time.ticks);
    if (Number.isFinite(ticks)) return String(Math.round(ticks));
  } catch (ignoredTicks) {}
  const seconds = Number(time.seconds);
  if (!Number.isFinite(seconds)) return "0";
  return String(Math.round(seconds * TICKS_PER_SECOND));
}

function secondsOfTicks(value) {
  return Number(value) / TICKS_PER_SECOND;
}

function tick(value) {
  return ppro.TickTime.createWithSeconds(Number(value));
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function errorCodeError(code, message) {
  const error = new Error(message);
  error.svfCode = code;
  return error;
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

async function activateWorkingSequence(project, sequenceId, sequenceName) {
  let active = await project.getActiveSequence();
  if (active && String(active.guid) === String(sequenceId)) return active;
  if (active && String(active.name) === String(sequenceName)) return active;
  const sequences = await project.getSequences();
  const target = sequences.find(
    (item) => String(item.guid) === String(sequenceId) || String(item.name) === String(sequenceName)
  );
  if (!target) throw errorCodeError("sequence_missing", "sequence " + sequenceName + " is missing");
  try {
    project.setActiveSequence(target);
    active = await project.getActiveSequence();
  } catch (ignoredActivate) {}
  if (!active || (String(active.guid) !== String(sequenceId) && String(active.name) !== String(sequenceName))) {
    throw errorCodeError("active_sequence_mismatch", "could not activate sequence " + sequenceName);
  }
  return active;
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
  const project = await ppro.Project.getActiveProject();
  if (!project) throw errorCodeError("no_project", "no active project");
  const sequence = await activateWorkingSequence(project, payload.sequenceId, payload.sequenceName);
  const markers = await ppro.Markers.getMarkers(sequence);
  const rows = await markers.getMarkers();
  let moved = 0;
  let deleted = 0;
  const actions = [];
  // Resolve marker fields once asynchronously.
  const resolved = [];
  for (const marker of rows || []) {
    resolved.push({
      marker,
      name: String(await marker.getName()),
      comments: String(await marker.getComments()),
      start: Number(ticksOf(await marker.getStart()))
    });
  }
  for (const del of payload.deletes || []) {
    const from = Number(del.from);
    const match = resolved.find(
      (row) => row.name === String(del.name) && row.comments === String(del.comments) && Math.abs(row.start - from) <= 1
    );
    if (match) {
      actions.push({ kind: "remove", marker: match.marker });
      resolved.splice(resolved.indexOf(match), 1);
      deleted += 1;
    }
  }
  for (const move of payload.moves || []) {
    const from = Number(move.from);
    const match = resolved.find(
      (row) => row.name === String(move.name) && row.comments === String(move.comments) && Math.abs(row.start - from) <= 1
    );
    if (!match) throw errorCodeError("marker_missing", "marker " + move.name + " at " + move.from + " was not found");
    actions.push({ kind: "remove", marker: match.marker });
    actions.push({
      kind: "add",
      name: String(move.name),
      comments: String(move.comments),
      seconds: secondsOfTicks(move.to)
    });
    resolved.splice(resolved.indexOf(match), 1);
    moved += 1;
  }
  let added = 0;
  for (const item of payload.adds || []) {
    actions.push({
      kind: "add",
      name: String(item.name),
      comments: String(item.comments),
      seconds: secondsOfTicks(item.start)
    });
    added += 1;
  }
  if (actions.length > 0) {
    let ok = false;
    project.lockedAccess(() => {
      ok = project.executeTransaction((compound) => {
        for (const action of actions) {
          if (action.kind === "remove") {
            compound.addAction(markers.createRemoveMarkerAction(action.marker));
          } else {
            compound.addAction(
              markers.createAddMarkerAction(
                action.name,
                "Comment",
                tick(action.seconds),
                tick(0),
                action.comments
              )
            );
          }
        }
      }, "SvaraFlow markers apply");
    });
    if (!ok) throw errorCodeError("markers_apply_failed", "marker transaction returned false");
    if (payload.lastBatch) {
      try {
        await project.save();
      } catch (ignoredSave) {}
    }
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

async function tryCloneBatch(context, slice, videoOffset, audioOffset, label) {
  let ok = false;
  let failure = null;
  try {
    context.project.lockedAccess(() => {
      ok = context.project.executeTransaction((compound) => {
        for (const item of slice) {
          compound.addAction(
            context.editor.createCloneTrackItemAction(
              item,
              tick(0),
              videoOffset,
              audioOffset,
              true,
              false
            )
          );
        }
      }, label);
    });
  } catch (error) {
    failure = String(error && error.message ? error.message : error);
  }
  return { ok, failure };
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
    let expectedCount = 0;
    let done = false;
    for (let attempt = 1; attempt <= 10 && !done; attempt += 1) {
      if (attempt > 1) {
        retries += 1;
        await sleep(30);
      }
      try {
        const context = await backupContext(payload.backupName, payload.workingName, payload.sequenceId);
        const sourceTrack =
          ref.kind === "video"
            ? await context.backup.getVideoTrack(Number(ref.index))
            : await context.backup.getAudioTrack(Number(ref.index));
        if (!sourceTrack) throw errorCodeError("track_missing", "backup track " + ref.kind + " " + ref.index + " is missing");
        const items = await sourceTrack.getTrackItems(ppro.Constants.TrackItemType.CLIP, false);
        if (attempt === 1) expectedCount = items.length;
        if (items.length !== expectedCount) {
          failures.push("source count changed on " + ref.kind + " " + ref.index);
          continue;
        }
        if (items.length === 0) {
          done = true;
          break;
        }
        const videoOffset = ref.kind === "video" ? 0 : -1;
        const audioOffset = ref.kind === "audio" ? 0 : -1;
        const outcome = await tryCloneBatch(
          context,
          items,
          videoOffset,
          audioOffset,
          "SvaraFlow restore " + ref.kind + " " + ref.index + " attempt " + attempt
        );
        if (outcome.ok) {
          cloned += items.length;
          done = true;
          break;
        }
        if (outcome.failure) failures.push(outcome.failure);
      } catch (error) {
        failures.push(String(error && error.message ? error.message : error));
        if (error && error.svfCode === "backup_missing") throw error;
      }
    }
    if (!done) {
      throw errorCodeError("restore_clone_failed", "could not clone " + ref.kind + " " + ref.index + ": " + failures.slice(-3).join("; "));
    }
  }
  if (payload.lastBatch) {
    for (let attempt = 1; attempt <= 3; attempt += 1) {
      try {
        const context = await backupContext(payload.backupName, payload.workingName, payload.sequenceId);
        await context.project.save();
        break;
      } catch (ignoredSave) {
        await sleep(30);
      }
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

const ALLOWED_TYPES = {
  "restore.batch": handleRestoreBatch,
  "markers.apply": handleMarkersApply,
  "clips.read": handleClipsRead
};

async function handleRequest(message) {
  const type = String(message.type || "");
  const handler = ALLOWED_TYPES[type];
  if (!handler) {
    return { error: { code: "unsupported_message", message: "UXP bridge does not handle " + type } };
  }
  try {
    const payload = await handler(message.payload || {});
    return { payload };
  } catch (error) {
    return {
      error: {
        code: (error && error.svfCode) || "host_error",
        message: String((error && error.message) || error)
      }
    };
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
    connect();
  }, delay);
}

async function connect() {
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
    if (socket !== nextSocket) return;
    setStatus("SvaraFlow UXP bridge: connected");
    let hostVersion = "";
    try {
      hostVersion = String((uxp.host && uxp.host.version) || "");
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
  };
  nextSocket.onmessage = (event) => {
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
  };
  nextSocket.onclose = () => {
    if (socket === nextSocket) socket = null;
    queue = [];
    busy = false;
    setStatus("SvaraFlow UXP bridge: reconnecting");
    scheduleConnect(500);
  };
  nextSocket.onerror = () => {
    try { nextSocket.close(); } catch (ignoredError) {}
  };
}

function pump(activeSocket) {
  if (busy || queue.length === 0) return;
  busy = true;
  const message = queue.shift();
  handleRequest(message).then((outcome) => {
    if (socket === activeSocket && activeSocket.readyState === 1) {
      let envelope;
      if (outcome.error) {
        envelope = {
          protocolVersion: "1.1",
          id: message.id,
          type: "error",
          payload: outcome.error
        };
      } else {
        envelope = {
          protocolVersion: "1.1",
          id: message.id,
          type: message.type,
          payload: outcome.payload
        };
      }
      try {
        activeSocket.send(JSON.stringify(envelope));
      } catch (ignoredRespond) {}
    }
    busy = false;
    pump(activeSocket);
  });
}

scheduleConnect(300);
