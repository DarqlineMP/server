"use strict";
// The Studio page: it draws what the editor resource sends and proposes actions; the resource decides all of it. The
// panels take the mouse, the rest of the screen stays the native tool's.

const bridge = window.darqlinemp;
const $ = (id) => document.getElementById(id);
const PENDING_MS = 2000; // a proposal no snapshot answered in this long was refused: the field shows the server's value
const TREE_PAGE = 50; // rows of a tree page, as the resource sends them
const SEARCH_MS = 300; // after the last key of a search
const HOVER_MS = 150; // on a catalog row before its preview
const RECENT = 20;
const MAX_DEPTH = 6; // levels a child is shown in by; deeper ones stand at the last
const KINDS = {
  object: "Object",
  vehicle: "Vehicle",
  pickup: "Pickup",
  point: "Point",
  label: "Label",
  blip: "Blip",
  marker: "Marker",
  gang_zone: "Gang zone",
  colshape: "Colshape",
  checkpoint: "Checkpoint",
};
// The tree's groups in the resource's order.
const GROUPS = {
  object: "Objects",
  vehicle: "Vehicles",
  pickup: "Pickups",
  point: "Points",
  label: "Labels",
  blip: "Blips",
  marker: "Markers",
  gang_zone: "Gang zones",
  colshape: "Colshapes",
  checkpoint: "Checkpoints",
};
// What has no model: the resource places it ahead of the camera.
const LOGIC = [
  { kind: "point", form: "spawn", name: "Spawn point" },
  { kind: "point", form: "vehicle_spawn", name: "Vehicle spawn point" },
  { kind: "point", form: "checkpoint", name: "Checkpoint point" },
  { kind: "point", form: "zone", name: "Zone point" },
  { kind: "label", name: "Label" },
  { kind: "blip", name: "Blip" },
  { kind: "marker", name: "Marker" },
  { kind: "gang_zone", name: "Gang zone" },
  { kind: "colshape", form: "box", name: "Colshape: box" },
  { kind: "colshape", form: "sphere", name: "Colshape: sphere" },
  { kind: "colshape", form: "cylinder", name: "Colshape: cylinder" },
  { kind: "checkpoint", name: "Checkpoint" },
];

let state = null;
let revision = 0;
let glow = 1;

// An edit moves the revision before its answer comes: an action sent meanwhile would carry the old one and be refused as
// stale, so it waits for the answer (a blur commits a field just before the click that caused it).
const held = [];
let awaiting = false;
let awaitTimer = 0;

function act(name, fields) {
  if (awaiting) held.push(() => act(name, fields));
  else bridge.action(name, fields);
}

function edit(name, fields) {
  if (awaiting) {
    held.push(() => edit(name, fields));
    return;
  }
  bridge.action(name, fields);
  awaiting = true;
  awaitTimer = setTimeout(release, PENDING_MS);
}

function release() {
  awaiting = false;
  clearTimeout(awaitTimer);
  while (held.length && !awaiting) held.shift()();
}

const unit = () => window.innerHeight / 1080;
const rgb = (c) => `${(c >> 16) & 255} ${(c >> 8) & 255} ${c & 255}`;
const hex = (c) => `#${(c & 0xffffff).toString(16).padStart(6, "0")}`;
const mix = (a, b, t) => {
  const ch = (shift) => Math.round(((a >> shift) & 255) + (((b >> shift) & 255) - ((a >> shift) & 255)) * t);
  return (ch(16) << 16) | (ch(8) << 8) | ch(0);
};
const colors = { line: 0x009dff, accent: 0xb548ff };

function span(className, text) {
  const node = document.createElement("span");
  node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

// The text color on the theme's gradient, by the brightness of its middle: the core's rule.
function onGradient(from, to) {
  const ch = (shift) => ((((from >> shift) & 255) + ((to >> shift) & 255)) / 510) ** 2.2;
  return 0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0) > 0.45 ? "#05060a" : "#ffffff";
}

function applyTheme(t) {
  const root = document.documentElement.style;
  for (const name of ["text", "name", "time", "line", "accent", "panel"]) {
    const value = t["color_" + name];
    if (Number.isInteger(value)) root.setProperty("--" + name, rgb(value));
  }
  if (typeof t.opacity === "number") root.setProperty("--opacity", String(t.opacity));
  if (Number.isInteger(t.color_line)) colors.line = t.color_line;
  if (Number.isInteger(t.color_accent)) colors.accent = t.color_accent;
  root.setProperty("--on-gradient", onGradient(colors.line, colors.accent));
  root.setProperty("--node", rgb(mix(colors.line, colors.accent, 0.3)));
  glow = typeof t.glow === "number" ? t.glow : 1;
  root.setProperty("--glow", String(glow));
  document.documentElement.classList.toggle("mono", t.font === "mono");
  drawMarks();
}

// The logo's figure under a title, as the core draws it: lower rail, a 45-degree step, upper rail, a second rail back,
// both meeting the node; the upper one fades in from the left.
const SVG = "http://www.w3.org/2000/svg";
let markIds = 0;

