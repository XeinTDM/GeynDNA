use std::{
    env,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui::{App, AppContext, Entity, WindowHandle};
use gpui_base::Root;

use crate::{Family, Geyn, Library, Workspace, files::Incoming, storage};

const PEOPLE: usize = 12_000;
const QUERIES: [&str; 8] = [
    "Example 12000",
    "Example 11997",
    "Example 08345",
    "Example 07121",
    "Example 05323",
    "Example 02567",
    "Example 01821",
    "Example 00465",
];

fn path(key: &str) -> PathBuf {
    PathBuf::from(env::var_os(key).unwrap_or_else(|| panic!("Missing {key}")))
}

pub fn prepare_requested() -> bool {
    if env::var_os("GEYN_COMPARE_PREPARE").is_none() {
        return false;
    }
    let data = path("GEYN_DATA_FILE");
    let imported = Incoming::read_transfer(&path("GEYN_COMPARE_GEDCOM"), None).unwrap();
    assert_eq!(imported.family.people.len(), PEOPLE);
    storage::save_local_json(&Family::default(), &data, false).unwrap();
    let mut library = Library::open(&data).unwrap();
    assert_eq!(
        library
            .add_when("Shared fixture".into(), &imported.family, || Ok(()))
            .unwrap(),
        1
    );
    library.set_active(Workspace::Personal).unwrap();
    true
}

fn record(output: &Path, name: &str, ms: f64) {
    let mut file = OpenOptions::new()
        .append(true)
        .create(true)
        .open(output)
        .unwrap();
    writeln!(file, "{name},{ms:.6}").unwrap();
}

fn elapsed(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1_000.
}

pub fn start(window: WindowHandle<Root>, app: Entity<Geyn>, cx: &mut App) {
    let Some(output) = env::var_os("GEYN_COMPARE_OUTPUT").map(PathBuf::from) else {
        return;
    };
    let gedcom = path("GEYN_COMPARE_GEDCOM");
    cx.spawn(async move |cx| {
        let background = cx.background_executor().clone();
        cx.update_window(window.into(), |_, window, cx| {
            assert!(app.read(cx).family().people.is_empty());
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        record(&output, "startup_ready", 0.);
        background.timer(Duration::from_millis(200)).await;

        let start = Instant::now();
        cx.update_window(window.into(), |_, window, cx| {
            app.update(cx, |app, cx| {
                app.switch_workspace(Workspace::Named(1), window, cx)
            });
        })
        .unwrap();
        let load_ms = elapsed(start);
        cx.update(|cx| assert_eq!(app.read(cx).family().people.len(), PEOPLE));
        record(&output, "tree_load", load_ms);

        cx.update_window(window.into(), |_, window, cx| {
            app.update(cx, |app, cx| app.open_search(window, cx));
        })
        .unwrap();
        for (index, query) in std::iter::once("Example 00001").chain(QUERIES).enumerate() {
            let start = Instant::now();
            cx.update_window(window.into(), |_, window, cx| {
                app.update(cx, |app, cx| app.benchmark_search_input(query, window, cx));
            })
            .unwrap();
            let search_ms = elapsed(start);
            cx.update(|cx| {
                assert!(
                    app.read(cx)
                        .benchmark_search_first()
                        .unwrap()
                        .ends_with(query)
                )
            });
            if index != 0 {
                record(&output, "search", search_ms);
            }
        }

        let start = Instant::now();
        let incoming = background
            .spawn(async move { Incoming::read_transfer(&gedcom, None).unwrap() })
            .await;
        cx.update_window(window.into(), |_, window, cx| {
            app.update(cx, |app, cx| {
                app.show_tree_draft(Some(incoming), window, cx);
                app.commit_tree(window, cx);
            });
        })
        .unwrap();
        loop {
            let imported = cx.update(|cx| {
                let app = app.read(cx);
                if matches!(app.workspace, Workspace::Named(id) if id != 1) {
                    assert_eq!(app.family().people.len(), PEOPLE);
                    return true;
                }
                assert!(matches!(
                    app.file_workflow,
                    Some(crate::files::FileWorkflow::Transfer { .. })
                ));
                false
            });
            if imported {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(90));
            background.timer(Duration::from_millis(2)).await;
        }
        record(&output, "import", elapsed(start));
        cx.update(|cx| cx.quit());
    })
    .detach();
}
