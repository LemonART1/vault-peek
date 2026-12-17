import strings from "./strings.js";
import { icon } from "./icons.js";

const $ = (selector) => document.querySelector(selector);
const viewport = $("#viewport");
const stage = $("#stage");
const tools = $("#toolstrip");
const inspector = $("#inspector");
const dialog = $("#dialog");
const token = new URLSearchParams(location.search).get("t") ?? "";
const settings = { background: "dark", layout: "bottom", color: "#252525", mode: "lit", rotate: false };
let lang = "en";
let catalog = { generation: -1, files: [], selected: null };
let current = null;
let info = {};
let controller;
let imageView;
let modelView;
let filter = "all";
let sort = "name";
let activeTiles;
let idleTimer;
let noticeTimer;
let observer;

const tr = (key, values = {}) => (strings[lang][key] ?? strings.en[key] ?? key)
  .replace(/\{(\w+)\}/g, (_, key) => values[key] ?? "");

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

async function api(name, body = {}) {
  const response = await fetch("/api/" + name, {
    method: "POST", headers: { "Content-Type": "application/json", "X-Token": token },
    body: JSON.stringify(body),
  });
  const value = await response.json();
  if (!response.ok) throw new Error(value.error);
  return value;
}

function preview(id, params = {}) {
  return "/preview/" + id + "?" + new URLSearchParams({ t: token, ...params });
}
const media = (id) => "/media/" + id + "?t=" + encodeURIComponent(token);
const idFor = (index) => catalog.generation + "-" + index;
const keyFor = (file) => file.kind;
const formatNumber = (value) => new Intl.NumberFormat(lang, { maximumFractionDigits: 2 }).format(value);
function units(bytes) {
  if (bytes < 1024) return bytes + " B";
  if (bytes < 1048576) return formatNumber(bytes / 1024) + " KiB";
  return formatNumber(bytes / 1048576) + " MiB";
}

function buttonContent(button, label, glyph, visible = false) {
  button.type = "button";
  button.title = tr(label);
  button.setAttribute("aria-label", tr(label));
  button.classList.toggle("icon", !!glyph && !visible);
  button.replaceChildren(...(glyph ? [icon(glyph)] : []), ...(visible || !glyph ? [tr(label)] : []));
  return button;
}

function button(label, glyph, action, visible = false) {
  const node = buttonContent(el("button"), label, glyph, visible);
  node.addEventListener("click", action);
  return node;
}

function select(node, choices, value, onChange, label) {
  node.replaceChildren(...choices.map((choice) => {
    const item = el("option", "", tr(choice));
    item.value = choice;
    return item;
  }));
  node.value = value;
  node.setAttribute("aria-label", tr(label));
  node.onchange = () => onChange(node.value);
  return node;
}

function notify(message) {
  const node = $("#notice");
  node.textContent = tr(message);
  node.hidden = false;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => { node.hidden = true; }, 3600);
}

const safe = (work) => async () => {
  try { await work(); } catch (error) { notify(strings.en[error.message] ? error.message : "internal_error"); }
};

async function choose(folder) {
  installCatalog(await api(folder ? "pick-folder" : "pick-file"));
}

function refreshLabels() {
  document.documentElement.lang = lang;
  document.querySelectorAll("[data-label]").forEach((node) => { node.textContent = tr(node.dataset.label); });
  for (const [id, label, glyph, visible] of [
    ["open-file", "openFile", "file"], ["open-folder", "openFolder", "folder"],
    ["info", "information", "info"], ["settings", "settings", "settings", true], ["help", "help", "help", true],
    ["previous", "previous", "back"], ["next", "next", "next"], ["clear", "clear"],
    ["copy", "copy"], ["reveal", "reveal"], ["close-dialog", "close", "close"],
  ]) buttonContent($("#" + id), label, glyph, visible);
  for (const choice of ["en", "ru"]) $("#" + choice).setAttribute("aria-pressed", String(lang === choice));
  select($("#filter"), ["all", "image", "model", "audio", "font", "text"], filter, (value) => { filter = value; renderStrip(); }, "type");
  select($("#sort"), ["name", "typeSort", "sizeSort", "dateSort"], sort, (value) => { sort = value; renderStrip(); }, "name");
  renderStrip();
  renderInformation();
}