function el(name, attrs, parent) {
  const node = document.createElementNS(SVG, name);
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, String(value));
  if (parent) parent.appendChild(node);
  return node;
}

function drawMark(host) {
  const s = unit();
  const w = host.clientWidth;
  const h = host.clientHeight;
  host.replaceChildren();
  if (w <= 0 || h <= 0) return;
  const id = "m" + ++markIds;
  const width = Math.max(1, Math.round(2 * s));
  const snap = (y) => Math.floor(y) + (width % 2 ? 0.5 : 0);
  const r = 7 * s;
  const gap = 4 * s;
  const cy = 10 * s;
  const x0 = 0;
  const nx = w - r;
  const step = x0 + (nx - x0) * 0.62;
  const up = snap(cy - gap);
  const lo = snap(cy + gap);
  const rise = lo - up;
  const tail = Math.min(120 * s, step - x0);

  const svg = el("svg", { width: w, height: h, viewBox: `0 0 ${w} ${h}` }, host);
  const defs = el("defs", {}, svg);
  const grad = el(
    "linearGradient",
    { id: id + "g", gradientUnits: "userSpaceOnUse", x1: x0, x2: w, y1: 0, y2: 0 },
    defs,
  );
  el("stop", { offset: 0, "stop-color": hex(colors.line) }, grad);
  el("stop", { offset: 1, "stop-color": hex(colors.accent) }, grad);
  const fade = el(
    "linearGradient",
    { id: id + "f", gradientUnits: "userSpaceOnUse", x1: x0, x2: x0 + tail, y1: 0, y2: 0 },
    defs,
  );
  el("stop", { offset: 0, "stop-color": "#fff", "stop-opacity": 0 }, fade);
  el("stop", { offset: 1, "stop-color": "#fff", "stop-opacity": 1 }, fade);
  const mask = el(
    "mask",
    { id: id + "k", maskUnits: "userSpaceOnUse", x: -20, y: -20, width: w + 40, height: h + 40 },
    defs,
  );
  el("rect", { x: -20, y: -20, width: w + 40, height: h + 40, fill: `url(#${id}f)` }, mask);

  const upper = `M${x0},${lo} L${step},${lo} L${step + rise},${up} L${nx},${up}`;
  const lower = `M${step + rise * 1.5},${lo} L${nx},${lo}`;
  const strokes =
    glow > 0
      ? [
          [width + 10 * s, 0.06 * glow],
          [width + 5 * s, 0.16 * glow],
          [width, 1],
        ]
      : [[width, 1]];
  for (const [sw, alpha] of strokes) {
    const common = {
      fill: "none",
      stroke: `url(#${id}g)`,
      "stroke-width": sw,
      "stroke-opacity": alpha,
      "stroke-linejoin": "miter",
    };
    el("path", { ...common, d: upper, mask: `url(#${id}k)` }, svg);
    el("path", { ...common, d: lower }, svg);
  }
  node(svg, nx, cy, r);
}

function node(svg, x, y, r) {
  const accent = hex(colors.accent);
  if (glow > 0) {
    for (const [k, alpha] of [
      [2.9, 0.05],
      [2.1, 0.1],
      [1.5, 0.18],
    ])
      el("circle", { cx: x, cy: y, r: r * k, fill: accent, "fill-opacity": alpha * glow }, svg);
  }
  el("circle", { cx: x, cy: y, r, fill: accent }, svg);
  el("circle", { cx: x, cy: y, r: r * 0.76, fill: hex(mix(colors.line, colors.accent, 0.3)) }, svg);
  el("circle", { cx: x, cy: y, r: r * 0.46, fill: "#ffffff" }, svg);
}

function drawMarks() {
  for (const host of document.querySelectorAll("[data-mark]")) drawMark(host);
}

// The rectangles of the panels take the mouse; the rest of the screen is the tool's.
let regionsQueued = false;

function declareRegions() {
  if (regionsQueued) return;
  regionsQueued = true;
  requestAnimationFrame(() => {
    regionsQueued = false;
    const rects = [];
    for (const panel of document.querySelectorAll(".panel")) {
      const r = panel.getBoundingClientRect();
      if (r.width > 0 && r.height > 0 && panel.offsetParent !== null)
        rects.push({
          x: Math.floor(r.left),
          y: Math.floor(r.top),
          width: Math.ceil(r.width),
          height: Math.ceil(r.height),
        });
    }
    bridge.setInputRegions(rects);
  });
}

// A list of fixed rows that draws only those in view: a group of 2000 costs no more than one of 20.
class List {
  constructor(host, draw, before, after) {
    this.host = host;
    this.spacer = host.querySelector(".spacer");
    this.draw = draw;
    this.before = before;
    this.after = after;
    this.count = 0;
    this.rows = [];
    host.addEventListener("scroll", () => this.paint());
    new ResizeObserver(() => this.paint()).observe(host);
  }

  rowPx() {
    return 38 * unit();
  }

  set(count) {
    this.count = count;
    this.spacer.style.height = `${count * this.rowPx()}px`;
    this.paint();
  }

