use std::collections::BTreeSet;

use gpui::{prelude::*, *};
use gpui_base::{
    FocusTrapElement, Textarea, h_flex,
    input::{InputAccessibility, InputEvent, InputState, TextareaState},
    v_flex,
};

use crate::{
    Geyn,
    files::FileWorkflow,
    life::{EventKey, is_web_url},
    model::{Citation, CitationFact, CitationScope, CitationTarget, PersonId, SourceRecord},
    ui::*,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Source,
    Scope,
    Quality,
}

pub struct EventEvidence {
    person: PersonId,
    key: EventKey,
    scroll: ScrollHandle,
    pub(crate) places_origin: Option<Box<crate::places_view::PlacesView>>,
}

enum CitationBatch {
    Profiles(BTreeSet<PersonId>),
    Events(Vec<CitationTarget>),
}

impl CitationBatch {
    fn people(&self) -> Vec<PersonId> {
        match self {
            Self::Profiles(people) => people.iter().copied().collect(),
            Self::Events(targets) => targets.iter().map(|target| target.person).collect(),
        }
    }
}

pub struct CitationEditor {
    target: CitationTarget,
    index: Option<usize>,
    batch: Option<CitationBatch>,
    source: Option<u64>,
    scan_id: String,
    edit_shared: bool,
    picker: Option<Picker>,
    scope: CitationScope,
    fact_label: Option<String>,
    quality: Option<u8>,
    source_inputs: SourceInputs,
    locator: Entity<InputState>,
    record_url: Entity<InputState>,
    transcription: Entity<TextareaState>,
    note: Entity<TextareaState>,
    source_search: Entity<InputState>,
    removing: bool,
    error: Option<String>,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
}

pub(crate) struct SourceInputs {
    title: Entity<InputState>,
    author: Entity<InputState>,
    publication: Entity<InputState>,
    url: Entity<InputState>,
    source_text: Entity<TextareaState>,
}

pub(crate) fn citation_web_button(
    id: impl Into<ElementId>,
    citation: &Citation,
    source: Option<&SourceRecord>,
) -> Option<Stateful<Div>> {
    let (url, label) = citation.web_link(source)?;
    let url = url.to_owned();
    Some(icon_button(id, Icon::Arrow, label).on_click(move |_, _, cx| cx.open_url(&url)))
}

impl SourceInputs {
    pub fn new(source: &SourceRecord, window: &mut Window, cx: &mut Context<Geyn>) -> Self {
        let mut field = |label: &'static str, hint, value: &str| {
            cx.new(|cx| {
                let mut field = InputState::new(window, cx).placeholder(hint);
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::TextInput)).with_label(Some(label.into())),
                );
                field.set_value(value.to_owned(), window, cx);
                field
            })
        };
        Self {
            title: field("Source title", "e.g. Parish birth register", &source.title),
            author: field(
                "Author or creator",
                "Person or organization",
                &source.author,
            ),
            publication: field(
                "Publication",
                "Publisher, collection, or repository",
                &source.publication,
            ),
            url: field("Source URL", "https://…", &source.url),
            source_text: cx.new(|cx| {
                let mut field = TextareaState::new(window, cx)
                    .rows(2)
                    .placeholder("Collection description or repository notes");
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::MultilineTextInput))
                        .with_label(Some("Source description".into())),
                );
                field.set_value(source.text.clone(), window, cx);
                field
            }),
        }
    }

    fn set(&self, source: SourceRecord, window: &mut Window, cx: &mut Context<Geyn>) {
        for (field, value) in [
            (&self.title, source.title),
            (&self.author, source.author),
            (&self.publication, source.publication),
            (&self.url, source.url),
        ] {
            field.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.source_text
            .update(cx, |input, cx| input.set_value(source.text, window, cx));
    }

    pub fn read(&self, id: u64, cx: &App) -> SourceRecord {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        SourceRecord {
            id,
            title: value(&self.title),
            author: value(&self.author),
            publication: value(&self.publication),
            url: value(&self.url),
            text: self.source_text.read(cx).value().trim().to_owned(),
            documents: Vec::new(),
        }
    }

    pub fn focus_title(&self, window: &mut Window, cx: &mut Context<Geyn>) {
        self.title.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub fn render(&self) -> Div {
        v_flex()
            .gap_3()
            .child(field_label("Title", field(&self.title, None)))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        field_label("Author or creator", field(&self.author, None))
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        field_label("Publication", field(&self.publication, None))
                            .flex_1()
                            .min_w_0(),
                    ),
            )
            .child(field_label("Source URL", field(&self.url, None)))
            .child(text_field("Source description", &self.source_text))
    }
}
impl Geyn {
    pub fn open_event_evidence(
        &mut self,
        person: PersonId,
        key: EventKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some()
            || self
                .current_profile()
                .is_none_or(|profile| profile.id != person)
            || self.family().event_citations(person, key).next().is_none()
        {
            return;
        }
        self.show_event_evidence(person, key, None, window, cx);
    }

