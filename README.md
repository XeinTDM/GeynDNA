# GeynDNA

**Build your family tree and keep the evidence behind it.**

Geyn is a Windows genealogy app that brings relatives, life events, source scans, and citations together in a locally stored tree.

**[Build from source](#run-from-source)** · [Try the Whitaker sample](#try-the-whitaker-sample) · [User guide](docs/user-guide.md)

![Three generations of the fictional Whitaker family connected on Geyn's interactive tree](docs/screenshots/family-tree.jpg)

*The Whitaker sample opens on the tree canvas. Select Amelia’s portrait to explore her profile.*

## Try the Whitaker sample

1. **Find Amelia.** Choose **Try the sample** on the welcome screen or **Whitaker sample** in the tree menu. Select **Find person**, search for `Amelia Whitaker`, and open her profile.
2. **Check the birth record.** On **Facts**, select **1 citation** under **Birth**. The citation points to **Family register, entry 6** in the **Whitaker family archive**.
3. **Follow a family link.** Close the citation and select **Daniel Whitaker** under **Relationships** to open her father’s profile. Select **Back to tree** to see where they sit in the family.

To work with your own records, choose **Create a tree** or **Import a tree** on the welcome screen. In an open tree, use **New tree…** or **Import tree file…** in the tree menu.

## What you can do

- **Trace a family line.** Switch between the full tree, ancestor and descendant branches, and a pedigree chart. Follow the links between any two people in the tree.
- **Keep track of evidence.** Attach scans and transcriptions to citations, compare conflicting dates, and follow up on leads in the research log.
- **Bring an existing tree.** Review profiles, relationships, and media before importing a GEDCOM or GEDZIP, then save it as a new tree or add it to an existing one.
- **Share a branch.** Export a private copy that filters identifying details, or print a pedigree chart, family group sheet, or descendant register.

## Run from source

Install [Rust through rustup](https://rustup.rs/) and [Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/#build-tools-for-visual-studio) with the **Desktop development with C++** workload and a Windows SDK. Rustup uses the pinned toolchain in [rust-toolchain.toml](rust-toolchain.toml).

Clone and run the app from PowerShell.

```powershell
git clone https://github.com/XeinTDM/GeynDNA.git
cd GeynDNA
cargo run --locked
```

To build the release executable at `target/release/geyn.exe`, run `cargo build --locked --release`.

## Desktop performance comparison

All three desktop apps ran on the same Windows 11 PC using one synthetic GEDCOM with 12,000 people and 12,000 birth citations. The fixture omitted binary scans. Times are medians from three trials per app, with eight timed name searches per trial after one warm-up query.

| Workflow | GeynDNA 0.1.0 (release) | Gramps 6.0.8 | RootsMagic 12.1.3 Essentials | GeynDNA speedup vs. Gramps |
| --- | ---: | ---: | ---: | ---: |
| Startup to first frame of an empty window | 763.1 ms | 4,048.5 ms | 3,237.1 ms | 5.3× |
| Open and activate the saved native tree | 119.9 ms | 1,439.4 ms | 1,148.8 ms | 12.0× |
| Warm name search | 2.5 ms | 774.7 ms | 955.9 ms | 309.9× |
| Import GEDCOM into a new native tree | 1,583.2 ms | 57,776.8 ms | 8,319.5 ms | 36.5× |

Speedup is the Gramps median divided by the GeynDNA median shown above.

GeynDNA and Gramps timed tree load and search through workspace activation or result computation. Search used GeynDNA’s **Find a person** and Gramps’s **Name contains** filter. Import included saving and activating the new tree. [Benchmark method and reproduction steps](docs/large-tree-benchmark.md#geyndna-vs-gramps-desktop)

RootsMagic was timed through the first visible ready screen for each workflow and used **Basic Search** for the same name fragments. Imports ran in fresh sessions and included native tree creation. Each saved RootsMagic tree contained 12,000 people and 12,000 citations. [RootsMagic measurement procedure and raw timings](docs/large-tree-benchmark.md#rootsmagic-essentials-desktop)

## Documentation

| Guide | What it covers |
| --- | --- |
| [User guide](docs/user-guide.md) | Navigating the tree, recording evidence, making backups, and sharing reports |
| [GEDCOM compatibility](docs/gedcom-migration.md) | Tested imports from Ancestry, MyHeritage, RootsMagic, and Gramps |
| [Performance benchmarks](docs/large-tree-benchmark.md) | Measure native workflows on a 12,000-person tree and collect browser page-load comparisons |
| [Contributing](CONTRIBUTING.md) | Build checks, test fixtures, and bug reports |

## Credits

Geyn uses [GPUI Fast](https://github.com/longbridge/gpui-fast) and [GPUI Base](https://github.com/longbridge/gpui-kit). The offline basemap uses [public-domain Natural Earth land data](https://www.naturalearthdata.com/downloads/110m-physical-vectors/110m-land/). The [Whitaker portraits](docs/user-guide.md#sample-portraits) are generated images of fictional people.

## License

GeynDNA is licensed under the [MIT License](LICENSE).
