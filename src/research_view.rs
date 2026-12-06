use gpui::{prelude::*, *};
use gpui_base::{
    Textarea, h_flex,
    input::{InputAccessibility, InputEvent, InputState, TextareaState},
    v_flex,
};

use crate::{
    Geyn,
    files::FileWorkflow,
    life::EventKey,
    life::is_web_url,
    merge::search_key,
    model::{CitationFact, Family, Person, PersonId},
    profile::ProfileTab,
    research::{ResearchConclusion, ResearchSearch, ResearchStatus, ResearchTask, SearchOutcome},
    research_evidence::{EvidenceTarget, ResearchEvidence},
    ui::*,
    views::person_row,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    Active,
    Closed,
    All,
}

impl Filter {
    const ALL: [Self; 3] = [Self::Active, Self::Closed, Self::All];

    fn label(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::Closed => "Closed",
            Self::All => "All",
        }
    }

    fn includes(self, status: ResearchStatus) -> bool {
        match self {
            Self::Active => status.is_open(),
            Self::Closed => !status.is_open(),
            Self::All => true,
        }
    }
}

struct ResearchDraft {
    person: PersonId,
    task: u64,
    question: Entity<InputState>,
    notes: Entity<TextareaState>,
    url: Entity<InputState>,
    status: ResearchStatus,
    tab: DraftTab,
    links: Vec<DraftLink>,
    searches: Vec<SearchDraft>,
    conclusion: Entity<TextareaState>,
    conclusion_evidence: Vec<DraftLink>,
    picking_evidence: bool,
    evidence_person: Option<PersonId>,
    removing: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DraftTab {
    Task,
    Evidence,
    Searches,
    Conclusion,
}

impl DraftTab {
    const ALL: [Self; 4] = [Self::Task, Self::Evidence, Self::Searches, Self::Conclusion];

    fn label(self) -> &'static str {
        match self {
            Self::Task => "Task",
            Self::Evidence => "Linked evidence",
            Self::Searches => "Search history",
            Self::Conclusion => "Conclusion",
        }
    }
}

#[derive(Clone, Copy)]
struct DraftLink {
    saved: Option<ResearchEvidence>,
    target: Option<EvidenceTarget>,
}

impl DraftLink {
    fn save(self, family: &mut Family) -> Result<ResearchEvidence, &'static str> {
        if let Some(saved) = self.saved {
            Ok(saved)
        } else {
            family.link_research_evidence(self.target.ok_or("Choose a record to link.")?)
        }
    }
}

impl ResearchDraft {
    fn selected_links(&self) -> &[DraftLink] {
        if self.tab == DraftTab::Conclusion {
            &self.conclusion_evidence
        } else {
            &self.links
        }
    }

    fn selected_links_mut(&mut self) -> &mut Vec<DraftLink> {
        if self.tab == DraftTab::Conclusion {
            &mut self.conclusion_evidence
        } else {
            &mut self.links
        }
    }

    fn build_task(&self, family: &mut Family, cx: &App) -> Result<ResearchTask, &'static str> {
        let text = self.conclusion.read(cx).value().trim().to_owned();
        let save_links = |links: &[DraftLink], family: &mut Family| {
            links
                .iter()
                .map(|link| link.save(family))
                .collect::<Result<Vec<_>, _>>()
        };
        let conclusion = if text.is_empty() && self.conclusion_evidence.is_empty() {
            None
        } else {
            Some(ResearchConclusion {
                text,
                evidence: save_links(&self.conclusion_evidence, family)?,
            })
        };
        Ok(ResearchTask {
            id: self.task,
            question: self.question.read(cx).value().trim().to_owned(),
            notes: self.notes.read(cx).value().trim().to_owned(),
            url: self.url.read(cx).value().trim().to_owned(),
            status: self.status,
            updated_at: chrono::Utc::now().timestamp(),
            record_leads: family
                .get(self.person)
                .and_then(|person| person.research_task(self.task))
                .map_or_else(Vec::new, |task| task.record_leads.clone()),
            links: save_links(&self.links, family)?,
            searches: self.searches.iter().map(|search| search.read(cx)).collect(),
            conclusion,
        })
    }
}

struct SearchDraft {
    collection: Entity<InputState>,
    date_range: Entity<InputState>,
    outcome: SearchOutcome,
    notes: Entity<InputState>,
}