  // The index of the row at a client y, or -1.
  at(y) {
    const r = this.host.getBoundingClientRect();
    if (y < r.top || y >= r.bottom) return -1;
    const i = Math.floor((y - r.top + this.host.scrollTop) / this.rowPx());
    return i < this.count ? i : -1;
  }

  // The row in view, near the middle when it has to move.
  show(index) {
    const h = this.rowPx();
    const top = index * h;
    if (top < this.host.scrollTop || top + h > this.host.scrollTop + this.host.clientHeight)
      this.host.scrollTop = Math.max(0, top - (this.host.clientHeight - h) / 2);
    this.paint();
  }

  // A hidden list draws nothing and asks for nothing: showing it paints it.
  paint() {
    if (this.host.offsetParent === null) return;
    const h = this.rowPx();
    const first = Math.max(0, Math.floor(this.host.scrollTop / h) - 2);
    const last = Math.min(this.count, Math.ceil((this.host.scrollTop + this.host.clientHeight) / h) + 2);
    if (this.before) this.before();
    while (this.rows.length < last - first) {
      const row = document.createElement("div");
      this.spacer.appendChild(row);
      this.rows.push(row);
    }
    this.rows.forEach((row, k) => {
      const index = first + k;
      if (index >= last) {
        row.hidden = true;
        return;
      }
      row.hidden = false;
      row.style.top = `${index * h}px`;
      row.className = "item";
      row.style.paddingLeft = "";
      row.dataset.index = String(index);
      this.draw(row, index);
    });
    if (this.after) this.after();
  }
}

// A row: what it is, an optional value at the right, and the node or the triangle at the left.
function fillRow(row, name, value, extra) {
  row.replaceChildren(span("node"), span("name", name));
  if (extra) row.classList.add(...extra);
  if (extra && (extra.includes("head") || extra.includes("back"))) row.prepend(span("tri"));
  if (value) row.appendChild(span("value", value));
}

// The tree of the map: pages the resource sends, one request in flight at a time, again after each change of the
// document or of the pick.
const tree = {
  open: new Set(), // shut at first: the groups with their counts are the map at a glance
  pages: {}, // by group: page number to { key, rows }
  lines: [],
  search: "",
  found: null, // { key, text, rows, total }
  around: null, // the entity "Show in list" waits for
  flight: null,
  timer: 0,
  missing: [],
};

const treeKey = () => `${revision}/${state && state.pick_parent ? 1 : 0}`;

function treeLines() {
  const lines = [];
  if (tree.search) {
    if (tree.found) for (const row of tree.found.rows) lines.push({ row });
  } else if (state) {
    for (const kind of Object.keys(GROUPS)) {
      const count = (state.groups && state.groups[kind]) || 0;
      if (count === 0) continue;
      lines.push({ group: kind, count });
      if (tree.open.has(kind)) for (let i = 0; i < count; i++) lines.push({ kind, index: i });
    }
  }
  tree.lines = lines;
}

function treeNote() {
  const note = $("tree-note");
  let text = "";
  if (tree.search && tree.found && tree.found.text === tree.search) {
    if (tree.found.total === 0) text = "Nothing matches";
    else if (tree.found.total > tree.found.rows.length)
      text = `The first ${tree.found.rows.length} of ${tree.found.total}: say more to narrow it`;
  } else if (!tree.search && state && state.count === 0) {
    text = "The map is empty: Add places the first one";
  }
  note.textContent = text;
  note.hidden = text === "";
}

function drawTreeRow(row, i) {
  const line = tree.lines[i];
  if (!line) return;
  if (line.group) {
    fillRow(row, GROUPS[line.group], String(line.count), ["head", ...(tree.open.has(line.group) ? ["open"] : [])]);
    return;
  }
  let entity = line.row;
  if (!entity) {
    const page = Math.floor(line.index / TREE_PAGE);
    const loaded = tree.pages[line.kind] && tree.pages[line.kind].get(page);
    if (!loaded || loaded.key !== treeKey()) tree.missing.push({ group: line.kind, page });
    entity = loaded && loaded.rows[line.index % TREE_PAGE];
  }
  if (!entity) {
    fillRow(row, "...", "", ["wait"]);
    return;
  }
  const classes = [];
  if (state && state.selected && state.selected.id === entity.id) classes.push("selected");
  if (entity.off) classes.push("off");
  const name = entity.name || KINDS[entity.kind] || entity.kind;
  fillRow(row, tree.search ? `${KINDS[entity.kind] || entity.kind} ${name}` : name, entity.id, classes);
  if (entity.depth) row.style.paddingLeft = `${(44 + 18 * Math.min(entity.depth, MAX_DEPTH)) * unit()}px`;
  row.dataset.id = entity.id;
}

// Each paint asks for the pages of the rows it drew.
const treeList = new List(
  $("tree"),
  (row, i) => drawTreeRow(row, i),
  () => (tree.missing = []),
  () => pump(),
);

function paintTree() {
  treeLines();
  treeList.set(tree.lines.length);
  treeNote();
}

