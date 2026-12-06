use std::{
    cell::RefCell,
    collections::BTreeMap,
    future::{Future, poll_fn},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Entity, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, NavigationDirection, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent,
    WindowBounds, WindowHandle, WindowOptions, canvas, point, prelude::*, px, size,
};
use gpui_base::Root;

use crate::{
    Family, Gender, Geyn, RelativeKind, files::FileWorkflow, initialize_app, life::EventKind,
    profile::ProfileTab, storage,
};

thread_local! {
    static TARGETS: RefCell<BTreeMap<String, Bounds<Pixels>>> = const { RefCell::new(BTreeMap::new()) };
}

pub fn target(id: String) -> impl IntoElement {
    canvas(
        move |bounds, _, _| {
            TARGETS.with_borrow_mut(|targets| targets.insert(id, bounds));
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

struct Desktop {
    window: WindowHandle<Root>,
    app: Entity<Geyn>,
}

impl Desktop {
    fn open(width: f32, data_file: PathBuf, cx: &mut App) -> Self {
        let mut app = None;
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(width), px(740.)),
                    ))),
                    show: false,
                    focus: false,
                    ..WindowOptions::default()
                },
                |window, cx| {
                    let entity = cx.new(|cx| Geyn::with_data_file(Some(data_file), window, cx));
                    app = Some(entity.clone());
                    cx.new(|cx| Root::new(entity, window, cx))
                },
            )
            .unwrap();
        Self {
            window,
            app: app.unwrap(),
        }
    }

    fn draw(&self, cx: &mut App) {
        TARGETS.with_borrow_mut(BTreeMap::clear);
        cx.update_window(self.window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    #[track_caller]
    fn bounds(&self, id: &str) -> Bounds<Pixels> {
        let caller = std::panic::Location::caller();
        TARGETS.with_borrow(|targets| {
            *targets.get(id).unwrap_or_else(|| {
                panic!(
                    "Could not find {id} at {caller}. Visible controls: {:?}",
                    targets.keys().collect::<Vec<_>>()
                )
            })
        })
    }

    #[track_caller]
    fn click(&self, id: &str, cx: &mut App) {
        self.draw(cx);
        self.click_at(self.bounds(id).center(), MouseButton::Left, cx);
    }

    fn assert_profile_timeline_layout(&self, cx: &mut App) {
        let viewport_center = cx
            .update_window(self.window.into(), |_, window, _| {
                window.viewport_size().width / 2.
            })
            .unwrap();
        let first = self.bounds("profile-tab-0");
        let last = self.bounds("profile-tab-3");
        let tab_center = (first.left() + last.right()) / 2.;
        assert!((tab_center - viewport_center).abs() <= px(1.));

        let date = self.bounds("timeline-date-0");
        let event = self.bounds("edit-timeline-event-0");
        let citation = self.bounds("view-event-evidence-0");
        assert!(date.right() < event.left());
        assert!(date.top() < event.bottom() && date.bottom() > event.top());
        assert!(event.bottom() <= citation.top());
    }

    fn click_at(&self, position: Point<Pixels>, button: MouseButton, cx: &mut App) {
        self.pointer(position, position, button, cx);
    }

    fn pointer(&self, start: Point<Pixels>, end: Point<Pixels>, button: MouseButton, cx: &mut App) {
        cx.update_window(self.window.into(), |_, window, cx| {
            let modifiers = Modifiers::none();
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: start,
                    pressed_button: None,
                    modifiers,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: start,
                    button,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            if start != end {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: end,
                        pressed_button: Some(button),
                        modifiers,
                    }),
                    cx,
                );
            }
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: end,
                    button,
                    modifiers,
                    click_count: 1,
                }),
                cx,
            );
        })
        .unwrap();
    }

    fn scroll(&self, position: Point<Pixels>, delta: i32, cx: &mut App) {
        self.draw(cx);
        cx.update_window(self.window.into(), |_, window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(delta as f32))),
                    ..ScrollEvent::default()
                }),
                cx,
            );
        })
        .unwrap();
    }

    fn key(&self, key: &'static str, cx: &mut App) {
        self.dispatch_key(Keystroke::parse(key).unwrap(), cx);
    }

    fn dispatch_key(&self, key: Keystroke, cx: &mut App) {
        self.draw(cx);
        cx.update_window(self.window.into(), |_, window, cx| {
            window.dispatch_keystroke(key, cx);
        })
        .unwrap();
    }

    fn type_ascii(&self, text: &str, cx: &mut App) {
        for character in text.chars() {
            self.dispatch_key(
                Keystroke {
                    key: if character == ' ' {
                        "space".into()
                    } else {
                        character.to_ascii_lowercase().to_string()
                    },
                    key_char: Some(character.to_string()),
                    modifiers: Modifiers::none(),
                },
                cx,
            );
        }
    }
}

fn hidden_tree() -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let data_file = directory.path().join("tree.json");
    let mut family = Family::sample();
    let scan = family.people[0].portrait.clone().unwrap();
    family.sources[0].documents.push(crate::life::GalleryPhoto {
        scan_id: String::new(),
        title: "Register scan".into(),
        image: scan,
        details: Default::default(),
    });
    family.people[1].citations.push(crate::model::Citation {
        source: 1,
        ..Default::default()
    });
    storage::save_json(&family, &data_file, false).unwrap();
    (directory, data_file)
}

fn in_hidden_window(verify: impl FnOnce(&Desktop, &mut App) + 'static) {
    let (_directory, data_file) = hidden_tree();
    in_hidden_window_with_tree(data_file, verify);
}

fn in_hidden_window_with_tree(
    data_file: PathBuf,
    verify: impl FnOnce(&Desktop, &mut App) + 'static,
) {
    let result = Rc::new(RefCell::new(None));
    let outcome = Rc::clone(&result);
    gpui_platform::application().run(move |cx| {
        let run = catch_unwind(AssertUnwindSafe(|| {
            initialize_app(cx);
            let desktop = Desktop::open(1100., data_file, cx);
            verify(&desktop, cx);
        }));
        *outcome.borrow_mut() = Some(run);
        cx.quit();
    });
    if let Err(panic) = result
        .borrow_mut()
        .take()
        .expect("The Windows event loop did not run")
    {
        resume_unwind(panic);
    }
}

fn in_hidden_window_async<F>(
    prepare: impl FnOnce(&Desktop, &mut App) + 'static,
    verify: impl FnOnce(Desktop, gpui::AsyncApp) -> F + 'static,
) where
    F: Future<Output = ()> + 'static,
{
    let (_directory, data_file) = hidden_tree();
    let result = Rc::new(RefCell::new(None));
    let outcome = Rc::clone(&result);
    gpui_platform::application().run(move |cx| {
        let setup = catch_unwind(AssertUnwindSafe(|| {
            initialize_app(cx);
            let desktop = Desktop::open(1100., data_file, cx);
            prepare(&desktop, cx);
            desktop
        }));
        let desktop = match setup {
            Ok(desktop) => desktop,
            Err(error) => {
                *outcome.borrow_mut() = Some(Err(error));
                cx.quit();
                return;
            }
        };
        cx.spawn(async move |cx| {
            let mut verify = std::pin::pin!(verify(desktop, cx.clone()));
            let run = poll_fn(|context| {
                match catch_unwind(AssertUnwindSafe(|| verify.as_mut().poll(context))) {
                    Ok(poll) => poll.map(|()| Ok(())),
                    Err(error) => std::task::Poll::Ready(Err(error)),
                }
            })
            .await;
            *outcome.borrow_mut() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    if let Err(panic) = result
        .borrow_mut()
        .take()
        .expect("The Windows event loop did not run")
    {
        resume_unwind(panic);
    }
}

async fn wait_for_transfer(desktop: &Desktop, cx: &gpui::AsyncApp) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let active = cx.update(|cx| {
            matches!(
                desktop.app.read(cx).file_workflow,
                Some(FileWorkflow::Transfer { .. })
            )
        });
        if !active {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "The file transfer did not finish"
        );
        cx.background_executor()
            .timer(Duration::from_millis(10))
            .await;
    }
}

#[test]
#[ignore = "requires a Windows desktop session and working graphics driver"]
fn windows_family_review_approves_the_batch_as_one_edit() {
    use crate::family_review::{Correction, Field, Queue, ReviewCopy, Suggestion};

    in_hidden_window(|desktop, cx| {
        let before = desktop.app.read(cx).family().clone();
        desktop
            .window
            .update(cx, |_, window, cx| {
                desktop.app.update(cx, |app, cx| {
                    let path = app
                        .recovery_tree_path()
                        .unwrap()
                        .with_extension("family-review.json");
                    let mut queue = Queue::load(&path).unwrap();
                    let copy =
                        ReviewCopy::prepare("Family".into(), &before, &before, &queue.key).unwrap();
                    let entries = [
                        ("Corrected name", Field::Name),
                        ("New profile note", Field::ProfileNotes),
                    ]
                    .into_iter()
                    .map(|(value, field)| {
                        Suggestion::new(
                            copy.people[0].token.clone(),
                            Some(Correction {
                                field,
                                value: value.into(),
                            }),
                            String::new(),
                            None,
                        )
                        .unwrap()
                    })
                    .collect();
                    queue.import(entries).unwrap();
                    queue.save(&path).unwrap();
                    app.open_family_queue(window, cx);
                });
            })
            .unwrap();
        desktop.click("select-family-suggestion-0", cx);
        desktop.click("select-family-suggestion-1", cx);
        assert_eq!(desktop.app.read(cx).family(), &before);
        desktop.click("approve-family-suggestions", cx);
        assert_eq!(
            desktop.app.read(cx).family().people[0].name,
            "Corrected name"
        );
        assert_eq!(
            desktop.app.read(cx).family().people[0].notes,
            "New profile note"
        );
        desktop.click("close-file-dialog", cx);
        desktop.key("ctrl-z", cx);
        assert_eq!(desktop.app.read(cx).family(), &before);
    });
}

#[test]
#[ignore = "requires a Windows desktop session and working graphics driver"]
fn windows_marriage_scan_extraction_is_one_undoable_edit() {
    in_hidden_window(|desktop, cx| {
        let before = desktop.app.read(cx).family().clone();
        desktop
            .window
            .update(cx, |_, window, cx| {
                desktop
                    .app
                    .update(cx, |app, cx| app.open_source_library(window, cx));
            })
            .unwrap();
        desktop.click("source-document-0", cx);
        desktop.click("gallery-extract", cx);
        desktop.type_ascii("Arthur", cx);
        desktop.click("marriage-spouse-0-person-1", cx);
        desktop.type_ascii("Evelyn", cx);
        desktop.click("marriage-spouse-1-person-2", cx);
        desktop.type_ascii("1954", cx);
        desktop.click("marriage-review", cx);
        assert_eq!(desktop.app.read(cx).family(), &before);
        desktop.click("marriage-apply", cx);
        let saved = desktop.app.read(cx).family();
        let marriage = &saved.relationship_events[0];
        assert_eq!(marriage.participants, [1, 2]);
        assert_eq!(marriage.event.date, "1954");
        assert_eq!(
            saved.sources[0].citation_scan(&marriage.event.citations[0]),
            Some(0)
        );
        desktop.click("close-gallery", cx);
        desktop.click("close-source-library", cx);
        desktop.key("ctrl-z", cx);
        assert_eq!(desktop.app.read(cx).family(), &before);
    });
}

#[test]
#[ignore = "requires a Windows desktop session and working graphics driver"]
fn windows_historical_record_lead_can_cite_selected_facts() {
    in_hidden_window(|desktop, cx| {
        desktop.click("person-card-1", cx);
        desktop.click(&format!("profile-tab-{}", ProfileTab::Explore as usize), cx);
        desktop.click("historical-search", cx);
        desktop.click("show-record-lead-form", cx);
        desktop.type_ascii("https://example.org/records/123", cx);
        desktop.key("tab", cx);
        desktop.type_ascii("Volume 4 page 18", cx);
        desktop.click("save-historical-lead", cx);
        let family = desktop.app.read(cx).family();
        let person = family.get(1).unwrap();
        assert_eq!(person.profile.record_leads[0].locator, "Volume 4 page 18");
        assert_eq!(
            person.profile.record_leads[0].url,
            "https://example.org/records/123"
        );
        let source_count = family.sources.len();

        desktop.click("review-new-lead", cx);
        desktop.click("approve-record-citations", cx);
        assert_eq!(desktop.app.read(cx).family().sources.len(), source_count);
        desktop.click("record-review-fact-0", cx);
        desktop.click("approve-record-citations", cx);
        let app = desktop.app.read(cx);
        assert!(matches!(
            app.file_workflow,
            Some(FileWorkflow::HistoricalSearch(_))
        ));
        let family = app.family();
        let source = family.sources.last().unwrap();
        assert_eq!(family.sources.len(), source_count + 1);
        let citations: Vec<_> = family
            .all_citations()
            .filter(|citation| citation.source == source.id)
            .collect();
        assert_eq!(citations.len(), 1);
        assert_eq!(citations[0].scope, crate::model::CitationScope::Name);
        assert_eq!(citations[0].locator, "Volume 4 page 18");
    });
}

#[test]
#[ignore = "requires a Windows desktop session and working graphics driver"]
fn windows_place_map_opens_event_and_citations() {
    use crate::{
        life::EventKey,
        places::{Coordinates, HistoricalPlace, NameUsage, PlaceUse},
    };

    in_hidden_window(|desktop, cx| {
        desktop
            .window
            .update(cx, |_, window, cx| {
                desktop.app.update(cx, |app, cx| {
                    let family = app.family();
                    let wording = &family.get(1).unwrap().place;
                    let record = PlaceUse::Personal {
                        person: 0,
                        event: EventKey::Primary(EventKind::Birth),
                    };
                    let (family, _) = family
                        .with_historical_place(
                            None,
                            HistoricalPlace {
                                name: "York".into(),
                                region: "England".into(),
                                coordinates: Coordinates::parse("53.96", "-1.08").unwrap(),
                                ..Default::default()
                            },
                            Some((wording, NameUsage::default())),
                            &[record],
                        )
                        .unwrap();
                    app.store_family(family, "place map fixture").unwrap();
                    app.open_place_map(Some(1), window, cx);
                });
            })
            .unwrap();
        desktop.click("event-map-pin-0", cx);
        desktop.click("open-map-citations-0", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::EventEvidence(_))
        ));
        desktop.click("close-event-evidence", cx);
        desktop.click("open-map-event-0", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 1);
        desktop.click("submit-profile-action", cx);
        desktop.draw(cx);
        desktop.bounds("event-map-pin-0");
        assert_eq!(
            desktop.app.read(cx).family().get(1).unwrap().place,
            "York, England"
        );
    });
}

