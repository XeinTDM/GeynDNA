import { readFile } from "node:fs/promises";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  options: { desktop: { type: "string" }, web: { type: "string" } },
});
if (!values.desktop && !values.web) throw new Error("Provide --desktop FILE and/or --web FILE.");

const format = new Intl.NumberFormat("en-US", { maximumFractionDigits: 2 });
const cell = (value) => String(value ?? "—")
  .replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;")
  .replaceAll("|", "&#124;").replace(/\r?\n/g, " ");
const row = (values) => `| ${values.map(cell).join(" | ")} |`;
const number = (value) => Number.isFinite(value) ? format.format(value) : "—";
const sortedMetric = (rows, key) => rows
  .map(({ metrics }) => metrics[key])
  .filter(Number.isFinite)
  .sort((a, b) => a - b);
const median = (sorted) => {
  if (!sorted.length) return undefined;
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
};
const p95 = (sorted) => sorted[Math.ceil(sorted.length * 0.95) - 1];

console.log("# GeynDNA performance measurements");
if (values.web) {
  const web = JSON.parse(await readFile(values.web, "utf8"));
  const successful = web.samples.filter((sample) => !sample.error);
  const pages = Map.groupBy(web.samples, (sample) => sample.url);
  const groups = Map.groupBy(successful, (sample) => JSON.stringify([sample.url, sample.mode]));
  const pageName = (sample) => sample.name ?? (sample.kind === "website" ? sample.url : sample.kind);
  console.log("\n## Family tree page-load comparison\n");
  console.log(`Captured ${web.startedAt} in ${web.browser} ${web.browserVersion} at ${web.viewport.width} × ${web.viewport.height}, with a ${web.settleMs} ms observation window after load.\n`);
  if (web.machine) {
    const { os, release, arch, cpu } = web.machine;
    console.log(`Browser host was ${os} ${release} (${arch}) on ${cpu ?? "an unspecified CPU"}.\n`);
  }
  console.log("Browser timings cover the pages and workloads listed below. GeynDNA serves this register from a local file. The hosted demos use their own sample trees and include network and server time.\n");
  console.log(row(["Product", "Page tested", "Fresh load (ms)", "Reload (ms)", "Fresh chart visible (ms)", "Fresh load P95 (ms)", "Fresh / reload samples"]));
  console.log(row(Array(7).fill("---")));
  for (const samples of pages.values()) {
    const [page] = samples;
    const navigations = (mode) => samples.filter((sample) => !sample.error && sample.mode === mode);
    const freshRows = navigations("fresh context");
    const fresh = sortedMetric(freshRows, "loadMs");
    const reload = sortedMetric(navigations("reload"), "loadMs");
    const content = sortedMetric(freshRows, "contentVisibleMs");
    console.log(row([pageName(page), page.workload ?? page.title,
      number(median(fresh)), number(median(reload)), number(median(content)), number(p95(fresh)),
      `${fresh.length} / ${reload.length}`]));
  }
  console.log("\nLoad columns show median time to the browser’s load event end. Chart visibility measures when the selected chart or report element first has a visible layout box.\n");
  console.log("## Browser timing details\n");
  console.log(row(["Page", "Navigation", "Successful", "TTFB", "Response read", "DOM ready", "FCP", "LCP candidate", "Chart visible", "Load", "P95 load"]));
  console.log(row(Array(11).fill("---")));
  for (const samples of groups.values()) {
    const [page] = samples;
    const keys = ["ttfbMs", "responseMs", "domContentLoadedMs", "fcpMs", "lcpMs", "contentVisibleMs", "loadMs"];
    console.log(row([pageName(page), page.mode, samples.length, ...keys.map((key) => number(median(sortedMetric(samples, key)))),
      number(p95(sortedMetric(samples, "loadMs")))]));
  }
  console.log("\nTimings are median milliseconds unless labeled P95. A dash indicates missing observations.\n");
  console.log(row(["Page", "Navigation", "Resource entries", "Document transfer (B)", "Reported resource transfer (B)"]));
  console.log(row(Array(5).fill("---")));
  for (const samples of groups.values()) {
    const [page] = samples;
    const keys = ["resourceEntries", "documentBytes", "reportedResourceBytes"];
    console.log(row([pageName(page), page.mode,
      ...keys.map((key) => number(median(sortedMetric(samples, key))))]));
  }
  console.log("\nTransfer values reflect browser timing visibility and caching.\n");
  const failures = web.samples.filter((sample) => sample.error);
  if (failures.length) {
    console.log("### Failed navigations\n");
    console.log(row(["URL", "Run", "Navigation", "Failure"]));
    console.log(row(Array(4).fill("---")));
    for (const { url, run, mode, error } of failures) console.log(row([url, run, mode, error]));
  }
}

if (values.desktop) {
  const desktop = (await readFile(values.desktop, "utf8"))
    .split(/\r?\n/).filter((line) => line.trim()).map((line) => JSON.parse(line));
  console.log("\n## GeynDNA desktop workflows\n");
  console.log("The native workflows use a synthetic tree. First-frame timing starts before GPUI initialization and ends after the first hidden-window draw.\n");
  console.log(row(["Suite", "Operation", "People", "Debug assertions", "Samples", "Min (ms)", "Median (ms)", "P95 (ms)", "Max (ms)"]));
  console.log(row(Array(9).fill("---")));
  for (const { suite, metric, people, debug_assertions, samples, min, median, p95, max } of desktop) {
    console.log(row([suite, metric, number(people), debug_assertions ? "On" : "Off",
      samples.length, number(min), number(median), number(p95), number(max)]));
  }
}