// The next request: the row "Show in list" waits for, then the search, then the pages in view.
function pump() {
  if (tree.flight || !state || !state.started) return;
  let request = null;
  if (tree.around) {
    request = { name: "tree_page", fields: { around: tree.around } };
  } else if (tree.search && !(tree.found && tree.found.text === tree.search && tree.found.key === treeKey())) {
    request = { name: "tree_search", fields: { text: tree.search } };
  } else if (!tree.search && tree.missing.length > 0) {
    request = { name: "tree_page", fields: tree.missing[0] };
  }
  if (!request) return;
  tree.flight = request;
  clearTimeout(tree.timer);
  // No answer: refused by the rate or the revision. The next paint asks again; a missing entity is let go.
  tree.timer = setTimeout(() => {
    tree.flight = null;
    tree.around = null;
    paintTree();
  }, PENDING_MS);
  act(request.name, request.fields);
}

function onTree(data, rev) {
  const key = `${rev}/${data.picking ? 1 : 0}`;
  clearTimeout(tree.timer);
  tree.flight = null;
  if (typeof data.search === "string") {
    tree.found = { key, text: data.search, rows: data.rows || [], total: data.total || 0 };
  } else if (typeof data.group === "string") {
    if (!tree.pages[data.group]) tree.pages[data.group] = new Map();
    tree.pages[data.group].set(data.page, { key, rows: data.rows || [] });
    if (data.around && data.around === tree.around) {
      tree.around = null;
      tree.open.add(data.group);
      const at = (data.rows || []).findIndex((row) => row.id === data.around);
      paintTree();
      const line = tree.lines.findIndex((l) => l.group === data.group);
      if (line >= 0 && at >= 0) treeList.show(line + 1 + data.page * TREE_PAGE + at);
      return;
    }
  }
  paintTree();
}

$("tree").addEventListener("click", (e) => {
  const row = e.target.closest(".item");
  if (!row || !state || !state.started) return;
  const line = tree.lines[Number(row.dataset.index)];
  if (!line) return;
  if (line.group) {
    if (tree.open.has(line.group)) tree.open.delete(line.group);
    else tree.open.add(line.group);
    paintTree();
    return;
  }
  const id = row.dataset.id;
  if (!id || row.classList.contains("off")) return;
  act(state.pick_parent ? "attach_to" : "select", { id });
});

let searchTimer = 0;

function setupSearch(input, apply) {
  input.addEventListener("input", () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => apply(input.value.trim()), SEARCH_MS);
  });
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      clearTimeout(searchTimer);
      apply(input.value.trim());
      input.blur();
    }
  });
}

setupSearch($("tree-search"), (text) => {
  if (text === tree.search) return;
  tree.search = text;
  if (!text) tree.found = null;
  $("tree").scrollTop = 0;
  paintTree();
});

// The catalog: the resource's client files and its pickups, listed here; an add or a preview carries only the id.
const cat = {
  categories: [],
  all: [],
  recent: [],
  level: -1, // the category shown, -1 the list of them
  search: "",
  lines: [],
  failed: false,
  hoverTimer: 0,
  hovered: null, // the entry whose preview was asked for
  mouseY: null,
};

function sizeText(entry) {
  if (entry.size === undefined) return entry.model !== undefined ? `id ${entry.model}` : "";
  return `${entry.size < 10 ? entry.size.toFixed(1) : entry.size.toFixed(0)} m, id ${entry.model}`;
}

const sameEntry = (a, b) => a && b && a.kind === b.kind && a.model === b.model && a.form === b.form;

async function loadCatalog() {
  try {
    const [models, vehicles] = await Promise.all(
      ["catalog.json", "vehicles.json"].map((file) =>
        fetch(file).then((r) => {
          if (!r.ok) throw new Error(file);
          return r.json();
        }),
      ),
    );
    cat.models = models.map((group) => ({
      name: group.name,
      entries: group.models.map(([model, name, radius]) => ({ kind: "object", model, name, size: radius * 2 })),
    }));
    cat.vehicles = vehicles.map(([model, name]) => ({ kind: "vehicle", model, name }));
  } catch {
    cat.failed = true;
  }
  buildCatalog();
}

function onPickups(data) {
  const list = (group) => (data[group] || []).map(([model, name]) => ({ kind: "pickup", model, name }));
  cat.pickups = { items: list("items"), weapons: list("weapons") };
  buildCatalog();
}

function buildCatalog() {
  const categories = [
    { name: "Recent", entries: cat.recent },
    { name: "Map logic", entries: LOGIC },
  ];
  if (cat.vehicles) categories.push({ name: "Vehicles", entries: cat.vehicles });
  if (cat.pickups) {
    categories.push({ name: "Pickups", entries: cat.pickups.items });
    categories.push({ name: "Weapon pickups", entries: cat.pickups.weapons });
  }
  if (cat.models) categories.push(...cat.models);
  cat.categories = categories;
  cat.all = categories.slice(1).flatMap((c) => c.entries);
  paintCatalog();
}

