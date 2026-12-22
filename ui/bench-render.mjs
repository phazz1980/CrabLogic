import { build } from "vite";
import { createServer } from "node:http";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { availableParallelism } from "node:os";

const result = await build({
  logLevel: "error",
  build: { write: false, rollupOptions: { input: "bench-render.tsx" } },
});
const files = result.output;
const html =
  '<!doctype html><div id="root"></div>' +
  files
    .map((f) =>
      f.fileName.endsWith(".css")
        ? '<link rel="stylesheet" href="/' + f.fileName + '">'
        : f.isEntry
          ? '<script type="module" src="/' + f.fileName + '"></script>'
          : "",
    )
    .join("");
let stats;
const server = createServer(async (req, res) => {
  if (req.url === "/stats") {
    let data = "";
    for await (const part of req) data += part;
    stats = JSON.parse(data);
    res.end();
    return;
  }
  const file = files.find((f) => "/" + f.fileName === req.url);
  res.setHeader("Content-Type", file ? (file.type === "chunk" ? "text/javascript" : "text/css") : "text/html");
  res.end(file?.code ?? file?.source ?? html);
});
server.listen(0, "127.0.0.1");
await new Promise((r) => server.once("listening", r));
const chrome = spawn(
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  [
    "--headless=new",
    ...(process.argv.includes("--canvas") ? ["--disable-webgl"] : []),
    "--no-first-run",
    "--disable-background-networking",
    "--disable-extensions",
    "--window-size=1440,900",
    "--user-data-dir=" + mkdtempSync(join(tmpdir(), "crab-bench-")),
    "http://127.0.0.1:" + server.address().port,
  ],
  { windowsHide: true, stdio: "ignore" },
);
try {
  await wait(5500);
  console.log(stats);
  if (!stats?.frames) throw Error("No plot frames");
  if (process.argv.includes("--canvas")) {
    if (!stats.fallback || stats.canvases !== 2) throw Error("Canvas fallback failed");
    console.log("Canvas fallback OK");
  } else {
    const script = `$ErrorActionPreference="Stop"; $rootId=${chrome.pid}; $ids=@($rootId); $all=Get-CimInstance Win32_Process -Filter "Name='chrome.exe'"; 1..4 | ForEach-Object { $ids+=@($all|Where-Object {$ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId}|Select-Object -ExpandProperty ProcessId) }; $p=Get-Process -Id $ids -ErrorAction Stop; [Console]::Error.WriteLine(("Processes "+$p.Count)); $sw=[Diagnostics.Stopwatch]::StartNew(); $a=($p|Measure-Object CPU -Sum).Sum; Start-Sleep -Seconds 15; $p|ForEach-Object {$_.Refresh()}; $b=($p|Measure-Object CPU -Sum).Sum; [Console]::WriteLine((($b-$a)/$sw.Elapsed.TotalSeconds*100).ToString([cultureinfo]::InvariantCulture))`;
    const ps = spawn("powershell.exe", ["-NoProfile", "-Command", script], { windowsHide: true });
    let out = "";
    ps.stdout.on("data", (d) => (out += d));
    ps.stderr.pipe(process.stderr);
    await new Promise((r) => ps.on("exit", r));
    if (!Number(out)) throw Error("CPU measurement failed");
    console.log(stats, "core %", Number(out), "machine %", Number(out) / availableParallelism());
  }
} finally {
  if (chrome.exitCode === null)
    execFileSync("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { windowsHide: true });
  server.close();
}