#[test]
#[ignore = "requires a Windows desktop session and working graphics driver"]
fn windows_resolved_task_previews_a_shareable_research_report() {
    use crate::{
        research::{ResearchConclusion, ResearchStatus, ResearchTask},
        research_evidence::ResearchEvidence,
    };

    in_hidden_window(|desktop, cx| {
        desktop
            .window
            .update(cx, |_, window, cx| {
                desktop.app.update(cx, |app, cx| {
                    let mut family = app.family().clone();
                    family.people[0]
                        .save_research_task(ResearchTask {
                            question: "Which family is documented?".into(),
                            status: ResearchStatus::Resolved,
                            conclusion: Some(ResearchConclusion {
                                text: "The evidence identifies this profile.".into(),
                                evidence: vec![ResearchEvidence::Person(1)],
                            }),
                            ..Default::default()
                        })
                        .unwrap();
                    app.store_family(family, "research report fixture").unwrap();
                    app.open_research_queue(Some(1), window, cx);
                });
            })
            .unwrap();
        desktop.click("research-export-report", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::ResearchReport(_))
        ));
        desktop.click("research-report-detail-0", cx);
        let report = desktop.app.read(cx).prepare_research_report(cx).unwrap();
        assert!(report.details.names);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Research report.html");
        report.printable().write(&path).unwrap();
        let html = std::fs::read_to_string(path).unwrap();
        assert!(html.contains("Which family is documented?"));
        assert!(html.contains("The evidence identifies this profile."));
        assert!(html.contains("Arthur Whitaker"));
        desktop.click("research-report-cancel", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::Research(_))
        ));
    });
}