function catalogLines() {
  if (cat.search) {
    const needle = cat.search.toLowerCase();
    const id = /^\d+$/.test(needle) ? Number(needle) : -1;
    const lines = cat.all
      .filter((entry) => entry.model === id || entry.name.toLowerCase().includes(needle))
      .map((entry) => ({ entry }));
    // Any object model makes a pickup too: found by its id, it is offered as one.
    const object = lines.find((line) => line.entry.kind === "object" && line.entry.model === id);
    if (object && !lines.some((line) => line.entry.kind === "pickup" && line.entry.model === id))
      lines.push({ entry: { kind: "pickup", model: id, name: object.entry.name + " as a pickup" } });
    return lines;
  }
  const category = cat.categories[cat.level];
  if (!category) return cat.categories.map((_c, i) => ({ category: i }));
  return [{ back: true }, ...category.entries.map((entry) => ({ entry }))];
}

function drawCatalogRow(row, i) {
  const line = cat.lines[i];
  if (!line) return;
  if (line.back) {
    const category = cat.categories[cat.level];
    fillRow(row, category.name, String(category.entries.length), ["head", "back"]);
  } else if (line.category !== undefined) {
    const category = cat.categories[line.category];
    fillRow(row, category.name, String(category.entries.length), ["head"]);
  } else {
    fillRow(row, line.entry.name, sizeText(line.entry), sameEntry(line.entry, cat.hovered) ? ["selected"] : []);
  }
}

const catalogList = new List($("catalog"), (row, i) => drawCatalogRow(row, i));

function paintCatalog() {
  cat.lines = catalogLines();
  catalogList.set(cat.lines.length);
  const note = $("catalog-note");
  let text = "";
  if (cat.failed) text = "The model list did not load";
  else if (cat.search && cat.lines.length === 0) text = "Nothing matches";
  else if (cat.level === 0 && !cat.search && cat.recent.length === 0) text = "What you add shows here";
  note.textContent = text;
  note.hidden = text === "";
}

setupSearch($("catalog-search"), (text) => {
  if (text === cat.search) return;
  cat.search = text;
  $("catalog").scrollTop = 0;
  paintCatalog();
});

$("catalog").addEventListener("click", (e) => {
  const row = e.target.closest(".item");
  if (!row || !state || !state.started) return;
  const line = cat.lines[Number(row.dataset.index)];
  if (!line) return;
  if (line.back || line.category !== undefined) {
    cat.level = line.back ? -1 : line.category;
    $("catalog").scrollTop = 0;
    paintCatalog();
    return;
  }
  const entry = line.entry;
  const fields = { kind: entry.kind };
  if (entry.model !== undefined) fields.model = entry.model;
  if (entry.form !== undefined) fields.form = entry.form;
  act("add", fields);
  if (entry.model !== undefined) {
    const at = cat.recent.findIndex((r) => sameEntry(r, entry));
    if (at >= 0) cat.recent.splice(at, 1);
    cat.recent.unshift(entry);
    cat.recent.length = Math.min(cat.recent.length, RECENT);
  }
  // The add takes the preview: the next hover asks again.
  cat.hovered = null;
  paintCatalog();
});

// A model's preview after HOVER_MS on its row; leaving the list takes it. A row without a model leaves the last one.
function hoverAt(y) {
  clearTimeout(cat.hoverTimer);
  const line = cat.lines[catalogList.at(y)];
  const entry = line && line.entry;
  if (!entry || entry.model === undefined || sameEntry(entry, cat.hovered) || !state || !state.started) return;
  cat.hoverTimer = setTimeout(() => {
    cat.hovered = entry;
    act("catalog_hover", { kind: entry.kind, model: entry.model });
    catalogList.paint();
  }, HOVER_MS);
}

$("catalog").addEventListener("mousemove", (e) => {
  cat.mouseY = e.clientY;
  hoverAt(e.clientY);
});
$("catalog").addEventListener("scroll", () => {
  if (cat.mouseY !== null) hoverAt(cat.mouseY);
});
$("catalog").addEventListener("mouseleave", () => {
  cat.mouseY = null;
  clearTimeout(cat.hoverTimer);
  if (cat.hovered) {
    cat.hovered = null;
    act("catalog_leave", {});
    catalogList.paint();
  }
});

function showTab(name) {
  for (const tab of document.querySelectorAll(".tab")) tab.classList.toggle("current", tab.dataset.tab === name);
  $("entities").hidden = name !== "entities";
  $("add").hidden = name !== "add";
  if (name === "entities") paintTree();
  else paintCatalog();
}

for (const tab of document.querySelectorAll(".tab")) tab.addEventListener("click", () => showTab(tab.dataset.tab));

// A field proposes its value on Enter or when it loses the focus, never on each key. The server answers with its value,
// or with why it took none; with no answer in PENDING_MS (a dropped action) the field shows the server's value in the
// error color.
const NUMBER = /^-?\d+(\.\d+)?$/;
const WHOLE = /^-?\d+$/;

function format(value) {
  return String(Math.round(value * 10000) / 10000);
}

function flashWrong(box) {
  box.classList.add("wrong");
  setTimeout(() => box.classList.remove("wrong"), PENDING_MS);
}

