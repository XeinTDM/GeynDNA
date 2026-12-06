# Contributing to GeynDNA

Follow the [Windows setup](README.md#run-from-source) to install the build tools. From the repository root, run these checks in PowerShell.

```powershell
cargo fmt --all -- --check
cargo build --locked
cargo test --locked
```

Keep real family records and plaintext exports outside the checkout. For local development, use the ignored `local-data/` and `local-exports/` folders if you need files inside the checkout. Point `GEYN_DATA_FILE` at an absolute path inside `local-data/` to keep the tree and its sidecar files together.

The default test run skips the native UI tests and large-tree benchmarks. To run the UI tests in a Windows desktop session with a working graphics driver, use the following command.

```powershell
cargo test --locked windows_ui_tests:: -- --ignored --test-threads=1
```

See the [migration notes](docs/gedcom-migration.md#reproduce-the-checks) for import tests and the [benchmark guide](docs/large-tree-benchmark.md) for performance measurements.

When [reporting a bug](https://github.com/XeinTDM/GeynDNA/issues/new), include the Windows version, the Geyn version or commit, the steps to reproduce it, and what you expected to happen. For import issues, include the exporting app and GEDCOM version if you know them. Reproduce the issue with the fictional Whitaker tree or a synthetic fixture before sharing files or screenshots. Remove real names, photos, scans, and research notes from anything you post.
