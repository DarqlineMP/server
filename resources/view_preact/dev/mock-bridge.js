// A stand-in for the page bridge of the DarqlineMP client, for building a view in an ordinary browser. Load it before
// the page's own scripts:
//
//   <script src="dev/mock-bridge.js" data-mock="dev/mock.json"></script>
//
// It gives the page the `darqlinemp` object, delivers the theme, the voice state, the HUD readout and the snapshots of
// the mock file after the page loads, logs every action the page proposes and outlines the input regions the page
// names. It answers no action: what an action does is the resource's decision on the server. To see another state,
// edit the mock file and press "Resend". Inside the client the real bridge is already there and this script does
// nothing; do not ship it in a resource's client files.
(function () {
  "use strict";
  if (window.darqlinemp) return;

  const script = document.currentScript;
  // `data-mock` is relative to the page, like `src`; without it the file next to this script.
  const mockUrl = (
    script.dataset.mock ? new URL(script.dataset.mock, document.baseURI) : new URL("mock.json", script.src)
  ).href;

  // The limits the client and the server enforce; the mock only warns, so that a page over them is noticed early.
  const NAME = /^[a-z0-9_]{1,31}$/;
  const MAX_FIELDS = 16;
  const MAX_REGIONS = 32;
  const MAX_SNAPSHOT_BYTES = 16 * 1024;

  const handlers = {};
  const themed = [];
  const voiced = [];
  const hudded = [];
  let revision = 0;
  let theme = null;
  let voice = null;
  let hud;

  const each = (list, value) =>
    list.forEach((handler) => {
      try {
        handler(value);
      } catch (error) {
        console.error(error);
      }
    });

  const bridge = {
    on(topic, handler) {
      (handlers[topic] = handlers[topic] || []).push(handler);
    },
    onTheme(handler) {
      themed.push(handler);
      if (theme) handler(theme);
    },
    onVoice(handler) {
      voiced.push(handler);
      if (voice) handler(voice);
    },
    onHud(handler) {
      hudded.push(handler);
      if (hud !== undefined) handler(hud);
    },
    action(name, fields) {
      const sent = fields || {};
      const problems = [];
      if (!NAME.test(String(name))) problems.push("the name must be [a-z0-9_], 1 to 31 bytes");
      const entries = Object.entries(sent);
      if (entries.length > MAX_FIELDS) problems.push("more than " + MAX_FIELDS + " fields");
      for (const [key, value] of entries) {
        if (!NAME.test(key)) problems.push("field name '" + key + "' must be [a-z0-9_], 1 to 31 bytes");
        if (!["boolean", "number", "string"].includes(typeof value))
          problems.push("field '" + key + "' must be a boolean, a number or a string");
      }
      log("action " + name + " " + JSON.stringify(sent) + " r" + revision, problems);
    },
    setInputRegions(rects) {
      const list = rects || [];
      if (list.length > MAX_REGIONS) log("setInputRegions", ["more than " + MAX_REGIONS + " rectangles"]);
      drawRegions(list);
    },
    submitAuth(jwt) {
      log("submitAuth " + String(jwt).slice(0, 24) + "...", []);
    },
    secure(action, fields) {
      log("secure " + action + " " + JSON.stringify(fields || []), []);
      return Promise.reject(new Error("unavailable"));
    },
  };
  Object.defineProperty(bridge, "revision", { get: () => revision });
  Object.defineProperty(window, "darqlinemp", { value: bridge });

  function emit(snapshot) {
    const json = JSON.stringify(snapshot.data);
    if (new TextEncoder().encode(json).length > MAX_SNAPSHOT_BYTES)
      log("snapshot " + snapshot.topic, ["over 16 KiB of JSON: view:send would refuse it"]);
    // A snapshot without a revision keeps the view's revision, like view:send without one.
    if (typeof snapshot.revision === "number") revision = snapshot.revision;
    const data = JSON.parse(json);
    (handlers[snapshot.topic] || []).forEach((handler) => {
      try {
        handler(data, revision);
      } catch (error) {
        console.error(error);
      }
    });
  }

  async function deliver() {
    let mock;
    try {
      const response = await fetch(mockUrl, { cache: "no-store" });
      if (!response.ok) throw new Error("HTTP " + response.status);
      mock = await response.json();
    } catch (error) {
      log("mock file " + mockUrl, [String(error)]);
      return;
    }
    if (mock.theme) each(themed, (theme = mock.theme));
    if (mock.voice) each(voiced, (voice = mock.voice));
    if (mock.hud !== undefined) each(hudded, (hud = mock.hud));
    const snapshots = mock.snapshots || [];
    snapshots.forEach(emit);
    log("delivered " + snapshots.length + " snapshot(s) from " + mockUrl, []);
  }

  // The panel and the region outlines live in a shadow tree, out of reach of the page's styles.
  const host = document.createElement("div");
  const shadow = host.attachShadow({ mode: "open" });
  shadow.innerHTML =
    "<style>" +
    ":host{all:initial}" +
    "#regions{position:fixed;inset:0;pointer-events:none;z-index:2147483646}" +
    "#regions div{position:absolute;outline:1px dashed #0f0}" +
    "#panel{position:fixed;right:8px;bottom:8px;width:380px;z-index:2147483647;padding:6px;" +
    "background:rgb(0 0 0/.85);border:1px solid #444;color:#ddd;font:12px/1.4 Consolas,monospace}" +
    "#log{max-height:160px;overflow:auto;white-space:pre-wrap;color:#9c9}" +
    "#log .problem{color:#f88}" +
    "button{font:inherit;margin:0 4px 4px 0}" +
    "</style>" +
    '<div id="regions"></div>' +
    '<div id="panel"><button id="resend">Resend</button><button id="toggle">Regions</button>' +
    '<button id="clear">Clear</button><div id="log"></div></div>';
  const regions = shadow.getElementById("regions");
  const logBox = shadow.getElementById("log");
  shadow.getElementById("resend").onclick = deliver;
  shadow.getElementById("toggle").onclick = () => (regions.hidden = !regions.hidden);
  shadow.getElementById("clear").onclick = () => logBox.replaceChildren();

  function log(line, problems) {
    const entry = document.createElement("div");
    entry.textContent = line;
    for (const problem of problems) {
      const note = document.createElement("div");
      note.className = "problem";
      note.textContent = "  the client would drop this: " + problem;
      entry.append(note);
    }
    logBox.prepend(entry);
    if (problems.length) console.warn("[darqlinemp mock] " + line, problems);
    else console.log("[darqlinemp mock] " + line);
  }

  function drawRegions(rects) {
    regions.replaceChildren(
      ...rects.map((rect) => {
        const outline = document.createElement("div");
        outline.style.left = rect.x + "px";
        outline.style.top = rect.y + "px";
        outline.style.width = rect.width + "px";
        outline.style.height = rect.height + "px";
        return outline;
      }),
    );
  }

  // The client delivers what it holds once the page has loaded; so does the mock.
  window.addEventListener("load", () => {
    document.documentElement.append(host);
    deliver();
  });
})();
