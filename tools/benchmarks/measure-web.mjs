import { readFile, writeFile } from "node:fs/promises";
import { arch, cpus, platform, release } from "node:os";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { chromium } from "playwright";

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    runs: { type: "string", default: "5" },
    "settle-ms": { type: "string", default: "1000" },
    channel: { type: "string", default: "msedge" },
    out: { type: "string", default: "target/website-benchmarks.json" },
    register: { type: "string" },
    targets: { type: "string" },
  },
});
const runs = Number(values.runs);
const settleMs = Number(values["settle-ms"]);
if (!Number.isSafeInteger(runs) || runs < 1 ||
    !Number.isSafeInteger(settleMs) || settleMs < 0 || settleMs > 30_000 ||
    (!positionals.length && !values.register && !values.targets)) {
  throw new Error("Provide public URLs, --targets FILE, or --register PATH. Use positive --runs and --settle-ms from 0 to 30000.");
}

const configured = values.targets ? JSON.parse(await readFile(values.targets, "utf8")) : [];
const targets = [...configured, ...positionals.map((url) => ({ url }))].map((target) => {
  const { url: input, name, workload, visibleSelector } = target;
  const url = new URL(input);
  if (!["http:", "https:"].includes(url.protocol) || url.username || url.password) {
    throw new Error("Provide HTTP(S) URLs without credentials.");
  }
  return { url: url.href, kind: "website", name, workload, visibleSelector };
});
if (values.register) {
  targets.unshift({
    url: pathToFileURL(values.register).href,
    kind: "Geyn HTML register",
    name: "GeynDNA",
    workload: "Local eight-generation descendant register",
    visibleSelector: "article.report-page",
  });
}
const distinctTargets = [...new Map(targets.map((target) => [target.url, target])).values()];
if (!distinctTargets.length) throw new Error("Choose at least one benchmark page.");

const viewport = { width: 1366, height: 768 };
const browser = await chromium.launch({ channel: values.channel, headless: true });
const result = {
  startedAt: new Date().toISOString(),
  browser: values.channel,
  browserVersion: browser.version(),
  machine: { os: platform(), release: release(), arch: arch(), cpu: cpus()[0]?.model },
  viewport,
  runs,
  settleMs,
  samples: [],
};
try {
  for (let run = 1; run <= runs; run++) {
    for (const target of distinctTargets) {
      const context = await browser.newContext({ viewport });
      try {
        await context.addInitScript((visibleSelector) => {
          performance.setResourceTimingBufferSize(10_000);
          if (PerformanceObserver.supportedEntryTypes.includes("largest-contentful-paint")) {
            globalThis.geynBenchmarkLcp = { latest: null };
            const observer = new PerformanceObserver((list) => {
              globalThis.geynBenchmarkLcp.latest = list.getEntries().at(-1)?.startTime;
            });
            observer.observe({ type: "largest-contentful-paint", buffered: true });
            globalThis.geynBenchmarkLcp.read = () =>
              observer.takeRecords().at(-1)?.startTime ?? globalThis.geynBenchmarkLcp.latest;
          }
          if (visibleSelector) {
            const checkVisibility = () => {
              const element = document.querySelector(visibleSelector);
              const bounds = element?.getBoundingClientRect();
              if (bounds?.width && bounds.height && getComputedStyle(element).visibility === "visible") {
                globalThis.geynBenchmarkContentMs = performance.now();
              } else {
                requestAnimationFrame(checkVisibility);
              }
            };
            requestAnimationFrame(checkVisibility);
          }
        }, target.visibleSelector ?? null);

        const page = await context.newPage();
        const cold = await sample(target, run, "fresh context", page, () =>
          page.goto(target.url, { waitUntil: "load", timeout: 30_000 }));
        result.samples.push(cold);
        if (!cold.error) {
          result.samples.push(await sample(target, run, "reload", page, () =>
            page.reload({ waitUntil: "load", timeout: 30_000 })));
        }
      } finally {
        await context.close();
      }
    }
  }
} finally {
  await browser.close();
}
await writeFile(values.out, JSON.stringify(result, null, 2) + "\n");
console.log(`Wrote ${result.samples.length} navigation attempts to ${values.out}`);
if (result.samples.some((row) => row.error)) process.exitCode = 1;

async function sample(target, run, mode, page, navigate) {
  const base = { ...target, run, mode };
  let status;
  try {
    const response = await navigate();
    status = response?.status();
    if (target.kind === "website" && !(status >= 200 && status < 300)) {
      throw new Error(`Navigation returned HTTP ${status ?? "unknown"}`);
    }
    await page.waitForTimeout(settleMs);
    const data = await page.evaluate(() => {
      const nav = performance.getEntriesByType("navigation")[0];
      if (!nav?.loadEventEnd) throw new Error("No completed navigation timing entry.");
      const resources = performance.getEntriesByType("resource");
      return {
        finalUrl: location.href,
        title: document.title,
        metrics: {
          ttfbMs: nav.responseStart,
          responseMs: nav.responseEnd - nav.responseStart,
          domContentLoadedMs: nav.domContentLoadedEventEnd,
          loadMs: nav.loadEventEnd,
          contentVisibleMs: globalThis.geynBenchmarkContentMs ?? null,
          fcpMs: performance.getEntriesByName("first-contentful-paint", "paint")[0]?.startTime ?? null,
          lcpMs: globalThis.geynBenchmarkLcp?.read() ?? null,
          documentBytes: nav.transferSize,
          resourceEntries: resources.length,
          reportedResourceBytes: resources.reduce((sum, entry) => sum + entry.transferSize, 0),
        },
      };
    });
    if (target.visibleSelector && data.metrics.contentVisibleMs === null) {
      throw new Error(`Expected page content was not visible at the cutoff (${target.visibleSelector})`);
    }
    console.log(`[${run} ${mode}] ${target.url} loaded in ${data.metrics.loadMs.toFixed(1)} ms`);
    return { ...base, status, ...data };
  } catch (error) {
    console.error(`[${run} ${mode}] ${target.url}: ${error.message}`);
    return { ...base, status, finalUrl: page.url(), error: error.message };
  }
}