function fileRows() {
  const rows = catalog.files.map((file, index) => ({ file, index })).filter(({ file }) => filter === "all" || file.kind === filter);
  const cmp = new Intl.Collator(lang, { numeric: true, sensitivity: "base" });
  rows.sort((a, b) => {
    if (sort === "typeSort") return cmp.compare(a.file.ext, b.file.ext) || cmp.compare(a.file.name, b.file.name);
    if (sort === "sizeSort") return a.file.size - b.file.size;
    if (sort === "dateSort") return b.file.modified - a.file.modified;
    return cmp.compare(a.file.name, b.file.name);
  });
  return rows;
}

function renderStrip() {
  const strip = $("#strip");
  if (observer) observer.disconnect();
  const rows = fileRows();
  $("#library").hidden = catalog.files.length === 0;
  $("#count").textContent = tr("count", { n: String(rows.length) + (catalog.truncated ? "+" : "") });
  observer = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      const img = el("img");
      img.alt = "";
      img.src = entry.target.dataset.source;
      img.onerror = () => entry.target.replaceChildren(icon("image"));
      entry.target.replaceChildren(img);
      observer.unobserve(entry.target);
    }
  }, { root: strip, rootMargin: "24px" });
  const fragment = document.createDocumentFragment();
  activeTiles = new Map();
  for (const { file, index } of rows) {
    const holder = el("span", "tile");
    const tile = el("button");
    tile.type = "button";
    tile.title = file.name;
    const square = el("span", "preview");
    square.append(icon(keyFor(file)));
    tile.append(square, el("span", "file-label", file.name));
    tile.addEventListener("click", () => activate(index));
    if (file.kind === "image") {
      square.dataset.source = preview(idFor(index), { mode: "thumb" });
      observer.observe(square);
    }
    const remove = button("remove", "close", safe(async () => { installCatalog(await api("remove", { index })); }));
    remove.classList.add("remove");
    holder.append(tile, remove);
    activeTiles.set(index, tile);
    fragment.append(holder);
  }
  strip.replaceChildren(fragment);
  highlight();
}

