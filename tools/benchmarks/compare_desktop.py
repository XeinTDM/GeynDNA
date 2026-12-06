"""Compare GeynDNA and Gramps on a shared 12,000-person GEDCOM on Windows."""

import argparse
from collections import defaultdict
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
from statistics import median
import subprocess
from time import perf_counter, sleep


@contextmanager
def gramps_probe(distribution):
    gui = distribution / "gramps" / "gui" / "grampsgui.py"
    probe = gui.with_name("geyn_comparison_probe.py")
    if probe.exists():
        raise FileExistsError(probe)
    original = gui.read_bytes()
    newline = b"\r\n" if b"\r\n" in original else b"\n"
    anchor = b"        arg_h.handle_args_gui()" + newline
    hook = newline.join([
        b'        if os.environ.get("GRAMPS_COMPARE_OUTPUT"):',
        b"            from .geyn_comparison_probe import install",
        b"            self._vm.post_init_interface(show_manager=False)",
        b"            install(self._vm, app)",
        b"            return",
        b"",
    ])
    if original.count(anchor) != 1:
        raise ValueError("Gramps 6.0.8 startup hook was not found")
    try:
        shutil.copyfile(Path(__file__).with_name("gramps_desktop_probe.py"), probe)
        gui.write_bytes(original.replace(anchor, anchor + hook))
        yield
    finally:
        gui.write_bytes(original)
        probe.unlink(missing_ok=True)


def run_app(exe, settings, directory, prepare=False):
    output = directory / "timings.csv"
    is_gramps = exe.name.lower() == "grampsw.exe"
    prefix = "GRAMPS" if is_gramps else "GEYN"
    env = {**os.environ, **settings}
    env.pop(f"{prefix}_COMPARE_PREPARE", None)
    if prepare:
        env[f"{prefix}_COMPARE_PREPARE"] = "1"
    if is_gramps or not prepare:
        env[f"{prefix}_COMPARE_OUTPUT"] = str(output)
    else:
        env.pop(f"{prefix}_COMPARE_OUTPUT", None)

    metrics = defaultdict(list)
    with (directory / "process.log").open("wb") as log:
        start = perf_counter()
        process = subprocess.Popen([str(exe)], env=env, cwd=exe.parent, stdout=log, stderr=log)
        try:
            while process.poll() is None:
                if "startup" not in metrics and output.exists():
                    if output.read_bytes().startswith(b"startup_ready,"):
                        metrics["startup"].append((perf_counter() - start) * 1_000)
                if perf_counter() - start > 300:
                    raise TimeoutError(f"{exe.name} timed out. Check {directory}")
                sleep(0.005 if "startup" not in metrics else 0.02)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
    if process.returncode:
        raise RuntimeError(f"{exe.name} exited with code {process.returncode}. Check {directory}")
    errors = directory / "gramps-error.txt"
    if errors.exists():
        raise RuntimeError(errors.read_text(encoding="utf-8"))
    if output.exists():
        for line in output.read_text(encoding="utf-8").splitlines():
            metric, value = line.split(",")
            if metric not in {"startup_ready", "done"}:
                metrics[metric].append(float(value))
    expected = {"startup": 1, "tree_load": 1, "search": 8, "import": 1}
    if not prepare and {key: len(rows) for key, rows in metrics.items()} != expected:
        raise RuntimeError(f"Incomplete results from {exe.name}. Check {directory}")
    if prepare and is_gramps and "done," not in output.read_text(encoding="utf-8"):
        raise RuntimeError(f"Gramps could not prepare the native tree. Check {directory}")
    return dict(metrics)


def settings_for(app, directory, fixture):
    if app == "Gramps":
        profile = directory / "profile"
        profile.mkdir(exist_ok=True)
        return {
            "GRAMPSHOME": str(profile),
            "LANGUAGE": "en",
            "GRAMPS_COMPARE_DATA": str(directory),
            "GRAMPS_COMPARE_GEDCOM": str(fixture),
        }
    return {
        "GEYN_DATA_FILE": str(directory / "personal.json"),
        "GEYN_COMPARE_GEDCOM": str(fixture),
    }


