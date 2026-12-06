use gpui::{prelude::*, *};
use gpui_base::{
    FocusTrapElement, h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    citations::quality_name,
    edit_history::{Direction, Edit},
    life::EventKind,
    lineage::Lineage,
    merge::{MergeChoices, MergePreview, conflicting_primary, related_candidates, search_key},
    model::{CitationScope, Person, PersonId},
    ui::*,
    views::person_row,
};

pub struct MergeDialog {
    anchor: PersonId,
    candidate: Option<PersonId>,
    keeper: PersonId,
    choices: MergeChoices,
    show_evidence: bool,
    preview: Option<Box<ReviewedMerge>>,
    query: Entity<InputState>,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
    error: Option<String>,
}

struct ReviewedMerge {
    revision: u64,
    preview: MergePreview,
}

#[derive(Clone, Copy)]
enum IdentityField {
    Name,
    Portrait,
}

impl IdentityField {
    fn choice(
        self,
        person: PersonId,
        dialog: &MergeDialog,
        cx: &mut Context<Geyn>,
    ) -> Stateful<Div> {
        let (id, label, active_label, from_other) = match self {
            Self::Name => (
                "merge-preferred-name",
                "Use this name",
                "Preferred name",
                dialog.choices.use_other_name,
            ),
            Self::Portrait => (
                "merge-preferred-portrait",
                "Use this portrait",
                "Preferred portrait",
                dialog.choices.use_other_portrait,
            ),
        };
        let active = from_other == (dialog.keeper != person);
        button(
            (id, person),
            if active { active_label } else { label },
            active.then_some(Icon::Check),
            active,
        )
        .h(px(28.))
        .on_click(cx.listener(move |app, _, _, cx| {
            if let Some(dialog) = &mut app.merge_dialog {
                let from_other = dialog.keeper != person;
                match self {
                    Self::Name => dialog.choices.use_other_name = from_other,
                    Self::Portrait => dialog.choices.use_other_portrait = from_other,
                }
                dialog.error = None;
                cx.notify();
            }
        }))
    }
}
impl ReviewedMerge {
    fn is_current(&self, revision: u64, photo_pending: bool) -> bool {
        self.revision == revision && !photo_pending
    }
}
impl Geyn {
    pub fn open_merge(&mut self, anchor: PersonId, window: &mut Window, cx: &mut Context<Self>) {
        if self.merge_dialog.is_some()
            || self.editor.is_some()
            || self.relationship_editor.is_some()
            || self.profile_editor.is_some()
            || self.citation_editor.is_some()
            || self.file_workflow.is_some()
            || self.current_load_error().is_some()
            || self.family().get(anchor).is_none()
        {
            return;
        }
        let query = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Search this tree…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput))
                    .with_label(Some("Find a possible duplicate".into())),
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
        query.read(cx).focus_handle(cx).focus(window, cx);
        self.merge_dialog = Some(MergeDialog {
            anchor,
            candidate: None,
            keeper: anchor,
            choices: MergeChoices::default(),
            show_evidence: false,
            preview: None,
            query,
            focus,
            previous_focus,
            error: None,
        });
        cx.notify();
    }

    pub fn open_merge_pair(
        &mut self,
        anchor: PersonId,
        candidate: PersonId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.family().get(candidate).is_none() {
            return;
        }
        self.open_merge(anchor, window, cx);
        if let Some(dialog) = &mut self.merge_dialog {
            dialog.candidate = Some(candidate);
            dialog.focus.focus(window, cx);
            cx.notify();
        }
    }
    pub fn close_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.merge_dialog.take() {
            dialog
                .previous_focus
                .unwrap_or_else(|| self.focus.clone())
                .focus(window, cx);
            cx.notify();
        }
    }

    fn review_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.merge_dialog else {
            return;
        };
        let Some(other) = dialog.other() else {
            return;
        };
        let result = self
            .family()
            .preview_merge(dialog.keeper, other, dialog.choices);
        if let Some(dialog) = &mut self.merge_dialog {
            match result {
                Ok(preview) => {
                    dialog.error = None;
                    dialog.preview = Some(Box::new(ReviewedMerge {
                        revision: self.family_revision,
                        preview,
                    }));
                    dialog.focus.focus(window, cx);
                }
                Err(error) => dialog.error = Some(error.into()),
            }
            cx.notify();
        }
    }

    fn commit_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.merge_dialog else {
            return;
        };
        let (Some(other), Some(preview)) = (dialog.other(), dialog.preview.take()) else {
            return;
        };
        if !preview.is_current(self.family_revision, self.gallery_pending) {
            dialog.error = Some(
                "The tree changed or a photo is still importing. Review the merge again.".into(),
            );
            cx.notify();
            return;
        }
        let (keeper, anchor) = (dialog.keeper, dialog.anchor);
        let branch = self.branch.as_ref().map(|branch| branch.lineage);
        let edit = Edit::Merge {
            anchor,
            keeper,
            removed: other,
            previous_branch: branch,
        };
        match self.store_tree_edit(preview.preview.family.clone(), edit) {
            Ok(()) => {
                if let Some(lineage) = branch.filter(|lineage| lineage.root == other) {
                    self.branch = (Lineage {
                        root: keeper,
                        ..lineage
                    })
                    .layout(self.family());
                }
                for visit in &mut self.profile_history {
                    if visit.person == other {
                        visit.person = keeper;
                    }
                }
                self.profile_history.dedup_by_key(|visit| visit.person);
                self.close_merge(window, cx);
                if self.review_active() {
                    self.refresh_tree_review();
                } else {
                    self.reset_profile_view();
                    self.open_profile(keeper, window, cx);
                }
                self.file_message(
                    "Profiles merged",
                    "You can undo this edit from the tree menu.".into(),
                    window,
                    cx,
                );
            }
            Err(error) => {
                if let Some(dialog) = &mut self.merge_dialog {
                    dialog.preview = Some(preview);
                    dialog.error = Some(error);
                }
                cx.notify();
            }
        }
    }

    pub fn undo_merge_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.gallery_pending
            && self.source_document_pending.is_none()
            && matches!(
                self.edit_history.next_edit(Direction::Undo),
                Some(Edit::Merge { .. })
            )
        {
            self.dismiss_file(window, cx);
            self.step_edit_history(Direction::Undo, window, cx);
        }
    }

    fn find_duplicate(&self, anchor: &Person, dialog: &MergeDialog, cx: &mut Context<Self>) -> Div {
        let query = search_key(dialog.query.read(cx).value().trim());
        let family = self.family();
        let mut results = if query.is_empty() {
            related_candidates(family, anchor)
        } else {
            family
                .people
                .iter()
                .filter(|person| {
                    person.id != anchor.id
                        && (search_key(&person.name).contains(&query)
                            || search_key(&person.details.birth_name).contains(&query))
                })
                .collect::<Vec<_>>()
        };
        if !query.is_empty() {
            results.sort_by_cached_key(|person| (person.name.to_lowercase(), person.id));
        }
        let more = results.len() > 40;
        v_flex()
            .p_5()
            .gap_3()
            .child(title(anchor.name.clone(), 17.))
            .child(field(&dialog.query, Some(Icon::Search)))
            .child(eyebrow(if query.is_empty() {
                "Possible matches"
            } else {
                "Search results"
            }))
            .when(results.is_empty(), |body| {
                body.child(label(
                    "Search by name to compare another profile.",
                    13.,
                    MUTED,
                ))
            })
            .children(results.into_iter().take(40).map(|person| {
                let id = person.id;
                person_row("duplicate-candidate", person, false, false).on_click(cx.listener(
                    move |app, _, window, cx| {
                        if let Some(dialog) = &mut app.merge_dialog {
                            dialog.candidate = Some(id);
                            dialog.error = None;
                            dialog.focus.focus(window, cx);
                            cx.notify();
                        }
                    },
                ))
            }))
            .when(more, |body| {
                body.child(label("Refine the name to see more results.", 12., MUTED))
            })
    }

    fn merge_comparison(
        &self,
        left: &Person,
        right: &Person,
        dialog: &MergeDialog,
        cx: &mut Context<Self>,
    ) -> Div {
        let name_conflict = left.name.trim() != right.name.trim();
        let portrait_conflict =
            left.portrait.is_some() && right.portrait.is_some() && left.portrait != right.portrait;
        let primary_records: Vec<_> = EventKind::PRIMARY
            .into_iter()
            .filter(|&kind| {
                matches!(kind, EventKind::Birth | EventKind::Death)
                    || left.has_primary_event(kind)
                    || right.has_primary_event(kind)
            })
            .map(|kind| (kind, conflicting_primary(left, right, kind)))
            .collect();
        h_flex()
            .items_start()
            .p_5()
            .gap_3()
            .children([left, right].into_iter().map(|person| {
                let id = person.id;
                let is_keeper = dialog.keeper == id;
                let family = self.family();
                let links = [
                    (
                        "Parents",
                        person
                            .parents
                            .iter()
                            .filter_map(|&id| family.get(id))
                            .collect::<Vec<_>>(),
                    ),
                    ("Partners", family.partners_of(id).collect()),
                    ("Children", family.children_of(id).collect()),
                ];
                let sources = person.all_citations().count()
                    + family
                        .relationship_events_for(id)
                        .map(|(_, record)| record.event.citations.len())
                        .sum::<usize>();
                let photos = person.profile.photos.len() + usize::from(person.portrait.is_some());
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .p_3()
                    .rounded(px(8.))
                    .bg(rgb(BASE))
                    .border_1()
                    .border_color(rgb(if is_keeper { ACCENT } else { LINE }))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(person_avatar(person, 54., false))
                            .child(title(person.name.clone(), 16.).flex_1().min_w_0()),
                    )
                    .child(
                        button(
                            ("choose-merge-profile", id),
                            if is_keeper {
                                "Profile to keep"
                            } else {
                                "Keep this profile"
                            },
                            Some(if is_keeper { Icon::Check } else { Icon::Person }),
                            is_keeper,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(dialog) = &mut app.merge_dialog
                                && dialog.keeper != id
                            {
                                dialog.keeper = id;
                                dialog.choices = MergeChoices::default();
                                dialog.error = None;
                                cx.notify();
                            }
                        })),
                    )
                    .when(name_conflict || portrait_conflict, |column| {
                        column.child(
                            h_flex()
                                .flex_wrap()
                                .gap_1()
                                .when(name_conflict, |row| {
                                    row.child(IdentityField::Name.choice(id, dialog, cx))
                                })
                                .when(portrait_conflict, |row| {
                                    row.child(IdentityField::Portrait.choice(id, dialog, cx))
                                }),
                        )
                    })
                    .children(primary_records.iter().map(|&(kind, conflict)| {
                        self.merge_fact(person, kind, conflict, dialog, cx)
                    }))
                    .children(
                        links
                            .into_iter()
                            .filter(|(_, relatives)| !relatives.is_empty())
                            .map(|(heading, relatives)| {
                                let names = relatives
                                    .iter()
                                    .take(4)
                                    .map(|person| person.name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                let names = if relatives.len() > 4 {
                                    format!("{names}, and {} more", relatives.len() - 4)
                                } else {
                                    names
                                };
                                v_flex()
                                    .gap_1()
                                    .child(eyebrow(heading))
                                    .child(label(names, 12., SECONDARY))
                            }),
                    )
                    .child(label(
                        format!("{sources} citations · {photos} photos"),
                        12.,
                        MUTED,
                    ))
            }))
    }

    fn merge_fact(
        &self,
        person: &Person,
        kind: EventKind,
        conflict: bool,
        dialog: &MergeDialog,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = person.id;
        let event = person
            .event(crate::life::EventKey::Primary(kind))
            .unwrap_or_default();
        let selected = dialog.choices.uses_other(kind) == (dialog.keeper != id);
        let scope = CitationScope::for_primary(kind);
        let citations: Vec<_> = person
            .citations
            .iter()
            .filter(|citation| Some(citation.scope) == scope)
            .collect();
        let count = citations.len();
        v_flex()
            .gap_1()
            .child(eyebrow(kind.label()))
            .when(!event.title.is_empty(), |detail| {
                detail.child(label(event.title, 13., TEXT))
            })
            .when(!event.date.is_empty() || kind.unique(), |detail| {
                let date = if event.date.is_empty() {
                    "Date unknown".into()
                } else {
                    event.date
                };
                detail.child(label(date, 13., TEXT))
            })
            .when(!event.place.is_empty(), |detail| {
                detail.child(label(event.place, 12., SECONDARY))
            })
            .when(
                !kind.unique() && !person.has_primary_event(kind),
                |detail| detail.child(label("No record", 12., MUTED)),
            )
            .when(dialog.show_evidence, |detail| {
                detail
                    .when(!event.note.is_empty(), |detail| {
                        detail.child(label(event.note, 12., SECONDARY))
                    })
                    .children(citations.into_iter().filter_map(|citation| {
                        let source = self.family().source(citation.source)?;
                        let locator = [
                            Some(citation.locator.as_str()).filter(|value| !value.is_empty()),
                            citation.quality.map(|_| quality_name(citation.quality)),
                        ]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" · ");
                        let card = v_flex()
                            .relative()
                            .gap_1()
                            .p_2()
                            .rounded(px(6.))
                            .bg(rgb(PANEL))
                            .child(title(source.title.clone(), 12.))
                            .when(!locator.is_empty(), |card| {
                                card.child(label(locator, 12., SECONDARY))
                            })
                            .when(!citation.transcription.is_empty(), |card| {
                                card.child(field_label(
                                    "Transcription",
                                    label(citation.transcription.clone(), 12., TEXT),
                                ))
                            })
                            .when(!citation.note.is_empty(), |card| {
                                card.child(field_label(
                                    "Research note",
                                    label(citation.note.clone(), 12., SECONDARY),
                                ))
                            });
                        #[cfg(all(test, target_os = "windows"))]
                        let card = card.child(crate::windows_ui_tests::target(format!(
                            "merge-evidence-{}-{id}",
                            kind.label()
                        )));
                        Some(card)
                    }))
            })
            .when(!dialog.show_evidence && count != 0, |detail| {
                detail.child(label(
                    if count == 1 {
                        "1 citation".into()
                    } else {
                        format!("{count} citations")
                    },
                    12.,
                    MUTED,
                ))
            })
            .when(conflict, |detail| {
                detail.child(
                    button(
                        (kind.label(), id),
                        if selected {
                            "Primary record"
                        } else {
                            "Use this record"
                        },
                        selected.then_some(Icon::Check),
                        selected,
                    )
                    .h(px(28.))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(dialog) = &mut app.merge_dialog {
                            let use_other = dialog.keeper != id;
                            dialog.choices.select(kind, use_other);
                            dialog.error = None;
                            cx.notify();
                        }
                    })),
                )
            })
    }

    pub fn merge_overlay(&self, dialog: &MergeDialog, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if let Some(reviewed) = &dialog.preview {
            let preview = &reviewed.preview;
            let name = preview
                .family
                .get(dialog.keeper)
                .map(|person| person.name.clone())
                .unwrap_or_default();
            v_flex()
                .p_5()
                .gap_3()
                .child(title(format!("Keep {name}"), 17.))
                .child(label(
                    "Family links, events, photos, and sources will be combined in this profile.",
                    13.,
                    SECONDARY,
                ))
                .when(preview.report.alternate_facts > 0, |body| {
                    body.child(label(
                        format!(
                            "{} conflicting facts or names will remain in the profile.",
                            preview.report.alternate_facts
                        ),
                        13.,
                        SECONDARY,
                    ))
                })
                .when(preview.report.parent_conflicts > 0, |body| {
                    body.child(label(
                        format!(
                            "{} parent-type conflicts will be recorded on the affected profiles.",
                            preview.report.parent_conflicts
                        ),
                        13.,
                        SECONDARY,
                    ))
                })
        } else if let Some((anchor, candidate)) = self
            .family()
            .get(dialog.anchor)
            .zip(dialog.candidate.and_then(|id| self.family().get(id)))
        {
            self.merge_comparison(anchor, candidate, dialog, cx)
        } else {
            self.family()
                .get(dialog.anchor)
                .map_or_else(div, |anchor| self.find_duplicate(anchor, dialog, cx))
        };
        let footer = dialog_footer()
            .when(dialog.candidate.is_some(), |row| {
                row.child(
                    button("back-merge", "Back", Some(Icon::Back), false).on_click(cx.listener(
                        |app, _, window, cx| {
                            if let Some(dialog) = &mut app.merge_dialog {
                                if dialog.preview.take().is_none() {
                                    dialog.candidate = None;
                                    dialog.keeper = dialog.anchor;
                                    dialog.choices = MergeChoices::default();
                                    dialog.show_evidence = false;
                                    dialog.query.read(cx).focus_handle(cx).focus(window, cx);
                                }
                                dialog.error = None;
                                cx.notify();
                            }
                        },
                    )),
                )
            })
            .when(
                dialog.candidate.is_some() && dialog.preview.is_none(),
                |row| {
                    row.child(
                        button(
                            "toggle-merge-evidence",
                            if dialog.show_evidence {
                                "Hide evidence"
                            } else {
                                "Show evidence"
                            },
                            Some(Icon::Document),
                            false,
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(dialog) = &mut app.merge_dialog {
                                dialog.show_evidence = !dialog.show_evidence;
                                cx.notify();
                            }
                        })),
                    )
                },
            )
            .child(div().flex_1())
            .when(dialog.candidate.is_some(), |row| {
                row.child(
                    button(
                        "review-merge",
                        if dialog.preview.is_some() {
                            "Merge profiles"
                        } else {
                            "Review merge"
                        },
                        None,
                        true,
                    )
                    .on_click(cx.listener(|app, _, window, cx| {
                        if app
                            .merge_dialog
                            .as_ref()
                            .is_some_and(|dialog| dialog.preview.is_some())
                        {
                            app.commit_merge(window, cx);
                        } else {
                            app.review_merge(window, cx);
                        }
                    })),
                )
            });
        let width = if dialog.candidate.is_some() && dialog.preview.is_none() {
            700.
        } else {
            520.
        };
        dialog_overlay("merge-overlay", cx).child(
            dialog_surface("merge-dialog", "Merge duplicate profiles", width)
                .child(
                    dialog_header("Merge duplicate profiles").child(
                        icon_button("close-merge", Icon::Close, "Close merge review").on_click(
                            cx.listener(|app, _, window, cx| app.close_merge(window, cx)),
                        ),
                    ),
                )
                .child(dialog_scroll("merge-content", body))
                .when_some(dialog.error.clone(), |dialog, error| {
                    dialog.child(label(error, 13., ACCENT).px_5())
                })
                .child(footer)
                .focus_trap("merge-focus", &dialog.focus),
        )
    }
}

impl MergeDialog {
    fn other(&self) -> Option<PersonId> {
        let candidate = self.candidate?;
        Some(if self.keeper == self.anchor {
            candidate
        } else {
            self.anchor
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ReviewedMerge;
    use crate::{
        merge::{MergePreview, MergeReport},
        model::Family,
    };

    #[test]
    fn rejects_a_review_after_an_intervening_edit_or_pending_photo() {
        let reviewed = ReviewedMerge {
            revision: 4,
            preview: MergePreview {
                family: Family::default(),
                report: MergeReport::default(),
            },
        };
        assert!(reviewed.is_current(4, false));
        assert!(!reviewed.is_current(5, false));
        assert!(!reviewed.is_current(4, true));
    }
}
