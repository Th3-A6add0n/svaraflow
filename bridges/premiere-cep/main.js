/* SvaraFlow CEP bridge: reads {port, token} from the app bridge file, keeps a
 * WebSocket connection to the local app server and evaluates bounded
 * ExtendScript requests in Premiere Pro. No third-party code. */
(function () {
  "use strict";

  var cep = window.__adobe_cep__ || null;
  var hostEnv = {};
  try {
    hostEnv = cep ? JSON.parse(cep.getHostEnvironment()) : {};
  } catch (ignoredEnv) {
    hostEnv = {};
  }

  var statusEl = document.getElementById("status");
  var detailEl = document.getElementById("detail");
  function setStatus(text, detail) {
    try {
      if (statusEl) statusEl.textContent = text;
      if (detailEl && detail !== undefined) detailEl.textContent = detail;
    } catch (ignored) {}
  }

  var nodeRequire = null;
  try {
    if (typeof require === "function") {
      nodeRequire = require;
    } else if (window.cep_node && window.cep_node.require) {
      nodeRequire = window.cep_node.require.bind(window.cep_node);
    }
  } catch (ignoredRequire) {
    nodeRequire = null;
  }
  var proc = null;
  try {
    if (window.cep_node && window.cep_node.process) proc = window.cep_node.process;
    else if (typeof process !== "undefined") proc = process;
  } catch (ignoredProc) {
    proc = null;
  }
  function nodeModule(name) {
    if (!nodeRequire) return null;
    try {
      return nodeRequire(name);
    } catch (ignored) {
      return null;
    }
  }
  var fs = nodeModule("fs");
  var pathModule = nodeModule("path");
  var osModule = nodeModule("os");

  function env(name) {
    try {
      if (proc && proc.env && proc.env[name]) return proc.env[name];
    } catch (ignored) {}
    return null;
  }

  function bridgeFilePath() {
    if (!pathModule || !osModule) return null;
    try {
      var home = osModule.homedir();
      var platform = (proc && proc.platform) || osModule.platform() || "win32";
      if (platform === "win32") {
        var roaming = env("APP" + "DATA") || pathModule.join(home, "App" + "Data", "Roaming");
        return pathModule.join(roaming, "app.svaraflow.desktop", "bridge.json");
      }
      if (platform === "darwin") {
        return pathModule.join(home, "Library", "Application Support", "app.svaraflow.desktop", "bridge.json");
      }
      var config = env("XDG_CONFIG_HOME") || pathModule.join(home, ".config");
      return pathModule.join(config, "app.svaraflow.desktop", "bridge.json");
    } catch (ignored) {
      return null;
    }
  }

  function readBridgeFile() {
    var file = bridgeFilePath();
    if (!file || !fs) return null;
    try {
      if (!fs.existsSync(file)) return null;
      var text = fs.readFileSync(file, "utf8");
      var doc = JSON.parse(text);
      if (!doc || typeof doc.port !== "number" || !doc.token) return null;
      return { port: doc.port, token: String(doc.token) };
    } catch (ignored) {
      return null;
    }
  }

  function extensionPath() {
    if (!cep) return "";
    try {
      var raw = String(cep.getSystemPath("extension"));
      if (raw.indexOf("file:///") === 0) raw = decodeURIComponent(raw.substring(8));
      else if (raw.indexOf("file://") === 0) raw = decodeURIComponent(raw.substring(7));
      return raw;
    } catch (ignored) {
      return "";
    }
  }

  function findWavPreset() {
    if (!fs || !pathModule) return "";
    try {
      var platform = (proc && proc.platform) || (osModule && osModule.platform()) || "win32";
      var candidates = [];
      if (platform === "win32") {
        var base = env("ProgramFiles") || env("ProgramW6432") || "";
        var adobe = base ? pathModule.join(base, "Adobe") : "";
        if (adobe && fs.existsSync(adobe)) {
          fs.readdirSync(adobe).forEach(function (name) {
            if (/^Adobe Premiere Pro/i.test(name)) {
              candidates.push(pathModule.join(adobe, name, "Settings", "EncoderPresets", "Wave48mono16.epr"));
            }
          });
        }
      } else if (platform === "darwin") {
        var apps = "/Applications";
        if (fs.existsSync(apps)) {
          fs.readdirSync(apps).forEach(function (name) {
            if (/^Adobe Premiere Pro/i.test(name)) {
              candidates.push(pathModule.join(apps, name, "Contents", "Settings", "EncoderPresets", "Wave48mono16.epr"));
              candidates.push(pathModule.join(apps, name, "Settings", "EncoderPresets", "Wave48mono16.epr"));
            }
          });
        }
      }
      candidates.sort();
      for (var i = candidates.length - 1; i >= 0; i -= 1) {
        if (fs.existsSync(candidates[i])) return candidates[i];
      }
    } catch (ignored) {}
    return "";
  }

  function evalScript(script, callback) {
    if (!cep) {
      callback("EvalScript error. no CEP runtime");
      return;
    }
    try {
      cep.evalScript(script, function (result) {
        callback(String(result));
      });
    } catch (error) {
      callback("EvalScript error. " + error);
    }
  }

  var jsxReady = false;
  var capabilities = { qe: false, razor: false, addTransition: false, hostRender: false };
  var allowedTypes = {
    "sequence.get": true,
    "scope.get": true,
    "audio.map": true,
    "audio.render": true,
    "backup.create": true,
    "cut.batch": true,
    "restore.prepare": true,
    "restore.batch": true,
    "restore.swap": true,
    "transitions.apply": true,
    "transitions.read": true,
    "locks.restore": true,
    "outputs.restore": true,
    "sequence.usage": true,
    "markers.apply": true,
    "clips.read": true
  };
  var wavPreset = "";

  function ensureJsx(callback) {
    if (jsxReady) {
      callback(true);
      return;
    }
    var root = extensionPath();
    if (!fs || !pathModule || !root) {
      setStatus("SvaraFlow bridge: cannot read extension files");
      callback(false);
      return;
    }
    var parts = [];
    try {
      ["json.jsx", "core.jsx", "ops.jsx"].forEach(function (name) {
        parts.push(fs.readFileSync(pathModule.join(root, "jsx", name), "utf8"));
      });
    } catch (error) {
      setStatus("SvaraFlow bridge: jsx read failed", String(error));
      callback(false);
      return;
    }
    wavPreset = findWavPreset();
    var combined =
      parts.join("\n") +
      "\nSVF_WAV_PRESET=" +
      JSON.stringify(wavPreset || "") +
      ";\n'svf-jsx-ready';";
    evalScript(combined, function (result) {
      if (result !== "svf-jsx-ready") {
        setStatus("SvaraFlow bridge: jsx load failed", result);
        callback(false);
        return;
      }
      evalScript("(function(){try{return svfCapabilities();}catch(e){return JSON.stringify({qe:false,razor:false,addTransition:false,hostRender:false});}})();", function (capRaw) {
        try {
          var parsed = JSON.parse(capRaw);
          if (parsed && typeof parsed === "object") {
            capabilities = {
              qe: !!parsed.qe,
              razor: !!parsed.razor,
              addTransition: !!parsed.addTransition,
              hostRender: !!parsed.hostRender
            };
          }
        } catch (ignoredCaps) {}
        jsxReady = true;
        callback(true);
      });
    });
  }

  function handleRequest(message, callback) {
    var type = String(message.type || "");
    if (!allowedTypes[type]) {
      callback(null, { code: "unsupported_message", message: "CEP bridge does not handle " + type });
      return;
    }
    var payload = message.payload || {};
    var call =
      "(function(){try{var out=svfHandle(" +
      JSON.stringify(type) +
      "," +
      JSON.stringify(JSON.stringify(payload)) +
      ");return JSON.stringify(out);}catch(e){return JSON.stringify({__svfError:{code:e.svfCode||'host_error',message:String(e.message||e)+' line '+(e.line||0)}});}})();";
    evalScript(call, function (raw) {
      if (raw.indexOf("EvalScript error.") === 0) {
        callback(null, { code: "extendscript_error", message: raw });
        return;
      }
      var parsed;
      try {
        parsed = JSON.parse(raw);
      } catch (error) {
        callback(null, { code: "bridge_parse_error", message: "cannot parse host result: " + String(error) });
        return;
      }
      if (parsed && parsed.__svfError) {
        callback(null, { code: parsed.__svfError.code || "host_error", message: parsed.__svfError.message || "host error" });
        return;
      }
      callback(parsed, null);
    });
  }

  var socket = null;
  var queue = [];
  var busy = false;
  var connectTimer = null;

  function scheduleConnect(delay) {
    if (connectTimer) return;
    connectTimer = setTimeout(function () {
      connectTimer = null;
      connect();
    }, delay);
  }

  function connect() {
    if (socket && (socket.readyState === 0 || socket.readyState === 1)) return;
    if (!jsxReady) {
      ensureJsx(function (ok) {
        if (ok) scheduleConnect(150);
        else scheduleConnect(1000);
      });
      return;
    }
    var info = readBridgeFile();
    if (!info) {
      setStatus("SvaraFlow bridge: waiting for app bridge file");
      scheduleConnect(500);
      return;
    }
    var nextSocket;
    try {
      nextSocket = new WebSocket("ws://127.0.0.1:" + info.port);
    } catch (error) {
      scheduleConnect(500);
      return;
    }
    socket = nextSocket;
    nextSocket.onopen = function () {
      if (socket !== nextSocket) return;
      setStatus("SvaraFlow bridge: connected");
      try {
        nextSocket.send(
          JSON.stringify({
            protocolVersion: "1.1",
            id: "hello-cep",
            type: "hello",
            payload: {
              token: info.token,
              host: "Premiere Pro",
              hostVersion: String(hostEnv.appVersion || ""),
              bridgeVersion: "0.1.0",
              component: "cep",
              capabilities: capabilities
            }
          })
        );
      } catch (ignoredSend) {}
    };
    nextSocket.onmessage = function (event) {
      if (socket !== nextSocket) return;
      var message;
      try {
        message = JSON.parse(String(event.data));
      } catch (ignoredParse) {
        return;
      }
      if (!message || !message.id) return;
      if (message.type === "error") {
        if (message.id === "hello-cep") {
          try { nextSocket.close(); } catch (ignoredClose) {}
        }
        return;
      }
      queue.push(message);
      pump(nextSocket);
    };
    nextSocket.onclose = function () {
      if (socket === nextSocket) socket = null;
      queue = [];
      busy = false;
      setStatus("SvaraFlow bridge: reconnecting");
      scheduleConnect(500);
    };
    nextSocket.onerror = function () {
      try { nextSocket.close(); } catch (ignoredError) {}
    };
  }

  function pump(activeSocket) {
    if (busy || queue.length === 0) return;
    busy = true;
    var message = queue.shift();
    handleRequest(message, function (payload, error) {
      if (socket === activeSocket && activeSocket.readyState === 1) {
        var envelope;
        if (error) {
          envelope = {
            protocolVersion: "1.1",
            id: message.id,
            type: "error",
            payload: { code: error.code, message: error.message }
          };
        } else {
          envelope = {
            protocolVersion: "1.1",
            id: message.id,
            type: message.type,
            payload: payload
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

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", function () {
      ensureJsx(function () { scheduleConnect(200); });
    });
  } else {
    ensureJsx(function () { scheduleConnect(200); });
  }
})();
