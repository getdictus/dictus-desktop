// Test-only harness for the macOS proof of PR #127. Not committed.
// Wraps the repo's vite.config.ts and adds a remote-eval channel so the
// dev app's own UI can be driven from a shell without taking focus.
import base from "./vite.config";
import type { Plugin, UserConfig } from "vite";

type Job = { id: number; code: string };
const queue: Job[] = [];
const pending = new Map<number, (v: string) => void>();
let seq = 0;

function readBody(req: any): Promise<string> {
  return new Promise((resolve) => {
    let b = "";
    req.on("data", (c: any) => (b += c));
    req.on("end", () => resolve(b));
  });
}

const harness: Plugin = {
  name: "proof-harness",
  configureServer(server) {
    server.middlewares.use(async (req: any, res: any, next: any) => {
      if (!req.url?.startsWith("/__h/")) return next();
      if (req.url === "/__h/next") {
        const job = queue.shift();
        if (!job) {
          res.statusCode = 204;
          return res.end();
        }
        res.setHeader("content-type", "application/json");
        return res.end(JSON.stringify(job));
      }
      if (req.url === "/__h/result") {
        const body = JSON.parse(await readBody(req));
        pending.get(body.id)?.(JSON.stringify(body));
        pending.delete(body.id);
        return res.end("ok");
      }
      if (req.url === "/__h/cmd") {
        const code = await readBody(req);
        const id = ++seq;
        const done = new Promise<string>((r) => pending.set(id, r));
        queue.push({ id, code });
        const timeout = new Promise<string>((r) =>
          setTimeout(() => r(JSON.stringify({ id, ok: false, value: "timeout" })), 600000),
        );
        res.setHeader("content-type", "application/json");
        return res.end(await Promise.race([done, timeout]));
      }
      next();
    });
  },
  transformIndexHtml(html, ctx) {
    if (ctx.path !== "/index.html") return html;
    const script = `
<script type="module">
const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;
async function loop() {
  for (;;) {
    try {
      const r = await fetch("/__h/next");
      if (r.status === 200) {
        const job = await r.json();
        let ok = true, value;
        try { value = await new AsyncFunction(job.code)(); }
        catch (e) { ok = false; value = String(e && e.stack || e); }
        try { value = JSON.parse(JSON.stringify(value ?? null)); } catch { value = String(value); }
        await fetch("/__h/result", { method: "POST", body: JSON.stringify({ id: job.id, ok, value }) });
        continue;
      }
    } catch (e) {}
    await new Promise((r) => setTimeout(r, 400));
  }
}
loop();
</script>`;
    return html.replace("</head>", script + "</head>");
  },
};

export default async (env: any): Promise<UserConfig> => {
  const cfg: UserConfig = await (typeof base === "function" ? (base as any)(env) : base);
  return { ...cfg, plugins: [...(cfg.plugins ?? []), harness] };
};
