use std::{collections::BTreeSet, path::Path};

use gpui::{prelude::*, *};
use gpui_base::{
    Textarea, h_flex,
    input::{InputAccessibility, InputEvent, InputState, TextareaState},
    v_flex,
};

use crate::{
    Geyn,
    census::{CensusEvidence, CensusRecord},
    files::FileWorkflow,
    life::{EventKey, EventKind, GalleryPhoto, LifeEvent},
    model::{Citation, PersonId, SourceRecord},
    person_search::search_key,
    photo::Portrait,
    ui::*,
    views::person_row,
};

pub struct CensusDraft {
    existing: Option<(PersonId, usize)>,
    date: Entity<InputState>,
    place: Entity<InputState>,
    notes: Entity<TextareaState>,
    source: Entity<InputState>,
    reference: Entity<InputState>,
    url: Entity<InputState>,
    transcription: Entity<TextareaState>,
    query: Entity<InputState>,
    people: BTreeSet<PersonId>,
    new_people: Vec<String>,
    scan: Option<GalleryPhoto>,
    allow_evidence: bool,
    preview: bool,
    full_size: bool,
    loading: bool,
    error: Option<String>,
}

fn census_field(id: &'static str, name: &'static str, input: &Entity<InputState>) -> Div {
    let control = field(input, None).relative();
    #[cfg(all(test, target_os = "windows"))]
    let control = control.child(crate::windows_ui_tests::target(id.into()));
    #[cfg(not(all(test, target_os = "windows")))]
    let _ = id;
    field_label(name, control)
}

fn load_scan(path: &Path) -> Result<GalleryPhoto, String> {
    Ok(GalleryPhoto {
        scan_id: String::new(),
        title: path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("Census scan")
            .to_owned(),
        image: Portrait::from_scan_file(path)?,
        details: Default::default(),
    })
}