impl SearchDraft {
    fn new(search: &ResearchSearch, window: &mut Window, cx: &mut Context<Geyn>) -> Self {
        Self {
            collection: research_field(
                "Collection",
                "e.g. Parish baptism registers",
                &search.collection,
                window,
                cx,
            ),
            date_range: research_field(
                "Date range searched",
                "e.g. 1880–1900",
                &search.date_range,
                window,
                cx,
            ),
            outcome: search.outcome,
            notes: research_field(
                "Search outcome details",
                "Record the match or what you checked",
                &search.notes,
                window,
                cx,
            ),
        }
    }

    fn read(&self, cx: &App) -> ResearchSearch {
        ResearchSearch {
            collection: self.collection.read(cx).value().trim().to_owned(),
            date_range: self.date_range.read(cx).value().trim().to_owned(),
            outcome: self.outcome,
            notes: self.notes.read(cx).value().trim().to_owned(),
        }
    }
}

enum Mode {
    Browse,
    PickPerson,
    Edit(Box<ResearchDraft>),
}

pub struct ResearchQueue {
    scope: Option<PersonId>,
    query: Entity<InputState>,
    person_query: Entity<InputState>,
    mode: Mode,
    filter: Filter,
    from_profile: bool,
    error: Option<String>,
}

fn research_field(
    name: &'static str,
    hint: &'static str,
    value: &str,
    window: &mut Window,
    cx: &mut Context<Geyn>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(hint);
        input.set_accessibility(
            InputAccessibility::new(Some(Role::TextInput)).with_label(Some(name.into())),
        );
        input.set_value(value, window, cx);
        input
    })
}

impl Geyn {
    pub fn open_research_queue(
        &mut self,
        scope: Option<PersonId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some()
            || self.current_load_error().is_some()
            || self.family().people.is_empty()
        {
            return;
        }
        let query = research_field(
            "Search research tasks",
            "Find tasks by question, notes, or person…",
            "",
            window,
            cx,
        );
        let person_query = research_field("Find a person", "Search by name…", "", window, cx);
        for input in [&query, &person_query] {
            cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
        }
        self.panel = None;
        query.read(cx).focus_handle(cx).focus(window, cx);
        self.file_workflow = Some(FileWorkflow::Research(Box::new(ResearchQueue {
            scope,
            query,
            person_query,
            mode: Mode::Browse,
            filter: if scope.is_some() {
                Filter::All
            } else {
                Filter::Active
            },
            from_profile: false,
            error: None,
        })));
        cx.notify();
    }

    pub fn open_profile_research_task(
        &mut self,
        person: PersonId,
        task: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some()
            || self
                .family()
                .get(person)
                .is_none_or(|person| task != 0 && person.research_task(task).is_none())
        {
            return;
        }
        self.open_research_queue(Some(person), window, cx);
        if let Some(queue) = self.research_queue() {
            queue.from_profile = true;
            self.edit_research_task(person, task, window, cx);
        }
    }

    fn research_queue(&mut self) -> Option<&mut ResearchQueue> {
        match self.file_workflow.as_mut()? {
            FileWorkflow::Research(queue) => Some(queue),
            _ => None,
        }
    }

