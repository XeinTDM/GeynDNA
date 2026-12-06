use gpui::{prelude::*, *};
use gpui_base::{
    Textarea, h_flex,
    input::{InputAccessibility, InputState, TextareaState},
    v_flex,
};

use crate::{
    Geyn,
    files::FileWorkflow,
    historical_records::{
        Archive, ArchiveQuery, RecordLead, name_variants, split_name, suggested_years,
    },
    life::GalleryPhoto,
    model::{CitationScope, CitationTarget, Person, PersonId},
    photo::read_scans,
    ui::*,
};

pub struct HistoricalSearch {
    person: PersonId,
    archive: Archive,
    variant: usize,
    names: Vec<(String, String)>,
    given: Entity<InputState>,
    surname: Entity<InputState>,
    birth: Entity<InputState>,
    birthplace: Entity<InputState>,
    death: Entity<InputState>,
    death_place: Entity<InputState>,
    keywords: Entity<InputState>,
    record_years: Entity<InputState>,
    record_url: Entity<InputState>,
    locator: Entity<InputState>,
    saving_lead: bool,
    choosing_task: bool,
    task: Option<u64>,
    saved: Option<RecordLead>,
    error: Option<String>,
}

struct ReviewFact {
    target: CitationTarget,
    scope: CitationScope,
    title: String,
    details: String,
    approved: bool,
}

pub struct RecordReview {
    person: PersonId,
    lead: RecordLead,
    title: Entity<InputState>,
    transcription: Entity<TextareaState>,
    scan: Option<GalleryPhoto>,
    loading: bool,
    error: Option<String>,
    facts: Vec<ReviewFact>,
    revision: u64,
    previous: Option<FileWorkflow>,
}

fn record_input(
    label: &'static str,
    hint: &'static str,
    value: &str,
    window: &mut Window,
    cx: &mut Context<Geyn>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(hint);
        input.set_accessibility(
            InputAccessibility::new(Some(Role::TextInput)).with_label(Some(label.into())),
        );
        input.set_value(value, window, cx);
        input
    })
}

fn input_value(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_owned()
}

