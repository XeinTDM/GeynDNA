use std::collections::HashSet;

use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    files::FileWorkflow,
    model::{Person, PersonId},
    person_search::search_key,
    tags::{self, TagEntry, tag_key},
    ui::*,
};

const PAGE_SIZE: usize = 6;

enum Mode {
    Browse,
    Assign(Assignment),
    Rename(Entity<InputState>),
    Remove,
}

struct Assignment {
    label: Entity<InputState>,
    existing: bool,
    query: Entity<InputState>,
    people: HashSet<PersonId>,
    page: usize,
}

pub struct TagsView {
    entries: Vec<TagEntry>,
    selected: Option<String>,
    query: Entity<InputState>,
    page: usize,
    revision: u64,
    mode: Mode,
    error: Option<String>,
}

impl TagsView {
    fn entry(&self) -> Option<&TagEntry> {
        self.selected
            .as_ref()
            .and_then(|key| self.entries.iter().find(|entry| &entry.key == key))
    }
}

fn input(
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
    pub fn open_tags(&mut self, tag: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_workflow.is_some() || self.current_load_error().is_some() {
            return;
        }
        let entries = tags::index(self.family());
        let selected = tag
            .map(tag_key)
            .filter(|key| entries.iter().any(|entry| entry.key == *key))
            .or_else(|| entries.first().map(|entry| entry.key.clone()));
        let query = input("Find tag", "Search tags…", "", window, cx);
        cx.subscribe(&query, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(FileWorkflow::Tags(view)) = &mut app.file_workflow
            {
                let query = search_key(&view.query.read(cx).value());
                let mut matching = view
                    .entries
                    .iter()
                    .filter(|entry| search_key(&entry.label).contains(&query));
                if view
                    .entry()
                    .is_none_or(|entry| !search_key(&entry.label).contains(&query))
                {
                    view.selected = matching.next().map(|entry| entry.key.clone());
                    view.page = 0;
                }
                cx.notify();
            }
        })
        .detach();
        query.read(cx).focus_handle(cx).focus(window, cx);
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Tags(Box::new(TagsView {
            entries,
            selected,
            query,
            page: 0,
            revision: self.family_revision,
            mode: Mode::Browse,
            error: None,
        })));
        cx.notify();
    }

    pub fn refresh_tags(&mut self) {
        let Some(FileWorkflow::Tags(view)) = &self.file_workflow else {
            return;
        };
        if view.revision != self.family_revision {
            let entries = tags::index(self.family());
            if let Some(FileWorkflow::Tags(view)) = &mut self.file_workflow {
                view.entries = entries;
                view.revision = self.family_revision;
                if view.entry().is_none() {
                    view.selected = view.entries.first().map(|entry| entry.key.clone());
                    view.page = 0;
                    view.mode = Mode::Browse;
                }
            }
        }
    }

    fn set_tag_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Tags(view)) = &mut self.file_workflow {
            let focus = match &mode {
                Mode::Browse => Some(&view.query),
                Mode::Assign(Assignment {
                    label,
                    existing: false,
                    ..
                })
                | Mode::Rename(label) => Some(label),
                Mode::Assign(assignment) => Some(&assignment.query),
                Mode::Remove => None,
            };
            if let Some(input) = focus {
                input.read(cx).focus_handle(cx).focus(window, cx);
            } else {
                self.file_focus.focus(window, cx);
            }
            view.mode = mode;
            view.error = None;
            cx.notify();
        }
    }

    fn prepare_tag_assignment(
        &mut self,
        existing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(FileWorkflow::Tags(view)) = &self.file_workflow else {
            return;
        };
        let tag = if existing {
            let Some(entry) = view.entry() else { return };
            entry.label.as_str()
        } else {
            ""
        };
        let label = input("Tag name", "e.g. Census verified", tag, window, cx);
        let query = input(
            "Find people to tag",
            "Name, year, or birthplace…",
            "",
            window,
            cx,
        );
        cx.subscribe(&query, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                app.set_tag_page(0, cx);
            }
        })
        .detach();
        self.set_tag_mode(
            Mode::Assign(Assignment {
                label,
                existing,
                query,
                people: HashSet::new(),
                page: 0,
            }),
            window,
            cx,
        );
    }

    fn prepare_tag_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Tags(view)) = &self.file_workflow else {
            return;
        };
        let Some(entry) = view.entry() else { return };
        let label = input("New tag name", "Tag name", &entry.label, window, cx);
        cx.subscribe(&label, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.set_tag_mode(Mode::Rename(label), window, cx);
    }

    fn save_tag_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Tags(view)) = &self.file_workflow else {
            return;
        };
        let (result, key, description) = match &view.mode {
            Mode::Assign(assignment) => {
                let tag = assignment.label.read(cx).value();
                (
                    self.family().tag_people(&assignment.people, &tag),
                    Some(tag_key(&tag)),
                    "tag assignment",
                )
            }
            Mode::Rename(input) => {
                let Some(entry) = view.entry() else { return };
                let name = input.read(cx).value();
                (
                    self.family()
                        .rename_tag(&entry.key, &name)
                        .map_err(str::to_owned),
                    Some(tag_key(&name)),
                    "tag rename",
                )
            }
            Mode::Remove => {
                let Some(entry) = view.entry() else { return };
                (
                    self.family().remove_tag(&entry.key).map_err(str::to_owned),
                    None,
                    "tag removal",
                )
            }
            Mode::Browse => return,
        };
        match result.and_then(|family| self.store_family(family, description)) {
            Ok(()) => {
                self.refresh_tags();
                if let Some(FileWorkflow::Tags(view)) = &mut self.file_workflow {
                    view.selected =
                        key.or_else(|| view.entries.first().map(|entry| entry.key.clone()));
                    view.page = 0;
                    view.query
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                self.set_tag_mode(Mode::Browse, window, cx);
            }
            Err(error) => {
                if let Some(FileWorkflow::Tags(view)) = &mut self.file_workflow {
                    view.error = Some(error);
                    cx.notify();
                }
            }
        }
    }

    fn set_tag_page(&mut self, next: usize, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Tags(view)) = &mut self.file_workflow {
            if let Mode::Assign(assignment) = &mut view.mode {
                assignment.page = next;
            } else {
                view.page = next;
            }
            cx.notify();
        }
    }

    pub fn tag_library_content(&self, view: &TagsView, cx: &mut Context<Self>) -> Div {
        let (body, submit) = match &view.mode {
            Mode::Browse => (self.tag_browser(view, cx), None),
            Mode::Assign(assignment) => (
                self.tag_assignment(view, assignment, cx),
                Some(format!("Tag {}", people_count(assignment.people.len()))),
            ),
            Mode::Rename(name) => {
                let value = tag_key(&name.read(cx).value());
                let merges = view.entry().is_some_and(|tag| tag.key != value)
                    && view.entries.iter().any(|tag| tag.key == value);
                let count = view.entry().map_or(0, |tag| tag.people.len());
                (
                    v_flex()
                        .p_4()
                        .gap_3()
                        .child(field_label("New tag name", field(name, None)))
                        .when(merges, |body| {
                            body.child(label(
                                "The new name already exists. The tagged people will be combined.",
                                13.,
                                SECONDARY,
                            ))
                        }),
                    Some(format!("Update {}", people_count(count))),
                )
            }
            Mode::Remove => {
                let body = v_flex()
                    .p_4()
                    .gap_2()
                    .when_some(view.entry(), |body, tag| {
                        body.child(title(
                            format!(
                                "Remove “{}” from {}?",
                                tag.label,
                                people_count(tag.people.len())
                            ),
                            16.,
                        ))
                    })
                    .child(label(
                        "You can undo this tag change from the tree menu.",
                        13.,
                        SECONDARY,
                    ));
                (body, Some("Remove tag".into()))
            }
        };
        v_flex()
            .min_h_0()
            .when_some(view.error.as_ref(), |panel, error| {
                panel.child(label(error.clone(), 13., ACCENT).px_4().pt_3())
            })
            .child(
                div()
                    .id("tag-library-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_end()
                    .p_4()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(if submit.is_some() {
                        button("cancel-tag-change", "Cancel", None, false).on_click(cx.listener(
                            |app, _, window, cx| app.set_tag_mode(Mode::Browse, window, cx),
                        ))
                    } else {
                        button("close-tag-library", "Done", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        )
                    })
                    .when_some(submit, |row, text| {
                        row.child(button("save-tag-change", text, None, true).on_click(
                            cx.listener(|app, _, window, cx| app.save_tag_change(window, cx)),
                        ))
                    })
                    .when(matches!(view.mode, Mode::Browse), |row| {
                        row.child(
                            button("tag-browser-new", "New tag", Some(Icon::Plus), true).on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.prepare_tag_assignment(false, window, cx)
                                }),
                            ),
                        )
                    }),
            )
    }

    fn tag_browser(&self, view: &TagsView, cx: &mut Context<Self>) -> Div {
        let query = search_key(&view.query.read(cx).value());
        let matching: Vec<_> = view
            .entries
            .iter()
            .filter(|entry| search_key(&entry.label).contains(&query))
            .collect();
        h_flex()
            .items_start()
            .child(
                v_flex()
                    .w(px(250.))
                    .flex_shrink_0()
                    .gap_2()
                    .p_3()
                    .border_r_1()
                    .border_color(rgb(LINE))
                    .child(field(&view.query, Some(Icon::Search)))
                    .child(
                        div()
                            .id("tag-list")
                            .max_h(px(376.))
                            .overflow_y_scroll()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .when(matching.is_empty(), |body| {
                                        body.child(
                                            label(
                                                if view.entries.is_empty() {
                                                    "No tags yet."
                                                } else {
                                                    "No matching tags."
                                                },
                                                13.,
                                                SECONDARY,
                                            )
                                            .p_2(),
                                        )
                                    })
                                    .children(matching.into_iter().enumerate().map(
                                        |(index, tag)| {
                                            let key = tag.key.clone();
                                            button(
                                                ("tag-result", index),
                                                format!("{} · {}", tag.label, tag.people.len()),
                                                None,
                                                view.selected.as_ref() == Some(&key),
                                            )
                                            .justify_start()
                                            .overflow_hidden()
                                            .on_click(
                                                cx.listener(move |app, _, _, cx| {
                                                    if let Some(FileWorkflow::Tags(view)) =
                                                        &mut app.file_workflow
                                                    {
                                                        view.selected = Some(key.clone());
                                                        view.page = 0;
                                                        cx.notify();
                                                    }
                                                }),
                                            )
                                        },
                                    )),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .p_4()
                    .gap_2()
                    .when_some(view.entry(), |body, tag| {
                        self.tagged_people(body, view, tag, cx)
                    }),
            )
    }

    fn tagged_people(
        &self,
        body: Div,
        view: &TagsView,
        tag: &TagEntry,
        cx: &mut Context<Self>,
    ) -> Div {
        let pages = tag.people.len().div_ceil(PAGE_SIZE).max(1);
        let page = view.page.min(pages - 1);
        let key = tag.key.clone();
        body.child(title(tag.label.clone(), 17.))
            .child(label(people_count(tag.people.len()), 12., SECONDARY))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button(
                            "highlight-tag-on-canvas",
                            "Highlight on tree",
                            Some(Icon::Tag),
                            false,
                        )
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                app.show_tag_on_canvas(key.clone(), window, cx);
                            },
                        )),
                    )
                    .child(
                        button("tag-browser-add", "Add people", Some(Icon::Plus), false).on_click(
                            cx.listener(|app, _, window, cx| {
                                app.prepare_tag_assignment(true, window, cx)
                            }),
                        ),
                    )
                    .child(
                        button("tag-browser-rename", "Rename tag", Some(Icon::Edit), false)
                            .on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.prepare_tag_rename(window, cx)
                                }),
                            ),
                    )
                    .child(
                        icon_button(
                            "tag-browser-remove",
                            Icon::Close,
                            "Remove tag from the tree",
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.set_tag_mode(Mode::Remove, window, cx)
                        })),
                    ),
            )
            .children(
                tag.people
                    .iter()
                    .skip(page * PAGE_SIZE)
                    .take(PAGE_SIZE)
                    .filter_map(|&id| self.family().get(id))
                    .map(|person| {
                        let id = person.id;
                        h_flex()
                            .gap_1()
                            .child(
                                button(
                                    ("open-tagged-person", id as usize),
                                    describe_person(person),
                                    Some(Icon::Person),
                                    false,
                                )
                                .justify_start()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.dismiss_file(window, cx);
                                        app.open_profile(id, window, cx);
                                    },
                                )),
                            )
                            .child(
                                icon_button(
                                    ("locate-tagged-person", id as usize),
                                    Icon::Pin,
                                    "Locate person on tree",
                                )
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.dismiss_file(window, cx);
                                        app.show_person_on_tree(id, window, cx);
                                    },
                                )),
                            )
                    }),
            )
            .child(tag_pager(page, pages, cx))
    }

    fn tag_assignment(
        &self,
        view: &TagsView,
        assignment: &Assignment,
        cx: &mut Context<Self>,
    ) -> Div {
        let query_text = search_key(&assignment.query.read(cx).value());
        let tagged: HashSet<_> = if assignment.existing {
            view.entry()
                .into_iter()
                .flat_map(|entry| entry.people.iter().copied())
                .collect()
        } else {
            HashSet::new()
        };
        let matches: Vec<_> = self
            .family()
            .people
            .iter()
            .filter(|person| !tagged.contains(&person.id) && person_matches(person, &query_text))
            .collect();
        let pages = matches.len().div_ceil(PAGE_SIZE).max(1);
        let page = assignment.page.min(pages - 1);
        v_flex()
            .p_4()
            .gap_2()
            .when(!assignment.existing, |body| {
                body.child(field_label("Tag name", field(&assignment.label, None)))
            })
            .when(assignment.existing, |body| {
                body.when_some(view.entry(), |body, tag| {
                    body.child(title(tag.label.clone(), 17.))
                })
            })
            .child(field(&assignment.query, Some(Icon::Search)))
            .when(matches.is_empty(), |body| {
                body.child(label("No matching people to tag.", 13., SECONDARY))
            })
            .children(
                matches
                    .into_iter()
                    .skip(page * PAGE_SIZE)
                    .take(PAGE_SIZE)
                    .map(|person| {
                        let id = person.id;
                        let picked = assignment.people.contains(&id);
                        button(
                            ("choose-tag-person", id as usize),
                            describe_person(person),
                            picked.then_some(Icon::Check),
                            picked,
                        )
                        .justify_start()
                        .overflow_hidden()
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(FileWorkflow::Tags(view)) = &mut app.file_workflow
                                && let Mode::Assign(assignment) = &mut view.mode
                            {
                                if !assignment.people.remove(&id) {
                                    assignment.people.insert(id);
                                }
                                view.error = None;
                                cx.notify();
                            }
                        }))
                    }),
            )
            .child(tag_pager(page, pages, cx))
    }
}