class Field {
  // `parse` gives the value of a text or null, `send` proposes it.
  constructor(input, parse, show, send) {
    this.input = input;
    this.box = input.parentElement;
    this.parse = parse;
    this.format = show;
    this.send = send;
    this.value = undefined;
    this.timer = 0;
    // The first click takes the whole value, so typing replaces it; a later click places the caret. Selecting on focus
    // alone would be undone by the click's own mouseup.
    input.addEventListener("mousedown", (e) => {
      if (document.activeElement === input || input.disabled) return;
      e.preventDefault();
      input.focus();
      input.select();
    });
    input.addEventListener("input", () => this.box.classList.toggle("wrong", this.parse(input.value) === null));
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        input.blur();
      }
    });
    input.addEventListener("blur", () => this.commit());
  }

  pending() {
    return this.box.classList.contains("pending");
  }

  // The server's value; what is typed or waits for an answer stays until that is over.
  show(value) {
    this.value = value;
    if (this.pending() || document.activeElement === this.input) return;
    this.input.value = this.format(value);
    this.box.classList.remove("wrong");
  }

  settle(why) {
    clearTimeout(this.timer);
    this.box.classList.remove("pending");
    this.show(this.value);
    if (why) flashWrong(this.box);
  }

  commit() {
    const value = this.parse(this.input.value);
    if (value === null || this.input.disabled) {
      this.settle(value === null && this.input.value !== this.format(this.value));
      return;
    }
    if (value === this.value || (typeof value === "number" && Math.abs(value - this.value) < 1e-9)) {
      this.settle(false);
      return;
    }
    this.box.classList.add("pending");
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.settle(true), PENDING_MS);
    this.send(value);
  }
}

function numberParser(min, max, whole) {
  return (text) => {
    const t = text.trim().replace(",", ".");
    if (!(whole ? WHOLE : NUMBER).test(t)) return null;
    const value = Number(t);
    return value >= min && value <= max ? value : null;
  };
}

// The snap and the interior: the session's own, answered by the session snapshot.
const snap = {};
for (const name of ["grid", "angle"]) {
  const input = $(name);
  snap[name] = new Field(
    input,
    numberParser(Number(input.dataset.min), Number(input.dataset.max), false),
    format,
    (value) => {
      const proposal = { grid: state.grid, angle: state.angle };
      proposal[name] = value;
      act("set_snap", proposal);
    },
  );
}
const interiorField = new Field($("interior"), numberParser(0, 255, true), String, (value) =>
  edit("set_interior", { interior: value }),
);

// The inspector: the selected entity's fields as the resource sends them. The same set of fields is updated in place, so
// a field being typed in keeps its text; another selection builds them anew.
let inspector = null;
let inspectorShape = "";
const answers = new Map(); // field name to what settles it: a Field, or a function
let lastAnswer = 0;

function refuse(why) {
  const line = $("refusal");
  line.textContent = why ? "Not applied: " + why : "";
  line.hidden = !why;
}

