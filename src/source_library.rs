use std::collections::BTreeSet;

use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    citations::SourceInputs,
    files::FileWorkflow,
    life::is_web_url,
    model::{PersonId, SourceRecord},
    person_search::search_key,
    photo::{append_images, read_scans},
    sources::SourceUsage,
    ui::*,
    views::person_row,
};

enum Mode {
    Browse,
    Edit {
        id: u64,
        fields: SourceInputs,
    },
    PickPeople {
        selected: BTreeSet<PersonId>,
        selected_only: bool,
    },
    Remove(u64),
    Combine {
        keep: u64,
        other: u64,
    },
}

pub struct SourceLibrary {
    query: Entity<InputState>,
    person_query: Entity<InputState>,
    selected: Option<u64>,
    mode: Mode,
    revision: u64,
    usage: SourceUsage,
    error: Option<String>,
}

fn search_input(
    label: &'static str,
    hint: &'static str,
    window: &mut Window,
    cx: &mut Context<Geyn>,
) -> Entity<InputState> {
    let input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(hint);
        input.set_accessibility(
            InputAccessibility::new(Some(Role::TextInput)).with_label(Some(label.into())),
        );
        input
    });
    cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
    .detach();
    input
}

impl Geyn {
    pub fn open_source_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_workflow.is_some() || self.current_load_error().is_some() {
            return;
        }
        let query = search_input("Search sources", "Search sources…", window, cx);
        let person_query = search_input(
            "Find people to cite",
            "Search names and places…",
            window,
            cx,
        );
        self.panel = None;
        query.read(cx).focus_handle(cx).focus(window, cx);
        self.file_workflow = Some(FileWorkflow::SourceLibrary(Box::new(SourceLibrary {
            query,
            person_query,
            selected: self.family().sources.first().map(|source| source.id),
            mode: Mode::Browse,
            revision: self.family_revision,
            usage: self.family().source_usage(),
            error: None,
        })));
        cx.notify();
    }

    pub fn refresh_source_library(&mut self) {
        let Some(FileWorkflow::SourceLibrary(library)) = &self.file_workflow else {
            return;
        };
        if library.revision == self.family_revision {
            return;
        }
        let usage = self.family().source_usage();
        let selection = library
            .selected
            .filter(|id| self.family().source(*id).is_some());
        if let Some(FileWorkflow::SourceLibrary(library)) = &mut self.file_workflow {
            library.usage = usage;
            library.revision = self.family_revision;
            library.selected = selection;
        }
    }

    fn add_source_documents(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.source_document_pending.is_some() || self.family().source(id).is_none() {
            return;
        }
        let workspace = self.workspace;
        self.source_document_pending = Some((workspace, id));
        if let Some(FileWorkflow::SourceLibrary(library)) = &mut self.file_workflow {
            library.error = None;
        }
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add scanned images to this source".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn(async move |entity, cx| {
            let (images, mut notice) = match selection.await {
                Ok(Ok(Some(paths))) => background.spawn(async move { read_scans(paths) }).await,
                Ok(Err(error)) => (Vec::new(), Some(error.to_string())),
                _ => (Vec::new(), None),
            };
            let _ = entity.update(cx, |app, cx| {
                app.source_document_pending = None;
                if app.workspace == workspace {
                    if !images.is_empty() {
                        let mut duplicates = 0;
                        let result = app
                            .family()
                            .with_source_documents(id, |documents| {
                                duplicates = append_images(documents, images);
                                Ok(())
                            })
                            .map_err(str::to_owned)
                            .and_then(|family| app.store_family(family, "source scan import"));
                        if let Err(error) = result {
                            notice = Some(error);
                        } else if duplicates > 0 {
                            let skipped = if duplicates == 1 {
                                "Skipped 1 image already attached.".to_owned()
                            } else {
                                format!("Skipped {duplicates} images already attached.")
                            };
                            notice = Some(notice.map_or(skipped.clone(), |message| {
                                format!("{message}\n{skipped}")
                            }));
                        }
                    }
                    if let Some(FileWorkflow::SourceLibrary(library)) = &mut app.file_workflow
                        && library.selected == Some(id)
                    {
                        library.error = notice;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn source_documents(&self, source: &SourceRecord, cx: &mut Context<Self>) -> Div {
        let id = source.id;
        let pending = self.source_document_pending == Some((self.workspace, id));
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(title("Documents", 14.))
                    .child(
                        button(
                            "source-library-add-document",
                            if pending {
                                "Opening scans…"
                            } else {
                                "Add scans"
                            },
                            Some(Icon::Plus),
                            false,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.add_source_documents(id, cx);
                        })),
                    ),
            )
            .children(source.documents.iter().enumerate().map(|(index, scan)| {
                button(
                    ("source-document", index),
                    scan.title.clone(),
                    Some(Icon::Document),
                    false,
                )
                .justify_start()
                .overflow_hidden()
                .aria_label(format!("Open scan {}", scan.title))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.open_source_document(id, index, window, cx)
                }))
            }))
    }

    fn set_library_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::SourceLibrary(library)) = &mut self.file_workflow {
            match &mode {
                Mode::Edit { fields, .. } => fields.focus_title(window, cx),
                Mode::PickPeople { .. } => library.person_query.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                }),
                _ => self.file_focus.focus(window, cx),
            }
            library.error = None;
            library.mode = mode;
            cx.notify();
        }
    }

    pub fn return_to_source_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_library_mode(Mode::Browse, window, cx);
    }

    fn edit_library_record(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let source = if id == 0 {
            SourceRecord::default()
        } else if let Some(source) = self.family().source(id) {
            source.clone()
        } else {
            return;
        };
        let fields = SourceInputs::new(&source, window, cx);
        self.set_library_mode(Mode::Edit { id, fields }, window, cx);
    }

    fn commit_library_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::SourceLibrary(library)) = &self.file_workflow else {
            return;
        };
        let candidate = match &library.mode {
            Mode::Edit { id, fields } => self
                .family()
                .with_source(fields.read(*id, cx))
                .map(|(family, id)| (family, Some(id))),
            Mode::Remove(id) => self
                .family()
                .without_unused_source(*id)
                .map(|family| (family, None)),
            Mode::Combine { keep, other } => self
                .family()
                .combine_identical_sources(*keep, *other)
                .map(|family| (family, Some(*keep))),
            _ => return,
        };
        let result = candidate
            .map_err(str::to_owned)
            .and_then(|(family, selection)| {
                self.store_family(family, "source library edit")?;
                Ok(selection)
            });
        if let Some(FileWorkflow::SourceLibrary(library)) = &mut self.file_workflow {
            match result {
                Ok(selection) => {
                    library.selected = selection;
                    self.set_library_mode(Mode::Browse, window, cx);
                }
                Err(error) => {
                    library.error = Some(error);
                    cx.notify();
                }
            }
        }
    }

    pub fn source_library(&self, library: &SourceLibrary, cx: &mut Context<Self>) -> Div {
        let content = match &library.mode {
            Mode::Browse => self.source_browser(library, cx),
            Mode::Edit { id, fields } => v_flex()
                .p_5()
                .gap_4()
                .child(title(
                    if *id == 0 {
                        "New source"
                    } else {
                        "Edit source"
                    },
                    17.,
                ))
                .child(fields.render())
                .child(self.source_library_actions("Save source", cx)),
            Mode::PickPeople {
                selected,
                selected_only,
            } => self.source_people_picker(library, selected, *selected_only, cx),
            Mode::Remove(_) => v_flex()
                .p_5()
                .gap_4()
                .child(title("Remove unused source?", 17.))
                .child(label(
                    "This source has no citations. Its details will be removed from this tree.",
                    13.,
                    SECONDARY,
                ))
                .child(self.source_library_actions("Remove source", cx)),
            Mode::Combine { .. } => v_flex()
                .p_5()
                .gap_4()
                .child(title("Combine identical sources?", 17.))
                .child(label(
                    "All citations on both records will be grouped under the selected source.",
                    13.,
                    SECONDARY,
                ))
                .child(self.source_library_actions("Combine sources", cx)),
        };
        v_flex()
            .min_h_0()
            .when_some(library.error.as_ref(), |body, error| {
                body.child(div().px_5().pt_3().child(label(error.clone(), 13., ACCENT)))
            })
            .child(
                div()
                    .id("source-library-content")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
    }

    fn source_library_actions(&self, submit: &'static str, cx: &mut Context<Self>) -> Div {
        h_flex()
            .gap_2()
            .justify_end()
            .child(
                button("source-library-cancel", "Cancel", None, false).on_click(
                    cx.listener(|app, _, window, cx| {
                        app.set_library_mode(Mode::Browse, window, cx)
                    }),
                ),
            )
            .child(
                button("source-library-save", submit, None, true).on_click(
                    cx.listener(|app, _, window, cx| app.commit_library_record(window, cx)),
                ),
            )
    }

    fn source_browser(&self, library: &SourceLibrary, cx: &mut Context<Self>) -> Div {
        let query = search_key(library.query.read(cx).value().as_ref());
        let mut sources: Vec<_> = self
            .family()
            .sources
            .iter()
            .filter(|source| {
                query.is_empty()
                    || [
                        &source.title,
                        &source.author,
                        &source.publication,
                        &source.url,
                    ]
                    .iter()
                    .any(|field| search_key(field).contains(&query))
            })
            .map(|source| (search_key(&source.title), source))
            .collect();
        sources.sort_by(|(left_key, left), (right_key, right)| {
            left_key.cmp(right_key).then(left.id.cmp(&right.id))
        });
        v_flex()
            .child(
                h_flex()
                    .items_start()
                    .child(
                        v_flex()
                            .w(px(272.))
                            .flex_shrink_0()
                            .p_4()
                            .gap_3()
                            .child(field(&library.query, Some(Icon::Search)))
                            .child(
                                v_flex()
                                    .id("source-library-records")
                                    .h(px(352.))
                                    .overflow_y_scroll()
                                    .gap_1()
                                    .when(sources.is_empty(), |list| {
                                        list.child(label(
                                            if query.is_empty() {
                                                "No sources yet"
                                            } else {
                                                "No matching sources"
                                            },
                                            13.,
                                            MUTED,
                                        ))
                                    })
                                    .children(sources.into_iter().map(|(_, source)| {
                                        let id = source.id;
                                        let count = library.usage.get(&id).map_or(0, Vec::len);
                                        let active = library.selected == Some(id);
                                        h_flex()
                                            .id(("source-library-record", id))
                                            .role(Role::Button)
                                            .tab_stop(true)
                                            .aria_label(format!(
                                                "{} · {} citations",
                                                source.title, count
                                            ))
                                            .px_2()
                                            .py_2()
                                            .gap_2()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(SURFACE)))
                                            .focus(|style| style.bg(rgb(SURFACE)))
                                            .when(active, |row| row.bg(rgb(TINT)))
                                            .child(
                                                title(source.title.clone(), 13.)
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate(),
                                            )
                                            .child(label(count.to_string(), 12., MUTED))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                if let Some(FileWorkflow::SourceLibrary(library)) =
                                                    &mut app.file_workflow
                                                {
                                                    library.selected = Some(id);
                                                    cx.notify();
                                                }
                                            }))
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .border_l_1()
                            .border_color(rgb(LINE))
                            .child(
                                if let Some(source) =
                                    library.selected.and_then(|id| self.family().source(id))
                                {
                                    self.source_record(source, library, cx)
                                } else {
                                    div().p_5().child(label(
                                        "Select a source to see its details and citations.",
                                        13.,
                                        MUTED,
                                    ))
                                },
                            ),
                    ),
            )
            .child(
                h_flex()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .justify_between()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        button("source-library-new", "New source", Some(Icon::Plus), true)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.edit_library_record(0, window, cx)
                            })),
                    )
                    .child(
                        button("close-source-library", "Close", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    ),
            )
    }

    fn source_record(
        &self,
        source: &SourceRecord,
        library: &SourceLibrary,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = source.id;
        let uses = library.usage.get(&id).map_or(&[][..], Vec::as_slice);
        let duplicate = self
            .family()
            .sources
            .iter()
            .find(|other| other.id != id && source.same_record_as(other))
            .map(|source| source.id);
        div().child(
            v_flex()
                .id("source-library-record-detail")
                .h(px(424.))
                .overflow_y_scroll()
                .p_4()
                .gap_3()
                .child(title(source.title.clone(), 19.))
                .children(
                    [&source.author, &source.publication]
                        .into_iter()
                        .filter(|value| !value.is_empty())
                        .map(|value| label(value.clone(), 13., SECONDARY)),
                )
                .when(!source.url.is_empty(), |record| {
                    if is_web_url(&source.url) {
                        let url = source.url.clone();
                        record.child(
                            button(
                                "source-library-open-link",
                                "Open web link",
                                Some(Icon::Arrow),
                                false,
                            )
                            .self_start()
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                    } else {
                        record.child(label(source.url.clone(), 13., SECONDARY))
                    }
                })
                .when(!source.text.is_empty(), |record| {
                    record.child(label(source.text.clone(), 13., SECONDARY))
                })
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            button(
                                "source-library-edit",
                                "Edit source",
                                Some(Icon::Edit),
                                false,
                            )
                            .on_click(cx.listener(
                                move |app, _, window, cx| app.edit_library_record(id, window, cx),
                            )),
                        )
                        .when(!self.family().people.is_empty(), |row| {
                            row.child(
                                button(
                                    "source-library-cite",
                                    "Cite source",
                                    Some(Icon::Plus),
                                    false,
                                )
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.set_library_mode(
                                            Mode::PickPeople {
                                                selected: BTreeSet::new(),
                                                selected_only: false,
                                            },
                                            window,
                                            cx,
                                        )
                                    },
                                )),
                            )
                        })
                        .when_some(duplicate, |row, other| {
                            row.child(
                                button("source-library-combine", "Combine duplicate", None, false)
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.set_library_mode(
                                            Mode::Combine { keep: id, other },
                                            window,
                                            cx,
                                        )
                                    })),
                            )
                        })
                        .when(uses.is_empty(), |row| {
                            row.child(
                                button("source-library-remove", "Remove", None, false).on_click(
                                    cx.listener(move |app, _, window, cx| {
                                        app.set_library_mode(Mode::Remove(id), window, cx)
                                    }),
                                ),
                            )
                        }),
                )
                .child(rule())
                .child(self.source_documents(source, cx))
                .child(rule())
                .child(title(format!("Citations · {}", uses.len()), 14.))
                .when(uses.is_empty(), |record| {
                    record.child(label("No citations yet", 13., MUTED))
                })
                .children(uses.iter().enumerate().map(|(row, usage)| {
                    let names = usage
                        .people
                        .iter()
                        .filter_map(|id| self.family().get(*id))
                        .map(|person| person.name.as_str())
                        .collect::<Vec<_>>()
                        .join(" & ");
                    let detail = [&usage.fact, &usage.locator]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let (target, index) = (usage.target, usage.index);
                    h_flex()
                        .id(("source-library-citation", row))
                        .role(Role::Button)
                        .tab_stop(true)
                        .aria_label(format!("Edit citation for {names} · {detail}"))
                        .gap_2()
                        .px_2()
                        .py_2()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(SURFACE)))
                        .focus(|style| style.bg(rgb(SURFACE)))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(title(names, 13.))
                                .child(label(detail, 12., SECONDARY)),
                        )
                        .child(icon(Icon::Edit, 14., MUTED))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.open_citation(target, Some(index), window, cx);
                        }))
                })),
        )
    }

    fn source_people_picker(
        &self,
        library: &SourceLibrary,
        selected: &BTreeSet<PersonId>,
        selected_only: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        const VISIBLE_RESULTS: usize = 80;
        let query = search_key(library.person_query.read(cx).value().as_ref());
        let words: Vec<_> = query.split_whitespace().collect();
        let mut people: Vec<_> = self
            .family()
            .people
            .iter()
            .filter(|person| !selected_only || selected.contains(&person.id))
            .map(|person| (search_key(&person.name), person))
            .filter(|(name, person)| {
                if selected_only || words.is_empty() {
                    return true;
                }
                let context = search_key(&format!(
                    "{} {} {} {} {} {}",
                    person.place,
                    person.details.residence,
                    person.details.death_place,
                    person.details.burial_place,
                    person.born,
                    person.died
                ));
                let aliases = person
                    .searchable_names()
                    .map(|(name, _)| search_key(name))
                    .collect::<Vec<_>>();
                words.iter().all(|word| {
                    name.contains(word)
                        || context.contains(word)
                        || aliases.iter().any(|name| name.contains(word))
                })
            })
            .collect();
        people.sort_by(|(left, a), (right, b)| left.cmp(right).then(a.id.cmp(&b.id)));
        let matches = people.len();
        let count = selected.len();
        v_flex()
            .p_5()
            .gap_3()
            .child(title("Who does this source document?", 17.))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button(
                            "source-citation-all-people",
                            "All people",
                            None,
                            !selected_only,
                        )
                        .on_click(
                            cx.listener(|app, _, _, cx| {
                                app.show_selected_citation_people(false, cx)
                            }),
                        ),
                    )
                    .child(
                        button(
                            "source-citation-selected-people",
                            format!("Selected ({count})"),
                            None,
                            selected_only,
                        )
                        .on_click(
                            cx.listener(|app, _, _, cx| {
                                app.show_selected_citation_people(true, cx)
                            }),
                        ),
                    ),
            )
            .when(!selected_only, |body| {
                let search = div()
                    .relative()
                    .child(field(&library.person_query, Some(Icon::Search)));
                #[cfg(all(test, target_os = "windows"))]
                let search = search.child(crate::windows_ui_tests::target(
                    "source-citation-search".into(),
                ));
                body.child(search)
            })
            .child(
                v_flex()
                    .id(if selected_only {
                        "selected-source-people"
                    } else {
                        "source-library-people"
                    })
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .when(people.is_empty(), |list| {
                        list.child(label(
                            if selected_only {
                                "No people selected"
                            } else {
                                "No matching people"
                            },
                            13.,
                            MUTED,
                        ))
                    })
                    .children(
                        people
                            .into_iter()
                            .take(if selected_only {
                                usize::MAX
                            } else {
                                VISIBLE_RESULTS
                            })
                            .map(|(_, person)| {
                                let id = person.id;
                                let active = selected.contains(&id);
                                let mut detail = person.lifespan();
                                if !person.place.is_empty() {
                                    detail.push_str(" · ");
                                    detail.push_str(&person.place);
                                }
                                let action = if active { "Deselect" } else { "Select" };
                                let row =
                                    person_row("source-library-person", person, active, false)
                                        .aria_label(format!("{action} {} · {detail}", person.name))
                                        .child(
                                            label(detail, 12., SECONDARY)
                                                .max_w(px(220.))
                                                .truncate(),
                                        )
                                        .child(icon(
                                            if active { Icon::Check } else { Icon::Plus },
                                            14.,
                                            if active { ACCENT } else { MUTED },
                                        ))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.toggle_citation_person(id, cx)
                                        }));
                                #[cfg(all(test, target_os = "windows"))]
                                let row = row.child(crate::windows_ui_tests::target(format!(
                                    "source-cite-person-{id}"
                                )));
                                row
                            }),
                    ),
            )
            .when(!selected_only && matches > VISIBLE_RESULTS, |body| {
                body.child(label(
                    format!(
                        "Showing {VISIBLE_RESULTS} of {matches} people. Search to narrow the list."
                    ),
                    12.,
                    SECONDARY,
                ))
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        button(
                            "source-library-picker-back",
                            "Back",
                            Some(Icon::Back),
                            false,
                        )
                        .on_click(
                            cx.listener(|app, _, window, cx| {
                                app.return_to_source_record(window, cx)
                            }),
                        ),
                    )
                    .when_some(library.selected.filter(|_| count != 0), |row, source| {
                        row.child(
                            button("source-library-continue", "Enter citation", None, true)
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    if let Some(FileWorkflow::SourceLibrary(library)) =
                                        &app.file_workflow
                                        && let Mode::PickPeople { selected, .. } = &library.mode
                                    {
                                        app.cite_source_for_people(
                                            selected.clone(),
                                            source,
                                            window,
                                            cx,
                                        );
                                    }
                                })),
                        )
                    }),
            )
    }

    fn show_selected_citation_people(&mut self, show: bool, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::SourceLibrary(library)) = &mut self.file_workflow
            && let Mode::PickPeople { selected_only, .. } = &mut library.mode
        {
            *selected_only = show;
            cx.notify();
        }
    }

    fn toggle_citation_person(&mut self, id: PersonId, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::SourceLibrary(library)) = &mut self.file_workflow
            && let Mode::PickPeople { selected, .. } = &mut library.mode
        {
            if !selected.remove(&id) {
                selected.insert(id);
            }
            cx.notify();
        }
    }
}
