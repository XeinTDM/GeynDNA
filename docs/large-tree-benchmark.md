# Performance benchmarks

Run from the repository root in PowerShell.

```powershell
cargo test --locked large_tree_benchmark::large_tree -- --ignored --nocapture
```

The benchmarks default to three samples and print the median and range. Set
`$env:GEYN_BENCH_RUNS = '1'` for a single-sample smoke run. Use the same
Rust profile, sample count, and machine when comparing results. For an
optimized build, run the same command with `--release`.

The fixture is generated locally and deterministically. It contains 12,000
people, 12,000 birth citations, and 64 PNG source scans. The benchmark writes a
GEDZIP once, imports it through the app's reader, and verifies the counts. It
measures search index construction, eight exact and typo queries, full canvas
layout, 240 pan and zoom positions through the canvas visibility indexes,
an edit save with recovery history, and a plaintext JSON export. Canvas
timings measure CPU layout and visibility work. Windows compositor and GPU
times are outside the measurement.

Each save variant edits the same seeded local tree on its own copy of the
same starting file. The reference save verifies the previous tree by reading,
decrypting, and comparing its records. The cached save checks a SHA-256
fingerprint of the last successful write. A changed file triggers full
validation. Both variants write the new tree and its recovery point. The
benchmark also compares direct and buffered JSON output and asserts that the
files are byte-for-byte identical. All fixtures and outputs use a temporary
directory.

## Genealogy workflows

```powershell
cargo test --locked large_tree_benchmark::genealogy_workflows -- --ignored --nocapture
```

This suite uses the same fixture and sample count. It measures an eight-level
descendant branch layout, a four-level pedigree layout, a relationship search and
path through a shared ancestor, and preparation of a 4,094-person descendant
export with partners and source records. It also measures generating an
eight-generation descendant register and writing its HTML as separate timings.
Fixture setup and output checks are outside the timed operations.

## Tree indexes and file workflows

```powershell
cargo test --locked large_tree_benchmark::tree_indexes -- --ignored --nocapture
cargo test --locked large_tree_benchmark::file_workflows -- --ignored --nocapture
```

The index suite covers validation, generation rows, family groups, places,
tree review, and 1,000 candidate import matches. The file suite covers local
tree reopening, GEDCOM import and export, GEDZIP export, encrypted portable
backup and restore, and preparation and export of an anonymized tree.

## Generate a comparison report

The desktop cases report minimum, median, nearest-rank P95, maximum, and
sample count. On Windows, the native test also records GPUI initialization,
local tree opening, and the first hidden-window draw as one elapsed sample.
The timer starts inside the test process and ends when GPUI draws, before
display presentation. The native canvas timing uses 120 key events.

Set fresh output paths before collecting a new run. The desktop JSONL writer
appends records and the HTML export requires a path that does not yet exist.
On Windows with a working graphics driver, run:

```powershell
$env:GEYN_BENCH_JSONL = Join-Path (Get-Location) 'target/desktop-benchmark.jsonl'
$env:GEYN_BENCH_REGISTER_HTML = Join-Path (Get-Location) 'target/benchmark-register.html'
cargo test --locked --release large_tree_benchmark:: -- --ignored --nocapture --test-threads=1
Remove-Item Env:GEYN_BENCH_JSONL, Env:GEYN_BENCH_REGISTER_HTML
```