    pub(crate) fn show_event_evidence(
        &mut self,
        person: PersonId,
        key: EventKey,
        places_origin: Option<Box<crate::places_view::PlacesView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_workflow = Some(FileWorkflow::EventEvidence(EventEvidence {
            person,
            key,
            scroll: ScrollHandle::new(),
            places_origin,
        }));
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    pub fn event_evidence(&self, view: &EventEvidence, cx: &mut Context<Self>) -> Div {
        let family = self.family();
        let Some(person) = family.get(view.person) else {
            return div();
        };
        let Some(event) = family.profile_event(person, view.key) else {
            return div()
                .p_5()
                .child(label("This record is no longer available.", 13., SECONDARY));
        };
        let target = CitationTarget::event(view.person, view.key);
        let citations = family.event_citations(view.person, view.key);
        let empty = family
            .event_citations(view.person, view.key)
            .next()
            .is_none();
        v_flex()
            .min_h_0()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_3()
                    .p_4()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(title(event.name().to_owned(), 17.))
                            .child(label(
                                [
                                    person.name.as_str(),
                                    event.date.as_str(),
                                    event.place.as_str(),
                                ]
                                .into_iter()
                                .filter(|value| !value.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · "),
                                13.,
                                SECONDARY,
                            )),
                    )
                    .child(
                        button(
                            "event-evidence-add",
                            "Add citation",
                            Some(Icon::Plus),
                            false,
                        )
                        .on_click(cx.listener(
                            move |app, _, window, cx| app.open_citation(target, None, window, cx),
                        )),
                    ),
            )
            .child(rule())
            .child(
                v_flex()
                    .id("event-evidence-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&view.scroll)
                    .p_4()
                    .gap_3()
                    .when(empty, |body| {
                        body.child(label("No citations for this event.", 13., SECONDARY))
                    })
                    .children(citations.map(|(index, citation)| {
                        let source = family.source(citation.source);
                        let source_id = citation.source;
                        let source_title =
                            source.map_or("Source unavailable", |source| source.title.as_str());
                        v_flex()
                            .id(("event-evidence-citation", index))
                            .gap_2()
                            .p_3()
                            .rounded(px(7.))
                            .bg(rgb(BASE))
                            .child(
                                h_flex()
                                    .items_start()
                                    .gap_2()
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(title(source_title.to_owned(), 15.))
                                            .when_some(citation.quality, |column, quality| {
                                                column.child(eyebrow(quality_name(Some(quality))))
                                            }),
                                    )
                                    .when_some(
                                        source.and_then(|source| source.citation_scan(citation)),
                                        |row, scan| {
                                            row.child(
                                                icon_button(
                                                    ("event-evidence-scan", index),
                                                    Icon::Document,
                                                    if citation.scan_id.is_empty() {
                                                        "Open source scans"
                                                    } else {
                                                        "Open cited scan"
                                                    },
                                                )
                                                .on_click(cx.listener(
                                                    move |app, _, window, cx| {
                                                        app.open_source_document(
                                                            source_id, scan, window, cx,
                                                        )
                                                    },
                                                )),
                                            )
                                        },
                                    )
                                    .when_some(
                                        citation_web_button(
                                            ("event-evidence-link", index),
                                            citation,
                                            source,
                                        ),
                                        |row, link| row.child(link),
                                    )
                                    .child(
                                        icon_button(
                                            ("event-evidence-edit", index),
                                            Icon::Edit,
                                            "Edit citation",
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, window, cx| {
                                                app.open_citation(target, Some(index), window, cx)
                                            }),
                                        ),
                                    ),
                            )
                            .children(
                                [
                                    ("Reference", citation.locator.as_str()),
                                    ("Transcription", citation.transcription.as_str()),
                                    ("Research note", citation.note.as_str()),
                                ]
                                .into_iter()
                                .filter(|(_, detail)| !detail.is_empty())
                                .map(|(heading, detail)| {
                                    v_flex().gap_1().child(eyebrow(heading)).child(
                                        label(detail.to_owned(), 13., SECONDARY)
                                            .line_height(crate::settings::line_height(20.)),
                                    )
                                }),
                            )
                    })),
            )
    }

    pub fn open_citation(
        &mut self,
        target: CitationTarget,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.is_some()
            || self
                .file_workflow
                .as_ref()
                .is_some_and(|workflow| match workflow {
                    FileWorkflow::SourceLibrary(_) | FileWorkflow::EventEvidence(_) => false,
                    FileWorkflow::Gallery(viewer) => {
                        index.is_none() || viewer.source_id().is_none()
                    }
                    _ => true,
                })
            || self.merge_dialog.is_some()
            || self.relationship_editor.is_some()
            || self.citation_editor.is_some()
            || self.profile_editor.is_some()
            || self.current_load_error().is_some()
        {
            return;
        }
        let Some(profile) = self.family().get(target.person) else {
            return;
        };
        let fact_label = match target.fact {
            CitationFact::Profile => None,
            CitationFact::AlternateName(index) => {
                let Some(name) = profile.profile.alternate_names.get(index) else {
                    return;
                };
                Some(format!("{} · {}", name.label(), name.name))
            }
            CitationFact::Event(key) => {
                let Some(event) = self.family().profile_event(profile, key) else {
                    return;
                };
                let name = if matches!(key, EventKey::Relationship(_)) {
                    event.kind.label()
                } else {
                    event.name()
                };
                let label = if event.date.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name} · {}", event.date)
                };
                Some(label)
            }
        };
        let existing = match index {
            Some(index) => match self.family().citation_at(target, index) {
                Some(citation) => citation.clone(),
                None => return,
            },
            None => Citation::default(),
        };
        if let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow
            && viewer.source_id() != Some(existing.source)
        {
            return;
        }
        let source = self
            .family()
            .source(existing.source)
            .cloned()
            .unwrap_or_default();
        let previous_focus = window.focused(cx);
        let source_inputs = SourceInputs::new(&source, window, cx);
        let mut input = |name, hint, value: String| {
            cx.new(|cx| {
                let mut field = InputState::new(window, cx).placeholder(hint);
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::TextInput))
                        .with_label(Some(SharedString::from(name))),
                );
                field.set_value(value, window, cx);
                field
            })
        };
        let locator = input(
            "Page or record",
            "e.g. Volume 2, page 17, entry 21",
            existing.locator,
        );
        let record_url = input(
            "Record URL",
            "https://archive.example/record/123",
            existing.record_url,
        );
        let source_search = input(
            "Find a source",
            "Search all sources in this tree…",
            String::new(),
        );
        let mut multiline = |name, hint, value: String| {
            cx.new(|cx| {
                let mut field = TextareaState::new(window, cx).rows(2).placeholder(hint);
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::MultilineTextInput))
                        .with_label(Some(SharedString::from(name))),
                );
                field.set_value(value, window, cx);
                field
            })
        };
        let transcription = multiline(
            "Transcription",
            "Copy only the portion that supports this fact",
            existing.transcription,
        );
        let note = multiline(
            "Research note",
            "Record your interpretation of the evidence",
            existing.note,
        );
        let editor = CitationEditor {
            target,
            index,
            batch: None,
            source: (source.id != 0).then_some(source.id),
            scan_id: existing.scan_id,
            edit_shared: false,
            picker: None,
            scope: target.fixed_scope().unwrap_or(existing.scope),
            fact_label,
            quality: existing.quality,
            source_inputs,
            locator,
            record_url,
            transcription,
            note,
            source_search,
            removing: false,
            error: None,
            focus: cx.focus_handle(),
            previous_focus,
        };
        cx.subscribe(&editor.source_search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        if editor.source.is_none() {
            editor.source_inputs.focus_title(window, cx);
        } else {
            editor.locator.read(cx).focus_handle(cx).focus(window, cx);
        }
        self.citation_editor = Some(editor);
        cx.notify();
    }

    pub fn cite_source_for_people(
        &mut self,
        recipients: BTreeSet<PersonId>,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(&person) = recipients.first()
            && self.family().source(id).is_some()
            && self.citation_editor.is_none()
        {
            self.open_citation(CitationTarget::person(person), None, window, cx);
            self.choose_citation_source(Some(id), window, cx);
            if let Some(editor) = &mut self.citation_editor {
                editor.batch = Some(CitationBatch::Profiles(recipients));
            }
        }
    }

    pub fn cite_household_events(
        &mut self,
        targets: Vec<CitationTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(&target) = targets.first() {
            self.open_citation(target, None, window, cx);
            if let Some(editor) = &mut self.citation_editor {
                editor.batch = Some(CitationBatch::Events(targets));
            }
        }
    }

    pub fn close_citation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.citation_editor.take() {
            if self.resume_review_after_editor(window, cx) {
                return;
            }
            if !matches!(editor.batch, Some(CitationBatch::Profiles(_)))
                && matches!(
                    self.file_workflow,
                    Some(FileWorkflow::SourceLibrary(_) | FileWorkflow::EventEvidence(_))
                )
            {
                self.file_focus.focus(window, cx);
            } else {
                editor
                    .previous_focus
                    .as_ref()
                    .unwrap_or(&self.focus)
                    .focus(window, cx);
            }
            cx.notify();
        }
    }

    fn citation_picker(&mut self, picker: Picker, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.citation_editor {
            editor.picker = if editor.picker == Some(picker) {
                None
            } else {
                Some(picker)
            };
            if editor.picker == Some(Picker::Source) {
                editor.source_search.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                });
            }
            cx.notify();
        }
    }

    fn choose_citation_source(
        &mut self,
        id: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = id
            .and_then(|id| self.family().source(id).cloned())
            .unwrap_or_default();
        if let Some(editor) = &mut self.citation_editor {
            if editor.source != id {
                editor.scan_id.clear();
            }
            editor.source = id;
            editor.edit_shared = false;
            editor.picker = None;
            editor.error = None;
            editor.source_inputs.set(source, window, cx);
            if id.is_none() {
                editor.source_inputs.focus_title(window, cx);
            } else {
                editor.locator.read(cx).focus_handle(cx).focus(window, cx);
            }
            cx.notify();
        }
    }

    fn save_citation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.citation_editor else {
            return;
        };
        let read = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let source = (editor.source.is_none() || editor.edit_shared).then(|| {
            editor
                .source_inputs
                .read(editor.source.unwrap_or_default(), cx)
        });
        let citation = Citation {
            source: editor.source.unwrap_or_default(),
            scan_id: editor.scan_id.clone(),
            scope: editor.scope,
            locator: read(&editor.locator),
            record_url: read(&editor.record_url),
            transcription: editor.transcription.read(cx).value().trim().to_owned(),
            note: editor.note.read(cx).value().trim().to_owned(),
            quality: editor.quality,
            ..Default::default()
        };
        let from_library = matches!(editor.batch, Some(CitationBatch::Profiles(_)));
        let candidate = match &editor.batch {
            Some(CitationBatch::Profiles(recipients)) => self
                .family()
                .with_citations_for_people(recipients, citation),
            Some(CitationBatch::Events(targets)) => self
                .family()
                .with_citations_for_events(targets, citation, source),
            None => self
                .family()
                .with_citation(editor.target, editor.index, citation, source),
        };
        let description = if editor.batch.is_some() {
            "source citations"
        } else {
            "citation edit"
        };
        let result = candidate
            .map_err(str::to_owned)
            .and_then(|family| self.store_family(family, description));
        let return_to_library = from_library && result.is_ok();
        self.finish_citation(result, window, cx);
        if return_to_library {
            self.return_to_source_record(window, cx);
        }
    }

    fn remove_citation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.citation_editor else {
            return;
        };
        let Some(index) = editor.index else { return };
        if !editor.removing {
            editor.removing = true;
            cx.notify();
            return;
        }
        let target = editor.target;
        let result = self
            .family()
            .without_citation(target, index)
            .map_err(str::to_owned)
            .and_then(|family| self.store_family(family, "citation removal"));
        self.finish_citation(result, window, cx);
    }

    fn finish_citation(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => self.close_citation(window, cx),
            Err(error) => {
                if let Some(editor) = &mut self.citation_editor {
                    editor.error = Some(error);
                    editor.removing = false;
                }
                cx.notify();
            }
        }
    }

    pub fn citation_overlay(
        &self,
        editor: &CitationEditor,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let recipients = editor.batch.as_ref().map(CitationBatch::people);
        let recipient_count = recipients.as_ref().map_or(0, Vec::len);
        let heading = if recipient_count > 1 {
            "Add citations"
        } else if editor.index.is_some() {
            "Edit citation"
        } else {
            "Add citation"
        };
        let source = editor.source.and_then(|id| self.family().source(id));
        let form = v_flex()
            .p_5()
            .gap_4()
            .child(self.citation_source_fields(editor, source, cx))
            .when_some(recipients, |form, recipients| {
                let mut names = recipients
                    .into_iter()
                    .filter_map(|id| self.family().get(id))
                    .map(|person| person.name.as_str());
                let mut summary = names.by_ref().take(4).collect::<Vec<_>>().join(", ");
                if recipient_count > 4 {
                    summary.push_str(&format!(" and {} more", recipient_count - 4));
                }
                let count = if recipient_count == 1 {
                    "1 selected person".to_owned()
                } else {
                    format!("{recipient_count} selected people")
                };
                form.child(field_label(&count, label(summary, 13., SECONDARY)))
            })
            .child(rule())
            .child(
                h_flex()
                    .gap_3()
                    .when_some(editor.fact_label.as_ref(), |row, fact_label| {
                        row.child(
                            field_label("Evidence for", title(fact_label.clone(), 13.))
                                .flex_1()
                                .min_w_0(),
                        )
                    })
                    .when(editor.fact_label.is_none(), |row| {
                        row.child(
                            field_label(
                                "Evidence for",
                                button(
                                    "cite-scope",
                                    editor.scope.label(),
                                    Some(Icon::ChevronDown),
                                    false,
                                )
                                .w_full()
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.citation_picker(Picker::Scope, window, cx)
                                    },
                                )),
                            )
                            .flex_1(),
                        )
                    })
                    .child(
                        field_label(
                            "Evidence quality",
                            button(
                                "cite-quality",
                                quality_name(editor.quality),
                                Some(Icon::ChevronDown),
                                false,
                            )
                            .w_full()
                            .on_click(cx.listener(
                                |app, _, window, cx| {
                                    app.citation_picker(Picker::Quality, window, cx)
                                },
                            )),
                        )
                        .flex_1(),
                    ),
            )
            .when(editor.picker == Some(Picker::Scope), |form| {
                form.child(div().flex().flex_wrap().gap_2().children(
                    CitationScope::ALL.into_iter().map(|scope| {
                        button(
                            ("scope", scope as usize),
                            scope.label(),
                            None,
                            scope == editor.scope,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(editor) = &mut app.citation_editor {
                                editor.scope = scope;
                                editor.picker = None;
                                cx.notify();
                            }
                        }))
                    }),
                ))
            })
            .when(editor.picker == Some(Picker::Quality), |form| {
                form.child(
                    div().flex().flex_wrap().gap_2().children(
                        [None, Some(0), Some(1), Some(2), Some(3)]
                            .into_iter()
                            .map(|quality| {
                                let name = quality_name(quality);
                                button(
                                    ("quality", quality.map_or(4, usize::from)),
                                    name,
                                    None,
                                    quality == editor.quality,
                                )
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if let Some(editor) = &mut app.citation_editor {
                                            editor.quality = quality;
                                            editor.picker = None;
                                            cx.notify();
                                        }
                                    },
                                ))
                            }),
                    ),
                )
            })
            .child({
                let record_url = field(&editor.record_url, None).relative();
                #[cfg(all(test, target_os = "windows"))]
                let record_url = record_url.child(crate::windows_ui_tests::target(
                    "citation-record-url".into(),
                ));
                h_flex()
                    .gap_3()
                    .child(
                        field_label("Page or record", field(&editor.locator, None))
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(field_label("Record URL", record_url).flex_1().min_w_0())
            })
            .child(text_field("Transcription", &editor.transcription))
            .child(text_field("Research note", &editor.note));
        let footer = v_flex()
            .gap_2()
            .px_5()
            .py_3()
            .flex_shrink_0()
            .when(editor.removing, |footer| {
                footer.child(label(
                    "Remove this citation? The source stays in your library.",
                    13.,
                    SECONDARY,
                ))
            })
            .when_some(editor.error.as_ref(), |footer, error| {
                footer.child(label(error.clone(), 13., 0xFDA98E))
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .when(editor.index.is_some(), |bar| {
                        bar.child(
                            button(
                                "remove-citation",
                                if editor.removing {
                                    "Confirm removal"
                                } else {
                                    "Remove citation"
                                },
                                None,
                                false,
                            )
                            .on_click(
                                cx.listener(|app, _, window, cx| app.remove_citation(window, cx)),
                            ),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        button("cancel-citation", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.close_citation(window, cx)),
                        ),
                    )
                    .child(
                        button(
                            "save-citation",
                            if recipient_count > 1 {
                                "Save citations"
                            } else {
                                "Save citation"
                            },
                            None,
                            true,
                        )
                        .on_click(cx.listener(|app, _, window, cx| app.save_citation(window, cx))),
                    ),
            );
        dialog_overlay("citation-overlay", cx).child(
            dialog_surface("citation-dialog", heading, 575.)
                .child(
                    dialog_header(heading).child(
                        icon_button("close-citation", Icon::Close, "Close citation").on_click(
                            cx.listener(|app, _, window, cx| app.close_citation(window, cx)),
                        ),
                    ),
                )
                .child(dialog_scroll("citation-scroll", form))
                .child(footer)
                .focus_trap("citation-focus", &editor.focus),
        )
    }

    fn citation_source_fields(
        &self,
        editor: &CitationEditor,
        source: Option<&SourceRecord>,
        cx: &mut Context<Self>,
    ) -> Div {
        let sources = &self.family().sources;
        let query = editor.source_search.read(cx).value().trim().to_lowercase();
        let mut matches: Vec<_> = sources
            .iter()
            .filter(|source| {
                [&source.title, &source.author, &source.publication]
                    .iter()
                    .any(|value| value.to_lowercase().contains(&query))
            })
            .collect();
        matches.sort_by_cached_key(|source| source.title.to_lowercase());

        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(title("Source", 15.))
                    .when(
                        !matches!(editor.batch, Some(CitationBatch::Profiles(_)))
                            && !sources.is_empty(),
                        |row| {
                            row.child(
                                button(
                                    "cite-pick-source",
                                    if editor.source.is_some() {
                                        "Change source"
                                    } else {
                                        "Use existing source"
                                    },
                                    Some(Icon::ChevronDown),
                                    false,
                                )
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.citation_picker(Picker::Source, window, cx)
                                    },
                                )),
                            )
                        },
                    ),
            )
            .when(editor.picker == Some(Picker::Source), |form| {
                form.child(
                    v_flex()
                        .p_2()
                        .gap_2()
                        .rounded(px(7.))
                        .bg(rgb(SURFACE))
                        .child(field(&editor.source_search, Some(Icon::Search)))
                        .child(
                            button(
                                "cite-new-source",
                                "Use a new source",
                                Some(Icon::Plus),
                                false,
                            )
                            .on_click(cx.listener(
                                |app, _, window, cx| app.choose_citation_source(None, window, cx),
                            )),
                        )
                        .child(
                            div()
                                .id("cite-source-options")
                                .max_h(px(138.))
                                .overflow_y_scroll()
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .when(matches.is_empty(), |list| {
                                            list.child(label("No source matches", 12., MUTED).p_2())
                                        })
                                        .children(matches.into_iter().take(50).map(|source| {
                                            let id = source.id;
                                            button(
                                                ("cite-source-option", id),
                                                source.title.clone(),
                                                None,
                                                false,
                                            )
                                            .on_click(
                                                cx.listener(move |app, _, window, cx| {
                                                    app.choose_citation_source(Some(id), window, cx)
                                                }),
                                            )
                                        })),
                                ),
                        ),
                )
            })
            .when(!editor.edit_shared, |form| {
                form.when_some(source, |form, source| {
                    let source_url = source.url.clone();
                    let citation_count = self
                        .family()
                        .all_citations()
                        .filter(|citation| citation.source == source.id)
                        .count();
                    form.child(
                        h_flex()
                            .gap_3()
                            .p_3()
                            .rounded(px(7.))
                            .bg(rgb(BASE))
                            .child(
                                v_flex()
                                    .gap_1()
                                    .min_w_0()
                                    .flex_1()
                                    .child(title(source.title.clone(), 14.))
                                    .when(!source.author.is_empty(), |row| {
                                        row.child(label(source.author.clone(), 12., SECONDARY))
                                    })
                                    .when(!source.publication.is_empty(), |row| {
                                        row.child(label(source.publication.clone(), 12., SECONDARY))
                                    })
                                    .when(citation_count > 0, |row| {
                                        row.child(eyebrow(if citation_count == 1 {
                                            "1 citation in this tree".to_owned()
                                        } else {
                                            format!("{citation_count} citations in this tree")
                                        }))
                                    }),
                            )
                            .when(is_web_url(&source_url), |row| {
                                row.child(
                                    icon_button(
                                        "open-cited-source",
                                        Icon::Arrow,
                                        "Open source website",
                                    )
                                    .on_click(move |_, _, cx| cx.open_url(&source_url)),
                                )
                            })
                            .when(
                                !matches!(editor.batch, Some(CitationBatch::Profiles(_))),
                                |row| {
                                    row.child(
                                        button(
                                            "cite-edit-shared",
                                            "Edit source",
                                            Some(Icon::Edit),
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(|app, _, _, cx| {
                                                if let Some(editor) = &mut app.citation_editor {
                                                    editor.edit_shared = true;
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    )
                                },
                            ),
                    )
                })
            })
            .when(editor.source.is_none() || editor.edit_shared, |form| {
                form.when(editor.edit_shared, |row| {
                    row.child(label(
                        "Source edits apply wherever this source is cited.",
                        12.,
                        SECONDARY,
                    ))
                })
                .child(editor.source_inputs.render())
            })
    }
}

fn text_field(name: &str, input: &Entity<TextareaState>) -> Div {
    field_label(
        name,
        div()
            .px_3()
            .py_2()
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(BASE))
            .text_size(crate::settings::text_size(13.))
            .child(Textarea::new(input)),
    )
}

pub(crate) fn quality_name(quality: Option<u8>) -> &'static str {
    match quality {
        Some(0) => "Unreliable",
        Some(1) => "Questionable",
        Some(2) => "Secondary",
        Some(3) => "Direct",
        _ => "Unrated",
    }
}
