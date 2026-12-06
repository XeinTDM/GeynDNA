use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    files::FileWorkflow,
    kinship::{LinkScope, RelationshipResult, Step, TraceChoice, find},
    merge::search_key,
    model::PersonId,
    relationship_trace::TraceRequest,
    ui::*,
    views::person_row,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    First,
    Second,
}

pub struct KinshipDraft {
    first: PersonId,
    second: Option<PersonId>,
    scope: LinkScope,
    choosing: Option<Slot>,
    search: Entity<InputState>,
    result: Option<RelationshipResult>,
    path_index: usize,
    expanded: bool,
}

impl Geyn {
    pub fn open_kinship(
        &mut self,
        root: Option<PersonId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some()
            || self.family().people.len() < 2
            || self.current_load_error().is_some()
        {
            return;
        }
        let first = root
            .or_else(|| self.current_profile().map(|person| person.id))
            .or_else(|| self.branch.as_ref().map(|branch| branch.lineage.root))
            .or_else(|| self.family().people.first().map(|person| person.id));
        let Some(first) = first.filter(|&first| self.family().get(first).is_some()) else {
            return;
        };
        let search = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Find someone by name…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput))
                    .with_label(Some("Find a person to compare".into())),
            );
            field
        });
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.panel = None;
        search.read(cx).focus_handle(cx).focus(window, cx);
        self.file_workflow = Some(FileWorkflow::Kinship(Box::new(KinshipDraft {
            first,
            second: None,
            choosing: Some(Slot::Second),
            scope: LinkScope::Recorded,
            search,
            result: None,
            path_index: 0,
            expanded: false,
        })));
        cx.notify();
    }

    fn refresh_kinship(&mut self, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Kinship(draft)) = &self.file_workflow else {
            return;
        };
        let result = draft
            .second
            .and_then(|second| find(self.family(), draft.first, second, draft.scope));
        if let Some(FileWorkflow::Kinship(draft)) = &mut self.file_workflow {
            draft.result = result;
            draft.path_index = 0;
            draft.expanded = false;
        }
        cx.notify();
    }

    fn choose_kinship_slot(&mut self, slot: Slot, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Kinship(draft)) = &mut self.file_workflow {
            draft.choosing = Some(slot);
            draft.search.update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
            draft.search.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    fn pick_kinship_person(
        &mut self,
        slot: Slot,
        person: PersonId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(FileWorkflow::Kinship(draft)) = &mut self.file_workflow {
            match slot {
                Slot::First => draft.first = person,
                Slot::Second => draft.second = Some(person),
            }
            draft.choosing = None;
            self.file_focus.focus(window, cx);
            self.refresh_kinship(cx);
        }
    }

    fn kinship_picker(&self, draft: &KinshipDraft, slot: Slot, cx: &mut Context<Self>) -> Div {
        let exclude = match slot {
            Slot::First => draft.second,
            Slot::Second => Some(draft.first),
        };
        let query = search_key(draft.search.read(cx).value().trim());
        let mut people: Vec<_> = self
            .family()
            .people
            .iter()
            .filter(|person| {
                Some(person.id) != exclude && search_key(&person.name).contains(&query)
            })
            .collect();
        people.sort_by_cached_key(|person| (person.name.to_lowercase(), person.id));
        let show_refine = people.len() > 40;
        v_flex()
            .gap_1()
            .child(field(&draft.search, Some(Icon::Search)))
            .child(
                div()
                    .id("kinship-people")
                    .max_h(px(190.))
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .gap_1()
                            .when(people.is_empty(), |body| {
                                body.child(label("No matching people.", 12., MUTED))
                            })
                            .children(people.into_iter().take(40).map(|person| {
                                let id = person.id;
                                let row = person_row("kinship-person", person, false, false)
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.pick_kinship_person(slot, id, window, cx)
                                    }));
                                #[cfg(all(test, target_os = "windows"))]
                                let row = row.child(crate::windows_ui_tests::target(format!(
                                    "kinship-person-{id}"
                                )));
                                row
                            }))
                            .when(show_refine, |body| {
                                body.child(label(
                                    "Refine the name to see more results.",
                                    12.,
                                    MUTED,
                                ))
                            }),
                    ),
            )
    }

    pub fn kinship_draft(&self, draft: &KinshipDraft, cx: &mut Context<Self>) -> Div {
        let names = [
            (Slot::First, "First person", Some(draft.first)),
            (Slot::Second, "Second person", draft.second),
        ];
        v_flex()
            .p_5()
            .gap_3()
            .child(
                h_flex()
                    .items_end()
                    .gap_2()
                    .children(names.into_iter().map(|(slot, heading, id)| {
                        let person = id.and_then(|id| self.family().get(id));
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(eyebrow(heading))
                            .child(
                                button(
                                    ("choose-kinship-person", slot as usize),
                                    person.map_or_else(
                                        || "Choose a person".into(),
                                        |person| person.name.clone(),
                                    ),
                                    Some(Icon::ChevronDown),
                                    draft.choosing == Some(slot),
                                )
                                .aria_label(person.map_or_else(
                                    || format!("Choose {heading}"),
                                    |person| format!("{heading}: {}", person.name),
                                ))
                                .w_full()
                                .overflow_hidden()
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.choose_kinship_slot(slot, window, cx)
                                    },
                                )),
                            )
                    }))
                    .when(draft.second.is_some(), |row| {
                        row.child(button("swap-kinship-people", "Swap", None, false).on_click(
                            cx.listener(|app, _, _, cx| {
                                if let Some(FileWorkflow::Kinship(draft)) = &mut app.file_workflow
                                    && let Some(second) = &mut draft.second
                                {
                                    std::mem::swap(&mut draft.first, second);
                                    draft.choosing = None;
                                    app.refresh_kinship(cx);
                                }
                            }),
                        ))
                    }),
            )
            .when_some(draft.choosing, |body, slot| {
                body.child(self.kinship_picker(draft, slot, cx))
            })
            .when(draft.second.is_some() && draft.choosing.is_none(), |body| {
                body.child(rule())
                    .child(
                        h_flex().gap_2().children(
                            [
                                (LinkScope::Recorded, "Recorded links"),
                                (LinkScope::Biological, "Biological only"),
                            ]
                            .into_iter()
                            .map(|(scope, name)| {
                                button(
                                    ("kinship-scope", scope as usize),
                                    name,
                                    None,
                                    draft.scope == scope,
                                )
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if let Some(FileWorkflow::Kinship(draft)) =
                                            &mut app.file_workflow
                                        {
                                            draft.scope = scope;
                                            app.refresh_kinship(cx);
                                        }
                                    },
                                ))
                            }),
                        ),
                    )
                    .when(draft.scope == LinkScope::Biological, |body| {
                        body.child(label(
                            "Uses parent links explicitly marked Biological.",
                            12.,
                            MUTED,
                        ))
                    })
                    .when_some(draft.result.as_ref(), |body, result| {
                        body.child(self.kinship_result(draft, result, cx))
                    })
            })
            .child(
                h_flex().justify_end().child(
                    button("close-kinship", "Done", None, false)
                        .on_click(cx.listener(|app, _, window, cx| app.dismiss_file(window, cx))),
                ),
            )
    }

    fn kinship_result(
        &self,
        draft: &KinshipDraft,
        result: &RelationshipResult,
        cx: &mut Context<Self>,
    ) -> Div {
        let total = result.common.len() + usize::from(result.family_link.is_some());
        if total == 0 {
            return div().py_2().child(label(
                if draft.scope == LinkScope::Biological {
                    "No connection through biological links."
                } else {
                    "No connecting links recorded in this tree."
                },
                14.,
                SECONDARY,
            ));
        }
        let index = draft.path_index.min(total - 1);
        let direct = result.family_link.as_ref().filter(|_| index == 0);
        let ancestor = index
            .checked_sub(usize::from(result.family_link.is_some()))
            .and_then(|index| result.common.get(index));
        let heading = direct
            .map(|connection| connection.relation.label())
            .or_else(|| ancestor.map(|ancestor| ancestor.relation().label()))
            .unwrap_or_default();
        let explanation = ancestor.and_then(|ancestor| {
            self.family().get(ancestor.person).map(|person| {
                if ancestor.first_distance == 0 || ancestor.second_distance == 0 {
                    format!("Direct line through {}", person.name)
                } else {
                    format!("Shared ancestor · {}", person.name)
                }
            })
        });
        let relative = self.family().get(draft.second.unwrap_or(draft.first));
        let start = self.family().get(draft.first);
        let direction = relative
            .zip(start)
            .map(|(relative, start)| format!("{} relative to {}", relative.name, start.name));
        let lines = ancestor.and_then(|ancestor| result.lines(ancestor.person));
        let choice = direct
            .map(|_| TraceChoice::Connection)
            .or_else(|| ancestor.map(|ancestor| TraceChoice::Ancestor(ancestor.person)));
        let trace_request = choice
            .zip(draft.second)
            .map(|(choice, second)| TraceRequest {
                first: draft.first,
                second,
                scope: draft.scope,
                choice,
            });
        let expanded = draft.expanded;
        let long = direct.is_some_and(|connection| connection.path.len() > 16)
            || lines
                .as_ref()
                .is_some_and(|(first, second)| first.len() > 16 || second.len() > 16);
        v_flex()
            .gap_3()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(BASE))
            .child(
                h_flex()
                    .gap_3()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(title(heading, 21.))
                            .when_some(direction, |body, text| {
                                body.child(label(text, 12., SECONDARY))
                            }),
                    )
                    .when(total > 1, |row| {
                        row.child(
                            h_flex()
                                .gap_1()
                                .flex_shrink_0()
                                .when(index > 0, |row| {
                                    row.child(
                                        icon_button(
                                            "previous-kinship-path",
                                            Icon::Back,
                                            "Previous connection",
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                set_index(app, index - 1, cx)
                                            }),
                                        ),
                                    )
                                })
                                .child(label(format!("{} of {total}", index + 1), 12., MUTED))
                                .when(index + 1 < total, |row| {
                                    row.child(
                                        icon_button(
                                            "next-kinship-path",
                                            Icon::Arrow,
                                            "Next connection",
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                set_index(app, index + 1, cx)
                                            }),
                                        ),
                                    )
                                }),
                        )
                    }),
            )
            .when_some(trace_request, |body, request| {
                body.child(
                    button(
                        "show-relationship-trace",
                        "Show path on tree",
                        Some(Icon::Tree),
                        true,
                    )
                    .self_start()
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.show_relationship_trace(request, window, cx);
                    })),
                )
            })
            .when(
                ancestor
                    .is_some_and(|ancestor| ancestor.first_paths > 1 || ancestor.second_paths > 1),
                |body| {
                    body.child(label(
                        "More than one shortest line reaches this ancestor. One is shown here.",
                        12.,
                        SECONDARY,
                    ))
                },
            )
            .when_some(explanation, |body, text| {
                body.child(label(text, 13., ACCENT))
            })
            .when_some(direct, |body, connection| {
                body.child(self.kinship_path(&connection.path, 0, expanded, cx))
            })
            .when_some(lines, |body, (first, second)| {
                if first.len() == 1 {
                    body.child(self.kinship_path(&second, 1, expanded, cx))
                } else if second.len() == 1 {
                    body.child(self.kinship_path(&first, 0, expanded, cx))
                } else {
                    body.child(
                        h_flex()
                            .gap_3()
                            .items_start()
                            .child(
                                self.kinship_path(&first, 0, expanded, cx)
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(
                                self.kinship_path(&second, 1, expanded, cx)
                                    .flex_1()
                                    .min_w_0(),
                            ),
                    )
                }
            })
            .when(long, |body| {
                body.child(
                    button(
                        "expand-kinship-path",
                        if expanded {
                            "Collapse intermediate people"
                        } else {
                            "Show complete path"
                        },
                        None,
                        false,
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(FileWorkflow::Kinship(draft)) = &mut app.file_workflow {
                            draft.expanded = !draft.expanded;
                            cx.notify();
                        }
                    })),
                )
            })
    }

    fn kinship_path(
        &self,
        steps: &[Step],
        column: usize,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let split = !expanded && steps.len() > 16;
        v_flex().id(("kinship-line", column)).gap_1().children(
            steps
                .iter()
                .enumerate()
                .filter(|(index, _)| !split || *index < 12 || *index >= steps.len() - 3)
                .filter_map(|(index, step)| {
                    let id = step.person;
                    let person = self.family().get(id)?;
                    let edge = step.link_to_next.map(|link| {
                        link.parent_type().map_or_else(
                            || link.label().to_owned(),
                            |kind| format!("{} · {}", link.label(), kind.label()),
                        )
                    });
                    Some(
                        v_flex()
                            .gap_1()
                            .when(split && index == steps.len() - 3, |row| {
                                row.child(
                                    label(
                                        format!("{} intermediate people", steps.len() - 15),
                                        12.,
                                        MUTED,
                                    )
                                    .pl_3(),
                                )
                            })
                            .child(person_row("kinship-step", person, false, true).on_click(
                                cx.listener(move |app, _, window, cx| {
                                    app.dismiss_file(window, cx);
                                    app.open_profile(id, window, cx);
                                }),
                            ))
                            .when_some(edge, |row, edge| {
                                row.child(label(edge, 11., SECONDARY).pl_3())
                            }),
                    )
                }),
        )
    }
}

fn set_index(app: &mut Geyn, path: usize, cx: &mut Context<Geyn>) {
    if let Some(FileWorkflow::Kinship(draft)) = &mut app.file_workflow {
        draft.path_index = path;
        draft.expanded = false;
        cx.notify();
    }
}
