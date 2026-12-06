use gpui::{prelude::*, *};
use gpui_base::{
    FocusTrapElement, h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    model::{PersonId, RelativeKind},
    relationships::{LinkChange, ParentKind},
    ui::*,
    views::person_row,
};

#[derive(Clone, Copy)]
enum Step {
    Overview,
    Find(RelativeKind),
    Review {
        kind: RelativeKind,
        relative: PersonId,
        attaching: bool,
    },
    Remove(RelativeKind, PersonId),
}

pub struct RelationshipEditor {
    person: PersonId,
    step: Step,
    query: Entity<InputState>,
    parent_kind: ParentKind,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
    error: Option<String>,
}

impl Geyn {
    pub fn open_relationships(
        &mut self,
        person: PersonId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.relationship_editor.is_some()
            || self.editor.is_some()
            || self.profile_editor.is_some()
            || self.citation_editor.is_some()
            || self.file_workflow.is_some()
            || self.merge_dialog.is_some()
            || self.current_load_error().is_some()
            || self.family().get(person).is_none()
        {
            return;
        }
        let query = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Find someone by name…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput))
                    .with_label(Some("Find a person to link".into())),
            );
            field
        });
        cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let previous_focus = if self.panel.take().is_some() {
            Some(self.focus.clone())
        } else {
            window.focused(cx)
        };
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.relationship_editor = Some(RelationshipEditor {
            person,
            step: Step::Overview,
            query,
            parent_kind: ParentKind::Unspecified,
            focus,
            previous_focus,
            error: None,
        });
        cx.notify();
    }

    pub fn close_relationships(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.relationship_editor.take() {
            editor
                .previous_focus
                .unwrap_or_else(|| self.focus.clone())
                .focus(window, cx);
            cx.notify();
        }
    }

    fn set_relationship_step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.relationship_editor else {
            return;
        };
        let selected = match step {
            Step::Review {
                kind,
                relative,
                attaching: false,
            } => kind
                .parent_and_child(editor.person, relative)
                .and_then(|(parent, child)| {
                    self.family()
                        .get(child)
                        .map(|child| child.parent_kind(parent))
                })
                .unwrap_or_default(),
            _ => ParentKind::Unspecified,
        };
        let Some(editor) = &mut self.relationship_editor else {
            return;
        };
        editor.parent_kind = selected;
        editor.step = step;
        editor.error = None;
        if matches!(step, Step::Find(_)) {
            editor
                .query
                .update(cx, |input, cx| input.set_value("", window, cx));
            editor.query.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            editor.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn save_relationship(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.relationship_editor else {
            return;
        };
        let (kind, relative, change) = match editor.step {
            Step::Review {
                kind,
                relative,
                attaching: true,
            } => (kind, relative, LinkChange::Attach(editor.parent_kind)),
            Step::Review {
                kind,
                relative,
                attaching: false,
            } => (kind, relative, LinkChange::Update(editor.parent_kind)),
            Step::Remove(kind, relative) => (kind, relative, LinkChange::Detach),
            _ => return,
        };
        let result = self
            .family()
            .with_link(editor.person, relative, kind, change)
            .map_err(str::to_owned)
            .and_then(|candidate| self.store_family(candidate, "relationship edit"));
        match result {
            Ok(()) => self.set_relationship_step(Step::Overview, window, cx),
            Err(error) => {
                if let Some(editor) = &mut self.relationship_editor {
                    editor.error = Some(error);
                }
                cx.notify();
            }
        }
    }

    fn relationship_overview(&self, editor: &RelationshipEditor, cx: &mut Context<Self>) -> Div {
        let family = self.family();
        let Some(person) = family.get(editor.person) else {
            return div();
        };
        let groups = [
            (
                RelativeKind::Parent,
                "Parents",
                person
                    .parents
                    .iter()
                    .filter_map(|&id| family.get(id))
                    .collect::<Vec<_>>(),
            ),
            (
                RelativeKind::Partner,
                "Partners",
                family.partners_of(person.id).collect(),
            ),
            (
                RelativeKind::Child,
                "Children",
                family.children_of(person.id).collect(),
            ),
        ];
        v_flex()
            .p_5()
            .gap_3()
            .child(title(person.name.clone(), 17.))
            .child(
                v_flex()
                    .gap_2()
                    .child(eyebrow("Link someone already in this tree"))
                    .child(
                        h_flex()
                            .gap_2()
                            .children(RelativeKind::ALL.into_iter().map(|kind| {
                                button(
                                    ("relationship-find", kind as usize),
                                    kind.label(),
                                    Some(Icon::Plus),
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.set_relationship_step(Step::Find(kind), window, cx)
                                    },
                                ))
                            })),
                    ),
            )
            .children(
                groups
                    .into_iter()
                    .filter(|(_, _, people)| !people.is_empty())
                    .map(|(kind, heading, people)| {
                        v_flex()
                            .gap_1()
                            .child(eyebrow(heading))
                            .children(people.into_iter().map(|person| {
                                let id = person.id;
                                let parent_kind = kind
                                    .parent_and_child(editor.person, id)
                                    .and_then(|(parent, child)| {
                                        family.get(child).map(|child| child.parent_kind(parent))
                                    });
                                button(
                                    (kind.label(), id),
                                    person.name.clone(),
                                    Some(Icon::Person),
                                    false,
                                )
                                .w_full()
                                .aria_label(format!(
                                    "Edit {} link with {}",
                                    kind.label().to_lowercase(),
                                    person.name
                                ))
                                .when_some(parent_kind, |row, kind| {
                                    row.child(label(kind.label(), 11., SECONDARY))
                                })
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.set_relationship_step(
                                            Step::Review {
                                                kind,
                                                relative: id,
                                                attaching: false,
                                            },
                                            window,
                                            cx,
                                        )
                                    },
                                ))
                            }))
                    }),
            )
    }

    fn relationship_candidates(
        &self,
        editor: &RelationshipEditor,
        kind: RelativeKind,
        cx: &mut Context<Self>,
    ) -> Div {
        let family = self.family();
        let Some(anchor) = family.get(editor.person) else {
            return div();
        };
        let mut excluded = match kind {
            RelativeKind::Parent => {
                let mut ids = family.descendants(anchor.id);
                ids.extend(anchor.parents.iter().copied());
                ids
            }
            RelativeKind::Child => {
                let mut ids = family.ancestors(anchor.id);
                ids.extend(family.children_of(anchor.id).map(|person| person.id));
                ids
            }
            RelativeKind::Partner => family
                .partners_of(anchor.id)
                .map(|person| person.id)
                .collect(),
        };
        excluded.insert(anchor.id);
        let query = editor.query.read(cx).value().trim().to_lowercase();
        let mut matches: Vec<_> = family
            .people
            .iter()
            .filter(|person| {
                !excluded.contains(&person.id) && person.name.to_lowercase().contains(&query)
            })
            .collect();
        matches.sort_by_cached_key(|person| (person.name.to_lowercase(), person.id));
        let more = matches.len() > 40;
        v_flex()
            .p_5()
            .gap_3()
            .child(title(
                format!("Link existing {}", kind.label().to_lowercase()),
                17.,
            ))
            .child(field(&editor.query, Some(Icon::Search)))
            .when(matches.is_empty(), |body| {
                body.child(label("No eligible people match.", 13., MUTED))
            })
            .children(matches.into_iter().take(40).map(|person| {
                let id = person.id;
                person_row("existing-relative", person, false, false).on_click(cx.listener(
                    move |app, _, window, cx| {
                        app.set_relationship_step(
                            Step::Review {
                                kind,
                                relative: id,
                                attaching: true,
                            },
                            window,
                            cx,
                        )
                    },
                ))
            }))
            .when(more, |body| {
                body.child(label("Search by name to see more results.", 12., MUTED))
            })
    }

    fn relationship_review(
        &self,
        editor: &RelationshipEditor,
        kind: RelativeKind,
        relative: PersonId,
        attaching: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let family = self.family();
        let Some(person) = family.get(relative) else {
            return div();
        };
        let direction =
            kind.parent_and_child(editor.person, relative)
                .and_then(|(parent, child)| {
                    Some(format!(
                        "{} is a parent of {}",
                        family.get(parent)?.name,
                        family.get(child)?.name
                    ))
                });
        v_flex()
            .p_5()
            .gap_3()
            .child(title(
                direction.unwrap_or_else(|| format!("Partner · {}", person.name)),
                17.,
            ))
            .when(kind != RelativeKind::Partner, |body| {
                body.child(eyebrow("Parent type"))
                    .child(div().flex().flex_wrap().gap_2().children(
                        ParentKind::ALL.into_iter().map(|category| {
                            button(
                                ("parent-type", category as usize),
                                category.label(),
                                None,
                                category == editor.parent_kind,
                            )
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    if let Some(editor) = &mut app.relationship_editor {
                                        editor.parent_kind = category;
                                        cx.notify();
                                    }
                                },
                            ))
                        }),
                    ))
            })
            .when(!attaching, |body| {
                body.child(h_flex().child(
                    button("review-unlink", "Remove link…", None, false).on_click(cx.listener(
                        move |app, _, window, cx| {
                            app.set_relationship_step(Step::Remove(kind, relative), window, cx)
                        },
                    )),
                ))
            })
    }

    pub fn relationship_overlay(
        &self,
        editor: &RelationshipEditor,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let body = match editor.step {
            Step::Overview => self.relationship_overview(editor, cx),
            Step::Find(kind) => self.relationship_candidates(editor, kind, cx),
            Step::Review {
                kind,
                relative,
                attaching,
            } => self.relationship_review(editor, kind, relative, attaching, cx),
            Step::Remove(kind, relative) => {
                let other = self
                    .family()
                    .get(relative)
                    .map(|person| person.name.as_str())
                    .unwrap_or("this person");
                let is_partner = kind == RelativeKind::Partner;
                v_flex().p_5().gap_3()
                    .child(title(format!("Remove the {} link with {other}?", kind.label().to_lowercase()), 17.))
                    .when(is_partner && self.family().relationship_events_for(editor.person)
                        .any(|(_, record)| record.event.kind.relationship_tag().is_some() && record.participants.contains(&relative)), |body| {
                        body.child(label("Shared events and their citations stay as personal events on both profiles.", 13., SECONDARY))
                    })
            }
        };
        let submit = match editor.step {
            Step::Review {
                attaching: true, ..
            } => Some("Link person"),
            Step::Review { kind, .. } if kind != RelativeKind::Partner => Some("Save parent type"),
            Step::Remove(..) => Some("Remove link"),
            _ => None,
        };
        dialog_overlay("relationship-overlay", cx).child(
            dialog_surface("relationships-dialog", "Manage relationships", 520.)
                .child(
                    dialog_header("Manage relationships").child(
                        icon_button("close-relationships", Icon::Close, "Close relationships")
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.close_relationships(window, cx)
                            })),
                    ),
                )
                .child(dialog_scroll("relationship-form", body))
                .when_some(editor.error.clone(), |dialog, error| {
                    dialog.child(label(error, 13., ACCENT).px_5())
                })
                .child(
                    dialog_footer()
                        .when(!matches!(editor.step, Step::Overview), |row| {
                            row.child(
                                button("back-relationships", "Back", Some(Icon::Back), false)
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        let step = match app
                                            .relationship_editor
                                            .as_ref()
                                            .map(|editor| editor.step)
                                        {
                                            Some(Step::Review {
                                                kind,
                                                attaching: true,
                                                ..
                                            }) => Step::Find(kind),
                                            Some(Step::Remove(kind, relative)) => Step::Review {
                                                kind,
                                                relative,
                                                attaching: false,
                                            },
                                            _ => Step::Overview,
                                        };
                                        app.set_relationship_step(step, window, cx);
                                    })),
                            )
                        })
                        .child(div().flex_1())
                        .when_some(submit, |row, text| {
                            row.child(button("save-relationship", text, None, true).on_click(
                                cx.listener(|app, _, window, cx| app.save_relationship(window, cx)),
                            ))
                        }),
                )
                .focus_trap("relationships-focus", &editor.focus),
        )
    }
}