function el2(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function setField(name, payload) {
  refuse(null);
  edit("set_field", { id: inspector.id, field: name, ...payload });
}

function textField(spec, row) {
  const box = el2("span", "field" + (spec.type === "color" ? " color" : ""));
  const input = el2("input");
  input.type = "text";
  input.autocomplete = "off";
  input.spellcheck = false;
  box.appendChild(input);
  if (spec.type === "color") box.prepend(el2("span", "swatch"));
  row.appendChild(box);
  let parse;
  let show = (value) => String(value);
  if (spec.type === "number") {
    parse = numberParser(spec.min, spec.max, spec.int === true);
    show = format;
    input.inputMode = "decimal";
  } else if (spec.type === "color") {
    input.maxLength = 6;
    input.placeholder = "default";
    parse = (text) => (/^[0-9a-fA-F]{6}$|^$/.test(text.trim()) ? text.trim().toUpperCase() : null);
  } else {
    input.maxLength = spec.max_len || 255;
    parse = (text) => text;
  }
  const field = new Field(input, parse, show, (value) =>
    setField(spec.name, spec.type === "number" ? { number: value } : { text: value }),
  );
  return field;
}

// Off and On halves; a click proposes at once.
function flagControl(spec, row) {
  const box = el2("span", "toggle");
  const halves = [el2("button", "half", "Off"), el2("button", "half", "On")];
  halves.forEach((half, i) => {
    half.addEventListener("click", () => {
      if ((i === 1) === box.value || box.classList.contains("pending")) return;
      box.classList.add("pending");
      setField(spec.name, { flag: i === 1 });
    });
    box.appendChild(half);
  });
  row.appendChild(box);
  return {
    show(value) {
      box.value = value;
      halves[0].classList.toggle("on", !value);
      halves[1].classList.toggle("on", value);
    },
    settle(why) {
      box.classList.remove("pending");
      if (why) flashWrong(box);
    },
  };
}

// The value between two arrows; an arrow proposes the next one, around the list.
function selectControl(spec, row) {
  const box = el2("span", "choice");
  const back = el2("button", "arrow", "\u2039");
  const current = el2("span", "current");
  const next = el2("button", "arrow", "\u203a");
  const step = (by) => {
    if (box.classList.contains("pending")) return;
    const options = spec.options;
    const at = options.indexOf(box.value);
    box.classList.add("pending");
    setField(spec.name, { text: options[(at + by + options.length) % options.length] });
  };
  back.addEventListener("click", () => step(-1));
  next.addEventListener("click", () => step(1));
  box.append(back, current, next);
  row.appendChild(box);
  return {
    show(value) {
      box.value = value;
      current.textContent = value;
    },
    settle(why) {
      box.classList.remove("pending");
      if (why) flashWrong(box);
    },
  };
}

function buildInspector() {
  const host = $("fields");
  host.replaceChildren();
  answers.clear();
  const controls = new Map();
  if (!inspector || !inspector.id) return controls;
  let group = null;
  let triple = null;
  for (const spec of inspector.fields) {
    if (spec.group !== group) {
      group = spec.group;
      triple = null;
      host.appendChild(el2("h2", "group", group));
    }
    if (spec.axis) {
      if (!triple) {
        triple = el2("div", "triple");
        host.appendChild(triple);
      }
      const cell = el2("label", "cell");
      cell.title = spec.label;
      cell.appendChild(el2("span", "axis " + spec.axis, spec.axis.toUpperCase()));
      triple.appendChild(cell);
      const field = textField(spec, cell);
      controls.set(spec.name, field);
      answers.set(spec.name, field);
      continue;
    }
    triple = null;
    const row = el2(spec.type === "flag" || spec.type === "select" ? "div" : "label", "row");
    row.appendChild(el2("span", "label", spec.label));
    const control =
      spec.type === "flag"
        ? flagControl(spec, row)
        : spec.type === "select"
          ? selectControl(spec, row)
          : textField(spec, row);
    controls.set(spec.name, control);
    answers.set(spec.name, control);
    host.appendChild(row);
  }
  if (inspector.attrs) buildAttrs(host, controls);
  return controls;
}

// The attributes of what is not an object: a value is edited where it stands, a new one goes in the last row.
function buildAttrs(host, controls) {
  host.appendChild(el2("h2", "group", "Attributes"));
  for (const [key] of inspector.attrs) {
    const row = el2("label", "row attr");
    row.appendChild(el2("span", "label", key));
    const field = textField({ name: "attr:" + key, type: "text", max_len: 64 }, row);
    field.send = (value) => {
      refuse(null);
      edit("set_attr", { id: inspector.id, key, value });
    };
    const remove = el2("button", "btn flat small remove", "\u00d7");
    remove.title = "Remove " + key;
    remove.addEventListener("click", (e) => {
      e.preventDefault();
      refuse(null);
      edit("remove_attr", { id: inspector.id, key });
    });
    row.appendChild(remove);
    host.appendChild(row);
    controls.set("attr:" + key, field);
    answers.set("attr:" + key, field);
  }
  const row = el2("div", "row attr new");
  const keyBox = el2("span", "field key");
  const keyInput = el2("input");
  keyInput.placeholder = "name";
  keyInput.maxLength = 32;
  keyBox.appendChild(keyInput);
  const valueBox = el2("span", "field");
  const valueInput = el2("input");
  valueInput.placeholder = "value";
  valueInput.maxLength = 64;
  valueBox.appendChild(valueInput);
  const add = el2("button", "btn flat small remove", "\u2713");
  add.title = "Add the attribute";
  row.append(keyBox, valueBox, add);
  host.appendChild(row);
  // The check mark or Enter in either field adds it.
  const submit = () => {
    const key = keyInput.value.trim();
    if (!/^[A-Za-z_]\w*$/.test(key) || !valueInput.value.trim()) {
      flashWrong(!/^[A-Za-z_]\w*$/.test(key) ? keyBox : valueBox);
      return;
    }
    refuse(null);
    edit("set_attr", { id: inspector.id, key, value: valueInput.value.trim() });
    if (document.activeElement) document.activeElement.blur();
  };
  add.addEventListener("click", submit);
  for (const input of [keyInput, valueInput]) {
    input.type = "text";
    input.autocomplete = "off";
    input.spellcheck = false;
    input.addEventListener("keydown", (e) => {
      if (e.key !== "Enter") return;
      e.preventDefault();
      submit();
    });
  }
}

let inspectorControls = new Map();

function renderInspector() {
  const shape =
    inspector && inspector.id
      ? [
          inspector.id,
          ...inspector.fields.map((f) => `${f.group}/${f.name}/${f.type}`),
          ...(inspector.attrs || []).map((a) => a[0]),
          inspector.attrs ? "a" : "",
        ].join("|")
      : "";
  if (shape !== inspectorShape) {
    inspectorShape = shape;
    refuse(null);
    inspectorControls = buildInspector();
  }
  if (!inspector || !inspector.id) return;
  for (const spec of inspector.fields) {
    const control = inspectorControls.get(spec.name);
    if (control) control.show(spec.value);
  }
  for (const [key, value] of inspector.attrs || []) {
    const control = inspectorControls.get("attr:" + key);
    if (control) control.show(value);
  }
  for (const box of $("fields").querySelectorAll(".field.color")) {
    const input = box.querySelector("input");
    box.querySelector(".swatch").style.background = /^[0-9A-F]{6}$/i.test(input.value)
      ? "#" + input.value
      : "transparent";
  }
}

function onAnswer(data) {
  if (!data || data.seq === lastAnswer) return;
  lastAnswer = data.seq;
  release();
  const target = data.field === "interior" ? interiorField : answers.get(data.field);
  if (target) target.settle(data.error);
  if (data.error) refuse(data.error);
}

function renderSelection() {
  const box = $("selection");
  box.replaceChildren();
  const selected = state.selected;
  $("show-in-list").hidden = !selected || !state.started;
  $("entity-actions").hidden = !selected || !state.started;
  if (!selected) {
    box.appendChild(el2("div", "nothing", "Nothing selected"));
  } else {
    const title = el2("div", "selection-title", `${KINDS[selected.kind] || selected.kind} ${selected.name}`.trim());
    title.appendChild(span("id", selected.id));
    box.appendChild(title);
    if (selected.parent) {
      const line = el2("div", "selection-line with-button", "Attached to " + selected.parent);
      const detach = el2("button", "btn flat small", "Detach");
      detach.addEventListener("click", () => act("detach", { id: selected.id }));
      line.appendChild(detach);
      box.appendChild(line);
    }
  }
  if (state.pick_parent) {
    const call = el2("div", "selection-line call with-button", "Click the new parent in the world or in the list");
    const cancel = el2("button", "btn flat small", "Cancel");
    cancel.addEventListener("click", () => act("attach_cancel", {}));
    call.appendChild(cancel);
    box.appendChild(call);
  }
  $("attach").hidden = !selected || selected.kind !== "object" || state.pick_parent;
}

for (const [id, action] of [
  ["duplicate", "duplicate"],
  ["delete", "delete"],
  ["attach", "attach_begin"],
])
  $(id).addEventListener("click", () => {
    if (state && state.selected) act(action, { id: state.selected.id });
  });

$("show-in-list").addEventListener("click", () => {
  if (!state || !state.selected) return;
  $("tree-search").value = "";
  tree.search = "";
  tree.found = null;
  tree.around = state.selected.id;
  showTab("entities");
});

function render() {
  // F2 hides both columns: the regions go with them, the whole screen is the tool's.
  $("right").hidden = state.studio_hidden === true;
  $("left").hidden = !state.started || state.studio_hidden === true;
  $("map-name").textContent = state.map;
  $("undo-count").textContent = state.undo > 0 ? String(state.undo) : "";
  $("redo-count").textContent = state.redo > 0 ? String(state.redo) : "";
  $("undo").disabled = !state.started || state.undo === 0;
  $("redo").disabled = !state.started || state.redo === 0;
  $("save").disabled = !state.started;
  $("save").className = "btn " + (state.dirty ? "primary" : "secondary");
  $("end").disabled = !state.started;
  const saved = $("saved");
  saved.textContent = state.dirty ? "Unsaved changes" : "Saved";
  saved.classList.toggle("dirty", state.dirty);
  $("count").textContent = String(state.count);
  for (const name of ["grid", "angle"]) {
    snap[name].input.disabled = !state.started;
    snap[name].settle(false);
    snap[name].show(state[name]);
  }
  interiorField.input.disabled = !state.started;
  interiorField.show(state.interior);
  renderSelection();
  if (!$("entities").hidden) paintTree();
  drawMarks();
  declareRegions();
}

for (const [id, action] of [
  ["undo", "undo"],
  ["redo", "redo"],
  ["save", "save"],
  ["end", "end"],
])
  $(id).addEventListener("click", () => act(action, {}));
// A click on a button or a row must not keep the focus: the keys belong to the game again at once.
document.addEventListener("mouseup", () => {
  const active = document.activeElement;
  if (active && active.tagName === "BUTTON") active.blur();
});

// The client takes the focus back (Esc, a click in the world): what had it lets go as well, or a later click on a panel
// would hand the keys straight back to that field.
window.addEventListener("blur", () => {
  const active = document.activeElement;
  if (active && active !== document.body) active.blur();
});

const resized = new ResizeObserver(() => {
  drawMarks();
  declareRegions();
});
resized.observe(document.body);
for (const panel of document.querySelectorAll(".panel")) resized.observe(panel);
bridge.onTheme(applyTheme);
bridge.on("session", (data, rev) => {
  const was = state;
  state = data;
  revision = rev;
  // A change of the document or of the pick leaves the pages in hand old: the request in flight may be refused.
  if (!was || treeKey() !== tree.key) {
    tree.key = treeKey();
    clearTimeout(tree.timer);
    tree.flight = null;
  }
  render();
});
bridge.on("inspector", (data) => {
  inspector = data;
  renderInspector();
});
bridge.on("result", onAnswer);
bridge.on("tree", onTree);
bridge.on("pickups", onPickups);
document.fonts.ready.then(drawMarks);
showTab("entities");
loadCatalog();
declareRegions();