def exchange_fixture(source, destination):
    with source.open(encoding="utf-8") as incoming, destination.open("w", encoding="utf-8", newline="\n") as shared:
        for line in incoming:
            if line.strip() == "1 SCHMA" or line.startswith(("2 TAG _GEYN_", "3 _GEYN_SCAN_ID ")):
                continue
            shared.write(line)
    return destination


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--geyn", type=Path, required=True)
    parser.add_argument("--gramps", type=Path, required=True, help="Extracted Gramps 6.0.8 benchmark copy")
    parser.add_argument("--gedcom", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True, help="New directory for all run data")
    parser.add_argument("--runs", type=int, default=3)
    options = parser.parse_args()
    if options.runs < 1:
        parser.error("--runs must be positive")
    root = options.out.resolve()
    source = options.gedcom.resolve(strict=True)
    gramps = options.gramps.resolve(strict=True)
    executables = {
        "GeynDNA": options.geyn.resolve(strict=True),
        "Gramps": (gramps / "grampsw.exe").resolve(strict=True),
    }
    root.mkdir(parents=True)
    fixture = exchange_fixture(source, root / source.name)

    samples = {app: [] for app in executables}
    with gramps_probe(gramps):
        for app, exe in executables.items():
            seed = root / app / "seed"
            seed.mkdir(parents=True)
            print(f"Preparing {app}", flush=True)
            run_app(exe, settings_for(app, seed, fixture), seed, prepare=True)
        for index in range(options.runs):
            order = list(executables)
            if index % 2:
                order.reverse()
            for app in order:
                print(f"Measuring {app} ({index + 1}/{options.runs})", flush=True)
                seed = root / app / "seed"
                trial = root / app / f"run-{index + 1}"
                shutil.copytree(seed, trial, ignore=shutil.ignore_patterns("timings.csv", "process.log"))
                samples[app].append(run_app(executables[app], settings_for(app, trial, fixture), trial))

    digest = hashlib.sha256(fixture.read_bytes()).hexdigest()
    (root / "samples.json").write_text(json.dumps({
        "fixture": fixture.name, "sha256": digest, "people": 12000,
        "windows": platform.platform(), "samples_ms": samples,
    }, indent=2) + "\n", encoding="utf-8")
    metrics = [
        ("Startup", "startup", "Process launch to first draw or paint of an empty window"),
        ("Tree load", "tree_load", "Open the saved native tree and activate its workspace before drawing"),
        ("Search", "search", "Submit a unique name fragment after one warm-up query"),
        ("GEDCOM import", "import", "Read the GEDCOM into a new native tree and activate its view"),
    ]
    report = [
        "# GeynDNA vs. Gramps desktop performance", "",
        f"Windows host: {platform.platform()}. Both apps used GEDCOM `{fixture.name}` "
        f"(SHA-256 `{digest}`). GeynDNA 0.1.0 uses an optimized build. Gramps uses "
        "the official Windows 6.0.8 distribution.", "",
        f"Times are medians, in milliseconds, across {options.runs} launches per app. "
        "Search uses eight measured queries per launch.", "",
        "| Workflow | GeynDNA | Gramps | Timing endpoint |",
        "| --- | ---: | ---: | --- |",
    ]
    for label, key, description in metrics:
        values = [median(value for run in samples[app] for value in run[key]) for app in executables]
        report.append(f"| {label} | {values[0]:,.1f} | {values[1]:,.1f} | {description} |")
    report += [
        "",
        "The synthetic GEDCOM contains 12,000 people and 12,000 birth citations. "
        "The plain GEDCOM exchange omits binary scans and Geyn-specific scan pointers. "
        "Each app reopened its own native "
        "copy. GeynDNA opens the canvas from its encrypted local format. Gramps "
        "opens its SQLite tree into the People Tree View. The search uses GeynDNA's Find a person "
        "and the Gramps People Tree View's Name contains filter. "
        "It excludes opening the search controls and rendering the results. "
        "Import includes parsing, persistence and activation. File picking, human review time, "
        "and onboarding prompts are outside the measurement.",
        "",
        "Runs used a fresh process and a copy of the isolated seed profile. "
        "The Windows disk cache was allowed to remain warm. Startup detection polls "
        "for the app's first frame signal every 5 ms.",
    ]
    markdown = "\n".join(report) + "\n"
    (root / "comparison.md").write_text(markdown, encoding="utf-8")
    print(markdown)


if __name__ == "__main__":
    main()
