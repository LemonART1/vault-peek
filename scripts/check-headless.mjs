import { spawn } from "node:child_process";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { once } from "node:events";

const root = process.cwd();
const exe = resolve(process.argv[2] ?? "target/debug/VaultPeek.exe");
const benchmark = process.argv[3] === "--benchmark";
const fixtures = resolve("build/speed-fixtures");
const edge = resolve(process.env["ProgramFiles(x86)"], "Microsoft/Edge/Application/msedge.exe");
const started = performance.now();
const server = spawn(exe, ["--serve-only", "--demo", ...(benchmark ? [fixtures] : [])], {
  windowsHide: true, env: { ...process.env, LOCALAPPDATA: resolve("build/headless-data") },
});
let uri;
let proc;
let webSocket;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
try {
  const [bytes] = await once(server.stdout, "data", {signal:AbortSignal.timeout(10000)});
  uri = new URL(String(bytes).trim());
  if (benchmark) console.log("Release process to loopback URL with demo generation: " + (performance.now() - started).toFixed(2) + " ms");
  const api = (name, value) => request(uri, name, value);
  const profile = resolve("build", "cdp-edge-" + Date.now());
  await mkdir(profile, {recursive: true});
  proc = spawn(edge, ["--headless=new", "--remote-debugging-port=0", "--no-first-run",
    "--no-default-browser-check", "--disable-background-networking", "--hide-scrollbars", "--window-size=1200,780",
    "--enable-unsafe-swiftshader", "--use-gl=angle", "--use-angle=swiftshader",
    "--user-data-dir=" + profile, "about:blank"], {windowsHide:true});
  let port;
  for (let i = 0; i < 100 && !port; i++) {
    try { port = Number((await readFile(resolve(profile, "DevToolsActivePort"), "utf8")).split("\n")[0]); }
    catch { await wait(150); }
  }
  if (!port) throw new Error("Edge did not publish its debugging port");
  const tabs = await (await fetch("http://127.0.0.1:" + port + "/json/list")).json();
  const tab = tabs.find((tab) => tab.type === "page");
  webSocket = new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise((ok, fail) => {
    webSocket.addEventListener("open", ok, {once:true});
    webSocket.addEventListener("error", fail, {once:true});
  });
  const pending = new Map();
  let serial = 0;
  webSocket.addEventListener("message", ({data}) => {
    const response = JSON.parse(data);
    const item = pending.get(response.id);
    if (item) {
      pending.delete(response.id);
      if (response.error) item.reject(new Error(response.error.message));
      else item.ok(response.result);
    }
  });
  const call = (method, params={}) => new Promise((ok, reject) => {
    const id = ++serial;
    pending.set(id, {ok,reject});
    webSocket.send(JSON.stringify({id,method,params}));
  });
  const evaluate = async (expression) => {
    const result = await call("Runtime.evaluate", {expression, returnByValue:true, awaitPromise:true});
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.text);
    return result.result.value;
  };
  async function until(expression) {
    for (let i=0; i<200; i++) {
      if (await evaluate(expression)) return;
      await wait(75);
    }
    throw new Error("Preview did not reach expected state: " + expression);
  }
  const frame = () => evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(performance.now()))))");
  await call("Page.enable");
  const state = await api("state");
  if (benchmark) {
    await call("Emulation.setDeviceMetricsOverride", { width:1200, height:780, deviceScaleFactor:1, mobile:false });
    await call("Page.navigate", {url:String(uri)});
    await until("!!document.querySelector('canvas.image')");
    console.log("PNG 4096 navigation to first paint opportunity: " + (await frame()).toFixed(2) + " ms");
    await evaluate("performance.clearMarks('vault-preview-ready'); window.modelStart = performance.now(); [...document.querySelectorAll('#strip button')].find(e => e.title === 'million.glb').click()");
    await until("!!document.querySelector('.model canvas') && performance.getEntriesByName('vault-preview-ready').length");
    const end = await frame();
    const modelStart = await evaluate("window.modelStart");
    console.log("GLB 1M click to first paint opportunity: " + (end - modelStart).toFixed(2) + " ms");
    await evaluate("performance.clearMarks('vault-preview-ready'); window.pngStart = performance.now(); [...document.querySelectorAll('#strip button')].find(e => e.title === 'large.png').click()");
    await until("!!document.querySelector('canvas.image') && performance.getEntriesByName('vault-preview-ready').length");
    const pngEnd = await frame();
    console.log("PNG 4096 warm click to first paint opportunity: " + (pngEnd - await evaluate("window.pngStart")).toFixed(2) + " ms");
    const folder = resolve(fixtures, "strip");
    const listStart = performance.now();
    await api("forward", {path:folder});
    const listEnd = performance.now();
    await call("Page.navigate", {url:String(uri)});
    await until("document.querySelectorAll('#strip button').length === 2000");
    console.log("2,000 files forward request: " + (listEnd - listStart).toFixed(2) + " ms");
    console.log("2,000 files browser navigation to strip paint opportunity: " + (await frame()).toFixed(2) + " ms");
    await until("[...document.querySelectorAll('#strip img')].filter(i => i.complete && i.naturalWidth).length >= 4");
    console.log("2,000 files navigation to first 4 thumbnails paint opportunity: " + (await frame()).toFixed(2) + " ms");
  } else {
    if (state.files.length < 6) throw new Error("Demo catalog failed");
    await call("Emulation.setDeviceMetricsOverride", { width:960, height:640, deviceScaleFactor:1, mobile:false });
    await call("Emulation.setVisibleSize", { width:960, height:640 });
    await frame();
    for (const lang of ["en", "ru"]) {
      await api("lang", {set:lang});
      await call("Emulation.setDeviceMetricsOverride", { width:1200, height:780, deviceScaleFactor:1, mobile:false });
      await call("Emulation.setVisibleSize", { width:1200, height:780 });
      await call("Page.navigate", {url:String(uri)});
      await until("document.documentElement.lang === " + JSON.stringify(lang) + " && !!document.querySelector('canvas.image') && !document.body.classList.contains('loading') && [...document.images].every(i=>i.complete)");
      await frame();
      await wait(160);
      const screenshot = await call("Page.captureScreenshot", {
        format:"png", captureBeyondViewport:false,
      });
      const bytes = Buffer.from(screenshot.data, "base64");
      await writeFile(resolve(root, "build/peek-" + lang + ".png"), bytes);
      console.log(lang + " screenshot " + bytes.readUInt32BE(16) + "x" + bytes.readUInt32BE(20) + ", " + bytes.length + " bytes");
      await call("Emulation.setDeviceMetricsOverride", { width:960, height:640, deviceScaleFactor:1, mobile:false });
      const layout = await evaluate("({viewport:[innerWidth,innerHeight],page:[document.documentElement.scrollWidth,document.documentElement.scrollHeight],image:!!document.querySelector('canvas.image')})");
      if (layout.viewport.some((v,i)=>v!==layout.page[i])) throw new Error("Layout scroll overflow");
      console.log(lang + " 960x640 " + JSON.stringify(layout));
    }
    for (const kind of ["model", "audio", "text"]) {
      const index = state.files.findIndex(file => file.kind === kind);
      await evaluate("document.querySelectorAll('#strip button')[" + index + "].click()");
      await until({model:"!!document.querySelector('.model canvas')",audio:"!!document.querySelector('audio') && !!document.querySelector('.wave')",text:"!!document.querySelector('pre .line')"}[kind]);
      console.log(kind + " preview rendered");
    }
    await evaluate(`(() => {
      const transfer = new DataTransfer();
      transfer.items.add(new File(["Drop smoke test"], "dropped.txt", {type:"text/plain"}));
      document.dispatchEvent(new DragEvent("drop", {dataTransfer:transfer, cancelable:true}));
    })()`);
    await until("document.querySelector('#filename')?.textContent === 'dropped.txt' && document.querySelector('pre')?.textContent.includes('Drop smoke test')");
    console.log("Synthetic browser file drop rendered");
  }
  await Promise.race([call("Browser.close").catch(() => {}), wait(1200)]);
} finally {
  webSocket?.close();
  proc?.kill();
  if (uri) await request(uri, "close").catch(() => {});
  if (server.exitCode === null) {
    await Promise.race([once(server,"exit"), wait(2500)]);
    if (server.exitCode === null) server.kill();
  }
}

async function request(uri, name, value) {
  const headers = { "X-Token": uri.searchParams.get("t"), "Content-Type": "application/json" };
  const response = await fetch(new URL("/api/" + name, uri), {method:"POST", headers, body: JSON.stringify(value ?? {}), signal:AbortSignal.timeout(5000)});
  if (!response.ok) throw new Error("API status " + response.status);
  return response.json();
}