impl Geyn {
    pub(crate) fn open_census_record(
        &mut self,
        person: PersonId,
        key: Option<EventKey>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some()
            || self.editor.is_some()
            || self.citation_editor.is_some()
            || self.relationship_editor.is_some()
            || self.merge_dialog.is_some()
            || self.current_load_error().is_some()
            || self.family().get(person).is_none()
        {
            return;
        }
        let (existing, event, people) = match key {
            Some(key @ EventKey::Relationship(index)) => {
                let Some(record) = self.family().shared_census(person, key) else {
                    return;
                };
                (
                    Some((person, index)),
                    record.event.clone(),
                    record.participants.iter().copied().collect(),
                )
            }
            None => (None, LifeEvent::default(), BTreeSet::from([person])),
            _ => return,
        };
        let scan = event
            .citations
            .iter()
            .filter_map(|citation| self.family().source(citation.source))
            .flat_map(|source| &source.documents)
            .next()
            .cloned();
        let allow_evidence = event.citations.is_empty();
        let mut input = |name, value: String| {
            cx.new(|cx| {
                let mut field = InputState::new(window, cx);
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::TextInput))
                        .with_label(Some(SharedString::from(name))),
                );
                field.set_value(value, window, cx);
                field
            })
        };
        let date = input("Census date", event.date);
        let place = input("Census place", event.place);
        let source = input("Source title", String::new());
        let reference = input("Page or household reference", String::new());
        let url = input("Record URL", String::new());
        let query = input("Find household member", String::new());
        let mut textarea = |name, value: String| {
            cx.new(|cx| {
                let mut field = TextareaState::new(window, cx).rows(2);
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::MultilineTextInput))
                        .with_label(Some(SharedString::from(name))),
                );
                field.set_value(value, window, cx);
                field
            })
        };
        let notes = textarea("Event notes", event.note);
        let transcription = textarea("Transcription", String::new());
        cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.profile_editor = None;
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Census(Box::new(CensusDraft {
            existing,
            date: date.clone(),
            place,
            notes,
            source,
            reference,
            url,
            transcription,
            query,
            people,
            new_people: Vec::new(),
            scan,
            allow_evidence,
            preview: false,
            full_size: false,
            loading: false,
            error: None,
        })));
        date.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn attach_census_scan(&mut self, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Census(draft)) = &mut self.file_workflow else {
            return;
        };
        if !draft.allow_evidence || draft.loading {
            return;
        }
        draft.loading = true;
        draft.error = None;
        let key = draft.date.clone();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose an original census scan (JPEG, PNG, or WebP)".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn(async move |entity, cx| {
            let scan = match selection.await {
                Ok(Ok(Some(mut paths))) => match paths.pop() {
                    Some(path) => background
                        .spawn(async move { load_scan(&path) })
                        .await
                        .map(Some),
                    None => Ok(None),
                },
                Ok(Err(error)) => Err(error.to_string()),
                _ => Ok(None),
            };
            let _ = entity.update(cx, |app, cx| {
                if let Some(FileWorkflow::Census(draft)) = &mut app.file_workflow
                    && draft.date == key
                {
                    draft.loading = false;
                    match scan {
                        Ok(Some(scan)) => draft.scan = Some(scan),
                        Err(error) => draft.error = Some(error),
                        Ok(None) => {}
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(all(test, target_os = "windows"))]
    pub(crate) fn attach_census_test_scan(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Census(draft)) = &mut self.file_workflow {
            draft.scan = Some(load_scan(path).unwrap());
            cx.notify();
        }
    }

    fn save_census(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Census(draft)) = &self.file_workflow else {
            return;
        };
        if draft.loading {
            return;
        }
        let read = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let date = read(&draft.date);
        let place = read(&draft.place);
        let title = read(&draft.source);
        let reference = read(&draft.reference);
        let url = read(&draft.url);
        let transcription = draft.transcription.read(cx).value().trim().to_owned();
        let evidence = (draft.allow_evidence
            && (draft.scan.is_some()
                || [&title, &reference, &url, &transcription]
                    .iter()
                    .any(|field| !field.is_empty())))
        .then(|| CensusEvidence {
            source: SourceRecord {
                title: if title.is_empty() {
                    ["Census", date.as_str(), place.as_str()]
                        .into_iter()
                        .filter(|field| !field.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ")
                } else {
                    title
                },
                documents: draft.scan.clone().into_iter().collect(),
                ..Default::default()
            },
            citation: Citation {
                locator: reference,
                record_url: url,
                transcription,
                ..Default::default()
            },
        });
        let event = LifeEvent {
            kind: EventKind::Census,
            title: draft
                .existing
                .and_then(|(_, index)| self.family().relationship_events.get(index))
                .map_or_else(String::new, |record| record.event.title.clone()),
            date,
            place,
            note: draft.notes.read(cx).value().trim().to_owned(),
            ..Default::default()
        };
        let result = self
            .family()
            .with_census_record(
                draft.existing,
                CensusRecord {
                    event,
                    people: draft.people.clone(),
                    new_people: draft.new_people.clone(),
                },
                evidence,
            )
            .map_err(str::to_owned)
            .and_then(|family| self.store_family(family, "household census"));
        match result {
            Ok(()) => self.dismiss_file(window, cx),
            Err(error) => {
                if let Some(FileWorkflow::Census(draft)) = &mut self.file_workflow {
                    draft.error = Some(error);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn census_view(&self, draft: &CensusDraft, cx: &mut Context<Self>) -> Div {
        let query_text = draft.query.read(cx).value().trim().to_owned();
        let query = search_key(&query_text);
        let mut matches: Vec<_> = self
            .family()
            .people
            .iter()
            .filter(|person| {
                !draft.people.contains(&person.id)
                    && (query.is_empty()
                        || std::iter::once(person.name.as_str())
                            .chain(person.searchable_names().map(|(name, _)| name))
                            .any(|name| search_key(name).contains(&query)))
            })
            .collect();
        matches.sort_by_cached_key(|person| (person.name.to_lowercase(), person.id));
        let preview = draft.scan.as_ref().filter(|_| draft.preview);
        let record_header = h_flex()
            .justify_between()
            .gap_2()
            .child(title(
                if preview.is_some() { "Scan" } else { "Record" },
                16.,
            ))
            .when(draft.scan.is_some(), |row| {
                row.child(
                    button(
                        "census-preview-scan",
                        if draft.preview {
                            "Back to record"
                        } else {
                            "Preview scan"
                        },
                        None,
                        false,
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(FileWorkflow::Census(draft)) = &mut app.file_workflow {
                            draft.preview = !draft.preview;
                        }
                        cx.notify();
                    })),
                )
            });
        let record = if let Some(scan) = preview {
            let (width, height) = scan.display_image().dimensions();
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .child(record_header)
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .child(label(scan.title.clone(), 13., SECONDARY))
                        .child(
                            button(
                                "census-zoom-scan",
                                if draft.full_size { "Fit" } else { "100%" },
                                None,
                                false,
                            )
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(FileWorkflow::Census(draft)) = &mut app.file_workflow {
                                    draft.full_size = !draft.full_size;
                                }
                                cx.notify();
                            })),
                        ),
                )
                .child(
                    div()
                        .id("census-scan-preview")
                        .w_full()
                        .h(px(400.))
                        .overflow_scroll()
                        .bg(rgb(BASE))
                        .child(
                            img(scan.display_image().image())
                                .object_fit(ObjectFit::Contain)
                                .when_else(
                                    draft.full_size,
                                    |image| image.w(px(width as f32)).h(px(height as f32)),
                                    |image| image.size_full(),
                                ),
                        ),
                )
        } else {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .child(record_header)
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            census_field("census-date", "Date", &draft.date)
                                .flex_1()
                                .min_w_0(),
                        )
                        .child(
                            census_field("census-place", "Place or address", &draft.place)
                                .flex_1()
                                .min_w_0(),
                        ),
                )
                .child(field_label("Event notes", Textarea::new(&draft.notes)))
                .when(draft.allow_evidence, |record| {
                    record
                        .child(rule())
                        .child(
                            h_flex()
                                .justify_between()
                                .gap_2()
                                .child(title("Evidence", 16.))
                                .child(
                                    button(
                                        "census-find-record",
                                        "Search archives",
                                        Some(Icon::Arrow),
                                        false,
                                    )
                                    .on_click(|_, _, cx| {
                                        cx.open_url("https://www.familysearch.org/en/Search")
                                    }),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    button(
                                        "census-attach-scan",
                                        if draft.loading {
                                            "Loading scan…"
                                        } else if draft.scan.is_some() {
                                            "Replace scan…"
                                        } else {
                                            "Attach original scan…"
                                        },
                                        Some(Icon::Document),
                                        false,
                                    )
                                    .on_click(
                                        cx.listener(|app, _, _, cx| app.attach_census_scan(cx)),
                                    ),
                                )
                                .when_some(draft.scan.as_ref(), |row, scan| {
                                    row.child(
                                        label(scan.title.clone(), 12., SECONDARY)
                                            .min_w_0()
                                            .truncate(),
                                    )
                                    .child(
                                        icon_button(
                                            "census-remove-scan",
                                            Icon::Close,
                                            "Remove attached scan",
                                        )
                                        .on_click(
                                            cx.listener(|app, _, _, cx| {
                                                if let Some(FileWorkflow::Census(draft)) =
                                                    &mut app.file_workflow
                                                    && !draft.loading
                                                {
                                                    draft.scan = None;
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                }),
                        )
                        .child(census_field("census-source", "Source title", &draft.source))
                        .child(census_field(
                            "census-reference",
                            "Page or household reference",
                            &draft.reference,
                        ))
                        .child(census_field("census-url", "Record URL", &draft.url))
                        .child(field_label(
                            "Transcription",
                            Textarea::new(&draft.transcription),
                        ))
                })
        };
        let household = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(title(
                format!(
                    "Household · {}",
                    draft.people.len() + draft.new_people.len()
                ),
                16.,
            ))
            .children(draft.people.iter().filter_map(|&id| {
                self.family().get(id).map(|person| {
                    let remove = icon_button(
                        ("census-unmatch", id),
                        Icon::Close,
                        format!("Remove {} from household", person.name),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(FileWorkflow::Census(draft)) = &mut app.file_workflow {
                            draft.people.remove(&id);
                        }
                        cx.notify();
                    }));
                    h_flex()
                        .gap_2()
                        .child(person_avatar(person, 24., false))
                        .child(
                            label(person.name.clone(), 13., TEXT)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .child(remove)
                })
            }))
            .children(draft.new_people.iter().enumerate().map(|(index, name)| {
                h_flex()
                    .gap_2()
                    .child(label(name.clone(), 13., TEXT).flex_1().min_w_0().truncate())
                    .child(label("New profile", 11., SECONDARY))
                    .child(
                        icon_button(
                            ("census-remove-new", index),
                            Icon::Close,
                            "Remove new profile",
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(FileWorkflow::Census(draft)) = &mut app.file_workflow
                                && index < draft.new_people.len()
                            {
                                draft.new_people.remove(index);
                            }
                            cx.notify();
                        })),
                    )
            }))
            .child(census_field(
                "census-search",
                "Match a household member",
                &draft.query,
            ))
            .child(
                v_flex()
                    .id("census-people")
                    .max_h(px(210.))
                    .overflow_y_scroll()
                    .gap_1()
                    .children(matches.into_iter().take(24).map(|person| {
                        let id = person.id;
                        let row = person_row("census-match", person, false, true)
                            .child(label(person.lifespan(), 11., MUTED))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if let Some(FileWorkflow::Census(draft)) = &mut app.file_workflow {
                                    draft.people.insert(id);
                                    draft
                                        .query
                                        .update(cx, |input, cx| input.set_value("", window, cx));
                                }
                                cx.notify();
                            }));
                        #[cfg(all(test, target_os = "windows"))]
                        let row = row
                            .relative()
                            .child(crate::windows_ui_tests::target(format!(
                                "census-match-{id}"
                            )));
                        row
                    })),
            )
            .when(!query.is_empty(), |row| {
                row.child(
                    button(
                        "census-new-person",
                        format!("Create profile for {query_text}"),
                        Some(Icon::Plus),
                        false,
                    )
                    .on_click(cx.listener(|app, _, window, cx| {
                        if let Some(FileWorkflow::Census(draft)) = &mut app.file_workflow {
                            let name = draft.query.read(cx).value().trim().to_owned();
                            if !name.is_empty() {
                                draft.new_people.push(name);
                            }
                            draft
                                .query
                                .update(cx, |input, cx| input.set_value("", window, cx));
                            cx.notify();
                        }
                    })),
                )
            });
        v_flex()
            .min_h_0()
            .child(
                div().id("census-body").min_h_0().overflow_y_scroll().child(
                    h_flex()
                        .items_start()
                        .gap_5()
                        .p_4()
                        .child(record)
                        .child(household),
                ),
            )
            .when_some(draft.error.as_ref(), |form, error| {
                form.child(label(error.clone(), 13., ACCENT).px_4())
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .p_4()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        button("census-cancel", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    )
                    .child(
                        button(
                            "census-save",
                            if draft.loading {
                                "Waiting for scan…"
                            } else {
                                "Save census"
                            },
                            None,
                            true,
                        )
                        .on_click(cx.listener(|app, _, window, cx| app.save_census(window, cx))),
                    ),
            )
    }
}
