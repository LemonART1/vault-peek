import * as THREE from "./vendor/three.module.min.js";
import { OrbitControls } from "./vendor/OrbitControls.js";

export function mountModel(viewport, tools, data, info, settings, tr, button, select, applyBackground) {
  const holder = document.createElement("div");
  holder.className = "model";
  viewport.replaceChildren(holder);
  applyBackground();
  const sizes = new Uint32Array(data, 0, 4);
  let offset = 16;
  function floats(count, dimensions) {
    const values = new Float32Array(data, offset, count * dimensions);
    offset += count * dimensions * 4;
    return new THREE.BufferAttribute(values, dimensions);
  }
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", floats(sizes[0], 3));
  if (sizes[1]) geometry.setAttribute("normal", floats(sizes[1], 3));
  if (sizes[2]) geometry.setAttribute("uv", floats(sizes[2], 2));
  geometry.setIndex(new THREE.BufferAttribute(new Uint32Array(data, offset, sizes[3]), 1));
  offset += sizes[3] * 4;
  const jsonSize = new DataView(data).getUint32(offset, true);
  offset += 4;
  const model = JSON.parse(new TextDecoder().decode(new Uint8Array(data, offset, jsonSize)));
  offset += jsonSize;
  if (!sizes[1]) geometry.computeVertexNormals();
  let renderer;
  try { renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true }); }
  catch { geometry.dispose(); throw new Error("webgl_error"); }
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
  holder.append(renderer.domElement);
  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(40, 1, .001, 1000);
  const orbit = new OrbitControls(camera, renderer.domElement);
  orbit.autoRotate = settings.rotate;
  const key = new THREE.DirectionalLight(0xffffff, 2.8);
  key.position.set(4, 6, 3);
  scene.add(key, new THREE.HemisphereLight(0xd4deed, 0x514636, 1.3));
  const size = new THREE.Vector3(...info.bounds[1]).sub(new THREE.Vector3(...info.bounds[0]));
  const center = new THREE.Vector3(...info.bounds[0]).addScaledVector(size, .5);
  const extent = Math.max(.001, size.length());
  const grid = new THREE.GridHelper(extent * 2.5, 20, 0x646468, 0x303032);
  grid.position.set(center.x, info.bounds[0][1], center.z);
  const axes = new THREE.AxesHelper(extent * .35);
  axes.position.copy(grid.position);
  const checker = new THREE.DataTexture(new Uint8Array([230,230,230,255,72,72,72,255,72,72,72,255,230,230,230,255]), 2, 2);
  checker.wrapS = checker.wrapT = THREE.RepeatWrapping;
  checker.repeat.set(8, 8);
  checker.needsUpdate = true;
  const sided = { side: THREE.DoubleSide };
  const materials = {
    lit: new THREE.MeshStandardMaterial({ ...sided, color: 0xbec1c6, roughness: .6 }),
    matcap: new THREE.MeshLambertMaterial({ ...sided, color: 0xaaa6a0 }),
    wire: new THREE.MeshBasicMaterial({ ...sided, color: 0xd0d0d0, wireframe: true }),
    normals: new THREE.MeshNormalMaterial(sided),
    uvCheck: new THREE.MeshBasicMaterial({ ...sided, map: checker }),
  };
  const bitmaps = [];
  let disposed = false;
  const surfaces = model.textures.map((size) => {
    const blob = new Blob([new Uint8Array(data, offset, size)]);
    offset += size;
    const map = new THREE.Texture();
    map.colorSpace = THREE.SRGBColorSpace;
    createImageBitmap(blob, { imageOrientation: "none" }).then((bitmap) => {
      if (disposed) { bitmap.close(); return; }
      bitmaps.push(bitmap);
      map.image = bitmap;
      map.flipY = false;
      map.needsUpdate = true;
    }).catch(() => {});
    return map;
  });
  const authored = model.materials.map(({rgba, texture, metallic, roughness}) => new THREE.MeshStandardMaterial({
    ...sided, color:new THREE.Color(...rgba.slice(0,3)), transparent:rgba[3] < 1, opacity:rgba[3],
    metalness:metallic, roughness, map:sizes[2] && texture !== null ? surfaces[texture] : null,
  }));
  for (const group of model.groups) geometry.addGroup(group.offset, group.count, group.material);
  const chooseMaterial = (mode) => mode === "lit" && authored.length ? authored : materials[mode] ?? materials.lit;
  const mesh = new THREE.Mesh(geometry, chooseMaterial(settings.mode));
  const bounds = new THREE.Box3Helper(new THREE.Box3(new THREE.Vector3(...info.bounds[0]), new THREE.Vector3(...info.bounds[1])), 0x9a9a9f);
  bounds.visible = axes.visible = false;
  scene.add(mesh, grid, axes, bounds);
  function fit() {
    orbit.target.copy(center);
    camera.position.copy(center).addScaledVector(new THREE.Vector3(1.4, .95, 1.6).normalize(), extent * 1.65);
    camera.near = extent / 10000;
    camera.far = extent * 100;
    camera.updateProjectionMatrix();
    orbit.update();
  }
  function resize() {
    camera.aspect = holder.clientWidth / Math.max(1, holder.clientHeight);
    camera.updateProjectionMatrix();
    renderer.setSize(holder.clientWidth, holder.clientHeight);
  }
  const observer = new ResizeObserver(resize);
  observer.observe(holder);
  fit();
  resize();
  const mode = select(document.createElement("select"), Object.keys(materials), settings.mode, (value) => { mesh.material = chooseMaterial(value); }, "model");
  mode.querySelector('[value="uvCheck"]').disabled = !sizes[2];
  tools.append(mode, button("fit", "fit", fit));
  for (const [name, glyph, object] of [
    ["grid", "grid", grid], ["axes", "axes", axes], ["bounds", "model", bounds],
    ["rotate", "rotate", orbit],
  ]) {
    const property = name === "rotate" ? "autoRotate" : "visible";
    const control = button(name, glyph, () => {
      object[property] = !object[property];
      control.setAttribute("aria-pressed", String(object[property]));
    });
    control.setAttribute("aria-pressed", String(object[property]));
    tools.append(control);
  }
  tools.hidden = false;
  renderer.setAnimationLoop(() => {
    orbit.update();
    renderer.render(scene, camera);
  });
  return {
    fit,
    dispose() {
      disposed = true;
      observer.disconnect();
      renderer.setAnimationLoop(null);
      orbit.dispose();
      geometry.dispose();
      checker.dispose();
      for (const surface of surfaces) surface.dispose();
      for (const bitmap of bitmaps) bitmap.close();
      for (const material of authored) material.dispose();
      for (const material of Object.values(materials)) material.dispose();
      for (const helper of [grid, axes, bounds]) {
        helper.geometry.dispose();
        helper.material.dispose();
      }
      renderer.dispose();
    },
  };
}