    fn edit_research_task(
        &mut self,
        id: PersonId,
        task: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(person) = self.family().get(id) else {
            return;
        };
        let empty = ResearchTask::default();
        let data = if task == 0 {
            &empty
        } else if let Some(data) = person.research_task(task) {
            data
        } else {
            return;
        };
        let question = research_field(
            "Research question",
            "e.g. Find the parish where they were born",
            &data.question,
            window,
            cx,
        );
        let url = research_field("Research resource URL", "https://…", &data.url, window, cx);
        cx.subscribe(&url, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let notes = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .rows(5)
                .placeholder("Record where you looked and what you found…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::MultilineTextInput))
                    .with_label(Some("Research notes and findings".into())),
            );
            field.set_value(data.notes.clone(), window, cx);
            field
        });
        let linked = |links: &[ResearchEvidence]| {
            links
                .iter()
                .map(|&link| DraftLink {
                    saved: Some(link),
                    target: self.family().resolve_research_evidence(link),
                })
                .collect()
        };
        let conclusion = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .rows(3)
                .placeholder("Summarize what the evidence establishes…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::MultilineTextInput))
                    .with_label(Some("Research conclusion".into())),
            );
            if let Some(conclusion) = &data.conclusion {
                field.set_value(conclusion.text.clone(), window, cx);
            }
            field
        });
        let editor = ResearchDraft {
            person: id,
            task,
            question,
            notes,
            url,
            status: data.status,
            tab: DraftTab::Task,
            links: linked(&data.links),
            searches: data
                .searches
                .iter()
                .map(|search| SearchDraft::new(search, window, cx))
                .collect(),
            conclusion,
            conclusion_evidence: data
                .conclusion
                .as_ref()
                .map_or_else(Vec::new, |conclusion| linked(&conclusion.evidence)),
            picking_evidence: false,
            evidence_person: None,
            removing: false,
        };
        if let Some(queue) = self.research_queue() {
            editor.question.read(cx).focus_handle(cx).focus(window, cx);
            queue.mode = Mode::Edit(Box::new(editor));
            queue.error = None;
            cx.notify();
        }
    }

    fn new_research_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(queue) = self.research_queue() {
            if let Some(id) = queue.scope {
                self.edit_research_task(id, 0, window, cx);
            } else {
                queue.mode = Mode::PickPerson;
                queue.error = None;
                queue.person_query.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                });
                cx.notify();
            }
        }
    }

    fn save_research_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_research_edit(None, window, cx);
    }

    fn finish_research_edit(
        &mut self,
        open: Option<EvidenceTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(FileWorkflow::Research(queue)) = &self.file_workflow else {
            return;
        };
        let Mode::Edit(editor) = &queue.mode else {
            return;
        };
        let result = self
            .build_research_family(editor, cx)
            .and_then(|(family, description)| self.store_family(family, description));
        match result {
            Ok(()) if let Some(target) = open => {
                self.dismiss_file(window, cx);
                match target {
                    EvidenceTarget::Person(id) => self.open_profile(id, window, cx),
                    EvidenceTarget::Event(id, key) => {
                        self.open_timeline_record(id, key, window, cx)
                    }
                    EvidenceTarget::Citation(target, index) => {
                        self.open_citation(target, Some(index), window, cx)
                    }
                }
            }
            Ok(()) => self.back_from_research_editor(window, cx),
            Err(error) => {
                if let Some(queue) = self.research_queue() {
                    queue.error = Some(error);
                    cx.notify();
                }
            }
        }
    }

    fn build_research_family(
        &self,
        editor: &ResearchDraft,
        cx: &App,
    ) -> Result<(Family, &'static str), String> {
        let mut family = self.family().clone();
        let task = (!editor.removing)
            .then(|| editor.build_task(&mut family, cx))
            .transpose()?;
        let person = family
            .people
            .iter_mut()
            .find(|person| person.id == editor.person)
            .ok_or("This person is no longer in the tree.")?;
        let description = if let Some(task) = task {
            person.save_research_task(task)?;
            "research task edit"
        } else {
            person.remove_research_task(editor.task)?;
            "research task removal"
        };
        Ok((family, description))
    }

    fn research_draft(&mut self) -> Option<&mut ResearchDraft> {
        match &mut self.research_queue()?.mode {
            Mode::Edit(draft) => Some(draft),
            _ => None,
        }
    }

    fn back_from_research_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(queue) = self.research_queue() {
            if queue.from_profile {
                self.dismiss_file(window, cx);
            } else {
                queue.mode = Mode::Browse;
                queue.error = None;
                queue.query.read(cx).focus_handle(cx).focus(window, cx);
                cx.notify();
            }
        }
    }

    pub fn profile_research(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        let id = person.id;
        let mut tasks: Vec<_> = person.profile.research.iter().collect();
        tasks.sort_by_key(|task| {
            (
                !task.status.is_open(),
                std::cmp::Reverse(task.updated_at),
                std::cmp::Reverse(task.id),
            )
        });
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(title("Research log", 17.).flex_1())
                    .child(
                        button("profile-research-log", "All tasks", None, false).on_click(
                            cx.listener(move |app, _, window, cx| {
                                app.open_research_queue(Some(id), window, cx)
                            }),
                        ),
                    )
                    .child(
                        button("profile-add-research", "Add task", Some(Icon::Plus), true)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.open_profile_research_task(id, 0, window, cx)
                            })),
                    ),
            )
            .when(tasks.is_empty(), |body| {
                body.child(label("No research tasks yet.", 13., MUTED))
            })
            .children(
                tasks
                    .into_iter()
                    .take(4)
                    .map(|task| self.research_row(person, task, true, cx)),
            )
    }

    pub fn research_content(
        &self,
        queue: &ResearchQueue,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let content = match &queue.mode {
            Mode::Browse => self.research_browse(queue, cx),
            Mode::PickPerson => self.research_pick_person(queue, cx),
            Mode::Edit(editor) => self.research_editor(queue, editor, cx),
        };
        div()
            .id("research-content")
            .min_h_0()
            .overflow_y_scroll()
            .child(content)
    }

    fn research_browse(&self, queue: &ResearchQueue, cx: &mut Context<Self>) -> Div {
        let query = search_key(queue.query.read(cx).value().as_ref());
        let mut tasks = Vec::new();
        for person in &self.family().people {
            if queue.scope.is_some_and(|id| id != person.id) {
                continue;
            }
            let name = search_key(&person.name);
            for task in &person.profile.research {
                if queue.filter.includes(task.status)
                    && (query.is_empty()
                        || name.contains(&query)
                        || search_key(&task.question).contains(&query)
                        || search_key(&task.notes).contains(&query)
                        || task.record_leads.iter().any(|lead| {
                            [
                                lead.archive.label(),
                                lead.locator.as_str(),
                                lead.url.as_str(),
                            ]
                            .into_iter()
                            .any(|value| search_key(value).contains(&query))
                        })
                        || task.conclusion.as_ref().is_some_and(|conclusion| {
                            search_key(&conclusion.text).contains(&query)
                        }))
                {
                    tasks.push((person, task));
                }
            }
        }
        tasks.sort_by_key(|(person, task)| {
            (
                std::cmp::Reverse(task.updated_at),
                person.id,
                std::cmp::Reverse(task.id),
            )
        });
        let scope = queue.scope.and_then(|id| self.family().get(id));
        v_flex()
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        title(
                            scope
                                .map_or("All profiles", |person| person.name.as_str())
                                .to_owned(),
                            15.,
                        )
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                    )
                    .when(scope.is_some(), |row| {
                        row.child(
                            button("research-include-all", "Whole tree", None, false).on_click(
                                cx.listener(|app, _, _, cx| {
                                    if let Some(queue) = app.research_queue() {
                                        queue.scope = None;
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                    })
                    .child(
                        button("research-new", "Add task", Some(Icon::Plus), true).on_click(
                            cx.listener(|app, _, window, cx| app.new_research_task(window, cx)),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(field(&queue.query, Some(Icon::Search)).flex_1().min_w_0())
                    .children(Filter::ALL.into_iter().map(|filter| {
                        button(
                            ("research-filter", filter as usize),
                            filter.label(),
                            None,
                            false,
                        )
                        .when(queue.filter == filter, |button| {
                            button.bg(rgb(TINT)).border_color(rgb(RUST))
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(queue) = app.research_queue() {
                                queue.filter = filter;
                                cx.notify();
                            }
                        }))
                    })),
            )
            .child(
                v_flex()
                    .id("research-list")
                    .max_h(px(345.))
                    .overflow_y_scroll()
                    .gap_2()
                    .when(tasks.is_empty(), |body| {
                        body.child(label("No matching research tasks.", 13., MUTED).p_2())
                    })
                    .children(
                        tasks
                            .into_iter()
                            .map(|(person, task)| self.research_row(person, task, false, cx)),
                    ),
            )
            .child(
                button("research-close", "Close", None, false)
                    .self_end()
                    .on_click(cx.listener(|app, _, window, cx| app.dismiss_file(window, cx))),
            )
    }

    fn research_row(
        &self,
        person: &Person,
        task: &ResearchTask,
        from_profile: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (person_id, task_id) = (person.id, task.id);
        let scope = format!("research-row-{person_id}-{task_id}");
        let subtitle = if from_profile {
            task.status.label().to_owned()
        } else {
            format!("{} · {}", person.name, task.status.label())
        };
        h_flex()
            .id(SharedString::from(scope))
            .gap_2()
            .rounded(px(7.))
            .bg(rgb(BASE))
            .child(
                v_flex()
                    .id("research-task")
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .p_3()
                    .role(Role::Button)
                    .tab_stop(true)
                    .aria_label(format!("Edit {} · {subtitle}", task.question))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(SURFACE)))
                    .focus(|style| style.bg(rgb(TINT)))
                    .child(title(task.question.clone(), 13.).truncate())
                    .child(
                        label(
                            subtitle,
                            12.,
                            if task.status == ResearchStatus::InProgress {
                                ACCENT
                            } else {
                                SECONDARY
                            },
                        )
                        .truncate(),
                    )
                    .when_some(task.conclusion.as_ref(), |row, conclusion| {
                        row.child(label(conclusion.text.clone(), 12., SECONDARY).truncate())
                    })
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if from_profile {
                            app.open_profile_research_task(person_id, task_id, window, cx);
                        } else {
                            app.edit_research_task(person_id, task_id, window, cx);
                        }
                    })),
            )
            .when(task.status == ResearchStatus::Resolved, |row| {
                row.child(
                    button(
                        "research-export-report",
                        "Export research report",
                        None,
                        false,
                    )
                    .mr_2()
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_research_report(person_id, task_id, window, cx);
                    })),
                )
            })
            .when(!from_profile, |row| {
                row.child(
                    icon_button(
                        "research-open-profile",
                        Icon::Person,
                        format!("Open {}’s profile", person.name),
                    )
                    .mr_2()
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.dismiss_file(window, cx);
                        app.open_profile(person_id, window, cx);
                        app.profile_tab = ProfileTab::Explore;
                        cx.notify();
                    })),
                )
            })
    }

    fn research_pick_person(&self, queue: &ResearchQueue, cx: &mut Context<Self>) -> Div {
        let people = self.match_research_people(queue, cx);
        let more = people.len() > 80;
        v_flex()
            .p_4()
            .gap_3()
            .child(title("Choose a profile", 17.))
            .child(field(&queue.person_query, Some(Icon::Search)))
            .child(
                v_flex()
                    .id("research-person-list")
                    .max_h(px(330.))
                    .overflow_y_scroll()
                    .when(people.is_empty(), |body| {
                        body.child(label("No matching people.", 13., MUTED).p_2())
                    })
                    .children(people.into_iter().take(80).map(|person| {
                        let id = person.id;
                        person_row("research-person", person, false, false).on_click(cx.listener(
                            move |app, _, window, cx| app.edit_research_task(id, 0, window, cx),
                        ))
                    }))
                    .when(more, |body| {
                        body.child(
                            label("Narrow the search to see more profiles.", 12., MUTED).p_2(),
                        )
                    }),
            )
            .child(
                button("research-picker-back", "Back", Some(Icon::Back), false)
                    .self_end()
                    .on_click(
                        cx.listener(|app, _, window, cx| app.back_from_research_editor(window, cx)),
                    ),
            )
    }

    fn match_research_people(&self, queue: &ResearchQueue, cx: &App) -> Vec<&Person> {
        let query = search_key(queue.person_query.read(cx).value().as_ref());
        let mut people: Vec<_> = self
            .family()
            .people
            .iter()
            .filter_map(|person| {
                let name = search_key(&person.name);
                (name.contains(&query) || search_key(&person.details.birth_name).contains(&query))
                    .then_some((name, person))
            })
            .collect();
        people.sort_by(|(left, _), (right, _)| left.cmp(right));
        people.into_iter().map(|(_, person)| person).collect()
    }

    fn research_editor(
        &self,
        queue: &ResearchQueue,
        editor: &ResearchDraft,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = self
            .family()
            .get(editor.person)
            .map_or("Profile", |person| person.name.as_str());
        let link = editor.url.read(cx).value().trim().to_owned();
        v_flex()
            .p_4()
            .gap_3()
            .child(title(name.to_owned(), 15.))
            .when(!editor.removing, |body| {
                body.child(
                    h_flex()
                        .gap_2()
                        .children(DraftTab::ALL.into_iter().map(|tab| {
                            button(("research-tab", tab as usize), tab.label(), None, false)
                                .when(editor.tab == tab, |button| {
                                    button.bg(rgb(TINT)).border_color(rgb(RUST))
                                })
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if let Some(editor) = app.research_draft() {
                                        editor.tab = tab;
                                        editor.picking_evidence = false;
                                        cx.notify();
                                    }
                                }))
                        })),
                )
                .child(match editor.tab {
                    DraftTab::Task => self.research_task_fields(editor, link, cx),
                    DraftTab::Evidence => self.research_links(queue, editor, cx),
                    DraftTab::Searches => self.research_searches(editor, cx),
                    DraftTab::Conclusion => v_flex()
                        .gap_3()
                        .child(
                            h_flex()
                                .justify_between()
                                .child(label(editor.status.label(), 13., SECONDARY))
                                .when(editor.status != ResearchStatus::Resolved, |row| {
                                    row.child(
                                        button(
                                            "research-mark-resolved",
                                            "Mark resolved",
                                            Some(Icon::Check),
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(|app, _, _, cx| {
                                                if let Some(editor) = app.research_draft() {
                                                    editor.status = ResearchStatus::Resolved;
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    )
                                }),
                        )
                        .child(field_label("Conclusion", Textarea::new(&editor.conclusion)))
                        .child(self.research_links(queue, editor, cx)),
                })
            })
            .when(editor.removing, |body| {
                body.child(title("Remove this research task?", 17.))
                    .child(label(
                        editor.question.read(cx).value().to_string(),
                        13.,
                        SECONDARY,
                    ))
            })
            .when_some(queue.error.as_ref(), |body, error| {
                body.child(label(error.clone(), 13., ACCENT))
            })
            .child(self.research_editor_actions(editor, cx))
    }

    fn research_task_fields(
        &self,
        editor: &ResearchDraft,
        link: String,
        cx: &mut Context<Self>,
    ) -> Div {
        v_flex()
            .gap_3()
            .child(field_label(
                "Question or task",
                field(&editor.question, None),
            ))
            .child(
                v_flex()
                    .gap_2()
                    .child(eyebrow("Status"))
                    .child(
                        h_flex()
                            .gap_2()
                            .children(ResearchStatus::ALL.into_iter().map(|status| {
                                button(
                                    ("research-status", status as usize),
                                    status.label(),
                                    None,
                                    false,
                                )
                                .when(editor.status == status, |button| {
                                    button.bg(rgb(TINT)).border_color(rgb(RUST))
                                })
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if let Some(queue) = app.research_queue()
                                            && let Mode::Edit(editor) = &mut queue.mode
                                        {
                                            editor.status = status;
                                            cx.notify();
                                        }
                                    },
                                ))
                            })),
                    ),
            )
            .child(field_label(
                "Notes and findings",
                Textarea::new(&editor.notes),
            ))
            .child(field_label("Web resource", field(&editor.url, None)))
            .when(editor.task != 0, |body| {
                body.child(self.record_lead_rows(editor.person, Some(editor.task), cx))
            })
            .when(is_web_url(&link), |body| {
                body.child(
                    button(
                        "research-open-link",
                        "Open web resource",
                        Some(Icon::Arrow),
                        false,
                    )
                    .self_start()
                    .on_click(move |_, _, cx| cx.open_url(&link)),
                )
            })
    }

    fn research_searches(&self, editor: &ResearchDraft, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_3()
            .when(editor.searches.is_empty(), |body| {
                body.child(label("No searches recorded.", 13., MUTED))
            })
            .children(editor.searches.iter().enumerate().map(|(index, search)| {
                v_flex()
                    .id(("research-search", index))
                    .rounded(px(7.))
                    .bg(rgb(BASE))
                    .p_3()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                field_label("Collection", field(&search.collection, None))
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(
                                field_label("Date range searched", field(&search.date_range, None))
                                    .flex_1()
                                    .min_w_0(),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(eyebrow("Outcome"))
                            .children(SearchOutcome::ALL.into_iter().map(|outcome| {
                                button(
                                    ("search-outcome", outcome as usize),
                                    outcome.label(),
                                    None,
                                    false,
                                )
                                .when(search.outcome == outcome, |button| {
                                    button.bg(rgb(TINT)).border_color(rgb(RUST))
                                })
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if let Some(editor) = app.research_draft() {
                                            editor.searches[index].outcome = outcome;
                                            cx.notify();
                                        }
                                    },
                                ))
                            }))
                            .child(
                                button("remove-search", "Remove search", None, false)
                                    .ml_auto()
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if let Some(editor) = app.research_draft() {
                                            editor.searches.remove(index);
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                    .child(field_label("Outcome details", field(&search.notes, None)))
            }))
            .child(
                button(
                    "research-add-search",
                    "Log a search",
                    Some(Icon::Plus),
                    false,
                )
                .self_start()
                .on_click(cx.listener(|app, _, window, cx| {
                    if let Some(editor) = app.research_draft() {
                        let search = SearchDraft::new(&ResearchSearch::default(), window, cx);
                        search
                            .collection
                            .read(cx)
                            .focus_handle(cx)
                            .focus(window, cx);
                        editor.searches.push(search);
                        cx.notify();
                    }
                })),
            )
    }

    fn research_links(
        &self,
        queue: &ResearchQueue,
        editor: &ResearchDraft,
        cx: &mut Context<Self>,
    ) -> Div {
        let links = editor.selected_links();
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        eyebrow(if editor.tab == DraftTab::Conclusion {
                            "Supporting evidence"
                        } else {
                            "Linked records"
                        })
                        .flex_1(),
                    )
                    .child(
                        button(
                            "research-pick-evidence",
                            if editor.picking_evidence {
                                "Done linking"
                            } else {
                                "Link records"
                            },
                            (!editor.picking_evidence).then_some(Icon::Plus),
                            false,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            if let Some(queue) = app.research_queue()
                                && let Mode::Edit(editor) = &mut queue.mode
                            {
                                editor.picking_evidence = !editor.picking_evidence;
                                if editor.picking_evidence {
                                    editor.evidence_person = None;
                                    queue.person_query.update(cx, |input, cx| {
                                        input.set_value("", window, cx);
                                        input.focus(window, cx);
                                    });
                                }
                                cx.notify();
                            }
                        })),
                    ),
            )
            .when(links.is_empty() && !editor.picking_evidence, |body| {
                body.child(label("No records linked.", 13., MUTED))
            })
            .when(editor.picking_evidence, |body| {
                body.child(self.research_evidence_picker(queue, editor, cx))
            })
            .children(links.iter().enumerate().map(|(index, link)| {
                let caption = link
                    .target
                    .and_then(|target| evidence_caption(self.family(), target))
                    .unwrap_or_else(|| match link.saved {
                        Some(ResearchEvidence::Person(_)) => "Person unavailable".into(),
                        Some(ResearchEvidence::Event(_)) => "Timeline fact unavailable".into(),
                        _ => "Citation unavailable".into(),
                    });
                h_flex()
                    .id(("linked-research-record", index))
                    .gap_2()
                    .bg(rgb(BASE))
                    .rounded(px(7.))
                    .p_2()
                    .child(
                        label(caption.clone(), 13., SECONDARY)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .when_some(link.target, |row, target| {
                        row.child(
                            button("open-research-evidence", "Save and open", None, false)
                                .aria_label(format!("Save task and open {caption}"))
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.finish_research_edit(Some(target), window, cx);
                                })),
                        )
                    })
                    .child(
                        icon_button(
                            "unlink-research-record",
                            Icon::Close,
                            format!("Unlink {caption}"),
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(editor) = app.research_draft() {
                                editor.selected_links_mut().remove(index);
                                cx.notify();
                            }
                        })),
                    )
            }))
    }

    fn research_evidence_picker(
        &self,
        queue: &ResearchQueue,
        editor: &ResearchDraft,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = v_flex().bg(rgb(BASE)).rounded(px(7.)).p_2().gap_2();
        let list = v_flex()
            .id("research-evidence-options")
            .max_h(px(240.))
            .overflow_y_scroll();
        if let Some(person) = editor.evidence_person.and_then(|id| self.family().get(id)) {
            let events = self
                .family()
                .profile_timeline(person)
                .into_iter()
                .map(|(key, _)| {
                    let owner = match key {
                        EventKey::Relationship(index) => {
                            self.family().relationship_events[index].participants[0]
                        }
                        _ => person.id,
                    };
                    EvidenceTarget::Event(owner, key)
                });
            let selected = editor.selected_links();
            let mut list = list.gap_1();
            for (heading, records) in [
                ("Person", vec![EvidenceTarget::Person(person.id)]),
                ("Timeline facts", events.collect()),
                (
                    "Source citations",
                    self.family().research_citation_targets(person).collect(),
                ),
            ] {
                if records.is_empty() {
                    continue;
                }
                list = list.child(eyebrow(heading)).children(
                    records
                        .into_iter()
                        .filter_map(|target| {
                            evidence_caption(self.family(), target).map(|caption| (target, caption))
                        })
                        .enumerate()
                        .map(|(index, (target, caption))| {
                            let linked = selected.iter().any(|link| link.target == Some(target));
                            h_flex()
                                .id((heading, index))
                                .gap_2()
                                .p_1()
                                .child(
                                    label(caption.clone(), 13., SECONDARY)
                                        .flex_1()
                                        .min_w_0()
                                        .truncate(),
                                )
                                .when(linked, |row| row.child(label("Linked", 12., MUTED)))
                                .when(!linked, |row| {
                                    row.child(
                                        button("link-evidence", "Link", Some(Icon::Plus), false)
                                            .aria_label(format!("Link {caption}"))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                if let Some(editor) = app.research_draft() {
                                                    editor.selected_links_mut().push(DraftLink {
                                                        saved: None,
                                                        target: Some(target),
                                                    });
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                })
                        }),
                );
            }
            return body
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            title(person.name.clone(), 14.)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .child(
                            button(
                                "research-change-evidence-person",
                                "Choose another person",
                                Some(Icon::Back),
                                false,
                            )
                            .on_click(cx.listener(
                                |app, _, window, cx| {
                                    if let Some(queue) = app.research_queue()
                                        && let Mode::Edit(editor) = &mut queue.mode
                                    {
                                        editor.evidence_person = None;
                                        queue
                                            .person_query
                                            .read(cx)
                                            .focus_handle(cx)
                                            .focus(window, cx);
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                )
                .child(list);
        }

        let people = self.match_research_people(queue, cx);
        body.child(field(&queue.person_query, Some(Icon::Search)))
            .child(
                list.when(people.is_empty(), |list| {
                    list.child(label("No matching people.", 13., MUTED).p_2())
                })
                .when(people.len() > 80, |list| {
                    list.child(label("Narrow the search to see more profiles.", 12., MUTED).p_2())
                })
                .children(people.into_iter().take(80).map(|person| {
                    let id = person.id;
                    person_row("research-evidence-person", person, false, false).on_click(
                        cx.listener(move |app, _, _, cx| {
                            if let Some(editor) = app.research_draft() {
                                editor.evidence_person = Some(id);
                                cx.notify();
                            }
                        }),
                    )
                })),
            )
    }

    fn research_editor_actions(&self, editor: &ResearchDraft, cx: &mut Context<Self>) -> Div {
        h_flex()
            .gap_2()
            .justify_end()
            .when(editor.task != 0 && !editor.removing, |row| {
                row.child(
                    button("research-remove", "Remove…", None, false)
                        .mr_auto()
                        .on_click(cx.listener(|app, _, window, cx| {
                            if let Some(queue) = app.research_queue()
                                && let Mode::Edit(editor) = &mut queue.mode
                            {
                                editor.removing = true;
                                queue.error = None;
                                app.file_focus.focus(window, cx);
                                cx.notify();
                            }
                        })),
                )
            })
            .child(
                button("research-editor-back", "Cancel", None, false).on_click(cx.listener(
                    |app, _, window, cx| {
                        if let Some(queue) = app.research_queue()
                            && let Mode::Edit(editor) = &mut queue.mode
                            && editor.removing
                        {
                            editor.removing = false;
                            editor.question.read(cx).focus_handle(cx).focus(window, cx);
                            cx.notify();
                        } else {
                            app.back_from_research_editor(window, cx);
                        }
                    },
                )),
            )
            .child(
                button(
                    "research-save",
                    if editor.removing {
                        "Remove task"
                    } else {
                        "Save task"
                    },
                    None,
                    true,
                )
                .on_click(cx.listener(|app, _, window, cx| app.save_research_draft(window, cx))),
            )
    }
}

fn evidence_caption(family: &Family, target: EvidenceTarget) -> Option<String> {
    let caption = match target {
        EvidenceTarget::Person(id) => {
            let person = family.get(id)?;
            format!("{} · {}", person.name, person.lifespan())
        }
        EvidenceTarget::Event(id, key) => {
            let person = family.get(id)?;
            let event = family.profile_event(person, key)?;
            [
                person.name.as_str(),
                event.name(),
                &event.date,
                &event.place,
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
        }
        EvidenceTarget::Citation(target, index) => {
            let person = family.get(target.person)?;
            let citation = family.citation_at(target, index)?;
            let source = family.source(citation.source)?;
            let fact = match target.fact {
                CitationFact::Profile => citation.scope.label().to_owned(),
                CitationFact::Event(key) => family.profile_event(person, key)?.name().to_owned(),
                CitationFact::AlternateName(index) => {
                    person.profile.alternate_names.get(index)?.name.clone()
                }
            };
            [
                person.name.as_str(),
                &source.title,
                &fact,
                &citation.locator,
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
        }
    };
    Some(caption)
}
