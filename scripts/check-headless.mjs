import { spawn } from "node:child_process";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { once } from "node:events";
const root = process.cwd();
const exe = resolve(process.argv[2] ?? "target/debug/VaultPeek.exe");
const edge = resolve(process.env["ProgramFiles(x86)"], "Microsoft/Edge/Application/msedge.exe");
const server = spawn(exe, ["--serve-only", "--demo"], {
  windowsHide: true, env: { ...process.env, LOCALAPPDATA: resolve("build/headless-data") },
});
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const first = await Promise.race([once(server.stdout, "data"), wait(10000).then(() => { throw new Error("No server URL"); })]);
const uri = new URL(String(first[0]).trim());
const headers = { "X-Token": uri.searchParams.get("t"), "Content-Type": "application/json" };
async function api(name, value) {
  const response = await fetch(new URL("/api/" + name, uri), {method:"POST", headers, body: JSON.stringify(value ?? {})});
  if (!response.ok) throw new Error("API status " + response.status);
  return response.json();
}
const profile = resolve("build", "cdp-edge-" + Date.now());
await mkdir(profile, {recursive: true});
const proc = spawn(edge, ["--headless=new", "--remote-debugging-port=0", "--no-first-run",
  "--no-default-browser-check", "--disable-background-networking", "--hide-scrollbars",
  "--enable-unsafe-swiftshader", "--use-gl=angle", "--use-angle=swiftshader",
  "--user-data-dir=" + profile, "about:blank"], {windowsHide:true});
let webSocket;
try {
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
    for (let i=0; i<100; i++) {
      if (await evaluate(expression)) return;
      await wait(100);
    }
    const body = await evaluate("document.body.innerText");
    throw new Error("Condition timed out. Body: " + body);
  }
  await call("Page.enable");
  let state = await api("state");
  if (state.files.length < 6) throw new Error("Demo catalog failed");
  for (const lang of ["en", "ru"]) {
    await api("lang", {set:lang});
    await call("Emulation.setDeviceMetricsOverride", { width:1200, height:780, deviceScaleFactor:1, mobile:false });
    await call("Page.navigate", {url:String(uri)});
    await until("document.documentElement.lang === " + JSON.stringify(lang) + " && !!document.querySelector('canvas.image') && [...document.images].every(i=>i.complete)");
    const screenshot = await call("Page.captureScreenshot", {format:"png", captureBeyondViewport:false});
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
  await call("Browser.close").catch(() => {});
} finally {
  webSocket?.close();
  proc.kill();
  await api("close").catch(() => {});
  server.kill();
}