function highlight() {
  for (const [index, node] of activeTiles ?? []) {
    const selected = index === current;
    node.classList.toggle("current", selected);
    node.setAttribute("aria-current", selected ? "true" : "false");
  }
  activeTiles?.get(current)?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

function renderInformation() {
  const file = catalog.files[current];
  $("#filename").textContent = file?.name ?? "Vault Peek";
  $("#summary").textContent = file ? [file.ext.toUpperCase(), units(file.size)].filter(Boolean).join("  /  ") : "";
  $("#type").textContent = file ? tr(keyFor(file)) : "";
  $("#file-actions").hidden = !file;
  $("#info").setAttribute("aria-pressed", String(!inspector.hidden));
  const rows = $("#properties");
  rows.replaceChildren();
  if (!file) return;
  const fields = {
    name: file.name, path: catalog.demo || catalog.dropped ? tr(catalog.demo ? "demoFolder" : "droppedFolder") + " / " + file.name : file.path.replace(/^\\\\\?\\/, ""),
    size: units(file.size), modified: file.modified ? new Date(file.modified).toLocaleString(lang, { day: "2-digit", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit", hour12: false }) : "",
  };
  for (const key of [
    "format", "width", "height", "bits", "color_space", "psd_channels", "vertices", "triangles",
    "dimensions", "materials", "textures", "uv", "normals", "family", "subfamily", "glyph_count", "codec", "rate",
    "channels", "duration", "peak", "encoding", "lines",
  ]) {
    const value = info[key];
    if (value !== undefined && value !== null) {
      fields[key] = typeof value === "boolean" ? tr(value ? "yes" : "no")
        : key === "duration" ? formatNumber(value) + " s"
        : key === "rate" ? formatNumber(value) + " Hz"
        : typeof value === "number" ? formatNumber(value) : value;
    }
  }
  if (info.dds) Object.assign(fields, { format: info.dds.format, mipmaps: info.dds.mipmaps, faces: info.dds.faces });
  for (const [key, value] of Object.entries(fields)) {
    if (!value && value !== 0) continue;
    const row = el("div", "property");
    const field = el("dd", "mono", value);
    if (key === "path") {
      row.classList.add("path");
      field.title = value;
    }
    row.append(el("dt", "", tr(key)), field);
    rows.append(row);
  }
}

function empty(code) {
  const node = el("div", code ? "empty error" : "empty");
  node.append(el("h1", "", tr(code ?? "intro")));
  if (!code) {
    const actions = el("div", "actions");
    actions.append(button("openFile", undefined, safe(() => choose(false))), button("openFolder", undefined, safe(() => choose(true))));
    node.append(actions, el("p", "", tr("drop")));
  }
  viewport.replaceChildren(node);
}

function installCatalog(value) {
  if (value.generation === catalog.generation) return;
  catalog = value;
  current = value.selected;
  if (value.files.length) inspector.hidden = false;
  renderStrip();
  activate(current);
}

async function activate(index) {
  controller?.abort();
  const run = new AbortController();
  controller = run;
  imageView = undefined;
  modelView?.dispose();
  modelView = undefined;
  current = index;
  info = {};
  highlight();
  renderInformation();
  tools.replaceChildren();
  tools.hidden = true;
  $("#readout").hidden = true;
  viewport.replaceChildren();
  stage.dataset.background = "dark";
  document.body.classList.remove("loading");
  const file = catalog.files[index];
  if (catalog.error) { empty(catalog.error); return; }
  if (!file) { empty(); return; }
  document.body.classList.add("loading");
  try {
    const id = idFor(index);
    const response = await fetch(preview(id, { mode: "rgba" }), { signal: run.signal });
    if (!response.ok) throw new Error((await response.json()).error);
    if (file.kind === "image") await showImage(response, id, run.signal);
    else if (file.kind === "model") {
      const data = await response.arrayBuffer();
      const { mountModel } = await import("./model.js");
      if (run.signal.aborted) return;
      info = JSON.parse(response.headers.get("X-Model-Info"));
      info.dimensions = info.bounds[1].map((v, i) => formatNumber(v - info.bounds[0][i])).join(" × ");
      modelView = mountModel(viewport, tools, data, info, settings, tr, button, select, applyBackground);
    } else {
      const value = await response.json();
      if (run.signal.aborted) return;
      info = value;
      if (file.kind === "audio") showAudio(id, value);
      else if (file.kind === "font") await showFont(id, value, run.signal);
      else showText(value);
    }
    if (!run.signal.aborted) {
      renderInformation();
      performance.mark("vault-preview-ready");
    }
  } catch (error) {
    if (!run.signal.aborted) empty(strings.en[error.message] ? error.message : "internal_error");
  } finally {
    if (!run.signal.aborted) document.body.classList.remove("loading");
  }
}

function applyBackground() {
  stage.dataset.background = settings.background;
  stage.style.setProperty("--custom", settings.color);
}

async function showImage(response, id, signal) {
  const canvas = el("canvas", "image");
  const context = canvas.getContext("2d");
  const tileCanvas = el("canvas");
  const tileContext = tileCanvas.getContext("2d");
  let channel = "RGB", scale = null, panX = 0, panY = 0, tiled = false;
  let normal = false, full = false, mip = 0, face = 0, ev = 0, sequence = 0;
  let data, width, height;
  let animated;
  let drag;
  let last = "";

  const readout = $("#readout");
  async function pixels(reply) {
    if (!reply.ok) throw new Error((await reply.json()).error);
    const metadata = JSON.parse(reply.headers.get("X-Image-Info"));
    const w = Number(reply.headers.get("X-Width"));
    const h = Number(reply.headers.get("X-Height"));
    const rgba = new Uint8ClampedArray(await reply.arrayBuffer());
    return { metadata, w, h, rgba };
  }
  function load(result) {
    info = result.metadata;
    width = result.w;
    height = result.h;
    data = result.rgba;
  }
  function draw() {
    if (signal.aborted) return;
    let rgba = data;
    if (channel !== "RGB" && !normal) {
      rgba = new Uint8ClampedArray(data.length);
      const c = "RGBA".indexOf(channel);
      for (let i = 0; i < data.length; i += 4) {
        rgba[i] = rgba[i + 1] = rgba[i + 2] = data[i + c];
        rgba[i + 3] = 255;
      }
    }
    canvas.width = tiled ? Math.min(width, 4096) * 3 : width;
    canvas.height = tiled ? Math.min(height, 4096) * 3 : height;
    if (!tiled) {
      context.putImageData(new ImageData(rgba, width, height), 0, 0);
      resize();
      return;
    }
    tileCanvas.width = width;
    tileCanvas.height = height;
    tileContext.putImageData(new ImageData(rgba, width, height), 0, 0);
    const n = 3;
    const w = canvas.width / n;
    const h = canvas.height / n;
    for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) context.drawImage(tileCanvas, x * w, y * h, w, h);
    resize();
  }
  function fitScale() {
    return Math.min((stage.clientWidth - 56) / canvas.width, (stage.clientHeight - 96) / canvas.height, 1);
  }
  function resize() {
    const factor = scale ?? fitScale();
    const target = animated ?? canvas;
    target.style.width = canvas.width * factor + "px";
    target.style.height = canvas.height * factor + "px";
    target.style.transform = "translate(" + panX + "px," + panY + "px)";
    const resolution = info.width + " × " + info.height;
    const previewScale = width / info.width;
    last = resolution + "  /  " + Math.round(100 * factor * previewScale) + "%";
    if (previewScale < 1) last += "  /  " + tr("scaledPreview");
    readout.textContent = last;
  }
  async function reload() {
    const count = ++sequence;
    const result = await pixels(await fetch(preview(id, { mode: "rgba", mip, face, ev, full: full ? 1 : 0 }), { signal }));
    if (signal.aborted || count !== sequence) return;
    load(result);
    draw();
    renderInformation();
  }
  function zoom(multiplier) {
    scale = Math.max(.01, Math.min(32, (scale ?? fitScale()) * multiplier));
    resize();
    if (!full && width < info.width && scale >= 1) {
      full = true;
      scale *= width / info.width;
      safe(reload)();
    }
  }
  function fit() { scale = null; panX = panY = 0; resize(); }
  function actual() {
    scale = 1; panX = panY = 0;
    if (!full && width < info.width) { full = true; safe(reload)(); }
    resize();
  }
  function setChannel(choice) {
    channel = choice === channel ? "RGB" : choice;
    for (const item of tools.querySelectorAll("[data-channel]")) item.setAttribute("aria-pressed", String(item.dataset.channel === channel));
    draw();
  }
  function toggle(element, label, glyph, state, action) {
    const control = button(label, glyph, () => {
      const next = control.getAttribute("aria-pressed") !== "true";
      control.setAttribute("aria-pressed", String(next));
      action(next);
    });
    control.setAttribute("aria-pressed", String(state));
    element.append(control);
  }
  load(await pixels(response));
  if (signal.aborted) return;
  applyBackground();
  viewport.replaceChildren(canvas);
  const fitButton = button("fit", "fit", fit);
  tools.append(button("zoomOut", "minus", () => zoom(1 / 1.2)), button("zoomIn", "plus", () => zoom(1.2)), fitButton,
    button("actual", undefined, actual));
  for (const name of ["RGB", "R", "G", "B", "A"]) {
    const control = button(name, undefined, () => setChannel(name));
    control.dataset.channel = name;
    control.setAttribute("aria-pressed", String(name === channel));
    tools.append(control);
  }
  toggle(tools, "tiles", "tiles", tiled, (next) => { tiled = next; draw(); });
  toggle(tools, "normalMap", undefined, normal, (next) => { normal = next; draw(); });
  if (info.dds) {
    for (const [name, count, change] of [
      ["mip", info.dds.mipmaps, (v) => { mip = v; }], ["face", info.dds.faces, (v) => { face = v; }],
    ]) {
      if (count < 2) continue;
      const label = el("label", "", tr(name));
      label.append(select(el("select"), Array.from({length: count}, (_, i) => String(i)), "0", (v) => { change(Number(v)); safe(reload)(); }, name));
      tools.append(label);
    }
  }
  if (info.color_space === "Linear") {
    const input = el("input");
    Object.assign(input, { type: "range", min: -8, max: 8, step: .25, value: 0 });
    input.onchange = () => { ev = Number(input.value); safe(reload)(); };
    const label = el("label", "", tr("exposure"));
    label.append(input);
    tools.append(label);
  }
  if (info.animated) toggle(tools, "playGif", undefined, false, (next) => {
    if (next) {
      animated = el("img", "image"); animated.alt = ""; animated.src = media(id);
      canvas.replaceWith(animated);
    } else { animated.replaceWith(canvas); animated = undefined; }
    resize();
  });
  tools.hidden = false;
  readout.hidden = false;
  stage.addEventListener("wheel", (event) => { if (!event.target.closest("#toolstrip")) { event.preventDefault(); zoom(event.deltaY < 0 ? 1.15 : 1 / 1.15); } }, { passive: false, signal });
  const observer = new ResizeObserver(resize);
  observer.observe(stage);
  signal.addEventListener("abort", () => observer.disconnect(), { once: true });
  canvas.addEventListener("pointerdown", (event) => { canvas.setPointerCapture(event.pointerId); drag = [event.clientX - panX, event.clientY - panY]; });
  canvas.addEventListener("lostpointercapture", () => { drag = undefined; });
  canvas.addEventListener("pointerleave", () => { readout.textContent = last; });
  canvas.addEventListener("pointermove", (event) => {
    if (drag) { panX = event.clientX - drag[0]; panY = event.clientY - drag[1]; resize(); }
    const bounds = canvas.getBoundingClientRect();
    const repeats = tiled ? 3 : 1;
    const x = Math.floor((event.clientX - bounds.x) / bounds.width * width * repeats) % width;
    const y = Math.floor((event.clientY - bounds.y) / bounds.height * height * repeats) % height;
    if (width === info.width && x >= 0 && y >= 0) readout.textContent = last + "  /  " + x + ", " + y + "  /  RGBA " + data.subarray((y * width + x) * 4, (y * width + x) * 4 + 4).join(" ");
  });
  draw();
  imageView = { fit, actual, zoom, setChannel };
}

function showAudio(id, value) {
  const view = el("div", "audio-view");
  const audio = el("audio");
  audio.preload = "metadata";
  audio.src = media(id);
  if (value.peaks?.length) {
    const wave = el("canvas", "wave");
    wave.width = 1024;
    wave.height = 160;
    wave.setAttribute("aria-label", tr("audio"));
    const ctx = wave.getContext("2d");
    const colors = getComputedStyle(document.documentElement);
    const paint = () => {
      ctx.clearRect(0, 0, wave.width, wave.height);
      ctx.fillStyle = colors.getPropertyValue("--secondary");
      const step = wave.width / value.peaks.length;
      for (const [i, peak] of value.peaks.entries()) {
        const h = Math.max(1, Math.min(peak, 1) * wave.height);
        ctx.fillRect(i * step, (wave.height - h) / 2, step, h);
      }
      ctx.fillStyle = colors.getPropertyValue("--accent");
      ctx.fillRect(audio.currentTime / value.duration * wave.width, 0, 2, wave.height);
    };
    wave.onclick = (event) => { if (Number.isFinite(audio.duration)) audio.currentTime = event.offsetX / wave.clientWidth * audio.duration; };
    audio.ontimeupdate = paint;
    view.append(wave);
    paint();
  }
  const play = el("button", "icon play-button");
  const time = el("span", "audio-time");
  const volume = el("input");
  volume.type = "range";
  volume.min = "0";
  volume.max = "1";
  volume.step = "0.01";
  volume.value = "1";
  volume.className = "volume";
  volume.setAttribute("aria-label", tr("volume"));
  volume.oninput = () => { audio.volume = Number(volume.value); };
  const loop = el("button");
  loop.setAttribute("aria-pressed", "false");
  loop.textContent = tr("loop");
  loop.onclick = () => {
    audio.loop = !audio.loop;
    loop.setAttribute("aria-pressed", String(audio.loop));
  };
  const clock = (seconds) => {
    const total = Number.isFinite(seconds) ? Math.floor(seconds) : 0;
    return Math.floor(total / 60) + ":" + String(total % 60).padStart(2, "0");
  };
  const refresh = () => {
    const playing = !audio.paused;
    play.replaceChildren(icon(playing ? "pause" : "play"));
    play.setAttribute("aria-label", tr(playing ? "pause" : "play"));
    time.textContent = clock(audio.currentTime) + " / " + clock(Number.isFinite(audio.duration) ? audio.duration : value.duration);
  };
  play.onclick = () => { if (audio.paused) audio.play().catch(() => {}); else audio.pause(); };
  for (const name of ["play", "pause", "ended", "timeupdate", "loadedmetadata"]) audio.addEventListener(name, refresh);
  const controls = el("div", "audio-controls");
  controls.append(play, time, el("span", "grow"), volume, loop);
  refresh();
  view.append(controls);
  viewport.replaceChildren(view);
}

async function showFont(id, value, signal) {
  const face = new FontFace("VaultPreview", "url(" + media(id) + ")");
  await face.load();
  if (signal.aborted) return;
  document.fonts.add(face);
  signal.addEventListener("abort", () => document.fonts.delete(face), { once: true });
  const page = el("div", "viewer font-view");
  const field = el("input");
  field.type = "text";
  field.value = tr("sample");
  field.setAttribute("aria-label", tr("sample"));
  page.append(field);
  const paragraphs = [16, 32, 48].map((size) => {
    const node = el("p", "", field.value);
    Object.assign(node.style, { fontFamily: "VaultPreview", fontSize: size + "px" });
    page.append(node);
    return node;
  });
  field.oninput = () => paragraphs.forEach((node) => { node.textContent = field.value; });
  const glyphs = el("p", "glyphs", value.codepoints.map((cp) => String.fromCodePoint(cp)).join(" "));
  glyphs.style.fontFamily = "VaultPreview";
  page.append(glyphs);
  viewport.replaceChildren(page);
}

function showText(value) {
  const page = el("div", "viewer source");
  if (value.truncated) page.append(el("p", "source-note", tr(value.bytes ? "hexLimit" : "textLimit")));
  const block = el("pre");
  if (value.bytes) {
    for (let i = 0; i < value.bytes.length; i += 16) {
      const bytes = value.bytes.slice(i, i + 16);
      const hex = bytes.map((byte) => byte.toString(16).padStart(2, "0")).join(" ");
      const ascii = bytes.map((byte) => byte >= 32 && byte < 127 ? String.fromCharCode(byte) : ".").join("");
      block.append(el("div", "", i.toString(16).padStart(8, "0") + "  " + hex.padEnd(47) + "  " + ascii));
    }
  } else {
    const lines = value.content.split(/\r?\n/);
    for (const [index, line] of lines.entries()) {
      const row = el("span", "line");
      const content = el("span");
      if (line.length > 4096 || index > 1500) content.textContent = line;
      else {
        for (const part of line.split(/("(?:[^"\\]|\\.)*"|\b\d+\.?\d*\b)/g)) {
          content.append(/^["\d]/.test(part) ? el("span", "syntax", part) : document.createTextNode(part));
        }
      }
      row.append(el("span", "no", index + 1), content);
      block.append(row);
    }
  }
  page.append(block);
  viewport.replaceChildren(page);
}

function navigate(direction) {
  const rows = fileRows();
  const index = rows.findIndex((row) => row.index === current);
  if (rows.length) activate(rows[Math.max(0, Math.min(rows.length - 1, index + direction))].index);
}

async function savePreferences() {
  await api("settings", { set: settings });
}

function showDialog(which) {
  $("#dialog-title").textContent = tr(which);
  const content = $("#dialog-body");
  content.replaceChildren();
  function row(label, control) {
    const container = el("label", "", label);
    container.append(control);
    content.append(container);
  }
  if (which === "help") {
    for (const [label, shortcut] of [
      ["keysNavigate", "←  →  ↑  ↓"], ["keysEnds", "Home / End"], ["fit", "0 / F"], ["actual", "1"],
      ["keysChannel", "R G B A"], ["information", "I"], ["keysHide", "H"], ["keysClose", "Esc"],
    ]) row(tr(label), el("kbd", "mono", shortcut));
  } else {
    row(tr("language"), select(el("select"), ["en", "ru"], lang, (v) => changeLanguage(v), "language"));
    row(tr("layout"), select(el("select"), ["bottom", "left"], settings.layout, (v) => {
      settings.layout = v; applyLayout(); safe(savePreferences)();
    }, "layout"));
    row(tr("background"), select(el("select"), ["dark", "light", "checker", "custom"], settings.background, (v) => {
      settings.background = v; applyBackground(); safe(savePreferences)();
    }, "background"));
    const color = el("input");
    Object.assign(color, { type: "color", value: settings.color });
    color.onchange = () => { settings.color = color.value; applyBackground(); safe(savePreferences)(); };
    row(tr("custom"), color);
    row(tr("model"), select(el("select"), ["lit", "matcap", "wire", "normals", "uvCheck"], settings.mode, (v) => {
      settings.mode = v; safe(savePreferences)();
    }, "model"));
    const rotate = el("input");
    Object.assign(rotate, { type: "checkbox", checked: settings.rotate });
    rotate.onchange = () => { settings.rotate = rotate.checked; safe(savePreferences)(); };
    row(tr("rotate"), rotate);
    content.append(button("clearCache", undefined, safe(async () => { await api("clear-cache"); notify("cacheCleared"); })));
    content.append(el("h2", "", tr("creator")));
    for (const [name, url] of [["ModVault", "https://modvault.space"], ["Vault 3D", "https://vault3d.app"]]) {
      const link = el("a", "", name);
      Object.assign(link, { href: url, target: "_blank", rel: "noreferrer" });
      content.append(link);
    }
  }
  if (!dialog.open) dialog.showModal();
}
function applyLayout() { document.body.classList.toggle("left-layout", settings.layout === "left"); }
const changeLanguage = (choice) => safe(async () => {
  lang = (await api("lang", { set: choice })).lang;
  refreshLabels();
  activate(current);
  if (dialog.open) showDialog("settings");
})();

function toggleInfo() { inspector.hidden = !inspector.hidden; renderInformation(); }
function wake() { document.body.classList.remove("idle"); }
window.vpRefresh = () => api("state").then(installCatalog).catch(() => {});
const actions = {
  "open-file": () => choose(false), "open-folder": () => choose(true), info: toggleInfo,
  settings: () => showDialog("settings"), help: () => showDialog("help"), previous: () => navigate(-1), next: () => navigate(1),
  clear: async () => { installCatalog(await api("clear")); },
  en: () => changeLanguage("en"), ru: () => changeLanguage("ru"),
  reveal: () => api("reveal", { id: idFor(current) }),
  copy: async () => {
    await navigator.clipboard.writeText(catalog.files[current].path.replace(/^\\\\\?\\/, ""));
    notify("copied");
  },
};
for (const [id, action] of Object.entries(actions)) $("#" + id).onclick = safe(action);
$("#close-dialog").onclick = () => dialog.close();
$("#mark").append(icon("mark"));
document.addEventListener("pointermove", wake);
document.addEventListener("dragover", (event) => { event.preventDefault(); document.body.classList.add("dragging"); });
document.addEventListener("dragleave", (event) => { if (!event.relatedTarget) document.body.classList.remove("dragging"); });
document.addEventListener("drop", (event) => {
  event.preventDefault();
  document.body.classList.remove("dragging");
  const entries = [...event.dataTransfer.items].map(item => item.webkitGetAsEntry?.()).filter(Boolean);
  const selected = [...event.dataTransfer.files];
  safe(async () => {
    const files = entries.length ? await listDropped(entries) : selected;
    if (!files.length) throw new Error("dropUnavailable");
    if (files.length > 5000 || files.reduce((sum, file) => sum + file.size, 0) > 512 * 1024 * 1024) {
      throw new Error("preview_limit");
    }
    const prefix = new Uint8Array(4);
    new DataView(prefix.buffer).setUint32(0, files.length, true);
    const segments = [prefix];
    for (const file of files) {
      const name = new TextEncoder().encode(file.name);
      const entry = new Uint8Array(12);
      const view = new DataView(entry.buffer);
      view.setUint32(0, name.length, true);
      view.setBigUint64(4, BigInt(file.size), true);
      segments.push(entry, name, file);
    }
    document.body.classList.add("loading");
    try {
      const reply = await fetch("/api/drop", {method:"POST", headers:{"X-Token":token}, body:new Blob(segments)});
      const result = await reply.json();
      if (!reply.ok) throw new Error(result.error);
      installCatalog(result);
    } finally {
      document.body.classList.remove("loading");
    }
  })();
});

async function listDropped(entries) {
  const files = [];
  const add = (entry) => new Promise((resolve, reject) => entry.file((file) => {
    files.push(file);
    if (files.length > 5000) reject(new Error("preview_limit"));
    else resolve();
  }, reject));
  for (const entry of entries) {
    if (entry.isFile) await add(entry);
    if (entry.isDirectory) {
      const reader = entry.createReader();
      for (;;) {
        const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
        if (!batch.length) break;
        for (const child of batch) if (child.isFile) await add(child);
      }
    }
  }
  return files;
}
document.addEventListener("keydown", (event) => {
  wake();
  if (dialog.open || event.target.matches("input, select, textarea") || event.ctrlKey || event.altKey || event.metaKey) return;
  const key = event.key.toLowerCase();
  const action = {
    arrowleft: () => navigate(-1), arrowup: () => navigate(-1),
    arrowright: () => navigate(1), arrowdown: () => navigate(1),
    home: () => navigate(-Infinity), end: () => navigate(Infinity),
    i: toggleInfo, h: () => document.body.classList.toggle("clean"), "?": () => showDialog("help"),
    escape: () => { api("close").finally(() => window.close()); },
    "0": () => imageView?.fit(), "1": () => imageView?.actual(), f: () => modelView?.fit(),
    "+": () => imageView?.zoom(1.2), "=": () => imageView?.zoom(1.2), "-": () => imageView?.zoom(1 / 1.2),
    r: () => imageView?.setChannel("R"), g: () => imageView?.setChannel("G"),
    b: () => imageView?.setChannel("B"), a: () => imageView?.setChannel("A"),
  }[key];
  if (action) { event.preventDefault(); action(); }
});

try {
  const [language, saved, initial] = await Promise.all([api("lang"), api("settings"), api("state")]);
  lang = language.lang;
  Object.assign(settings, saved);
  applyLayout();
  refreshLabels();
  installCatalog(initial);
  setInterval(() => api("state").then(installCatalog).catch(() => {}), 1500);
} catch (error) { empty(strings.en[error.message] ? error.message : "internal_error"); }