fn people_count(count: usize) -> String {
    if count == 1 {
        "1 person".into()
    } else {
        format!("{count} people")
    }
}

fn describe_person(person: &Person) -> String {
    format!("{} · {}", person.name, person.lifespan())
}

fn person_matches(person: &Person, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let details = search_key(&format!(
        "{} {} {}",
        person.name,
        person.lifespan(),
        person.place
    ));
    query.split_whitespace().all(|term| details.contains(term))
        || person.searchable_names().any(|(name, _)| {
            let name = search_key(name);
            query
                .split_whitespace()
                .all(|term| details.contains(term) || name.contains(term))
        })
}

fn tag_pager(page: usize, pages: usize, cx: &mut Context<Geyn>) -> Div {
    h_flex().justify_end().gap_2().when(pages > 1, |row| {
        row.when(page > 0, |row| {
            row.child(
                icon_button("tag-previous-people", Icon::Back, "Previous people")
                    .on_click(cx.listener(move |app, _, _, cx| app.set_tag_page(page - 1, cx))),
            )
        })
        .child(label(format!("{} of {pages}", page + 1), 12., SECONDARY))
        .when(page + 1 < pages, |row| {
            row.child(
                icon_button("tag-next-people", Icon::Arrow, "Next people")
                    .on_click(cx.listener(move |app, _, _, cx| app.set_tag_page(page + 1, cx))),
            )
        })
    })
}