With Node.js 22 or newer and Microsoft Edge installed, measure any public URLs
using an isolated headless browser session. The exported Geyn register can
be included as a local page. The preset compares it with the
[Topola chart demo](https://pewu.github.io/topola/) and the
[Branchwall GEDCOM viewer](https://branchwall.com/gedcom-viewer). The
runner checks that the sample chart is visible at the observation cutoff.
For these pages, it also records the first animation frame at which the
selected chart or report content has a visible layout box.

```powershell
npm ci --prefix tools/benchmarks
node tools/benchmarks/measure-web.mjs --runs 5 --targets tools/benchmarks/family-tree-pages.json --register target/benchmark-register.html --out target/website-benchmarks.json
node tools/benchmarks/report.mjs --desktop target/desktop-benchmark.jsonl --web target/website-benchmarks.json |
    Set-Content -Encoding utf8 target/performance-report.md
```

The browser runner records TTFB, response read time, DOM ready, first
contentful paint (FCP), the latest largest contentful paint (LCP) candidate
observed by the cutoff, load event end, document transfer, resource entries,
and visible resource transfer. It records both the first navigation in a
fresh context and a reload in that same context. The browser process and
system DNS cache can be shared across contexts. Set `--settle-ms` to change the
observation window after load. The default is 1,000 ms. Cross-origin
resources can hide byte counts and cached resources may transfer zero bytes.
[Navigation Timing](https://www.w3.org/TR/navigation-timing-2/) ·
[Browser contexts](https://playwright.dev/docs/api/class-browsercontext)

For shareable comparisons, use the same machine, browser build, viewport,
location, network and navigation mode. Record the date, CPU, and sample count.
Check the captured final URL and title for consent pages or interstitials.
Failed navigations are kept in the raw JSON and report without contributing
to the timing percentiles. Browser timings describe the specific pages and
test conditions. The local register is a static file, public pages include
server and network costs, and desktop timings describe native workflows with
their own start and end points.

To compare other tools, pass public URLs after the options. Use a target file
to supply product names, workload descriptions, and optional CSS selectors
that verify the intended chart is visible.

## Windows measurements

Unoptimized Rust test profile on an Intel Core i7-10700KF. The reference
column shows the medians from five measured runs after a warm-up. The
comparison column shows one later run on the same fixture and machine. Save
and export variants were paired within that run.

| Operation | Reference median | Comparison run |
| --- | ---: | ---: |
| GEDZIP import | 13.41 s | 12.88 s |
| Build search index | 120 ms | 121 ms |
| Search, mean of eight queries | 14.0 ms | 12.6 ms |
| Open and lay out canvas | 573 ms | 584 ms |
| Canvas visibility per pan or zoom | 0.39 ms | 0.42 ms |
| Edit save, reference check | 37.74 s | 35.97 s |
| Edit save, cached check | | 23.87 s |
| Plain JSON export, direct writes | 20.77 s | 16.97 s |
| Plain JSON export, buffered writes | | 2.78 s |

The edit save was the slowest measured workflow. Verifying the prior file
took 16.08 s with full decryption and deserialization, and 2.45 s when the
fingerprint matched. Total save time dropped 34% in the paired run. Encryption
and writing the new tree now account for most of the save time. Buffering
the plaintext JSON export reduced its paired time by 84%.

The following optional Windows run sends native pan and zoom key events and
draws the resulting frames in a hidden window.

```powershell
cargo test --locked windows_large_tree_canvas_navigation -- --ignored --nocapture
```

The hidden-window run measured 120 native pan and zoom inputs with a median
input-and-draw time of 23.84 ms and a 95th percentile of 31.52 ms.

## GeynDNA vs. Gramps desktop

The desktop comparison runs both Windows applications and opens the same
12,000-person GEDCOM in each. It reports process startup, reopening the saved
native tree, eight warm name searches, and importing the GEDCOM into a new
native tree. Each application uses its own native database and view. The
shared GEDCOM contains birth citations and omits the binary scans and
Geyn-specific scan pointers.

Use Python 3 and an extracted benchmark copy of the
[Gramps 6.0.8 Windows distribution](https://github.com/gramps-project/gramps/releases/tag/v6.0.8).
Keep the extracted copy separate from your regular installation. The runner
adds a temporary probe to the extracted copy and restores its source file
when the run ends. It creates fresh profiles and databases under the output
directory.

```powershell
New-Item -ItemType Directory -Force target/desktop-comparison | Out-Null
$env:GEYN_COMPARE_GEDCOM = Join-Path (Get-Location) 'target/desktop-comparison/shared-12000.ged'
cargo test --locked large_tree_benchmark::export_comparison_gedcom -- --ignored
cargo build --locked --release --features desktop-comparison
python tools/benchmarks/compare_desktop.py --geyn target/release/geyn.exe --gramps target/desktop-comparison/gramps --gedcom $env:GEYN_COMPARE_GEDCOM --out target/desktop-comparison/results
Remove-Item Env:GEYN_COMPARE_GEDCOM
```

The runner writes `comparison.md`, the samples, and the fixture's SHA-256
digest to the new output directory. Startup begins at process launch and
ends at the first instrumented draw or paint of an empty window. Tree load
ends when the loaded tree is active, before drawing. Search measures results
in the app and excludes rendering. The import timer includes
parsing, native storage, and activating the destination tree. It excludes
file picking and human confirmation. The Windows disk cache can remain warm.

## RootsMagic Essentials desktop

The RootsMagic 12.1.3 Essentials measurements used the same Windows 11 PC
and the generated fixture in the Gramps comparison's output directory
above. The shared GEDCOM had 12,000 people and 12,000 birth citations, with
no embedded scans. Its SHA-256 was
`12391e4fc651038c899a6d969a8cb43c4e6d6edb8185b0a18f05c6972c66be61`.

Use a Windows desktop session and record the screen or automate screen
observation so each stop point can be timed. Use the same RootsMagic
version and repeat each workflow three times.

1. **Startup.** Start with RootsMagic closed. Measure from process launch
   to the first visible Home screen. Include choosing Essentials if the
   startup prompt appears.
2. **Tree load.** Import the shared GEDCOM once to prepare a native tree.
   Start on Home with the tree closed. Measure from selecting that recent
   tree until its populated pedigree appears.
3. **Warm name search.** With the saved tree open, use Basic Search.
   Warm up with `Example 00001`. Then search for `Example 12000`,
   `Example 11997`, `Example 08345`, `Example 07121`, `Example 05323`,
   `Example 02567`, `Example 01821`, and `Example 00465` in that order.
   Measure from submitting each search until its matching result appears.
4. **GEDCOM import.** Start a fresh session and use a new native tree
   destination for each trial. Add the time from confirming the new-tree
   settings to the import options appearing and the time from confirming
   import to the populated pedigree appearing. File selection and time
   spent at prompts are outside the measured intervals. Verify that each
   saved tree has 12,000 people and 12,000 citations.

Take the median of the three startup, load, and import measurements and
the median of all 24 timed searches. RootsMagic's screen-based load and
search timings include display time. GeynDNA and Gramps measure those
workflows inside each app, so the results use different stop points.
[Raw RootsMagic timings in milliseconds](rootsmagic-benchmark-samples.json)