#[test]
#[ignore = "requires a Windows desktop session and working graphics driver"]
fn windows_canvas_and_profile_workflows() {
    fn start_import(desktop: &Desktop, cx: &mut App) -> (PathBuf, Family) {
        let preferences = tempfile::tempdir().unwrap();
        let preferences_tree = preferences.path().join("tree.json");
        let family = Family::sample();
        storage::save_local_json(&family, &preferences_tree, false).unwrap();
        let id = crate::library::Library::open(&preferences_tree)
            .unwrap()
            .add("Settings test tree".into(), &family)
            .unwrap();
        let configured = Desktop::open(1100., preferences_tree.clone(), cx);
        assert!(configured.app.read(cx).workspace == crate::Workspace::Named(id));
        configured.click("tree-picker", cx);
        configured.click("open-settings", cx);
        configured.click("settings-text-large", cx);
        configured.click("settings-motion-reduced", cx);
        assert!(cx.reduce_motion());
        configured.draw(cx);
        configured.bounds("settings-export-backup");
        configured.bounds("settings-restore-backup");
        configured.click("automatic-backup-settings", cx);
        assert!(matches!(
            configured.app.read(cx).file_workflow,
            Some(FileWorkflow::AutomaticBackup(_))
        ));
        configured.click("automatic-backup-daily", cx);
        configured.click("save-automatic-backup", cx);
        configured.draw(cx);
        configured.bounds("automatic-backup-error");
        configured.click("automatic-backup-enabled", cx);
        configured.click("save-automatic-backup", cx);
        assert!(matches!(
            configured.app.read(cx).file_workflow,
            Some(FileWorkflow::Settings { .. })
        ));
        configured.click("close-settings", cx);
        configured.click("person-card-1", cx);
        configured.click("profile-tab-1", cx);
        cx.update_window(configured.window.into(), |_, window, cx| {
            assert_eq!(window.rem_size(), px(18.));
            configured
                .app
                .update(cx, |app, _| app.remember_canvas(window));
            window.remove_window();
        })
        .unwrap();
        let restored = Desktop::open(1100., preferences_tree.clone(), cx);
        assert!(restored.app.read(cx).workspace == crate::Workspace::Named(id));
        assert_eq!(restored.app.read(cx).current_profile().unwrap().id, 1);
        assert!(restored.app.read(cx).profile_tab == ProfileTab::Gallery);
        restored.click("tree-picker", cx);
        restored.click("open-settings", cx);
        restored.click("settings-restore-view", cx);
        restored.click("close-settings", cx);
        cx.update_window(restored.window.into(), |_, window, _| {
            window.remove_window()
        })
        .unwrap();
        let no_view = Desktop::open(1100., preferences_tree.clone(), cx);
        assert!(no_view.app.read(cx).workspace == crate::Workspace::Named(id));
        assert!(no_view.app.read(cx).current_profile().is_none());
        no_view.click("tree-picker", cx);
        no_view.click("open-settings", cx);
        no_view.click("settings-reopen-tree", cx);
        no_view.click("settings-motion-system", cx);
        no_view.click("settings-text-standard", cx);
        no_view.click("close-settings", cx);
        cx.update_window(no_view.window.into(), |_, window, _| window.remove_window())
            .unwrap();
        let default_tree = Desktop::open(1100., preferences_tree, cx);
        assert!(default_tree.app.read(cx).workspace == crate::Workspace::Personal);
        assert!(default_tree.app.read(cx).current_profile().is_none());
        cx.update_window(default_tree.window.into(), |_, window, _| {
            window.remove_window()
        })
        .unwrap();

        let fresh = tempfile::tempdir().unwrap();
        let data_file = fresh.path().join("tree.json");
        let sample = Desktop::open(1100., data_file.clone(), cx);
        assert!(sample.app.read(cx).show_welcome);
        assert!(sample.app.read(cx).family().people.is_empty());
        assert!(sample.app.read(cx).sample.get().is_none());
        sample.draw(cx);
        sample.bounds("welcome-import");
        sample.click("welcome-create", cx);
        assert!(matches!(
            sample.app.read(cx).file_workflow,
            Some(FileWorkflow::Draft(_))
        ));
        sample.click("cancel-tree-draft", cx);
        assert!(sample.app.read(cx).show_welcome);
        assert!(!data_file.exists());
        assert!(!data_file.with_extension("sample.json").exists());
        sample.click("welcome-sample", cx);
        assert!(!sample.app.read(cx).show_welcome);
        assert!(matches!(
            sample.app.read(cx).workspace,
            crate::Workspace::Sample
        ));
        sample.click("add-person", cx);
        sample.type_ascii("Saved after restart", cx);
        sample.click("save-editor", cx);
        cx.update_window(sample.window.into(), |_, window, _| window.remove_window())
            .unwrap();
        let reopened = Desktop::open(1100., data_file.clone(), cx);
        assert!(matches!(
            reopened.app.read(cx).workspace,
            crate::Workspace::Sample
        ));
        assert!(
            reopened
                .app
                .read(cx)
                .family()
                .people
                .iter()
                .any(|person| person.name == "Saved after restart")
        );
        let stored = std::fs::read(data_file.with_extension("sample.json")).unwrap();
        assert!(crate::encryption::is_encrypted(&stored));
        cx.update_window(reopened.window.into(), |_, window, _| {
            window.remove_window()
        })
        .unwrap();
        desktop.click("tree-picker", cx);
        desktop.click("tree-export-encrypted", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::BackupPassword(_))
        ));
        desktop.type_ascii("test passphrase", cx);
        desktop.click("backup-confirmation", cx);
        desktop.type_ascii("another phrase", cx);
        desktop.click("submit-backup-password", cx);
        desktop.draw(cx);
        desktop.bounds("backup-password-error");
        desktop.click("cancel-backup-password", cx);
        assert!(desktop.app.read(cx).file_workflow.is_none());
        desktop.draw(cx);
        let viewport_bottom = cx
            .update_window(desktop.window.into(), |_, window, _| {
                window.viewport_size().height
            })
            .unwrap();
        assert_eq!(desktop.bounds("tree-frame").bottom(), viewport_bottom);
        assert!(
            desktop.bounds("card-vitals-1").bottom() <= desktop.bounds("person-card-1").bottom()
        );
        for (zoom, show_name) in [(0.30, false), (0.39, true)] {
            desktop.app.update(cx, |app, cx| {
                app.viewport.zoom = Some(zoom);
                cx.notify();
            });
            desktop.draw(cx);
            desktop.bounds("card-portrait-1");
            TARGETS.with_borrow(|targets| {
                assert_eq!(targets.contains_key("card-name-1"), show_name);
                assert!(!targets.contains_key("card-vitals-1"));
            });
        }
        desktop.click("fit", cx);
        let reduced_motion = cx.reduce_motion();
        cx.set_reduce_motion(false);
        desktop.click("person-card-1", cx);
        desktop.draw(cx);
        desktop.assert_profile_timeline_layout(cx);
        let wide_timeline = desktop.bounds("facts-timeline");
        let wide_sources = desktop.bounds("facts-sources");
        let wide_relationships = desktop.bounds("facts-relationships");
        assert!(wide_timeline.right() < wide_sources.left());
        assert!(wide_sources.right() < wide_relationships.left());
        assert_eq!(wide_sources.top(), wide_relationships.top());
        let actions_gap = desktop.bounds("page-add-relative").left()
            - desktop.bounds("manage-profile-relationships").right();
        assert!(actions_gap > px(0.) && actions_gap <= px(8.));
        desktop.click("page-add-relative", cx);
        assert!(matches!(
            desktop.app.read(cx).panel,
            Some(crate::Panel::AddRelative(1, _))
        ));
        desktop.draw(cx);
        desktop.bounds("quick-add-mother");
        desktop.bounds("quick-add-father");
        desktop.bounds("quick-add-daughter");
        TARGETS.with_borrow(|targets| {
            for id in [
                "quick-add-partner",
                "show-person-on-tree",
                "manage-card-relatives",
                "open-card-pedigree",
            ] {
                assert!(!targets.contains_key(id));
            }
        });
        desktop.click("quick-add-son", cx);
        let editor = desktop.app.read(cx).editor.as_ref().unwrap();
        let relative = editor.relative.unwrap();
        assert_eq!(relative.person, 1);
        assert_eq!(relative.kind, RelativeKind::Child);
        assert_eq!(editor.gender, Gender::Male);
        desktop.key("escape", cx);

        for tab in [
            ProfileTab::Gallery,
            ProfileTab::Timeline,
            ProfileTab::Explore,
            ProfileTab::Facts,
        ] {
            let id = format!("profile-tab-{}", tab as usize);
            desktop.click(&id, cx);
            desktop.draw(cx);
            let active_tab = desktop.bounds(&id);
            let underline = desktop.bounds("active-profile-tab-underline");
            let label = desktop.bounds(&format!("profile-tab-label-{}", tab as usize));
            TARGETS.with_borrow(|targets| {
                for id in ["add-alternate-name", "edit-biography"] {
                    assert_eq!(targets.contains_key(id), tab == ProfileTab::Timeline);
                }
            });
            assert!((underline.center().x - active_tab.center().x).abs() <= px(1.));
            assert!((label.left() - underline.left() - px(6.)).abs() <= px(1.));
            assert!((underline.right() - label.right() - px(6.)).abs() <= px(1.));
            assert_eq!(underline.bottom(), active_tab.bottom());
            assert_eq!(underline.size.height, px(2.));
            assert_eq!(
                desktop.bounds("profile-tab-content").top() - active_tab.bottom(),
                px(16.),
            );
        }

        desktop.key("right", cx);
        assert!(desktop.app.read(cx).profile_tab == ProfileTab::Gallery);
        desktop.key("end", cx);
        assert!(desktop.app.read(cx).profile_tab == ProfileTab::Explore);
        desktop.key("home", cx);
        assert!(desktop.app.read(cx).profile_tab == ProfileTab::Facts);
        desktop.click("partner-profile-2", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        desktop.draw(cx);
        desktop.bounds("profile-arrival-2");
        cx.set_reduce_motion(true);
        desktop.click("profile-back", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 1);
        desktop.draw(cx);
        TARGETS.with_borrow(|targets| assert!(!targets.contains_key("profile-arrival-1")));
        cx.set_reduce_motion(reduced_motion);
        desktop.key("alt-right", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        desktop.key("f1", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::Shortcuts)
        ));
        desktop.draw(cx);
        let guide = desktop.bounds("file-dialog").center();
        desktop.click_at(guide, MouseButton::Navigate(NavigationDirection::Back), cx);
        assert!(desktop.app.read(cx).file_workflow.is_none());
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        desktop.draw(cx);
        let profile_button = desktop.bounds("page-edit").center();
        desktop.click_at(
            profile_button,
            MouseButton::Navigate(NavigationDirection::Back),
            cx,
        );
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 1);

        let compact = Desktop::open(960., desktop.app.read(cx).data_file.clone().unwrap(), cx);
        compact.click("person-card-1", cx);
        compact.draw(cx);
        compact.assert_profile_timeline_layout(cx);
        let narrow_timeline = compact.bounds("facts-timeline");
        let narrow_sources = compact.bounds("facts-sources");
        let narrow_relationships = compact.bounds("facts-relationships");
        assert!(narrow_timeline.right() < narrow_sources.left());
        assert_eq!(narrow_sources.left(), narrow_relationships.left());
        assert!(narrow_sources.bottom() < narrow_relationships.top());
        assert!(narrow_sources.size.width > wide_sources.size.width);
        compact.click("add-profile-citation", cx);
        assert!(compact.app.read(cx).citation_editor.is_some());
        cx.update_window(compact.window.into(), |_, window, _| window.remove_window())
            .unwrap();

        let small_data = tempfile::tempdir().unwrap();
        let small_path = small_data.path().join("tree.json");
        storage::save_json(desktop.app.read(cx).family(), &small_path, false).unwrap();
        let small = Desktop::open(480., small_path.clone(), cx);
        small.key("ctrl-n", cx);
        small.draw(cx);
        let viewport = cx
            .update_window(small.window.into(), |_, window, _| window.viewport_size())
            .unwrap();
        let dialog = small.bounds("person-editor");
        let save = small.bounds("save-editor");
        assert!(dialog.left() >= px(16.) && dialog.right() <= viewport.width - px(16.));
        assert!(dialog.bottom() <= viewport.height - px(16.));
        assert!(save.right() < dialog.right() && save.bottom() < dialog.bottom());
        small.click("editor-birth-date", cx);
        small.type_ascii("1900", cx);
        small.draw(cx);
        small.bounds("editor-death-fields");
        TARGETS.with_borrow(|targets| assert!(!targets.contains_key("editor-deceased")));
        small.key("ctrl-a", cx);
        small.type_ascii("1990", cx);
        small.draw(cx);
        small.bounds("editor-deceased");
        TARGETS.with_borrow(|targets| assert!(!targets.contains_key("editor-death-fields")));
        small.click("editor-deceased", cx);
        small.draw(cx);
        small.bounds("editor-death-fields");
        small.click("editor-deceased", cx);
        small.draw(cx);
        TARGETS.with_borrow(|targets| assert!(!targets.contains_key("editor-death-fields")));
        small.key("alt-left", cx);
        assert!(small.app.read(cx).editor.is_none());
        small.key("ctrl-n", cx);
        small.type_ascii("Undated death", cx);
        small.click("editor-gender-Female", cx);
        small.click("editor-deceased", cx);
        small.click("save-editor", cx);
        let birth_unknown = Family::load(&small_path).unwrap();
        let person = birth_unknown
            .people
            .iter()
            .find(|person| person.name == "Undated death")
            .unwrap();
        assert!(person.profile.deceased && person.died.is_empty());
        assert_eq!(person.gender, Gender::Female);
        assert!(person.has_primary_event(EventKind::Death));
        let original = birth_unknown.get(1).unwrap();
        cx.update_window(small.window.into(), |_, window, cx| {
            small
                .app
                .update(cx, |app, cx| app.open_editor(Some(1), window, cx));
        })
        .unwrap();
        small.click("save-editor", cx);
        assert_eq!(Family::load(&small_path).unwrap().get(1), Some(original));
        cx.update_window(small.window.into(), |_, window, cx| {
            small
                .app
                .update(cx, |app, cx| app.open_profile(1, window, cx));
        })
        .unwrap();
        small.click("profile-tags", cx);
        small.type_ascii("solider", cx);
        small.click("profile-tag-option-Military service", cx);
        assert!(small.app.read(cx).profile_editor.is_some());
        assert_eq!(
            Family::load(&small_path)
                .unwrap()
                .get(1)
                .unwrap()
                .profile
                .tags,
            ["Military service"],
        );
        small.click("profile-tag-option-Military service", cx);
        small.click("profile-tag-search", cx);
        small.key("ctrl-a", cx);
        small.type_ascii("unmarried", cx);
        small.click("profile-tag-option-Never married", cx);
        small.click("profile-tag-search", cx);
        small.key("ctrl-a", cx);
        small.type_ascii("abortion", cx);
        small.draw(cx);
        small.bounds("profile-tag-option-Abortion");
        TARGETS.with_borrow(|targets| {
            assert!(!targets.contains_key("profile-tag-option-Miscarriage"));
        });
        small.click("profile-tag-option-Abortion", cx);
        small.click("profile-tag-search", cx);
        small.key("ctrl-a", cx);
        small.type_ascii("Parish index", cx);
        small.click("create-profile-tag", cx);
        small.click("cancel-profile-action", cx);
        assert!(small.app.read(cx).profile_editor.is_none());
        assert_eq!(
            Family::load(&small_path)
                .unwrap()
                .get(1)
                .unwrap()
                .profile
                .tags,
            ["Never married", "Abortion", "Parish index"],
        );
        cx.update_window(small.window.into(), |_, window, _| window.remove_window())
            .unwrap();

        desktop.click("view-event-evidence-0", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::EventEvidence(_))
        ));
        desktop.draw(cx);
        let edit_profile = desktop.bounds("page-edit").center();
        assert!(!desktop.bounds("file-dialog").contains(&edit_profile));
        desktop.key("ctrl-f", cx);
        assert!(desktop.app.read(cx).panel.is_none());
        let file_dialog = desktop.bounds("file-dialog");
        desktop.click_at(
            point(file_dialog.left() + px(24.), file_dialog.top() + px(24.)),
            MouseButton::Left,
            cx,
        );
        assert!(desktop.app.read(cx).file_workflow.is_some());
        desktop.click_at(edit_profile, MouseButton::Left, cx);
        assert!(desktop.app.read(cx).file_workflow.is_none());
        assert!(desktop.app.read(cx).editor.is_none());
        desktop.click("view-event-evidence-0", cx);
        desktop.click("event-evidence-scan-0", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::Gallery(_))
        ));
        desktop.click("close-gallery", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::EventEvidence(_))
        ));
        desktop.click("event-evidence-edit-0", cx);
        desktop.click_at(point(px(8.), px(8.)), MouseButton::Left, cx);
        assert!(desktop.app.read(cx).citation_editor.is_none());
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::EventEvidence(_))
        ));
        desktop.click("event-evidence-edit-0", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("Birth register, entry 1", cx);
        desktop.click("citation-record-url", cx);
        desktop.type_ascii("https://example.test/record/1", cx);
        desktop.click("save-citation", cx);
        let app = desktop.app.read(cx);
        assert!(app.citation_editor.is_none());
        assert!(matches!(
            app.file_workflow,
            Some(FileWorkflow::EventEvidence(_))
        ));
        assert_eq!(
            app.current_profile().unwrap().citations[0].locator,
            "Birth register, entry 1"
        );
        assert_eq!(
            app.current_profile().unwrap().citations[0].record_url,
            "https://example.test/record/1"
        );
        desktop.draw(cx);
        desktop.bounds("event-evidence-link-0");
        desktop.click("close-event-evidence", cx);
        desktop.draw(cx);
        desktop.bounds("open-cited-web-0");
        desktop.click("profile-back", cx);
        desktop.click("zoom-in", cx);
        desktop.key("right", cx);
        let pan = desktop.app.read(cx).viewport.pan;
        assert_ne!(pan, Point::default());
        desktop.draw(cx);
        let card = desktop.bounds("person-card-2");
        desktop.click("person-card-2", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        desktop.click("profile-back", cx);
        assert!(desktop.app.read(cx).current_profile().is_none());
        assert_eq!(desktop.app.read(cx).viewport.pan, pan);
        desktop.draw(cx);
        assert_eq!(desktop.bounds("person-card-2"), card);

        let zoom = desktop.app.read(cx).viewport.zoom;
        desktop.click("open-saved-views", cx);
        desktop.click("save-current-view", cx);
        desktop.type_ascii("Working tree view", cx);
        desktop.key("enter", cx);
        desktop.click("rename-saved-view-1", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("Whitaker overview", cx);
        desktop.click("commit-saved-view", cx);
        desktop.click("close-saved-views", cx);
        desktop.click("fit", cx);
        desktop.click("open-saved-views", cx);
        desktop.click("open-saved-view-1", cx);
        let app = desktop.app.read(cx);
        assert_eq!((app.viewport.pan, app.viewport.zoom), (pan, zoom));
        let catalog = crate::saved_views::load(app.data_file.as_ref().unwrap()).unwrap();
        assert_eq!(catalog.views[0].name, "Whitaker overview");
        desktop.draw(cx);
        assert_eq!(desktop.bounds("person-card-2"), card);

        desktop.click_at(card.center(), MouseButton::Right, cx);
        desktop.draw(cx);
        desktop.bounds("quick-add-mother");
        desktop.bounds("quick-add-father");
        desktop.bounds("quick-add-daughter");
        TARGETS.with_borrow(|targets| assert!(!targets.contains_key("quick-add-partner")));
        desktop.click("quick-add-son", cx);
        let link = desktop
            .app
            .read(cx)
            .editor
            .as_ref()
            .unwrap()
            .relative
            .unwrap();
        assert_eq!(link.kind, RelativeKind::Child);
        assert_eq!(link.person, 2);
        assert_eq!(
            desktop.app.read(cx).editor.as_ref().unwrap().gender,
            Gender::Male
        );
        desktop.click("editor-gender-Unknown", cx);
        assert_eq!(
            desktop.app.read(cx).editor.as_ref().unwrap().gender,
            Gender::Unknown
        );
        desktop.click_at(point(px(8.), px(8.)), MouseButton::Left, cx);
        assert!(desktop.app.read(cx).editor.is_none());

        desktop.click("person-card-2", cx);
        desktop.click("add-event", cx);
        desktop.type_ascii("Census", cx);
        desktop.click(&format!("event-type-{}", EventKind::Census as usize), cx);
        desktop.type_ascii("1911", cx);
        desktop.click("census-save", cx);
        desktop.click("add-event", cx);
        desktop.type_ascii("Census", cx);
        desktop.click(&format!("event-type-{}", EventKind::Census as usize), cx);
        desktop.type_ascii("1961", cx);
        desktop.click("census-place", cx);
        desktop.type_ascii("7 Garden Street", cx);
        desktop.click("census-search", cx);
        desktop.type_ascii("Arthur", cx);
        desktop.click("census-match-1", cx);
        desktop.click("census-search", cx);
        desktop.type_ascii("Daniel", cx);
        desktop.click("census-match-3", cx);
        desktop.click("census-source", cx);
        desktop.type_ascii("Whitaker household census 1961", cx);
        desktop.click("census-url", cx);
        desktop.type_ascii("https://example.test/1961/7", cx);
        let scan_folder = tempfile::tempdir().unwrap();
        let scan_path = scan_folder.path().join("Census sheet.png");
        image::RgbImage::from_pixel(120, 80, image::Rgb([53, 66, 75]))
            .save(&scan_path)
            .unwrap();
        let original = std::fs::read(&scan_path).unwrap();
        desktop
            .app
            .update(cx, |app, cx| app.attach_census_test_scan(&scan_path, cx));
        desktop.click("census-preview-scan", cx);
        desktop.click("census-zoom-scan", cx);
        desktop.click("census-preview-scan", cx);
        desktop.click("census-save", cx);
        let app = desktop.app.read(cx);
        let household = app
            .family()
            .relationship_events
            .iter()
            .find(|record| record.event.date == "1961")
            .unwrap();
        assert_eq!(household.participants, [1, 2, 3]);
        assert_eq!(household.event.citations.len(), 1);
        let citation = &household.event.citations[0];
        assert_eq!(citation.record_url, "https://example.test/1961/7");
        let source = app.family().source(citation.source).unwrap();
        assert_eq!(source.title, "Whitaker household census 1961");
        assert_eq!(
            source.documents[0].image.original(),
            Some(original.as_slice())
        );

        desktop.key("ctrl-f", cx);
        desktop.type_ascii("Daniel", cx);
        desktop.key("enter", cx);
        let app = desktop.app.read(cx);
        let daniel = app.current_profile().unwrap();
        assert_eq!(daniel.id, 3);
        let row = app
            .family()
            .profile_timeline(daniel)
            .iter()
            .position(|(_, event)| event.date == "1961")
            .unwrap();
        desktop.click(&format!("view-event-evidence-{row}"), cx);
        desktop.click("event-evidence-scan-0", cx);
        desktop.draw(cx);
        desktop.bounds("gallery-save-original");
        let exported = desktop
            .app
            .read(cx)
            .prepare_original_scan()
            .unwrap()
            .write(scan_folder.path().join("Saved original.png"))
            .unwrap();
        assert_eq!(std::fs::read(exported).unwrap(), original);
        desktop.click("close-gallery", cx);
        desktop.click("close-event-evidence", cx);
        desktop.click(&format!("edit-timeline-event-{row}"), cx);
        desktop.click("census-place", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("9 Garden Street", cx);
        desktop.click("census-save", cx);
        let has_census = |app: &Geyn, id: u64, place: &str| {
            app.family()
                .profile_timeline(app.family().get(id).unwrap())
                .iter()
                .any(|(_, event)| {
                    event.kind == EventKind::Census
                        && event.date == "1961"
                        && event.place == place
                        && event.citations.len() == 1
                })
        };
        assert!([1, 2, 3].into_iter().all(|id| has_census(
            desktop.app.read(cx),
            id,
            "9 Garden Street"
        )));
        assert!(!has_census(desktop.app.read(cx), 5, "9 Garden Street"));
        desktop.key("ctrl-z", cx);
        assert!([1, 2, 3].into_iter().all(|id| has_census(
            desktop.app.read(cx),
            id,
            "7 Garden Street"
        )));
        desktop.key("ctrl-z", cx);
        assert!(!has_census(desktop.app.read(cx), 3, "7 Garden Street"));
        assert!(
            !desktop
                .app
                .read(cx)
                .family()
                .sources
                .iter()
                .any(|source| source.title == "Whitaker household census 1961")
        );
        desktop.key("ctrl-y", cx);
        desktop.key("ctrl-y", cx);
        assert!(has_census(desktop.app.read(cx), 2, "9 Garden Street"));
        desktop.click("profile-back", cx);
        desktop.click("add-event", cx);
        desktop.type_ascii("naturalisation", cx);
        desktop.click(
            &format!("event-type-{}", EventKind::Naturalization as usize),
            cx,
        );
        desktop.type_ascii("1967", cx);
        desktop.click("submit-profile-action", cx);
        let has_naturalization = |app: &Geyn| {
            app.current_profile()
                .unwrap()
                .profile
                .events
                .iter()
                .any(|event| event.kind == EventKind::Naturalization && event.date == "1967")
        };
        assert!(has_naturalization(desktop.app.read(cx)));
        desktop.key("ctrl-z", cx);
        assert!(!has_naturalization(desktop.app.read(cx)));
        desktop.click("add-event", cx);
        desktop.click(&format!("event-type-{}", EventKind::Birth as usize), cx);
        desktop.type_ascii("1932", cx);
        desktop.click("submit-profile-action", cx);
        let profile = desktop.app.read(cx).current_profile().unwrap();
        assert_eq!(profile.born, "1931");
        let alternate = profile
            .profile
            .events
            .iter()
            .position(|event| {
                !event.primary && event.kind == EventKind::Birth && event.date == "1932"
            })
            .unwrap();
        desktop.click(&format!("compare-vital-record-{alternate}"), cx);
        desktop.key("escape", cx);
        desktop.click("tree-picker", cx);
        desktop.click("open-tree-review", cx);
        desktop.click("review-category-1", cx);
        desktop.key("ctrl-f", cx);
        desktop.type_ascii("Conflicting birth dates", cx);
        desktop.click("inspect-review-finding-0", cx);
        assert!(desktop.app.read(cx).profile_editor.is_some());
        desktop.click("keep-preferred-vital", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().born, "1931");
        assert!(desktop.app.read(cx).review_active());
        desktop.click("review-status-1", cx);
        desktop.click("dismiss-review-finding-0", cx);
        desktop.click("review-status-0", cx);
        desktop.click("inspect-review-finding-0", cx);
        desktop.click("submit-profile-action", cx);
        let profile = desktop.app.read(cx).current_profile().unwrap();
        assert_eq!(profile.born, "1932");
        assert!(profile.profile.events.iter().any(|event| {
            !event.primary && event.kind == EventKind::Birth && event.date == "1931"
        }));
        assert!(desktop.app.read(cx).review_active());
        desktop.draw(cx);
        assert!(!TARGETS.with_borrow(|targets| targets.contains_key("inspect-review-finding-0")));
        desktop.click("review-status-1", cx);
        desktop.draw(cx);
        assert!(TARGETS.with_borrow(|targets| targets.contains_key("inspect-review-finding-0")));
        desktop.click("review-status-0", cx);
        desktop.key("ctrl-f", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("Census recorded before birth", cx);
        desktop.click("inspect-review-finding-0", cx);
        assert!(desktop.app.read(cx).profile_editor.is_some());
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("1912", cx);
        desktop.click("submit-profile-action", cx);
        let census_date = |app: &Geyn| {
            app.family()
                .profile_timeline(app.current_profile().unwrap())
                .into_iter()
                .find(|(_, event)| event.kind == EventKind::Census)
                .unwrap()
                .1
                .date
        };
        assert_eq!(census_date(desktop.app.read(cx)), "1912");
        assert!(desktop.app.read(cx).review_active());
        desktop.key("ctrl-z", cx);
        assert_eq!(census_date(desktop.app.read(cx)), "1911");
        desktop.click("review-category-3", cx);
        desktop.key("ctrl-f", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("Claire Whitaker", cx);
        desktop.click("inspect-review-finding-0", cx);
        assert!(desktop.app.read(cx).citation_editor.is_some());
        desktop.key("escape", cx);
        assert!(desktop.app.read(cx).review_active());
        assert!(desktop.app.read(cx).citation_editor.is_none());
        desktop.click("back-from-review", cx);
        assert!(!desktop.app.read(cx).review_active());
        desktop.click("timeline-filter", cx);
        desktop.type_ascii("1911", cx);
        desktop.click("submit-profile-action", cx);
        let filter = desktop.app.read(cx).profile_filter.clone();
        assert!(filter.dates.contains("1911"));
        assert!(!filter.dates.contains("1900"));

        desktop.click(
            &format!("profile-tab-{}", ProfileTab::Timeline as usize),
            cx,
        );
        desktop.draw(cx);
        let add_name = desktop.bounds("add-alternate-name").center();
        if add_name.y >= viewport_bottom {
            desktop.scroll(point(add_name.x, px(495.)), -290, cx);
        }
        desktop.click("add-alternate-name", cx);
        desktop.type_ascii("Evelyn Ward", cx);
        desktop.click(
            &format!(
                "alternate-name-kind-{}",
                crate::names::NameKind::Maiden as usize
            ),
            cx,
        );
        desktop.click("submit-profile-action", cx);
        assert!(desktop.app.read(cx).profile_editor.is_none());
        desktop.draw(cx);
        let cite = desktop.bounds("cite-alternate-name-0").center();
        if cite.y >= viewport_bottom {
            desktop.scroll(point(cite.x, px(495.)), -290, cx);
        }
        desktop.click("cite-alternate-name-0", cx);
        assert!(desktop.app.read(cx).citation_editor.is_some());
        desktop.type_ascii("Marriage index", cx);
        desktop.click("save-citation", cx);
        let names = &desktop
            .app
            .read(cx)
            .current_profile()
            .unwrap()
            .profile
            .alternate_names;
        assert_eq!(names[0].name, "Evelyn Ward");
        assert_eq!(names[0].kind, crate::names::NameKind::Maiden);
        assert_eq!(names[0].citations.len(), 1);
        desktop.draw(cx);
        let edit_name = desktop.bounds("edit-alternate-name-0").center();
        if edit_name.y >= viewport_bottom - px(24.) {
            desktop.scroll(point(edit_name.x, px(495.)), -290, cx);
        }
        desktop.click("edit-alternate-name-0", cx);
        assert!(desktop.app.read(cx).profile_editor.is_some());
        desktop.click("use-display-name", cx);
        let promoted = desktop.app.read(cx).current_profile().unwrap();
        assert_eq!(promoted.name, "Evelyn Ward");
        assert_eq!(
            promoted.profile.preferred_name.kind,
            crate::names::NameKind::Maiden
        );
        assert_eq!(promoted.profile.alternate_names[0].name, "Evelyn Whitaker");
        assert!(
            promoted
                .citations
                .iter()
                .any(|citation| citation.scope == crate::model::CitationScope::Name)
        );
        desktop.click(&format!("profile-tab-{}", ProfileTab::Facts as usize), cx);
        desktop.key("ctrl-f", cx);
        desktop.type_ascii("Evelyn Whitaker", cx);
        desktop.key("enter", cx);
        assert_eq!(
            desktop.app.read(cx).current_profile().unwrap().name,
            "Evelyn Ward"
        );
        desktop.key("ctrl-z", cx);
        let restored = desktop.app.read(cx).current_profile().unwrap();
        assert_eq!(restored.name, "Evelyn Whitaker");
        assert_eq!(restored.profile.alternate_names[0].citations.len(), 1);
        desktop.key("ctrl-f", cx);
        desktop.type_ascii("Ward", cx);
        desktop.key("enter", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        desktop.key("ctrl-f", cx);
        desktop.type_ascii("Wrad 1932", cx);
        desktop.draw(cx);
        desktop.bounds("similar-search-results");
        desktop.key("enter", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        desktop.scroll(point(px(220.), px(475.)), 800, cx);

        desktop.click("open-cited-document-0", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::Gallery(_))
        ));
        desktop.click("gallery-evidence-toggle", cx);
        desktop.type_ascii("Arthur", cx);
        desktop.draw(cx);
        assert!(!TARGETS.with_borrow(|targets| targets.contains_key("gallery-edit-citation-1")));
        desktop.click("gallery-edit-citation-0", cx);
        assert!(desktop.app.read(cx).citation_editor.is_some());
        desktop.key("escape", cx);
        assert!(desktop.app.read(cx).citation_editor.is_none());
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::Gallery(_))
        ));
        desktop.click("gallery-evidence-toggle", cx);
        desktop.click("gallery-zoom", cx);
        let scan = desktop.app.read(cx).family().sources[0].documents[0]
            .image
            .clone();
        desktop.click("gallery-rotate-right", cx);
        assert_eq!(
            desktop.app.read(cx).family().sources[0].documents[0]
                .details
                .rotation,
            crate::photo::PhotoRotation::Right
        );
        desktop.click("gallery-edit", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("Register page", cx);
        desktop.click("gallery-save", cx);
        assert_eq!(
            desktop.app.read(cx).family().sources[0].documents[0].title,
            "Register page"
        );
        let rotated = &desktop.app.read(cx).family().sources[0].documents[0];
        assert_eq!(rotated.image, scan);
        assert_eq!(rotated.details.rotation, crate::photo::PhotoRotation::Right);
        let bytes = rotated.oriented_image().unwrap().jpeg();
        let output = tempfile::tempdir().unwrap();
        let export = desktop.app.read(cx).prepare_gallery_export().unwrap();
        assert_eq!(export.filename, "Scan - Register page.jpg");
        let path = output.path().join(&export.filename);
        assert_eq!(export.write(path.clone()).unwrap(), path);
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        desktop.draw(cx);
        desktop.bounds("gallery-copy-image");
        desktop.bounds("gallery-save-jpeg");
        desktop.click("gallery-rotate-left", cx);
        assert_eq!(
            desktop.app.read(cx).family().sources[0].documents[0]
                .details
                .rotation,
            crate::photo::PhotoRotation::Original
        );
        desktop.click("close-gallery", cx);
        assert!(desktop.app.read(cx).file_workflow.is_none());
        desktop.key("ctrl-z", cx);
        assert_eq!(
            desktop.app.read(cx).family().sources[0].documents[0]
                .details
                .rotation,
            crate::photo::PhotoRotation::Right
        );

        desktop.click("profile-source-library", cx);
        desktop.click("source-document-0", cx);
        desktop.click("close-gallery", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::SourceLibrary(_))
        ));
        desktop.click("source-library-new", cx);
        desktop.type_ascii("Census index", cx);
        desktop.click("source-library-save", cx);
        let census = desktop
            .app
            .read(cx)
            .family()
            .sources
            .iter()
            .find(|source| source.title == "Census index")
            .unwrap()
            .id;
        desktop.click("source-library-cite", cx);
        desktop.type_ascii("Ward", cx);
        desktop.click("source-cite-person-2", cx);
        desktop.click("source-citation-search", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("Daniel 1958", cx);
        desktop.click("source-cite-person-3", cx);
        desktop.click("source-citation-selected-people", cx);
        desktop.draw(cx);
        desktop.bounds("source-cite-person-2");
        desktop.bounds("source-cite-person-3");
        desktop.click("source-library-continue", cx);
        desktop.click("cancel-citation", cx);
        desktop.click("source-library-continue", cx);
        desktop.type_ascii("Page 12", cx);
        desktop.click("cite-scope", cx);
        desktop.click(
            &format!("scope-{}", crate::model::CitationScope::Residence as usize),
            cx,
        );
        desktop.click("save-citation", cx);
        let people_cited = |app: &Geyn| {
            app.family()
                .people
                .iter()
                .filter_map(|person| {
                    let citation = person
                        .citations
                        .iter()
                        .find(|citation| citation.source == census)?;
                    assert_eq!(citation.locator, "Page 12");
                    assert_eq!(citation.scope, crate::model::CitationScope::Residence);
                    Some(person.id)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(people_cited(desktop.app.read(cx)), [2, 3]);
        desktop.click("close-source-library", cx);
        desktop.key("ctrl-z", cx);
        assert!(people_cited(desktop.app.read(cx)).is_empty());
        desktop.key("ctrl-y", cx);
        assert_eq!(people_cited(desktop.app.read(cx)), [2, 3]);

        desktop.click(&format!("profile-tab-{}", ProfileTab::Gallery as usize), cx);
        desktop.click("gallery-profile-photo", cx);
        desktop.click("gallery-zoom", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::Gallery(_))
        ));
        desktop.click("close-gallery", cx);

        let photo = crate::life::GalleryPhoto {
            scan_id: String::new(),
            title: "Garden photograph".into(),
            image: desktop
                .app
                .read(cx)
                .family()
                .get(2)
                .unwrap()
                .portrait
                .clone()
                .unwrap(),
            details: crate::life::PhotoDetails {
                date: "1960".into(),
                place: "York, England".into(),
                caption: "Evelyn and Daniel".into(),
                rotation: crate::photo::PhotoRotation::Right,
            },
        };
        desktop.app.update(cx, |app, _| {
            app.update_profile(2, "Gallery transfer fixture", |person| {
                person.profile.photos.push(photo.clone());
                Ok(())
            })
            .unwrap();
        });
        for mode in ["copy", "move"] {
            desktop.click("gallery-photo-0", cx);
            desktop.click("gallery-transfer", cx);
            desktop.type_ascii("Daniel", cx);
            desktop.click("gallery-transfer-person-3", cx);
            desktop.click(&format!("gallery-transfer-{mode}"), cx);
            let family = desktop.app.read(cx).family();
            assert_eq!(
                family.get(3).unwrap().profile.photos,
                std::slice::from_ref(&photo)
            );
            assert_eq!(
                family.get(2).unwrap().profile.photos.len(),
                usize::from(mode == "copy")
            );
            desktop.click("close-gallery", cx);
            desktop.key("ctrl-z", cx);
            let family = desktop.app.read(cx).family();
            assert!(family.get(3).unwrap().profile.photos.is_empty());
            assert_eq!(
                family.get(2).unwrap().profile.photos,
                std::slice::from_ref(&photo)
            );
        }
        desktop.key("ctrl-z", cx);

        desktop.app.update(cx, |app, _| {
            app.update_profile(2, "Expand test biography", |person| {
                person.notes = "Biography entry.\n".repeat(45);
                Ok(())
            })
            .unwrap();
            app.update_profile(3, "Add test timeline records", |person| {
                person
                    .profile
                    .events
                    .extend((0..16).map(|_| crate::life::LifeEvent {
                        kind: EventKind::Custom,
                        title: "Test record".into(),
                        date: "1957".into(),
                        ..Default::default()
                    }));
                Ok(())
            })
            .unwrap();
        });
        desktop.click(
            &format!("profile-tab-{}", ProfileTab::Timeline as usize),
            cx,
        );
        let child_birth = format!("family-timeline-event-3-{}", EventKind::Birth as usize);
        let partner_death = format!("family-timeline-event-1-{}", EventKind::Death as usize);
        desktop.scroll(point(px(420.), px(495.)), 4_000, cx);
        if desktop.app.read(cx).profile_filter.is_active() {
            desktop.click("clear-timeline-filter", cx);
        }
        desktop.draw(cx);
        assert!(!TARGETS.with_borrow(|targets| targets.contains_key(&child_birth)));
        desktop.click("timeline-family", cx);
        desktop.draw(cx);
        assert!(TARGETS.with_borrow(|targets| targets.contains_key(&partner_death)));
        desktop.click("timeline-filter", cx);
        desktop.type_ascii("1958", cx);
        desktop.click("timeline-text-filter", cx);
        desktop.type_ascii("Daniel", cx);
        desktop.click("timeline-kind-1", cx);
        desktop.click("submit-profile-action", cx);
        let filter = desktop.app.read(cx).profile_filter.clone();
        assert_eq!(filter.kind, Some(EventKind::Birth));
        assert_eq!(filter.query, "Daniel");
        desktop.draw(cx);
        assert!(!TARGETS.with_borrow(|targets| targets.contains_key(&partner_death)));
        let timeline_scroll = |app: &Geyn| {
            app.profile_history.last().unwrap().scroll[ProfileTab::Timeline as usize].clone()
        };
        desktop.scroll(desktop.bounds(&child_birth).center(), -35, cx);
        desktop.draw(cx);
        let original_offset = timeline_scroll(desktop.app.read(cx)).offset().y;
        assert!(original_offset < px(0.));
        desktop.click(&child_birth, cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 3);
        assert!(desktop.app.read(cx).profile_tab == ProfileTab::Timeline);
        desktop.draw(cx);
        desktop.draw(cx);
        let target = desktop.bounds("jumped-timeline-record");
        let scroll = timeline_scroll(desktop.app.read(cx));
        assert!(scroll.offset().y < px(-300.));
        assert!(scroll.bounds().contains(&target.center()));
        desktop.click(&format!("profile-tab-{}", ProfileTab::Facts as usize), cx);
        desktop.click("sibling-profile-5", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 5);
        desktop.click("profile-back", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 3);
        desktop.click("profile-back", cx);
        let app = desktop.app.read(cx);
        assert_eq!(app.current_profile().unwrap().id, 2);
        assert!(app.profile_tab == ProfileTab::Timeline);
        assert!(app.profile_filter == filter);
        assert_eq!(timeline_scroll(app).offset().y, original_offset);
        desktop.draw(cx);
        let nav_position = desktop.bounds("profile-tab-0").center();
        desktop.click_at(
            nav_position,
            MouseButton::Navigate(NavigationDirection::Forward),
            cx,
        );
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 3);
        assert!(desktop.app.read(cx).profile_tab == ProfileTab::Facts);
        desktop.click("navigate-forward", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 5);
        desktop.click_at(
            nav_position,
            MouseButton::Navigate(NavigationDirection::Back),
            cx,
        );
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 3);
        desktop.key("alt-left", cx);
        let app = desktop.app.read(cx);
        assert_eq!(app.current_profile().unwrap().id, 2);
        assert!(app.profile_filter == filter);
        assert_eq!(timeline_scroll(app).offset().y, original_offset);

        desktop.click(&format!("profile-tab-{}", ProfileTab::Explore as usize), cx);
        desktop.click("profile-add-research", cx);
        desktop.type_ascii("Check parish register", cx);
        desktop.click("research-save", cx);
        assert_eq!(
            desktop
                .app
                .read(cx)
                .current_profile()
                .unwrap()
                .profile
                .research[0]
                .question,
            "Check parish register"
        );

        desktop.click("profile-export-branch", cx);
        let (payload, name) = desktop.app.read(cx).branch_export_payload().unwrap();
        assert!(name.ends_with("ancestors.gdz"));
        let FileWorkflow::BranchExport(_) = desktop.app.read(cx).file_workflow.as_ref().unwrap()
        else {
            panic!("Expected a branch export preview");
        };
        let crate::files::ExportPayload::Full(_, family) = payload else {
            panic!("Expected a full-evidence export");
        };
        assert_eq!(family.people.len(), 1);
        assert_eq!(family.people[0].id, 2);
        desktop.click("branch-export-partners", cx);
        let (payload, _) = desktop.app.read(cx).branch_export_payload().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let export = folder.path().join("evelyn-branch.gdz");
        payload.write(&export).unwrap();
        let family = crate::gedzip::read(&export).unwrap().family;
        assert_eq!(family.people.len(), 2);
        assert_eq!(family.partnerships.len(), 1);
        assert_eq!(family.sources[0].documents.len(), 1);
        desktop.click("branch-export-scope-2", cx);
        desktop.click("branch-export-format-2", cx);
        let (payload, name) = desktop.app.read(cx).branch_export_payload().unwrap();
        assert!(name.ends_with("descendants - Geyn backup.json"));
        let crate::files::ExportPayload::Full(crate::files::ExportKind::Backup, family) = payload
        else {
            panic!("Expected a branch backup");
        };
        assert!(family.get(8).is_some());
        assert_eq!(family.get(2).unwrap().profile.research.len(), 1);
        desktop.click("close-branch-export", cx);

        let tree_camera = {
            let viewport = &desktop.app.read(cx).viewport;
            (viewport.pan, viewport.zoom)
        };
        desktop.click("profile-kinship", cx);
        desktop.type_ascii("Noah", cx);
        desktop.click("kinship-person-7", cx);
        desktop.click("show-relationship-trace", cx);
        let app = desktop.app.read(cx);
        assert!(app.current_profile().is_none());
        let trace = app.relationship_trace.as_ref().unwrap();
        assert_eq!(
            trace
                .path
                .steps
                .iter()
                .map(|step| step.person)
                .collect::<Vec<_>>(),
            [2, 3, 7]
        );
        assert_eq!(app.graph_rows().into_iter().flatten().count(), 3);
        desktop.click("toggle-relationship-context", cx);
        let app = desktop.app.read(cx);
        assert_eq!(
            app.graph_rows().into_iter().flatten().count(),
            app.family().people.len()
        );
        desktop.click("toggle-relationship-context", cx);
        desktop.click("open-saved-views", cx);
        desktop.click("save-current-view", cx);
        desktop.type_ascii("Evelyn to Noah", cx);
        desktop.click("commit-saved-view", cx);
        desktop.click("close-saved-views", cx);
        desktop.click("toggle-relationship-context", cx);
        desktop.click("open-saved-views", cx);
        desktop.click("open-saved-view-2", cx);
        assert!(
            !desktop
                .app
                .read(cx)
                .relationship_trace
                .as_ref()
                .unwrap()
                .show_context
        );
        desktop.click("person-card-3", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 3);
        desktop.click("profile-back", cx);
        assert!(desktop.app.read(cx).relationship_trace.is_some());
        desktop.click("close-relationship-trace", cx);
        let app = desktop.app.read(cx);
        assert!(app.relationship_trace.is_none());
        assert_eq!(app.current_profile().unwrap().id, 2);
        assert!(app.profile_tab == ProfileTab::Explore);
        assert_eq!((app.viewport.pan, app.viewport.zoom), tree_camera);

        desktop.click("profile-pedigree", cx);
        assert!(desktop.app.read(cx).pedigree_active());
        desktop.draw(cx);
        desktop.click_at(
            desktop.bounds("pedigree-card-0").center(),
            MouseButton::Right,
            cx,
        );
        assert!(matches!(
            desktop.app.read(cx).panel,
            Some(crate::Panel::CardMenu(2, _))
        ));
        desktop.draw(cx);
        desktop.bounds("manage-card-relatives");
        desktop.key("escape", cx);
        assert!(desktop.app.read(cx).pedigree_active());
        desktop.click("pedigree-add-parent-1", cx);
        let relation = desktop
            .app
            .read(cx)
            .editor
            .as_ref()
            .unwrap()
            .relative
            .unwrap();
        assert_eq!(relation.kind, RelativeKind::Parent);
        assert_eq!(relation.person, 2);
        desktop.type_ascii("New Parent", cx);
        desktop.click("save-editor", cx);
        assert!(desktop.app.read(cx).pedigree_active());
        assert_eq!(
            desktop.app.read(cx).family().get(2).unwrap().parents.len(),
            1
        );
        desktop.key("ctrl-z", cx);
        assert!(desktop.app.read(cx).pedigree_active());
        assert!(
            desktop
                .app
                .read(cx)
                .family()
                .get(2)
                .unwrap()
                .parents
                .is_empty()
        );
        desktop.key("ctrl-shift-z", cx);
        assert_eq!(
            desktop.app.read(cx).family().get(2).unwrap().parents.len(),
            1
        );
        let parent = desktop.app.read(cx).family().get(2).unwrap().parents[0];
        desktop.draw(cx);
        desktop.click_at(
            desktop.bounds("pedigree-card-1").center(),
            MouseButton::Right,
            cx,
        );
        assert!(
            matches!(desktop.app.read(cx).panel, Some(crate::Panel::CardMenu(id, _)) if id == parent)
        );
        desktop.click("quick-add-daughter", cx);
        let editor = desktop.app.read(cx).editor.as_ref().unwrap();
        assert_eq!(editor.relative.unwrap().person, parent);
        assert_eq!(editor.gender, Gender::Female);
        desktop.key("escape", cx);
        assert!(desktop.app.read(cx).pedigree_active());
        desktop.click("pedigree-card-0", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        desktop.click("profile-back", cx);
        assert!(desktop.app.read(cx).pedigree_active());
        desktop.click("exit-pedigree", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        assert!(desktop.app.read(cx).profile_tab == ProfileTab::Explore);

        desktop.key("ctrl-f", cx);
        desktop.type_ascii("Noah", cx);
        let id = desktop
            .app
            .read(cx)
            .family()
            .people
            .iter()
            .find(|person| person.name.starts_with("Noah"))
            .unwrap()
            .id;
        desktop.click(&format!("locate-search-person-{id}"), cx);
        assert_eq!(desktop.app.read(cx).located_person, Some(id));
        assert!(desktop.app.read(cx).current_profile().is_none());

        desktop.draw(cx);
        if !TARGETS.with_borrow(|targets| targets.contains_key("tree-overview")) {
            desktop.click("toggle-tree-overview", cx);
            desktop.draw(cx);
        }
        let map_center = desktop.bounds("tree-overview").center();
        let zoom = desktop.app.read(cx).viewport.zoom;
        let pan = desktop.app.read(cx).viewport.pan;
        desktop.pointer(
            map_center,
            map_center + point(px(24.), px(8.)),
            MouseButton::Left,
            cx,
        );
        assert_ne!(desktop.app.read(cx).viewport.pan, pan);
        assert_eq!(desktop.app.read(cx).viewport.zoom, zoom);

        desktop.click("tree-picker", cx);
        desktop.click("open-recovery-history", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::Recovery(_))
        ));
        desktop.click("close-recovery-history", cx);
        assert!(desktop.app.read(cx).file_workflow.is_none());

        desktop.click("fit", cx);
        desktop.draw(cx);
        let canvas_card = desktop.bounds(&format!("person-card-{id}"));
        desktop.click_at(canvas_card.center(), MouseButton::Right, cx);
        desktop.click("open-card-pedigree", cx);
        assert!(desktop.app.read(cx).pedigree_active());
        desktop.click("pedigree-more", cx);
        desktop.click("exit-pedigree", cx);
        assert!(!desktop.app.read(cx).pedigree_active());
        desktop.draw(cx);
        assert_eq!(desktop.bounds(&format!("person-card-{id}")), canvas_card);

        desktop.click("tree-picker", cx);
        desktop.click("open-places", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::Places(_))
        ));
        desktop.type_ascii("York", cx);
        desktop.click("place-result-0", cx);
        desktop.click("choose-places-dates", cx);
        desktop.type_ascii("1928", cx);
        desktop.click("places-through-date", cx);
        desktop.type_ascii("1928", cx);
        desktop.click("apply-places-dates", cx);
        let Some(FileWorkflow::Places(places)) = &desktop.app.read(cx).file_workflow else {
            panic!("Places should remain open after applying dates");
        };
        assert_eq!(places.active_dates().fields(), ["1928", "1928"]);
        desktop.draw(cx);
        desktop.click("open-place-record-0", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 1);
        desktop.click("submit-profile-action", cx);
        let Some(FileWorkflow::Places(places)) = &desktop.app.read(cx).file_workflow else {
            panic!("Saving the event should return to Places");
        };
        assert_eq!(places.active_dates().fields(), ["1928", "1928"]);
        desktop.draw(cx);
        desktop.bounds("open-place-record-0");
        desktop.click("clear-places-dates", cx);
        desktop.click("rename-place", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("York, North Yorkshire, England", cx);
        desktop.key("ctrl-z", cx);
        assert_eq!(
            desktop.app.read(cx).family().get(1).unwrap().place,
            "York, England"
        );
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("York, North Yorkshire, England", cx);
        desktop.click("save-place-rename", cx);
        let family = desktop.app.read(cx).family();
        assert_eq!(
            family.get(1).unwrap().place,
            "York, North Yorkshire, England"
        );
        assert_eq!(
            family.get(2).unwrap().details.death_place,
            "York, North Yorkshire, England"
        );
        assert_eq!(family.get(4).unwrap().place, "Oxford, England");
        desktop.click("open-place-record-0", cx);
        let app = desktop.app.read(cx);
        assert_eq!(app.current_profile().unwrap().id, 1);
        assert!(app.profile_editor.is_some());
        desktop.key("escape", cx);
        assert!(matches!(
            desktop.app.read(cx).file_workflow,
            Some(FileWorkflow::Places(_))
        ));
        assert!(desktop.app.read(cx).current_profile().is_none());
        desktop.click("close-places", cx);
        assert!(desktop.app.read(cx).file_workflow.is_none());
        desktop.key("ctrl-z", cx);
        let app = desktop.app.read(cx);
        assert_eq!(app.family().get(1).unwrap().place, "York, England");
        let path = app.data_file.clone().unwrap();
        assert_eq!(
            Family::load(&path)
                .unwrap()
                .get(2)
                .unwrap()
                .details
                .death_place,
            "York, England"
        );
        desktop.click("tree-picker", cx);
        desktop.click("redo-tree-edit", cx);
        assert_eq!(
            desktop.app.read(cx).family().get(1).unwrap().place,
            "York, North Yorkshire, England",
        );
        desktop.key("ctrl-z", cx);
        desktop.key("ctrl-y", cx);
        assert_eq!(
            Family::load(&path).unwrap().get(1).unwrap().place,
            "York, North Yorkshire, England"
        );

        cx.update_window(desktop.window.into(), |_, _, cx| {
            desktop.app.update(cx, |app, cx| {
                let mut family = app.family().clone();
                family.people.extend([
                    crate::Person {
                        id: 101,
                        name: "Rosa Mendez".into(),
                        ..Default::default()
                    },
                    crate::Person {
                        id: 102,
                        name: "Javier Mendez".into(),
                        parents: vec![101],
                        ..Default::default()
                    },
                    crate::Person {
                        id: 103,
                        name: "Rosa Mendez".into(),
                        ..Default::default()
                    },
                ]);
                app.store_family(family, "fixture update").unwrap();
                cx.notify();
            });
        })
        .unwrap();
        desktop.click("zoom-in", cx);
        desktop.key("right", cx);
        let camera = {
            let view = &desktop.app.read(cx).viewport;
            (view.pan, view.zoom)
        };
        desktop.click("open-family-groups", cx);
        desktop.type_ascii("Javier", cx);
        desktop.click("show-family-group-102", cx);
        assert_eq!(desktop.app.read(cx).group_anchor, Some(102));
        let people: Vec<_> = desktop
            .app
            .read(cx)
            .graph_rows()
            .into_iter()
            .flatten()
            .map(|person| person.id)
            .collect();
        assert_eq!(people, [101, 102]);
        desktop.click("export-family-group", cx);
        let (payload, _) = desktop.app.read(cx).branch_export_payload().unwrap();
        let crate::files::ExportPayload::Full(_, family) = payload else {
            panic!("Expected a family group export");
        };
        assert_eq!(
            family
                .people
                .iter()
                .map(|person| person.id)
                .collect::<Vec<_>>(),
            [101, 102]
        );
        desktop.click("close-branch-export", cx);
        desktop.click("person-card-102", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 102);
        desktop.click("profile-back", cx);
        assert_eq!(desktop.app.read(cx).group_anchor, Some(102));
        desktop.click("open-family-groups", cx);
        desktop.type_ascii("Evelyn", cx);
        desktop.key("enter", cx);
        assert_eq!(desktop.app.read(cx).group_anchor, Some(2));
        desktop.click("whole-tree", cx);
        let app = desktop.app.read(cx);
        assert!(app.group_anchor.is_none());
        assert_eq!((app.viewport.pan, app.viewport.zoom), camera);

        desktop.click("fit", cx);
        desktop.draw(cx);
        desktop.click_at(
            desktop.bounds("person-card-2").center(),
            MouseButton::Right,
            cx,
        );
        desktop.click("card-lineage-1", cx);
        desktop.click("fewer-generations", cx);
        desktop.draw(cx);
        assert!(!TARGETS.with_borrow(|targets| targets.contains_key("person-card-1")));
        desktop.click("person-card-2", cx);
        desktop.click("profile-tree-actions", cx);
        desktop.click("show-person-on-tree", cx);
        assert!(desktop.app.read(cx).branch.is_some());
        assert_eq!(desktop.app.read(cx).located_person, Some(2));
        desktop.click("person-card-2", cx);
        desktop.draw(cx);
        desktop.click_at(
            desktop.bounds("partner-profile-1").center(),
            MouseButton::Right,
            cx,
        );
        desktop.click("show-person-on-tree", cx);
        let app = desktop.app.read(cx);
        assert!(app.current_profile().is_none());
        assert!(app.branch.is_none());
        assert_eq!(app.located_person, Some(1));
        desktop.draw(cx);
        let delta =
            desktop.bounds("person-card-1").center() - desktop.bounds("tree-frame").center();
        assert!(delta.x.abs() < px(3.) && delta.y.abs() < px(3.));

        desktop.click("fit", cx);
        desktop.draw(cx);
        desktop.click_at(
            desktop.bounds("person-card-3").center(),
            MouseButton::Right,
            cx,
        );
        desktop.draw(cx);
        TARGETS.with_borrow(|targets| {
            assert!(!targets.contains_key("quick-add-mother"));
            assert!(!targets.contains_key("quick-add-father"));
            assert!(targets.contains_key("quick-add-son"));
            assert!(targets.contains_key("quick-add-daughter"));
        });
        desktop.click("show-card-parents", cx);
        assert_eq!(desktop.app.read(cx).viewport.parent_focus, Some(3));
        desktop.draw(cx);
        desktop.bounds("locate-spotlight-parent-1");
        desktop.click("locate-spotlight-parent-2", cx);
        assert_eq!(desktop.app.read(cx).located_person, Some(2));
        assert_eq!(desktop.app.read(cx).viewport.parent_focus, Some(3));
        desktop.key("shift-left", cx);
        assert_eq!(desktop.app.read(cx).located_person, Some(1));
        desktop.key("shift-f10", cx);
        assert!(matches!(
            desktop.app.read(cx).panel,
            Some(crate::Panel::CardMenu(1, _))
        ));
        desktop.key("escape", cx);
        let pan = desktop.app.read(cx).viewport.pan;
        desktop.key("enter", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 1);
        desktop.click("profile-back", cx);
        assert_eq!(desktop.app.read(cx).viewport.pan, pan);
        assert_eq!(desktop.app.read(cx).located_person, Some(1));
        desktop.click("locate-spotlight-child", cx);
        assert_eq!(desktop.app.read(cx).located_person, Some(3));
        desktop.click("person-card-3", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 3);
        desktop.click("profile-back", cx);
        assert_eq!(desktop.app.read(cx).viewport.parent_focus, Some(3));
        desktop.key("escape", cx);
        assert!(desktop.app.read(cx).viewport.parent_focus.is_none());
        desktop.click("fit", cx);
        desktop.draw(cx);
        desktop.click_at(
            desktop.bounds("person-card-2").center(),
            MouseButton::Right,
            cx,
        );
        desktop.click("card-lineage-1", cx);
        desktop.click("fewer-generations", cx);
        desktop.click("export-visible-branch", cx);
        let (payload, name) = desktop.app.read(cx).branch_export_payload().unwrap();
        assert!(name.ends_with("visible branch.gdz"));
        let crate::files::ExportPayload::Full(_, family) = payload else {
            panic!("Expected a visible branch export");
        };
        assert_eq!(
            family
                .people
                .iter()
                .map(|person| person.id)
                .collect::<Vec<_>>(),
            [2, 3, 5]
        );
        desktop.click("close-branch-export", cx);
        desktop.click("tree-picker", cx);
        desktop.click("open-printable-reports", cx);
        let report = desktop.app.read(cx).prepare_report().unwrap();
        assert!(report.kind == crate::reports::ReportKind::DescendantRegister);
        let descendants = folder.path().join("Descendant register.html");
        report.write(&descendants).unwrap();
        let html = std::fs::read_to_string(&descendants).unwrap();
        assert!(html.contains("2 generations · 3 people"));
        assert!(html.contains("Evelyn"));
        assert!(!html.contains("Arthur"));
        desktop.click("report-depth-8", cx);
        desktop.click("toggle-report-private", cx);
        let descendants = folder.path().join("Private register.html");
        desktop
            .app
            .read(cx)
            .prepare_report()
            .unwrap()
            .write(&descendants)
            .unwrap();
        let html = std::fs::read_to_string(&descendants).unwrap();
        assert!(html.contains("Private copy"));
        assert!(!html.contains("Daniel"));
        desktop.click("report-kind-0", cx);
        assert!(desktop.app.read(cx).prepare_report().is_ok());
        desktop.click("cancel-report", cx);
        desktop.click("open-saved-views", cx);
        desktop.click("save-current-view", cx);
        desktop.type_ascii("Evelyn descendants", cx);
        desktop.click("commit-saved-view", cx);
        desktop.click("close-saved-views", cx);
        desktop.click("whole-tree", cx);
        desktop.click("open-saved-views", cx);
        desktop.click("open-saved-view-3", cx);
        let branch = desktop.app.read(cx).branch.as_ref().unwrap();
        assert_eq!(branch.lineage.root, 2);
        assert_eq!(branch.lineage.depth, 1);
        desktop.click("open-saved-views", cx);
        desktop.click("remove-saved-view-1", cx);
        desktop.click("commit-saved-view", cx);
        desktop.click("close-saved-views", cx);
        assert_eq!(crate::saved_views::load(&path).unwrap().views.len(), 2);
        desktop.click("whole-tree", cx);

        cx.update_window(desktop.window.into(), |_, window, cx| {
            desktop.app.update(cx, |app, cx| {
                let mut family = app.family().clone();
                for (id, place) in [(101, "Bristol"), (103, "York")] {
                    let person = family
                        .people
                        .iter_mut()
                        .find(|person| person.id == id)
                        .unwrap();
                    person.details.occupation = if id == 101 { "Tailor" } else { "Teacher" }.into();
                    person.born = "1900".into();
                    if id == 103 {
                        person.name = "Rosa Mendez Ward".into();
                        person
                            .profile
                            .alternate_names
                            .push(crate::names::AlternateName {
                                name: "Rosa Mendez".into(),
                                kind: crate::names::NameKind::Maiden,
                                ..Default::default()
                            });
                    }
                    person
                        .set_event(
                            crate::life::EventKey::Primary(EventKind::Burial),
                            Some(crate::life::LifeEvent {
                                kind: EventKind::Burial,
                                date: "1975".into(),
                                place: place.into(),
                                ..Default::default()
                            }),
                        )
                        .unwrap();
                    person.citations.push(crate::model::Citation {
                        source: 1,
                        scope: crate::model::CitationScope::Burial,
                        locator: format!("{place} register"),
                        transcription: format!("Burial recorded in {place}"),
                        ..Default::default()
                    });
                }
                app.store_family(family, "fixture burial records").unwrap();
                app.open_tree_review(window, cx);
            });
        })
        .unwrap();
        desktop.click("review-category-2", cx);
        desktop.key("ctrl-f", cx);
        desktop.type_ascii("share the recorded name Rosa Mendez", cx);
        desktop.click("inspect-review-finding-0", cx);
        desktop.click("toggle-merge-evidence", cx);
        desktop.draw(cx);
        desktop.bounds("merge-evidence-Burial-101");
        desktop.bounds("merge-evidence-Burial-103");
        desktop.click("toggle-merge-evidence", cx);
        desktop.click("Burial-103", cx);
        desktop.click("merge-preferred-name-103", cx);
        desktop.click("Occupation-103", cx);
        desktop.click("review-merge", cx);
        desktop.click("review-merge", cx);
        assert!(desktop.app.read(cx).family().get(103).is_none());
        assert!(desktop.app.read(cx).review_active());
        let merged = desktop.app.read(cx).family().get(101).unwrap();
        assert_eq!(merged.name, "Rosa Mendez Ward");
        assert_eq!(merged.details.occupation, "Teacher");
        assert!(
            merged
                .profile
                .alternate_names
                .iter()
                .any(|name| name.name == "Rosa Mendez")
        );
        assert!(merged.profile.events.iter().any(|event| {
            !event.primary && event.kind == EventKind::Occupation && event.title == "Tailor"
        }));
        assert_eq!(merged.details.burial_place, "York");
        assert!(merged.citations.iter().any(|citation| citation.scope
            == crate::model::CitationScope::Burial
            && citation.locator == "York register"));
        assert!(merged.profile.events.iter().any(|event| {
            !event.primary
                && event.kind == EventKind::Burial
                && event.place == "Bristol"
                && event
                    .citations
                    .iter()
                    .any(|citation| citation.locator == "Bristol register")
        }));
        desktop.click("undo-merge-message", cx);
        assert!(desktop.app.read(cx).family().get(103).is_some());
        assert!(desktop.app.read(cx).review_active());
        desktop.key("ctrl-y", cx);
        assert!(desktop.app.read(cx).family().get(103).is_none());
        assert_eq!(
            desktop.app.read(cx).family().get(102).unwrap().parents,
            [101]
        );
        desktop.click("back-from-review", cx);

        let before_import = desktop.app.read(cx).family().clone();
        let adoption_path = path.with_file_name("adoption-claims.ged");
        std::fs::write(
            &adoption_path,
            concat!(
                "0 HEAD\n1 GEDC\n2 VERS 7.0\n0 @I1@ INDI\n1 NAME Parent /Example/\n",
                "0 @I2@ INDI\n1 NAME Child /Example/\n1 FAMC @F1@\n2 STAT DISPROVEN\n",
                "1 ADOP\n2 FAMC @F1@\n3 ADOP HUSB\n0 @F1@ FAM\n1 HUSB @I1@\n1 CHIL @I2@\n0 TRLR\n",
            ),
        )
        .unwrap();
        let adoption = crate::files::Incoming::read(&adoption_path).unwrap();
        cx.update_window(desktop.window.into(), |_, window, cx| {
            desktop.app.update(cx, |app, cx| {
                app.show_tree_draft(Some(adoption), window, cx)
            });
        })
        .unwrap();
        desktop.draw(cx);
        desktop.bounds("parent-import-notice-0");
        desktop.bounds("parent-import-notice-1");
        desktop.click("cancel-tree-draft", cx);
        assert_eq!(desktop.app.read(cx).family(), &before_import);

        let branch = Family {
            people: vec![
                crate::Person {
                    id: 1,
                    name: "Evelyn Whitaker".into(),
                    born: "1933".into(),
                    citations: vec![crate::model::Citation {
                        source: 1,
                        scope: crate::model::CitationScope::Birth,
                        locator: "Page 7".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                crate::Person {
                    id: 2,
                    name: "Helen Ward".into(),
                    parents: vec![1],
                    ..Default::default()
                },
                crate::Person {
                    id: 3,
                    name: "Daniel Whitaker".into(),
                    born: "1958".into(),
                    notes: "The branch file confirms his birthplace.".into(),
                    parents: vec![1],
                    ..Default::default()
                },
            ],
            sources: vec![crate::model::SourceRecord {
                id: 1,
                title: "Ward branch register".into(),
                documents: before_import.sources[0].documents.clone(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let branch_path = path.with_file_name("ward-branch.gdz");
        crate::gedzip::write(&branch, &branch_path).unwrap();
        let incoming = crate::files::Incoming::read(&branch_path).unwrap();
        cx.update_window(desktop.window.into(), |_, window, cx| {
            desktop.app.update(cx, |app, cx| {
                app.show_tree_draft(Some(incoming), window, cx)
            });
        })
        .unwrap();
        desktop.click("review-combine-import", cx);
        desktop.click("combine-mode-1", cx);
        (path, before_import)
    }

    fn preview_import(desktop: &Desktop, cx: &mut App) {
        desktop.click("combine-current-person-2", cx);
        desktop.click("combine-imported-person-1", cx);
        desktop.click("add-import-match", cx);
        desktop.click("toggle-import-suggestions", cx);
        desktop.click("add-suggested-import-match-0", cx);
        desktop.draw(cx);
        assert!(
            !TARGETS.with_borrow(|targets| targets.contains_key("add-suggested-import-match-0"))
        );
        desktop.click("toggle-import-suggestions", cx);
        desktop.click("remove-import-match-3", cx);
        desktop.click("toggle-import-suggestions", cx);
        desktop.click("add-suggested-import-match-0", cx);
        desktop.click("toggle-import-suggestions", cx);
        desktop.click("preview-combine-import", cx);
    }

    fn commit_import(desktop: &Desktop, before_import: &Family, cx: &mut App) {
        assert_eq!(desktop.app.read(cx).family(), before_import);
        desktop.click("commit-combine-import", cx);
    }

    fn verify_import(
        desktop: &Desktop,
        path: &std::path::Path,
        before_import: Family,
        cx: &mut App,
    ) {
        let family = Family::load(&path).unwrap();
        assert_eq!(family.people.len(), before_import.people.len() + 1);
        assert!(
            family
                .get(3)
                .unwrap()
                .notes
                .contains("The branch file confirms his birthplace.")
        );
        assert_eq!(
            family
                .people
                .iter()
                .find(|person| person.name == "Helen Ward")
                .unwrap()
                .parents,
            [2]
        );
        let source = family
            .sources
            .iter()
            .find(|source| source.title == "Ward branch register")
            .unwrap();
        assert_eq!(source.documents.len(), 1);
        assert_eq!(family.get(2).unwrap().born, "1932");
        assert!(family.get(2).unwrap().profile.events.iter().any(|event| {
            event.date == "1933"
                && event
                    .citations
                    .iter()
                    .any(|citation| citation.source == source.id && citation.locator == "Page 7")
        }));
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        desktop.key("ctrl-z", cx);
        let mut restored = before_import;
        restored.reserve_removed_person_ids(&family);
        assert_eq!(Family::load(&path).unwrap(), restored);
    }

    fn verify_remaining_profile_workflows(desktop: &Desktop, path: PathBuf, cx: &mut App) {
        cx.update_window(desktop.window.into(), |_, window, cx| {
            desktop
                .app
                .update(cx, |app, cx| app.open_profile(102, window, cx));
        })
        .unwrap();
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 102);
        desktop.click("page-edit", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("Unsaved draft", cx);
        desktop.click("review-person-removal", cx);
        assert!(
            desktop
                .app
                .read(cx)
                .editor
                .as_ref()
                .unwrap()
                .removal
                .is_some()
        );
        desktop.click("cancel-person-removal", cx);
        let editor = desktop.app.read(cx).editor.as_ref().unwrap();
        assert_eq!(editor.name.read(cx).value().as_ref(), "Unsaved draft");
        desktop.click("review-person-removal", cx);
        desktop.click("confirm-person-removal", cx);
        assert!(desktop.app.read(cx).family().get(102).is_none());
        assert!(Family::load(&path).unwrap().get(102).is_none());
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 2);
        desktop.key("ctrl-z", cx);
        assert_eq!(
            Family::load(&path).unwrap().get(102).unwrap().name,
            "Javier Mendez"
        );
        assert_eq!(
            desktop.app.read(cx).family().get(102).unwrap().parents,
            [101]
        );

        desktop.click("tree-picker", cx);
        desktop.click("open-tags", cx);
        desktop.click("tag-browser-new", cx);
        desktop.type_ascii("Census verified", cx);
        desktop.click("choose-tag-person-1", cx);
        desktop.click("choose-tag-person-2", cx);
        desktop.click("save-tag-change", cx);
        assert_eq!(
            desktop.app.read(cx).family().get(2).unwrap().profile.tags,
            ["Census verified"]
        );
        desktop.click("tag-browser-add", cx);
        desktop.type_ascii("Daniel 1958", cx);
        desktop.click("choose-tag-person-3", cx);
        desktop.click("save-tag-change", cx);
        desktop.click("tag-browser-rename", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("Evidence reviewed", cx);
        desktop.click("save-tag-change", cx);
        let family = Family::load(&path).unwrap();
        for id in [1, 2, 3] {
            assert_eq!(family.get(id).unwrap().profile.tags, ["Evidence reviewed"]);
        }
        desktop.click("close-tag-library", cx);
        desktop.click("profile-tag-chip-0", cx);
        desktop.click("open-tagged-person-3", cx);
        assert_eq!(desktop.app.read(cx).current_profile().unwrap().id, 3);
        desktop.click("profile-back", cx);
        desktop.click("profile-tag-chip-0", cx);
        desktop.click("tag-browser-remove", cx);
        desktop.click("save-tag-change", cx);
        desktop.click("close-tag-library", cx);
        assert!(
            Family::load(&path)
                .unwrap()
                .get(2)
                .unwrap()
                .profile
                .tags
                .is_empty()
        );
        desktop.key("ctrl-z", cx);
        assert_eq!(
            Family::load(&path).unwrap().get(3).unwrap().profile.tags,
            ["Evidence reviewed"]
        );

        desktop.click("profile-tag-chip-0", cx);
        desktop.click("tag-browser-new", cx);
        desktop.type_ascii("Queue priority", cx);
        desktop.click("choose-tag-person-3", cx);
        desktop.click("save-tag-change", cx);
        desktop.click("tag-result-0", cx);
        desktop.click("highlight-tag-on-canvas", cx);
        let app = desktop.app.read(cx);
        assert!(app.current_profile().is_none());
        assert_eq!(app.viewport.tag_cursor, Some(1));
        desktop.click("tag-highlight-next", cx);
        assert_eq!(desktop.app.read(cx).viewport.tag_cursor, Some(2));
        desktop.click("tag-highlight-previous", cx);
        assert_eq!(desktop.app.read(cx).viewport.tag_cursor, Some(1));
        desktop.click("open-tag-highlight", cx);
        desktop.click("choose-highlight-tag-1", cx);
        desktop.click("highlight-tag-rule-1", cx);
        desktop.click("apply-tag-highlight", cx);
        let app = desktop.app.read(cx);
        assert_eq!(app.viewport.tag_filter.keys.len(), 2);
        let matched: Vec<_> = app
            .family()
            .people
            .iter()
            .filter(|person| app.viewport.tag_filter.matches(person))
            .map(|person| person.id)
            .collect();
        assert_eq!(matched, [3]);
        desktop.click("tag-highlight-next", cx);
        assert_eq!(desktop.app.read(cx).viewport.tag_cursor, Some(3));
        desktop.click("open-saved-views", cx);
        desktop.click("save-current-view", cx);
        desktop.type_ascii("Evidence queue", cx);
        desktop.click("commit-saved-view", cx);
        desktop.click("close-saved-views", cx);
        desktop.click("clear-tag-highlight", cx);
        assert!(desktop.app.read(cx).viewport.tag_filter.is_empty());
        desktop.click("open-saved-views", cx);
        desktop.click("open-saved-view-4", cx);
        let app = desktop.app.read(cx);
        assert!(app.viewport.tag_filter.rule == crate::tags::TagMatch::All);
        assert_eq!(app.viewport.tag_filter.keys.len(), 2);
        assert_eq!(app.viewport.tag_cursor, Some(3));
        desktop.click("clear-tag-highlight", cx);

        desktop.app.update(cx, |app, _| {
            let mut family = app.family().clone();
            for (kind, date) in [(EventKind::Marriage, "1952"), (EventKind::Divorce, "1949")] {
                family = family
                    .with_relationship_event(
                        1,
                        None,
                        Some(2),
                        Some(crate::life::LifeEvent {
                            kind,
                            date: date.into(),
                            ..Default::default()
                        }),
                    )
                    .unwrap();
            }
            app.store_family(family, "Relationship review fixture")
                .unwrap();
            app.update_profile(2, "Invalid date review fixture", |person| {
                person.profile.events.push(crate::life::LifeEvent {
                    kind: EventKind::Residence,
                    date: "31 APR 1962".into(),
                    ..Default::default()
                });
                Ok(())
            })
            .unwrap();
        });
        desktop.click("tree-picker", cx);
        desktop.click("open-tree-review", cx);
        desktop.click("review-category-1", cx);
        desktop.key("ctrl-f", cx);
        desktop.type_ascii("Divorce recorded before marriage", cx);
        desktop.click("inspect-review-marriage-0", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("1953", cx);
        desktop.click("submit-profile-action", cx);
        assert!(desktop.app.read(cx).review_active());
        let has_date = |app: &Geyn, kind, date: &str| {
            app.family().relationship_events.iter().any(|record| {
                record.participants == [1, 2]
                    && record.event.kind == kind
                    && record.event.date == date
            })
        };
        assert!(has_date(desktop.app.read(cx), EventKind::Marriage, "1953"));
        assert!(has_date(desktop.app.read(cx), EventKind::Divorce, "1949"));
        desktop.click("inspect-review-finding-0", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("1956", cx);
        desktop.click("submit-profile-action", cx);
        assert!(desktop.app.read(cx).review_active());
        assert!(has_date(desktop.app.read(cx), EventKind::Divorce, "1956"));
        desktop.draw(cx);
        assert!(!TARGETS.with_borrow(|targets| targets.contains_key("inspect-review-finding-0")));
        desktop.key("ctrl-f", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("Invalid calendar date", cx);
        desktop.click("inspect-review-finding-0", cx);
        desktop.key("ctrl-a", cx);
        desktop.type_ascii("30 APR 1962", cx);
        desktop.click("submit-profile-action", cx);
        assert!(desktop.app.read(cx).review_active());
        assert!(
            desktop
                .app
                .read(cx)
                .family()
                .get(2)
                .unwrap()
                .profile
                .events
                .iter()
                .any(|event| { event.kind == EventKind::Residence && event.date == "30 APR 1962" })
        );
        desktop.draw(cx);
        assert!(!TARGETS.with_borrow(|targets| targets.contains_key("inspect-review-finding-0")));
        desktop.click("back-from-review", cx);

        let mut external = desktop.app.read(cx).family().clone();
        external.people[0].notes = "An edit from another window".into();
        storage::save_json(&external, &path, true).unwrap();
        desktop.key("ctrl-z", cx);
        let app = desktop.app.read(cx);
        assert!(app.family().get(102).is_some());
        assert!(matches!(
            app.file_workflow,
            Some(FileWorkflow::Message {
                heading: "Could not undo the tree edit",
                ..
            })
        ));
        assert!(
            app.edit_history
                .next_edit(crate::edit_history::Direction::Undo)
                .is_some()
        );
        assert_eq!(Family::load(&path).unwrap(), external);

        desktop.click("close-file-message", cx);
        desktop.click("open-saved-views", cx);
        desktop.click("open-saved-view-4", cx);
        desktop.key("right", cx);
        let prior = &desktop.app.read(cx).viewport;
        let full_camera = (prior.pan, prior.zoom);
        desktop.draw(cx);
        desktop.click_at(
            desktop.bounds("person-card-3").center(),
            MouseButton::Right,
            cx,
        );
        desktop.click("card-lineage-1", cx);
        desktop.click("zoom-in", cx);
        desktop.key("left", cx);
        let prior = desktop.app.read(cx);
        let branch = prior.branch.as_ref().unwrap().lineage;
        let camera = (prior.viewport.pan, prior.viewport.zoom);
        cx.update_window(desktop.window.into(), |_, window, cx| {
            desktop.app.update(cx, |app, cx| {
                app.switch_workspace(crate::Workspace::Sample, window, cx);
            });
        })
        .unwrap();
        assert!(matches!(
            desktop.app.read(cx).workspace,
            crate::Workspace::Sample
        ));
        assert!(desktop.app.read(cx).viewport.tag_filter.is_empty());
        let resume = crate::saved_views::load_last_canvas(&path)
            .unwrap()
            .unwrap();
        assert!(
            matches!(resume.snapshot.scope, crate::saved_views::ViewScope::Lineage(saved) if saved == branch)
        );
        cx.update_window(desktop.window.into(), |_, window, cx| {
            desktop.app.update(cx, |app, cx| {
                app.switch_workspace(crate::Workspace::Personal, window, cx);
            });
        })
        .unwrap();
        let resumed = desktop.app.read(cx);
        assert!(resumed.branch.as_ref().unwrap().lineage == branch);
        assert_eq!((resumed.viewport.pan, resumed.viewport.zoom), camera);
        assert_eq!(resumed.viewport.tag_cursor, Some(3));
        assert_eq!(resumed.viewport.tag_filter.keys.len(), 2);

        let reopened = cx
            .update_window(desktop.window.into(), |_, window, cx| {
                cx.new(|cx| Geyn::with_data_file(Some(path.clone()), window, cx))
            })
            .unwrap();
        let reopened = reopened.read(cx);
        assert!(reopened.branch.as_ref().unwrap().lineage == branch);
        assert_eq!((reopened.viewport.pan, reopened.viewport.zoom), camera);
        assert_eq!(reopened.viewport.tag_filter.keys.len(), 2);
        desktop.click("whole-tree", cx);
        let viewport = &desktop.app.read(cx).viewport;
        assert_eq!((viewport.pan, viewport.zoom), full_camera);
    }

    let prepared = Rc::new(RefCell::new(None));
    let setup_result = prepared.clone();
    in_hidden_window_async(
        move |desktop, cx| *setup_result.borrow_mut() = Some(start_import(desktop, cx)),
        async move |desktop, cx| {
            let (path, before_import) = prepared.borrow_mut().take().unwrap();
            wait_for_transfer(&desktop, &cx).await;
            cx.update(|cx| preview_import(&desktop, cx));
            wait_for_transfer(&desktop, &cx).await;
            cx.update(|cx| commit_import(&desktop, &before_import, cx));
            wait_for_transfer(&desktop, &cx).await;
            cx.update(|cx| verify_import(&desktop, &path, before_import, cx));
            cx.update(|cx| verify_remaining_profile_workflows(&desktop, path, cx));
        },
    );
}

#[test]
#[ignore = "requires a Windows desktop session and working graphics driver"]
fn windows_cancelled_transfer_returns_to_canvas_and_ignores_late_completion() {
    in_hidden_window_async(
        |_, _| {},
        async move |desktop, cx| {
            let (release, blocker) = std::sync::mpsc::channel();
            let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let worker_finished = finished.clone();
            let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let worker_started = started.clone();
            let job = cx.update(|cx| {
                desktop
                    .window
                    .update(cx, |_, window, cx| {
                        desktop.app.update(cx, |app, cx| {
                            app.run_transfer(
                                "Importing tree",
                                "Checking scan records…",
                                move |job| {
                                    worker_started
                                        .store(true, std::sync::atomic::Ordering::Release);
                                    blocker.recv_timeout(Duration::from_secs(10)).unwrap();
                                    assert!(job.check().is_err());
                                    worker_finished
                                        .store(true, std::sync::atomic::Ordering::Release);
                                    Ok(())
                                },
                                |app, _, window, cx| {
                                    app.file_message(
                                        "Unexpected completion",
                                        "The import was cancelled.".into(),
                                        window,
                                        cx,
                                    );
                                },
                                window,
                                cx,
                            );
                            let Some(FileWorkflow::Transfer { job, .. }) = &app.file_workflow
                            else {
                                panic!("Missing transfer dialog");
                            };
                            job.clone()
                        })
                    })
                    .unwrap()
            });
            let deadline = Instant::now() + Duration::from_secs(10);
            while !started.load(std::sync::atomic::Ordering::Acquire) {
                assert!(Instant::now() < deadline, "The import worker did not start");
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            cx.update(|cx| {
                desktop.click("cancel-tree-transfer", cx);
                assert!(desktop.app.read(cx).file_workflow.is_none());
                assert!(matches!(job.status(), crate::transfer::Status::Cancelled));
                desktop.key("ctrl-f", cx);
                assert!(matches!(
                    desktop.app.read(cx).panel,
                    Some(crate::Panel::Search)
                ));
            });
            release.send(()).unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while !finished.load(std::sync::atomic::Ordering::Acquire) {
                assert!(
                    Instant::now() < deadline,
                    "The cancelled worker did not exit"
                );
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            cx.background_executor()
                .timer(Duration::from_millis(20))
                .await;
            cx.update(|cx| {
                assert!(desktop.app.read(cx).file_workflow.is_none());
                assert!(matches!(
                    desktop.app.read(cx).panel,
                    Some(crate::Panel::Search)
                ));
            });
        },
    );
}

#[test]
#[ignore = "requires a Windows desktop session and working graphics driver"]
fn windows_welcome_saves_created_and_imported_trees() {
    in_hidden_window_async(
        |_, _| {},
        async move |desktop, cx| {
            let (path, fresh) = cx.update(|cx| {
                let path = desktop
                    .app
                    .read(cx)
                    .data_file
                    .as_ref()
                    .unwrap()
                    .with_file_name("welcome.json");
                let fresh = Desktop::open(1100., path.clone(), cx);
                fresh.click("welcome-create", cx);
                fresh.type_ascii("First family", cx);
                fresh.click("save-tree-draft", cx);
                (path, fresh)
            });
            wait_for_transfer(&fresh, &cx).await;
            let (incoming, import) = cx.update(|cx| {
                let app = fresh.app.read(cx);
                assert!(!app.show_welcome);
                assert_eq!(app.family_name(), "First family");
                assert!(app.family().people.is_empty());
                assert!(app.sample.get().is_none());
                let reopened = Desktop::open(1100., path.clone(), cx);
                assert!(!reopened.app.read(cx).show_welcome);
                assert_eq!(reopened.app.read(cx).family_name(), "First family");
                let source = desktop.app.read(cx).data_file.as_ref().unwrap();
                let incoming = crate::files::Incoming::read(source).unwrap();
                let import = Desktop::open(1100., path.with_file_name("welcome-import.json"), cx);
                assert!(import.app.read(cx).show_welcome);
                (incoming, import)
            });
            let expected_people = incoming.family.people.len();
            cx.update(|cx| {
                import
                    .window
                    .update(cx, |_, window, cx| {
                        import.app.update(cx, |app, cx| {
                            app.show_tree_draft(Some(incoming), window, cx);
                        });
                    })
                    .unwrap();
                import.draw(cx);
                assert!(
                    !TARGETS.with_borrow(|targets| targets.contains_key("review-combine-import"))
                );
                import.click("save-tree-draft", cx);
            });
            wait_for_transfer(&import, &cx).await;
            cx.update(|cx| {
                let app = import.app.read(cx);
                assert!(!app.show_welcome);
                assert!(matches!(app.workspace, crate::Workspace::Named(_)));
                assert_eq!(app.family().people.len(), expected_people);
                assert!(app.sample.get().is_none());
            });
        },
    );
}

#[test]
#[ignore = "requires a Windows desktop session and working graphics driver"]
fn windows_reviewed_import_commits_and_remains_undoable() {
    in_hidden_window_async(
        |_, _| {},
        async move |desktop, cx| {
            let path = cx.update(|cx| {
                let path = desktop.app.read(cx).data_file.clone().unwrap();
                let import_file = path.with_file_name("import.json");
                let incoming = Family {
                    people: vec![crate::model::Person {
                        id: 1,
                        name: "Synthetic Import".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                };
                storage::save_json(&incoming, &import_file, false).unwrap();
                let draft = crate::files::Incoming::read(&import_file).unwrap();
                desktop
                    .window
                    .update(cx, |_, window, cx| {
                        desktop.app.update(cx, |app, cx| {
                            app.show_tree_draft(Some(draft), window, cx);
                        });
                    })
                    .unwrap();
                desktop.click("review-combine-import", cx);
                desktop.click("preview-combine-import", cx);
                path
            });
            wait_for_transfer(&desktop, &cx).await;
            cx.update(|cx| desktop.click("commit-combine-import", cx));
            wait_for_transfer(&desktop, &cx).await;
            cx.update(|cx| {
                let contains_import = |family: &Family| {
                    family
                        .people
                        .iter()
                        .any(|person| person.name == "Synthetic Import")
                };
                assert!(contains_import(desktop.app.read(cx).family()));
                assert!(contains_import(&Family::load(&path).unwrap()));
                desktop.key("ctrl-z", cx);
                assert!(!contains_import(desktop.app.read(cx).family()));
                assert!(!contains_import(&Family::load(&path).unwrap()));
            });
        },
    );
}

pub(crate) fn benchmark_canvas_navigation() {
    use crate::large_tree_benchmark::{print_metric, synthetic_tree};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tree.json");
    let family = synthetic_tree();
    let people = family.people.len();
    storage::save_local_json(&family, &path, false).unwrap();
    drop(family);
    let start = Instant::now();
    in_hidden_window_with_tree(path, move |desktop, cx| {
        desktop.draw(cx);
        let open_ms = start.elapsed().as_secs_f64() * 1_000.;
        assert_eq!(desktop.app.read(cx).family().people.len(), people);
        print_metric(
            "Windows desktop",
            "Initialize large tree and draw first frame",
            vec![open_ms],
        );
        desktop
            .window
            .update(cx, |_, window, cx| {
                desktop
                    .app
                    .update(cx, |app, cx| app.show_person_on_tree(4000, window, cx));
            })
            .unwrap();
        desktop.draw(cx);
        let mut timings = Vec::new();
        for key in ["left", "right", "up", "down", "=", "-"]
            .into_iter()
            .cycle()
            .take(120)
        {
            let camera = |cx: &App| {
                let viewport = &desktop.app.read(cx).viewport;
                (viewport.pan, viewport.zoom)
            };
            let before = camera(cx);
            let input = Keystroke::parse(key).unwrap();
            let start = Instant::now();
            cx.update_window(desktop.window.into(), |_, window, cx| {
                window.dispatch_keystroke(input, cx);
            })
            .unwrap();
            desktop.draw(cx);
            timings.push(start.elapsed().as_secs_f64() * 1_000.);
            assert_ne!(before, camera(cx), "Canvas ignored {key}");
        }
        print_metric("Windows desktop", "Canvas input and frame draw", timings);
    });
}
