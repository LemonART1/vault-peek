const paths = {
  mark: "M2 8s2-4 6-4 6 4 6 4-2 4-6 4-6-4-6-4Z M8 6v4",
  file: "M4 2h5l3 3v9H4Z M9 2v4h3",
  folder: "M2 4h5l1 2h6v7H2Z",
  info: "M8 14a6 6 0 1 0 0-12 6 6 0 0 0 0 12Z M8 7v4 M8 5h.01",
  settings: "M2 4h12 M2 8h12 M2 12h12 M5 2v4 M11 6v4 M7 10v4",
  help: "M8 14a6 6 0 1 0 0-12 6 6 0 0 0 0 12Z M6 6a2 2 0 1 1 3 2l-1 1 M8 11h.01",
  back: "m10 3-5 5 5 5",
  next: "m6 3 5 5-5 5",
  plus: "M3 8h10 M8 3v10",
  play: "M5 3.5v9l7-4.5Z",
  pause: "M5 3v10 M11 3v10",
  minus: "M3 8h10",
  fit: "M2 6V2h4 M10 2h4v4 M14 10v4h-4 M6 14H2v-4",
  tiles: "M2 2h12v12H2Z M6 2v12 M10 2v12 M2 6h12 M2 10h12",
  close: "m4 4 8 8 m0-8-8 8",
  image: "M2 3h12v10H2Z M2 11l4-4 4 4 2-2 2 2 M10 6h.01",
  model: "M8 2l6 3v6l-6 3-6-3V5Z M2 5l6 3 6-3 M8 8v6",
  audio: "M2 7v2 M5 4v8 M8 2v12 M11 4v8 M14 7v2",
  font: "M3 13 8 3l5 10 M5 9h6",
  text: "M3 3h10 M3 6h10 M3 9h10 M3 12h7",
  copy: "M6 6h7v8H6Z M3 10V2h7",
  reveal: "M9 2h5v5 M14 2 7 9 M7 3H2v11h11V9",
  grid: "M2 3h12v10H2Z M2 6h12 M2 10h12 M6 3v10 M10 3v10",
  axes: "M3 3v10h10 M3 13l7-7",
  rotate: "M3 8a5 5 0 1 1 2 4 M3 3v5h5",
};
export function icon(name) {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  for (const [key, val] of Object.entries({viewBox:"0 0 16 16",fill:"none",stroke:"currentColor","stroke-width":"1.5","stroke-linecap":"round","stroke-linejoin":"round","aria-hidden":"true"})) {
    svg.setAttribute(key, val);
  }
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", paths[name] ?? paths.file);
  svg.append(path);
  return svg;
}