impl Geyn {
    pub fn profile_record_leads(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        let id = person.id;
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(title("Historical records", 17.).flex_1())
                    .child(
                        button(
                            "historical-search",
                            "Search historical records",
                            Some(Icon::Search),
                            false,
                        )
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                app.open_historical_search(id, window, cx);
                            },
                        )),
                    ),
            )
            .child(self.record_lead_rows(person.id, None, cx))
    }

    pub fn record_lead_rows(
        &self,
        person: PersonId,
        task: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Div {
        let leads = self
            .family()
            .get(person)
            .and_then(|person| person.record_leads(task))
            .unwrap_or_default();
        v_flex()
            .gap_2()
            .when(!leads.is_empty(), |body| {
                body.child(eyebrow("Record leads"))
            })
            .children(leads.iter().enumerate().map(|(index, lead)| {
                let url = lead.url.clone();
                h_flex()
                    .id(("record-lead", index))
                    .gap_2()
                    .p_2()
                    .rounded(px(7.))
                    .bg(rgb(BASE))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(title(lead.locator.clone(), 13.).truncate())
                            .child(label(lead.archive.label(), 12., SECONDARY)),
                    )
                    .child(
                        icon_button("record-lead-url", Icon::Arrow, "Open record website")
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .child(
                        button("review-record-lead", "Review lead", None, false).on_click(
                            cx.listener(move |app, _, window, cx| {
                                app.open_record_review(person, task, Some(index), window, cx);
                            }),
                        ),
                    )
            }))
    }

    fn open_historical_search(
        &mut self,
        id: PersonId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(person) = self
            .family()
            .get(id)
            .filter(|_| self.file_workflow.is_none())
        else {
            return;
        };
        let names = name_variants(person);
        let (given, surname) = split_name(&person.name);
        let mut input = |label, hint, value: &str| record_input(label, hint, value, window, cx);
        let search = HistoricalSearch {
            person: id,
            archive: Archive::default(),
            variant: 0,
            given: input("Given names", "First and middle names", given),
            surname: input("Surname", "Family name", surname),
            birth: input(
                "Birth years",
                "Year or range",
                &suggested_years(&person.born),
            ),
            birthplace: input("Birthplace", "Town, region, or country", &person.place),
            death: input(
                "Death years",
                "Year or range",
                &suggested_years(&person.died),
            ),
            death_place: input(
                "Death place",
                "Town, region, or country",
                &person.details.death_place,
            ),
            keywords: input(
                "Discovery keywords",
                "Name, place, or subject",
                &person.name,
            ),
            record_years: input("Record years", "Year or range", ""),
            record_url: input("Record URL", "https://…", ""),
            locator: input(
                "Page or record reference",
                "Volume, page, image, or record number",
                "",
            ),
            names,
            saving_lead: false,
            choosing_task: false,
            task: None,
            saved: None,
            error: None,
        };
        self.file_workflow = Some(FileWorkflow::HistoricalSearch(Box::new(search)));
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    fn select_record_name(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::HistoricalSearch(search)) = &mut self.file_workflow else {
            return;
        };
        let name = &search.names[index].0;
        let (given, surname) = split_name(name);
        search.variant = index;
        search
            .given
            .update(cx, |input, cx| input.set_value(given, window, cx));
        search
            .surname
            .update(cx, |input, cx| input.set_value(surname, window, cx));
        search
            .keywords
            .update(cx, |input, cx| input.set_value(name.as_str(), window, cx));
        cx.notify();
    }

    fn open_archive_search(&mut self, cx: &mut Context<Self>) {
        let Some(FileWorkflow::HistoricalSearch(search)) = &mut self.file_workflow else {
            return;
        };
        let query = ArchiveQuery {
            given: &input_value(&search.given, cx),
            surname: &input_value(&search.surname, cx),
            birth: &input_value(&search.birth, cx),
            birthplace: &input_value(&search.birthplace, cx),
            death: &input_value(&search.death, cx),
            death_place: &input_value(&search.death_place, cx),
            keywords: &input_value(&search.keywords, cx),
            record_years: &input_value(&search.record_years, cx),
        };
        match query.url(search.archive) {
            Ok(url) => {
                search.error = None;
                cx.open_url(url.as_str());
            }
            Err(error) => search.error = Some(error.into()),
        }
        cx.notify();
    }

    fn save_historical_lead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::HistoricalSearch(search)) = &self.file_workflow else {
            return;
        };
        let lead = RecordLead {
            archive: search.archive,
            url: input_value(&search.record_url, cx),
            locator: input_value(&search.locator, cx),
        };
        let task = search.task;
        let result = self.update_profile(search.person, "record lead", |person| {
            person.save_record_lead(task, lead.clone())
        });
        if let Some(FileWorkflow::HistoricalSearch(search)) = &mut self.file_workflow {
            match result {
                Ok(()) => {
                    search.saved = Some(lead);
                    search.error = None;
                    search
                        .record_url
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    search
                        .locator
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                Err(error) => search.error = Some(error),
            }
            cx.notify();
        }
    }

    pub fn historical_search_content(
        &self,
        search: &HistoricalSearch,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(person) = self.family().get(search.person) else {
            return div();
        };
        if search.saving_lead {
            return v_flex().min_h_0().child(dialog_scroll(
                "historical-lead-scroll",
                self.historical_lead_form(person, search, cx).p_5(),
            ));
        }
        let family_search = search.archive == Archive::FamilySearch;
        let archive_choices = h_flex()
            .gap_2()
            .flex_wrap()
            .children(Archive::ALL.into_iter().map(|archive| {
                button(
                    ("historical-archive", archive as usize),
                    archive.label(),
                    None,
                    search.archive == archive,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Some(FileWorkflow::HistoricalSearch(search)) = &mut app.file_workflow {
                        search.archive = archive;
                        search.error = None;
                        cx.notify();
                    }
                }))
            }));
        let names = h_flex()
            .gap_2()
            .flex_wrap()
            .children(
                search
                    .names
                    .iter()
                    .enumerate()
                    .map(|(index, (name, kind))| {
                        button(
                            ("historical-name", index),
                            format!("{name} · {kind}"),
                            None,
                            search.variant == index,
                        )
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                app.select_record_name(index, window, cx);
                            },
                        ))
                    }),
            );
        v_flex().min_h_0().child(dialog_scroll(
            "historical-search-scroll",
            v_flex().p_5().gap_3()
                .child(eyebrow("Archive"))
                .child(archive_choices)
                .child(eyebrow("Recorded name variants"))
                .child(names)
                .when(family_search, |body| {
                    body.child(h_flex().gap_3()
                        .child(field_label("Given names", field(&search.given, None)).flex_1().min_w_0())
                        .child(field_label("Surname", field(&search.surname, None)).flex_1().min_w_0()))
                        .child(h_flex().gap_3()
                            .child(field_label("Birth years", field(&search.birth, None)).w(px(150.)))
                            .child(field_label("Birthplace", field(&search.birthplace, None)).flex_1().min_w_0()))
                        .child(h_flex().gap_3()
                            .child(field_label("Death years", field(&search.death, None)).w(px(150.)))
                            .child(field_label("Death place", field(&search.death_place, None)).flex_1().min_w_0()))
                })
                .when(!family_search, |body| {
                    body.child(field_label("Discovery keywords", field(&search.keywords, None)))
                        .child(field_label("Record years", field(&search.record_years, None)))
                })
                .children([
                    ("Birth", person.born.as_str(), person.place.as_str()),
                    ("Death", person.died.as_str(), person.details.death_place.as_str()),
                    ("Residence", "", person.details.residence.as_str()),
                ].into_iter().filter(|(_, date, place)| !date.is_empty() || !place.is_empty())
                    .map(|(kind, date, place)| label(
                        [format!("Recorded {kind}").as_str(), date, place].into_iter()
                            .filter(|value| !value.is_empty()).collect::<Vec<_>>().join(" · "),
                        12., SECONDARY,
                    )))
                .child(label("Opening the search sends the fields above to the selected archive in your browser.", 12., SECONDARY))
                .child(h_flex().gap_2().flex_wrap()
                    .child(button("open-historical-search", "Open archive search", Some(Icon::Arrow), true)
                        .on_click(cx.listener(|app, _, _, cx| app.open_archive_search(cx))))
                    .child(
                        button("show-record-lead-form", "Save a record as a lead", Some(Icon::Plus), false)
                            .on_click(cx.listener(|app, _, window, cx| {
                                if let Some(FileWorkflow::HistoricalSearch(search)) = &mut app.file_workflow {
                                    search.saving_lead = true;
                                    search.error = None;
                                    search.record_url.read(cx).focus_handle(cx).focus(window, cx);
                                    cx.notify();
                                }
                            })),
                    ))
                .when_some(search.error.as_ref(), |body, error| body.child(label(error.clone(), 13., ACCENT))),
        ))
    }

    fn historical_lead_form(
        &self,
        person: &Person,
        search: &HistoricalSearch,
        cx: &mut Context<Self>,
    ) -> Div {
        let person_id = person.id;
        let task = search.task;
        let destination = search
            .task
            .and_then(|id| person.research_task(id))
            .map_or_else(|| "This profile".to_owned(), |task| task.question.clone());
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(title(search.archive.label(), 16.).flex_1())
                    .child(
                        button(
                            "historical-return-to-search",
                            "Back to search",
                            Some(Icon::Back),
                            false,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            if let Some(FileWorkflow::HistoricalSearch(search)) =
                                &mut app.file_workflow
                            {
                                search.saving_lead = false;
                                search.error = None;
                                app.file_focus.focus(window, cx);
                                cx.notify();
                            }
                        })),
                    ),
            )
            .child(field_label("Record URL", field(&search.record_url, None)))
            .child(field_label(
                "Page or record reference",
                field(&search.locator, None),
            ))
            .child(eyebrow("Save to"))
            .when(!person.profile.research.is_empty(), |body| {
                body.child(
                    button("record-lead-destination", destination, None, false)
                        .self_start()
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(FileWorkflow::HistoricalSearch(search)) =
                                &mut app.file_workflow
                            {
                                search.choosing_task = !search.choosing_task;
                                cx.notify();
                            }
                        })),
                )
            })
            .when(person.profile.research.is_empty(), |body| {
                body.child(label("This profile", 13., SECONDARY))
            })
            .when(search.choosing_task, |body| {
                body.child(
                    div()
                        .id("record-lead-destinations")
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .child(
                            v_flex().gap_2().items_start().children(
                                std::iter::once((None, "This profile"))
                                    .chain(
                                        person
                                            .profile
                                            .research
                                            .iter()
                                            .map(|task| (Some(task.id), task.question.as_str())),
                                    )
                                    .enumerate()
                                    .map(|(index, (task, name))| {
                                        button(
                                            ("record-lead-task", index),
                                            name.to_owned(),
                                            None,
                                            search.task == task,
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                if let Some(FileWorkflow::HistoricalSearch(
                                                    search,
                                                )) = &mut app.file_workflow
                                                {
                                                    search.task = task;
                                                    search.saved = None;
                                                    search.choosing_task = false;
                                                    cx.notify();
                                                }
                                            }),
                                        )
                                    }),
                            ),
                        ),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        button("save-historical-lead", "Save lead", None, true).on_click(
                            cx.listener(|app, _, window, cx| app.save_historical_lead(window, cx)),
                        ),
                    )
                    .when(search.saved.is_some(), |row| {
                        row.child(
                            button(
                                "review-new-lead",
                                "Review saved lead",
                                Some(Icon::Check),
                                false,
                            )
                            .on_click(cx.listener(
                                move |app, _, window, cx| {
                                    app.open_record_review(person_id, task, None, window, cx);
                                },
                            )),
                        )
                    }),
            )
            .when_some(search.saved.as_ref(), |body, lead| {
                body.child(label(format!("Saved {}", lead.locator), 13., SECONDARY))
            })
            .when_some(search.error.as_ref(), |body, error| {
                body.child(label(error.clone(), 13., ACCENT))
            })
    }

    fn open_record_review(
        &mut self,
        id: PersonId,
        task: Option<u64>,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(person) = self.family().get(id) else {
            return;
        };
        let lead = match (&self.file_workflow, index) {
            (Some(FileWorkflow::HistoricalSearch(search)), None) => search.saved.as_ref(),
            (None | Some(FileWorkflow::Research(_)), Some(index)) => {
                person.record_leads(task).and_then(|leads| leads.get(index))
            }
            _ => None,
        };
        let Some(lead) = lead.cloned() else { return };
        let mut facts = vec![ReviewFact {
            target: CitationTarget::person(id),
            scope: CitationScope::Name,
            title: "Display name".into(),
            details: person.name.clone(),
            approved: false,
        }];
        facts.extend(
            person
                .profile
                .alternate_names
                .iter()
                .enumerate()
                .map(|(index, name)| ReviewFact {
                    target: CitationTarget::alternate_name(id, index),
                    scope: CitationScope::Name,
                    title: name.label().into(),
                    details: name.name.clone(),
                    approved: false,
                }),
        );
        facts.extend(
            self.family()
                .profile_timeline(person)
                .into_iter()
                .map(|(key, event)| ReviewFact {
                    target: CitationTarget::event(id, key),
                    scope: CitationScope::General,
                    title: event.name().to_owned(),
                    details: [event.date, event.place]
                        .into_iter()
                        .filter(|value| !value.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · "),
                    approved: false,
                }),
        );
        let title = record_input(
            "Source title",
            "Record or collection name",
            &format!("{} record · {}", lead.archive.label(), lead.locator),
            window,
            cx,
        );
        let transcription = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .rows(4)
                .placeholder("Enter the wording from the record");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::MultilineTextInput))
                    .with_label(Some("Transcription".into())),
            );
            field
        });
        let previous = self.file_workflow.take();
        self.file_workflow = Some(FileWorkflow::RecordReview(Box::new(RecordReview {
            person: id,
            lead,
            title,
            transcription,
            scan: None,
            loading: false,
            error: None,
            facts,
            revision: self.family_revision,
            previous,
        })));
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    pub fn return_from_record_review(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(FileWorkflow::RecordReview(review)) = &mut self.file_workflow else {
            return false;
        };
        let Some(previous) = review.previous.take() else {
            return false;
        };
        self.file_workflow = Some(previous);
        self.file_focus.focus(window, cx);
        cx.notify();
        true
    }

    fn attach_record_scan(&mut self, cx: &mut Context<Self>) {
        let Some(FileWorkflow::RecordReview(review)) = &mut self.file_workflow else {
            return;
        };
        if review.loading {
            return;
        }
        review.loading = true;
        review.error = None;
        let title = review.title.entity_id();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a record scan (JPEG, PNG, or WebP)".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn(async move |entity, cx| {
            let (mut scans, error) = match selection.await {
                Ok(Ok(Some(paths))) => background.spawn(async move { read_scans(paths) }).await,
                Ok(Err(error)) => (Vec::new(), Some(error.to_string())),
                _ => (Vec::new(), None),
            };
            let _ = entity.update(cx, |app, cx| {
                if let Some(FileWorkflow::RecordReview(review)) = &mut app.file_workflow
                    && review.title.entity_id() == title
                {
                    if let Some(scan) = scans.pop() {
                        review.scan = Some(scan);
                    }
                    review.loading = false;
                    review.error = error;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn save_record_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::RecordReview(review)) = &self.file_workflow else {
            return;
        };
        if review.loading {
            return;
        }
        let approved: Vec<_> = review
            .facts
            .iter()
            .filter(|fact| fact.approved)
            .map(|fact| (fact.target, fact.scope))
            .collect();
        let result = if review.revision != self.family_revision {
            Err("The tree changed while you were reviewing this record. Reopen the lead to review the current facts.".into())
        } else {
            self.family()
                .with_reviewed_record(
                    &review.lead,
                    input_value(&review.title, cx),
                    review.transcription.read(cx).value().trim().to_owned(),
                    review.scan.clone(),
                    &approved,
                )
                .and_then(|family| self.store_family(family, "historical record citations"))
        };
        match result {
            Ok(()) => self.dismiss_file(window, cx),
            Err(error) => {
                if let Some(FileWorkflow::RecordReview(review)) = &mut self.file_workflow {
                    review.error = Some(error);
                    cx.notify();
                }
            }
        }
    }

    pub fn record_review_content(&self, review: &RecordReview, cx: &mut Context<Self>) -> Div {
        let url = review.lead.url.clone();
        let profile_name = self
            .family()
            .get(review.person)
            .map(|person| person.name.clone());
        v_flex()
            .min_h_0()
            .child(dialog_scroll(
                "record-review-scroll",
                v_flex()
                    .p_5()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .flex_1()
                                    .min_w_0()
                                    .child(title(review.lead.locator.clone(), 16.))
                                    .child(label(review.lead.archive.label(), 13., SECONDARY)),
                            )
                            .child(
                                button(
                                    "review-record-website",
                                    "Open record",
                                    Some(Icon::Arrow),
                                    false,
                                )
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                            ),
                    )
                    .child(field_label("Source title", field(&review.title, None)))
                    .child(field_label(
                        "Transcription",
                        Textarea::new(&review.transcription),
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                button(
                                    "review-attach-scan",
                                    if review.loading {
                                        "Opening scan…"
                                    } else if review.scan.is_some() {
                                        "Replace scan…"
                                    } else {
                                        "Attach scan…"
                                    },
                                    Some(Icon::Plus),
                                    false,
                                )
                                .on_click(cx.listener(|app, _, _, cx| app.attach_record_scan(cx))),
                            )
                            .when_some(review.scan.as_ref(), |row, scan| {
                                row.child(label(scan.title.clone(), 13., SECONDARY)).child(
                                    icon_button(
                                        "review-remove-scan",
                                        Icon::Close,
                                        "Remove attached scan",
                                    )
                                    .on_click(cx.listener(
                                        |app, _, _, cx| {
                                            if let Some(FileWorkflow::RecordReview(review)) =
                                                &mut app.file_workflow
                                                && !review.loading
                                            {
                                                review.scan = None;
                                                cx.notify();
                                            }
                                        },
                                    )),
                                )
                            }),
                    )
                    .when_some(review.scan.as_ref(), |body, scan| {
                        body.child(
                            div().h(px(175.)).bg(rgb(BASE)).child(
                                img(scan.display_image().image())
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            ),
                        )
                    })
                    .child(rule())
                    .child(title(
                        profile_name.map_or_else(
                            || "Facts to cite".into(),
                            |name| format!("Facts to cite for {name}"),
                        ),
                        16.,
                    ))
                    .children(review.facts.iter().enumerate().map(|(index, fact)| {
                        let caption = [fact.title.as_str(), fact.details.as_str()]
                            .into_iter()
                            .filter(|value| !value.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ");
                        button(
                            ("record-review-fact", index),
                            caption,
                            fact.approved.then_some(Icon::Check),
                            fact.approved,
                        )
                        .aria_selected(fact.approved)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(FileWorkflow::RecordReview(review)) = &mut app.file_workflow
                            {
                                let fact = &mut review.facts[index];
                                fact.approved = !fact.approved;
                                cx.notify();
                            }
                        }))
                    })),
            ))
            .when_some(review.error.as_ref(), |body, error| {
                body.child(label(error.clone(), 13., ACCENT).px_5())
            })
            .child(
                dialog_footer()
                    .justify_end()
                    .child(
                        button("cancel-record-review", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    )
                    .child(
                        button(
                            "approve-record-citations",
                            "Cite selected facts",
                            Some(Icon::Check),
                            true,
                        )
                        .on_click(
                            cx.listener(|app, _, window, cx| app.save_record_review(window, cx)),
                        ),
                    ),
            )
    }
}
