use std::{cell::RefCell, hint::black_box, io::Write, path::PathBuf, sync::Mutex, time::Instant};

use gpui::{Bounds, point, px, size};

use crate::{
    branch_export::BranchExport,
    family_groups::Groups,
    files::Incoming,
    graph::{GraphFocus, Scene},
    kinship::{self, LinkScope, TraceChoice},
    life::GalleryPhoto,
    lineage::{Direction, Lineage},
    model::{Citation, CitationScope, Family, Person, SourceRecord},
    pedigree::{Entry, Pedigree},
    photo::Portrait,
    places::Places,
    portable_backup::PortableBackup,
    reports::{PrintableReport, ReportKind, ReportOptions},
    share::{PrivateShare, ShareBranch, ShareMode},
    storage, tree_import,
};

const PEOPLE: usize = 12_000;
const SCANS: usize = 64;
const RUNS: usize = 3;

type Profile = (Instant, Vec<(&'static str, f64)>);

thread_local! {
    static PROFILE: RefCell<Option<Profile>> = const { RefCell::new(None) };
}

pub(crate) fn stage(name: &'static str) {
    PROFILE.with_borrow_mut(|profile| {
        if let Some((previous, samples)) = profile {
            samples.push((name, previous.elapsed().as_secs_f64() * 1_000.));
            *previous = Instant::now();
        }
    });
}

fn profile<T>(operation: impl FnOnce() -> T) -> (T, f64, Vec<(&'static str, f64)>) {
    PROFILE.with_borrow_mut(|profile| *profile = Some((Instant::now(), Vec::new())));
    let (result, elapsed) = measure(operation);
    let (_, stages) = PROFILE.with_borrow_mut(|profile| profile.take().unwrap());
    (result, elapsed, stages)
}

pub(crate) fn synthetic_tree() -> Family {
    // Deterministic grayscale pixel data, with a different page number in each scan.
    let mut pixels = image::GrayImage::from_fn(768, 512, |x, y| {
        let n = (y * 768 + x).wrapping_mul(0x9e3779b9);
        image::Luma([(n ^ (n >> 15)) as u8])
    });
    let sources = (1..=SCANS)
        .map(|page| {
            pixels.put_pixel(0, 0, image::Luma([page as u8]));
            let mut buffer = std::io::Cursor::new(Vec::new());
            pixels
                .write_to(&mut buffer, image::ImageFormat::Png)
                .unwrap();
            SourceRecord {
                id: page as u64,
                title: format!("Fictional civil register, page {page}"),
                documents: vec![GalleryPhoto {
                    scan_id: format!("page-{page}"),
                    title: format!("Scan {page}"),
                    image: Portrait::from_scan_bytes(buffer.into_inner()).unwrap(),
                    details: Default::default(),
                }],
                ..Default::default()
            }
        })
        .collect();
    let people = (0..PEOPLE)
        .map(|i| {
            let generation = (i / 2 + 1).ilog2();
            let id = (i + 1) as u64;
            let parent_couple = ((i / 2).saturating_sub(1) / 2 * 2 + 1) as u64;
            Person {
                id,
                name: format!(
                    "{} Example {:05}",
                    ["Anna", "Linnea", "Erik", "Johan"][i % 4],
                    id
                ),
                born: (1680 + 26 * generation).to_string(),
                place: ["Uppsala", "Stockholm", "Lund", "Kiruna"][i % 4].into(),
                parents: if i < 2 {
                    Vec::new()
                } else {
                    vec![parent_couple, parent_couple + 1]
                },
                citations: vec![Citation {
                    source: (i % SCANS + 1) as u64,
                    scan_id: format!("page-{}", i % SCANS + 1),
                    scope: CitationScope::Birth,
                    locator: format!("Entry {id}"),
                    transcription: format!("Birth registration for synthetic person {id}."),
                    ..Default::default()
                }],
                ..Default::default()
            }
        })
        .collect();
    Family {
        people,
        sources,
        partnerships: (1..=PEOPLE as u64)
            .step_by(2)
            .map(|id| [id, id + 1])
            .collect(),
        ..Default::default()
    }
}

fn measure<T>(operation: impl FnOnce() -> T) -> (T, f64) {
    let start = Instant::now();
    let result = black_box(operation());
    (result, start.elapsed().as_secs_f64() * 1_000.)
}

fn sample_count() -> usize {
    let runs = std::env::var("GEYN_BENCH_RUNS").map_or(RUNS, |value| {
        value
            .parse::<usize>()
            .expect("GEYN_BENCH_RUNS must be a positive integer")
    });
    assert!(runs > 0, "GEYN_BENCH_RUNS must be a positive integer");
    runs
}

#[cfg(windows)]
#[test]
#[ignore = "write the shared GEDCOM for the desktop comparison"]
fn export_comparison_gedcom() {
    let path = PathBuf::from(std::env::var_os("GEYN_COMPARE_GEDCOM").unwrap());
    crate::gedcom::write(&synthetic_tree(), &path).unwrap();
}

#[test]
#[ignore = "large-tree timing benchmark"]
fn large_tree() {
    let runs = sample_count();
    let family = synthetic_tree();
    family.validate().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("synthetic.gdz");
    crate::gedzip::write(&family, &zip).unwrap();
    println!(
        "{PEOPLE} people, {PEOPLE} citations, {SCANS} scans, {} GEDZIP bytes",
        std::fs::metadata(&zip).unwrap().len()
    );
    let initial = dir.path().join("initial.json");
    let empty = Family::default();
    let mut revision = storage::SaveRevision::default();
    storage::save_if_unchanged_with_revision(
        &empty,
        &family,
        &initial,
        Family::default,
        || Ok(()),
        Some(&mut revision),
    )
    .unwrap();
    let mut edited = family.clone();
    edited.people[0].notes.push_str("Benchmark edit");
    let mut results = Vec::new();
    let mut phases = std::collections::BTreeMap::<_, Vec<f64>>::new();
    for run in 0..runs {
        let (import, import_ms, import_phases) = profile(|| Incoming::read(&zip).unwrap());
        assert_eq!(import.family.people.len(), PEOPLE);
        assert_eq!(import.family.all_citations().count(), PEOPLE);
        assert_eq!(
            import
                .family
                .sources
                .iter()
                .map(|s| s.documents.len())
                .sum::<usize>(),
            SCANS
        );
        let (index_ms, query_ms) = crate::person_search::benchmark(&import.family);
        let (scene, layout_ms) = measure(|| {
            Scene::new(
                &family.generation_indices(),
                &family,
                GraphFocus::default(),
                None,
                &Default::default(),
            )
        });
        let (cards, navigation_ms) = measure(|| {
            (0..240)
                .map(|i| {
                    let zoom = [0.35, 0.65, 1.0][i % 3];
                    let width = scene.layout.width * zoom;
                    let height = scene.layout.height * zoom;
                    let view = Bounds::new(
                        point(
                            px(-width * (i % 23) as f32 / 23.),
                            px(-height * (i % 11) as f32 / 11.),
                        ),
                        size(px(1280.), px(800.)),
                    );
                    scene.benchmark_navigation(view, zoom)
                })
                .sum::<usize>()
        });
        assert!(cards > 0);
        let mut save_times = [0.; 2];
        for variant in [run % 2, 1 - run % 2] {
            let path = dir.path().join(format!("tree-{run}-{variant}.json"));
            std::fs::copy(&initial, &path).unwrap();
            let mut cached = revision;
            let (_, elapsed, profile) = profile(|| {
                storage::save_if_unchanged_with_revision(
                    &family,
                    &edited,
                    &path,
                    Family::default,
                    || Ok(()),
                    (variant == 1).then_some(&mut cached),
                )
                .unwrap()
            });
            save_times[variant] = elapsed;
            for (name, elapsed) in profile {
                phases
                    .entry((["Uncached save", "Cached save"][variant], name))
                    .or_default()
                    .push(elapsed);
            }
        }
        let reference_json = dir.path().join(format!("reference-{run}.json"));
        let (_, reference_ms) = measure(|| {
            storage::write_atomic(&reference_json, false, |file| {
                serde_json::to_writer_pretty(file, &family)?;
                Ok(())
            })
            .unwrap()
        });
        let json = dir.path().join(format!("export-{run}.json"));
        let (_, json_ms, json_phases) =
            profile(|| storage::save_json(&family, &json, false).unwrap());
        assert_eq!(
            std::fs::read(&reference_json).unwrap(),
            std::fs::read(&json).unwrap()
        );
        for (name, elapsed) in import_phases.into_iter().chain(json_phases) {
            phases.entry(("", name)).or_default().push(elapsed);
        }
        println!("Sample {}/{} complete", run + 1, runs);
        results.push([
            import_ms,
            index_ms,
            query_ms,
            layout_ms,
            navigation_ms / 240.,
            save_times[0],
            save_times[1],
            reference_ms,
            json_ms,
        ]);
    }
    print_results(
        "large tree",
        [
            "GEDZIP import",
            "Search index",
            "Search query (mean of 8)",
            "Canvas open/layout",
            "Canvas navigation (mean of 240)",
            "Local edit save (uncached)",
            "Local edit save (cached)",
            "JSON export (unbuffered)",
            "JSON export (buffered)",
        ],
        &results,
    );
    println!("\nProduction phase timings");
    for ((variant, name), samples) in phases {
        let label = if variant.is_empty() {
            name.to_owned()
        } else {
            format!("{variant} / {name}")
        };
        print_metric("production phases", &label, samples);
    }
}

#[test]
#[ignore = "large-tree genealogy workflow timing benchmark"]
fn genealogy_workflows() {
    let runs = sample_count();
    let family = synthetic_tree();
    family.validate().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let founder = 1;
    let youngest = PEOPLE as u64;
    let distant_relative = 4093;
    let branch = Lineage {
        root: founder,
        direction: Direction::Descendants,
        depth: 8,
    };
    let report_options = ReportOptions {
        kind: ReportKind::DescendantRegister,
        generations: 8,
        ..ReportOptions::new(founder)
    };
    let today = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    println!("{PEOPLE} people, {PEOPLE} citations, {SCANS} scans");
    let mut results = Vec::new();
    for run in 0..runs {
        let (layout, layout_ms) = measure(|| branch.layout(&family).unwrap());
        assert_eq!(layout.rows.iter().map(Vec::len).sum::<usize>(), 1021);
        assert!(layout.has_more);

        let (pedigree, pedigree_ms) = measure(|| Pedigree::new(&family, youngest, 4).unwrap());
        assert!(
            pedigree
                .nodes
                .iter()
                .any(|node| { matches!(node.entry, Entry::Person { id, .. } if id == youngest) })
        );
        assert!(pedigree.can_expand);

        let (path, relationship_ms) = measure(|| {
            kinship::find(&family, youngest, distant_relative, LinkScope::Recorded)
                .unwrap()
                .path(TraceChoice::Ancestor(founder))
                .unwrap()
        });
        assert_eq!(path.steps.first().unwrap().person, youngest);
        assert_eq!(path.steps.last().unwrap().person, distant_relative);
        assert!(path.steps.iter().any(|step| step.person == founder));

        let (export, export_ms) = measure(|| {
            // Select the leftmost subtree rooted two generations below the founder.
            BranchExport::prepare(&family, family.descendants(7), true).unwrap()
        });
        assert_eq!(export.family.people.len(), 4094);
        assert!(export.family.get(7).is_some());
        assert!(export.family.get(founder).is_none());
        assert_eq!(export.family.sources.len(), SCANS);

        let (report, report_ms) =
            measure(|| PrintableReport::prepare(&family, report_options, today).unwrap());
        let path = dir.path().join(format!("register-{run}.html"));
        let (_, report_write_ms) = measure(|| report.write(&path).unwrap());
        let html = std::fs::read_to_string(path).unwrap();
        assert!(html.contains("Descendant register"));
        assert!(html.contains(&family.get(founder).unwrap().name));
        if run == 0
            && let Some(path) = std::env::var_os("GEYN_BENCH_REGISTER_HTML")
        {
            report.write(&PathBuf::from(path)).unwrap();
        }

        results.push([
            layout_ms,
            pedigree_ms,
            relationship_ms,
            export_ms,
            report_ms,
            report_write_ms,
        ]);
        println!("Sample {}/{} complete", run + 1, runs);
    }

    print_results(
        "genealogy workflows",
        [
            "Descendant branch layout",
            "Pedigree layout",
            "Relationship search and path",
            "Descendant branch export preparation",
            "Descendant register HTML generation",
            "Descendant register HTML write",
        ],
        &results,
    );
}

#[test]
#[ignore = "large-tree index timing benchmark"]
fn tree_indexes() {
    let runs = sample_count();
    let mut family = synthetic_tree();
    let last = family.people.last_mut().unwrap();
    last.born.clear();
    let last_name = last.name.clone();
    let incoming = Family {
        people: family.people.iter().step_by(12).cloned().collect(),
        ..Family::default()
    };
    let mut results = Vec::new();
    for _ in 0..runs {
        let (_, validation_ms) = measure(|| family.validate().unwrap());
        let (rows, generation_ms) = measure(|| family.generation_indices());
        assert_eq!(rows.iter().map(Vec::len).sum::<usize>(), PEOPLE);

        let (groups, group_ms) = measure(|| Groups::new(&family, &rows));
        assert_eq!(groups.with_person(1).unwrap().member_count, PEOPLE);
        let (matches, group_search_ms) = measure(|| groups.matching(&family, &last_name));
        assert_eq!(matches.len(), 1);
        assert_eq!(family.people[matches[0].1].id, PEOPLE as u64);

        let (places, places_ms) = measure(|| Places::new(&family));
        assert_eq!(places.entries.len(), 4);
        let (matches, place_search_ms) = measure(|| places.find("upps"));
        assert_eq!(matches.len(), 1);

        let (findings, audit_ms) = measure(|| crate::review::audit(&family));
        assert!(
            findings
                .iter()
                .any(|finding| finding.key.person == PEOPLE as u64
                    && finding.key.kind == crate::review::FindingKind::MissingBirthDate)
        );

        let (matches, suggestions_ms) =
            measure(|| tree_import::suggest_import_matches(&family, &incoming));
        assert_eq!(matches.len(), incoming.people.len());
        assert!(
            matches
                .iter()
                .all(|suggestion| suggestion.pair.existing == suggestion.pair.incoming)
        );
        results.push([
            validation_ms,
            generation_ms,
            group_ms,
            group_search_ms,
            places_ms,
            place_search_ms,
            audit_ms,
            suggestions_ms,
        ]);
    }
    print_results(
        "tree indexes",
        [
            "Validate tree",
            "Build generation rows",
            "Build family groups",
            "Find family group",
            "Build place index",
            "Find place",
            "Audit tree",
            "Find 1,000 candidate import matches",
        ],
        &results,
    );
}

#[test]
#[ignore = "large-tree file workflow timing benchmark"]
fn file_workflows() {
    let runs = sample_count();
    let family = synthetic_tree();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let local = path.join("tree.json");
    storage::save_local_json(&family, &local, false).unwrap();
    let backup = PortableBackup {
        name: "Synthetic benchmark tree".into(),
        family,
    };
    let password = b"synthetic benchmark fixture";
    let today = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let mut results = Vec::new();
    for run in 0..runs {
        let (loaded, reopen_ms) = measure(|| Family::load(&local).unwrap());
        assert_eq!(loaded.people.len(), PEOPLE);
        assert_eq!(loaded.sources.len(), SCANS);
        drop(loaded);

        let ged = path.join(format!("tree-{run}.ged"));
        let (_, ged_write_ms) = measure(|| crate::gedcom::write(&backup.family, &ged).unwrap());
        let (import, ged_read_ms) = measure(|| Incoming::read(&ged).unwrap());
        assert_eq!(import.family.people.len(), PEOPLE);
        drop(import);

        let zip = path.join(format!("tree-{run}.gdz"));
        let (_, zip_ms) = measure(|| crate::gedzip::write(&backup.family, &zip).unwrap());
        assert!(std::fs::metadata(&zip).unwrap().len() > 0);

        let exported = path.join(format!("tree-{run}.geynbackup"));
        let (_, backup_ms) = measure(|| {
            backup
                .write_when(&exported, password, || Ok(()), || Ok(()))
                .unwrap()
        });
        let (restored, restore_ms) = measure(|| PortableBackup::read(&exported, password).unwrap());
        assert_eq!(restored.family.people.len(), PEOPLE);
        assert_eq!(restored.family.sources.len(), SCANS);
        drop(restored);

        let (share, share_ms) = measure(|| {
            PrivateShare::prepare(
                &backup.family,
                ShareMode::HideAll,
                ShareBranch::WholeTree,
                &Default::default(),
                today,
            )
            .unwrap()
        });
        let private = path.join(format!("private-{run}.ged"));
        let (_, share_write_ms) = measure(|| share.write(&private).unwrap());
        let shared = Incoming::read(&private).unwrap().family;
        assert_eq!(shared.people.len(), PEOPLE);
        assert!(shared.sources.is_empty());
        assert_eq!(shared.people[0].name, "Private person 1");

        results.push([
            reopen_ms,
            ged_write_ms,
            ged_read_ms,
            zip_ms,
            backup_ms,
            restore_ms,
            share_ms,
            share_write_ms,
        ]);
        println!("Sample {}/{} complete", run + 1, runs);
    }
    print_results(
        "file workflows",
        [
            "Open local tree (load and validate)",
            "Export GEDCOM",
            "Import GEDCOM",
            "Export GEDZIP",
            "Write encrypted portable backup",
            "Read encrypted portable backup",
            "Prepare anonymized share",
            "Write anonymized GEDCOM",
        ],
        &results,
    );
}

fn print_results<const N: usize>(suite: &str, names: [&str; N], results: &[[f64; N]]) {
    for (i, label) in names.into_iter().enumerate() {
        print_metric(suite, label, results.iter().map(|run| run[i]).collect());
    }
}

pub(crate) fn print_metric(suite: &str, label: &str, mut samples: Vec<f64>) {
    samples.sort_by(f64::total_cmp);
    let median = median(&samples);
    let min = samples[0];
    let max = samples[samples.len() - 1];
    let p95 = samples[(samples.len() * 95).div_ceil(100) - 1];
    println!(
        "{label:44} {median:>10.3} ms  (min {min:.3}, p95 {p95:.3}, max {max:.3}, n={})",
        samples.len()
    );

    if let Some(path) = std::env::var_os("GEYN_BENCH_JSONL") {
        static OUTPUT: Mutex<()> = Mutex::new(());
        let _guard = OUTPUT.lock().unwrap();
        let row = serde_json::json!({
            "suite": suite,
            "metric": label,
            "unit": "ms",
            "people": PEOPLE,
            "citations": PEOPLE,
            "scans": SCANS,
            "debug_assertions": cfg!(debug_assertions),
            "median": median,
            "p95": p95,
            "min": min,
            "max": max,
            "samples": samples,
        });
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        writeln!(file, "{row}").unwrap();
    }
}

fn median(sorted: &[f64]) -> f64 {
    let a = sorted[(sorted.len() - 1) / 2];
    let b = sorted[sorted.len() / 2];
    (a + b) / 2.
}

#[cfg(target_os = "windows")]
#[test]
#[ignore = "large-tree timing benchmark requiring a Windows desktop"]
fn windows_large_tree_canvas_navigation() {
    crate::windows_ui_tests::benchmark_canvas_navigation();
}
