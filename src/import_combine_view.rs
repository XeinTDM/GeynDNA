use std::collections::HashSet;

use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use super::{FileWorkflow, Incoming};
use crate::{
    Geyn, Workspace,
    model::{Family, Person, PersonId, RelativeKind},
    person_search::search_key,
    relationships::ParentKind,
    tree_import::{
        ImportConnection, ImportMatch, SuggestedMatch, TreeImport, suggest_import_matches,
    },
    ui::*,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Separate,
    SamePerson,
    Relative,
}

pub(super) struct CombineDraft {
    mode: Mode,
    current: Option<PersonId>,
    imported: Option<PersonId>,
    current_query: Entity<InputState>,
    imported_query: Entity<InputState>,
    kind: RelativeKind,
    parent_kind: ParentKind,
    matches: Vec<ImportMatch>,
    suggestions: Option<Vec<SuggestedMatch>>,
    show_suggestions: bool,
    suggestion_limit: usize,
    preview: Option<(u64, TreeImport)>,
}

const SUGGESTIONS_PER_PAGE: usize = 12;

impl CombineDraft {
    fn pending_match(&self) -> Result<Option<ImportMatch>, &'static str> {
        match (self.current, self.imported) {
            (None, None) => Ok(None),
            (Some(existing), Some(incoming)) => {
                if self
                    .matches
                    .iter()
                    .any(|pair| pair.existing == existing || pair.incoming == incoming)
                {
                    return Err("Each profile can be used in only one match.");
                }
                Ok(Some(ImportMatch { existing, incoming }))
            }
            _ => Err("Choose both profiles to complete this match."),
        }
    }

    fn connection(&self) -> Result<ImportConnection, &'static str> {
        match self.mode {
            Mode::Separate => Ok(ImportConnection::Separate),
            Mode::SamePerson => {
                let mut matches = self.matches.clone();
                matches.extend(self.pending_match()?);
                Ok(ImportConnection::Matches(matches))
            }
            Mode::Relative => Ok(ImportConnection::Relative {
                existing: self
                    .current
                    .ok_or("Choose a person from the current tree.")?,
                incoming: self
                    .imported
                    .ok_or("Choose a person from the imported file.")?,
                kind: self.kind,
                parent_kind: self.parent_kind,
            }),
        }
    }
}

fn people_query(
    label: &'static str,
    window: &mut Window,
    cx: &mut Context<Geyn>,
) -> Entity<InputState> {
    let input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder("Name, year, or birthplace…");
        input.set_accessibility(
            InputAccessibility::new(Some(Role::SearchInput)).with_label(Some(label.into())),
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
    pub(super) fn can_combine_import(&self) -> bool {
        !self.show_welcome
            && self.current_load_error().is_none()
            && match self.workspace {
                Workspace::Sample => false,
                Workspace::Personal => self.data_file.is_some(),
                Workspace::Named(_) => self.library.is_some(),
            }
    }

    pub(super) fn begin_combine_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_combine_import() {
            return;
        }
        if let Some(FileWorkflow::Draft(draft)) = &mut self.file_workflow
            && draft
                .incoming
                .as_ref()
                .is_some_and(|tree| !tree.recovery && !tree.family.people.is_empty())
        {
            draft.combine = Some(Box::new(CombineDraft {
                mode: Mode::Separate,
                current: None,
                imported: None,
                current_query: people_query("Find someone in the current tree", window, cx),
                imported_query: people_query("Find someone in the imported file", window, cx),
                kind: RelativeKind::Child,
                parent_kind: ParentKind::Unspecified,
                matches: Vec::new(),
                suggestions: None,
                show_suggestions: false,
                suggestion_limit: SUGGESTIONS_PER_PAGE,
                preview: None,
            }));
            draft.error = None;
            self.file_focus.focus(window, cx);
            cx.notify();
        }
    }

    fn set_combine_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_combine_import(|draft| draft.mode = mode, cx);
        if mode != Mode::SamePerson {
            return;
        }
        let Some(FileWorkflow::Draft(draft)) = &self.file_workflow else {
            return;
        };
        let (Some(incoming), Some(combine)) = (&draft.incoming, &draft.combine) else {
            return;
        };
        if combine.suggestions.is_some() {
            return;
        }
        let incoming = incoming.family.clone();
        let current = self.family().clone();
        let draft = self.file_workflow.take();
        self.run_transfer(
            "Finding possible matches",
            "Comparing names and birth records…",
            move |job| {
                job.check().map_err(|error| error.to_string())?;
                Ok(suggest_import_matches(&current, &incoming))
            },
            move |app, result, window, cx| {
                app.file_workflow = draft;
                if let Some(FileWorkflow::Draft(draft)) = &mut app.file_workflow
                    && let Some(combine) = &mut draft.combine
                {
                    match result {
                        Ok(suggestions) => combine.suggestions = Some(suggestions),
                        Err(error) => draft.error = Some(error),
                    }
                }
                app.file_focus.focus(window, cx);
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn accept_suggested_match(&mut self, pair: ImportMatch, cx: &mut Context<Self>) {
        self.edit_combine_import(
            |draft| {
                if draft.mode != Mode::SamePerson
                    || draft.matches.iter().any(|other| {
                        other.existing == pair.existing || other.incoming == pair.incoming
                    })
                {
                    return;
                }
                if draft.current == Some(pair.existing) || draft.imported == Some(pair.incoming) {
                    draft.current = None;
                    draft.imported = None;
                }
                draft.matches.push(pair);
            },
            cx,
        );
    }

    fn add_import_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Draft(draft)) = &mut self.file_workflow
            && let Some(combine) = &mut draft.combine
        {
            match combine.pending_match() {
                Ok(Some(pair)) => {
                    combine.matches.push(pair);
                    combine.current = None;
                    combine.imported = None;
                    combine
                        .current_query
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    combine
                        .imported_query
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    combine
                        .current_query
                        .read(cx)
                        .focus_handle(cx)
                        .focus(window, cx);
                    draft.error = None;
                }
                Ok(None) => draft.error = Some("Choose both profiles to add a match.".into()),
                Err(error) => draft.error = Some(error.into()),
            }
            cx.notify();
        }
    }

    fn edit_combine_import(
        &mut self,
        change: impl FnOnce(&mut CombineDraft),
        cx: &mut Context<Self>,
    ) {
        if let Some(FileWorkflow::Draft(draft)) = &mut self.file_workflow
            && let Some(combine) = &mut draft.combine
        {
            combine.preview = None;
            draft.error = None;
            change(combine);
            cx.notify();
        }
    }

    fn back_combine_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Draft(draft)) = &mut self.file_workflow {
            if draft
                .combine
                .as_mut()
                .is_some_and(|combine| combine.preview.take().is_some())
            {
                self.file_focus.focus(window, cx);
            } else {
                draft.combine = None;
                draft.name.read(cx).focus_handle(cx).focus(window, cx);
            }
            draft.error = None;
            cx.notify();
        }
    }

    fn preview_combine_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Draft(draft)) = &self.file_workflow else {
            return;
        };
        let (Some(incoming), Some(combine)) = (&draft.incoming, &draft.combine) else {
            return;
        };
        let connection = match combine.connection() {
            Ok(connection) => connection,
            Err(error) => {
                if let Some(FileWorkflow::Draft(draft)) = &mut self.file_workflow {
                    draft.error = Some(error.into());
                    cx.notify();
                }
                return;
            }
        };
        let current = self.family().clone();
        let incoming = incoming.family.clone();
        let revision = self.family_revision;
        let draft = self.file_workflow.take();
        self.run_transfer(
            "Preparing import review",
            "Matching records and linking families…",
            move |job| {
                job.check().map_err(|error| error.to_string())?;
                current
                    .preview_tree_import(&incoming, connection)
                    .map_err(str::to_owned)
            },
            move |app, result, window, cx| {
                app.file_workflow = draft;
                if let Some(FileWorkflow::Draft(draft)) = &mut app.file_workflow
                    && let Some(combine) = &mut draft.combine
                {
                    match result {
                        Ok(preview) => {
                            combine.preview = Some((revision, preview));
                            draft.error = None;
                        }
                        Err(error) => draft.error = Some(error),
                    }
                }
                app.file_focus.focus(window, cx);
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn commit_combine_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_combine_import() {
            return;
        }
        let path = self.workspace_save_path();
        let Some(FileWorkflow::Draft(draft)) = &mut self.file_workflow else {
            return;
        };
        let Some(combine) = &mut draft.combine else {
            return;
        };
        let Some((revision, preview)) = &combine.preview else {
            return;
        };
        if *revision != self.family_revision {
            combine.preview = None;
            draft.error = Some("The current tree changed. Review the import again.".into());
            cx.notify();
            return;
        }
        if self.gallery_pending || self.source_document_pending.is_some() {
            draft.error = Some("Wait for the current photo or scan import to finish.".into());
            cx.notify();
            return;
        }
        let focus = preview.focus;
        let mode = combine.mode;
        let mut family = preview.family.clone();
        let path = match path {
            Ok(path) => path,
            Err(error) => {
                draft.error = Some(error);
                cx.notify();
                return;
            }
        };
        let expected = self.family().clone();
        family.reserve_removed_person_ids(&expected);
        let initial = self.initial_family();
        let mut saved_revision = self.save_revision;
        let draft = self.file_workflow.take();
        self.run_transfer(
            "Adding people to the tree",
            "Preparing the local tree…",
            move |job| {
                let notice = crate::storage::save_if_unchanged_with_revision(
                    &expected,
                    &family,
                    &path,
                    initial,
                    || job.commit(),
                    Some(&mut saved_revision),
                )
                .map_err(|error| format!("Could not save your changes. {error}"))?;
                Ok((family, saved_revision, notice))
            },
            move |app, result, window, cx| match result {
                Ok((family, saved_revision, notice)) => {
                    let changed = app.family() != &family;
                    let previous = app.install_saved_family(family, saved_revision, notice);
                    if changed {
                        app.edit_history
                            .record(previous, crate::edit_history::Edit::Standard("tree import"));
                    }
                    app.finish_file(window, cx);
                    if mode == Mode::Separate {
                        app.show_family_group(focus, window, cx);
                    } else {
                        app.open_profile(focus, window, cx);
                    }
                }
                Err(error) => {
                    app.file_workflow = draft;
                    if let Some(FileWorkflow::Draft(draft)) = &mut app.file_workflow {
                        draft.error = Some(error);
                    }
                    app.file_focus.focus(window, cx);
                    cx.notify();
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn combine_import_content(
        &self,
        incoming: &Incoming,
        combine: &CombineDraft,
        error: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let review = combine.preview.as_ref().map(|(_, preview)| preview);
        let content = if let Some(review) = review {
            self.combined_import_summary(incoming, combine, review, cx)
        } else {
            self.combine_import_options(incoming, combine, cx)
        };
        v_flex()
            .min_h_0()
            .child(
                div()
                    .id("combine-import-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .p_4()
                            .gap_3()
                            .child(label(
                                format!("{} → {}", incoming.file, self.family_name()),
                                13.,
                                SECONDARY,
                            ))
                            .child(content)
                            .when(review.is_some(), |body| {
                                body.child(self.incoming_transfer_review(incoming))
                            })
                            .when_some(error, |body, error| {
                                body.child(label(error.to_owned(), 13., ACCENT))
                            }),
                    ),
            )
            .child(
                h_flex()
                    .justify_end()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .p_4()
                    .gap_2()
                    .child(
                        button("back-combine-import", "Back", Some(Icon::Back), false).on_click(
                            cx.listener(|app, _, window, cx| app.back_combine_import(window, cx)),
                        ),
                    )
                    .child(if review.is_some() {
                        button("commit-combine-import", "Add to tree", None, true).on_click(
                            cx.listener(|app, _, window, cx| app.commit_combine_import(window, cx)),
                        )
                    } else {
                        button("preview-combine-import", "Review changes", None, true).on_click(
                            cx.listener(|app, _, window, cx| {
                                app.preview_combine_import(window, cx)
                            }),
                        )
                    }),
            )
    }

    fn combine_import_options(
        &self,
        incoming: &Incoming,
        combine: &CombineDraft,
        cx: &mut Context<Self>,
    ) -> Div {
        v_flex().gap_3()
            .when(!self.family().people.is_empty(), |body| {
                body.child(
                    h_flex().gap_2().flex_wrap().children([
                        (Mode::Separate, "Keep as a separate group"),
                        (Mode::SamePerson, "Match existing profiles"),
                        (Mode::Relative, "Connect a relative"),
                    ].into_iter().enumerate().map(|(index, (mode, name))| {
                        button(("combine-mode", index), name, None, combine.mode == mode)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.set_combine_mode(mode, window, cx)
                            }))
                    })).when(combine.mode == Mode::SamePerson, |row| {
                        row.child(button("toggle-import-suggestions", "Suggested matches", Some(Icon::ChevronDown), combine.show_suggestions)
                            .ml_auto().on_click(cx.listener(|app, _, _, cx| {
                                app.edit_combine_import(|draft| draft.show_suggestions = !draft.show_suggestions, cx);
                            })))
                    }),
                )
            })
            .when(combine.mode == Mode::Separate, |body| {
                body.child(label(
                    "The imported people keep their links to one another. You can connect them to this tree later.",
                    13., SECONDARY,
                ))
            })
            .when(combine.mode == Mode::SamePerson && combine.show_suggestions, |body| {
                body.child(self.import_suggestions(incoming, combine, cx))
            })
            .when(combine.mode != Mode::Separate, |body| {
                body.child(h_flex().gap_3().items_start()
                    .child(combine_person_picker(self.family(), &incoming.family, combine, false, cx))
                    .child(combine_person_picker(&incoming.family, self.family(), combine, true, cx)))
            })
            .when(combine.mode == Mode::SamePerson, |body| {
                body.child(
                    h_flex().gap_2().justify_end()
                        .when(combine.current.is_some() || combine.imported.is_some(), |row| {
                            row.child(button("clear-import-match", "Clear selection", None, false)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.edit_combine_import(|draft| {
                                        draft.current = None;
                                        draft.imported = None;
                                    }, cx);
                                })))
                        })
                        .child(button("add-import-match", "Add match", Some(Icon::Plus), false)
                            .on_click(cx.listener(|app, _, window, cx| app.add_import_match(window, cx)))),
                )
                .when(!combine.matches.is_empty(), |body| {
                    body.child(title(format!("{} selected {}", combine.matches.len(),
                        if combine.matches.len() == 1 { "match" } else { "matches" }), 14.))
                        .children(combine.matches.iter().filter_map(|pair| {
                            self.match_row(incoming, *pair, true, cx)
                        }))
                })
            })
            .when(combine.mode == Mode::Relative, |body| {
                body.child(
                    v_flex().gap_2().child(eyebrow("The imported person is their…"))
                        .child(h_flex().gap_2().children(RelativeKind::ALL.into_iter().enumerate()
                            .map(|(index, kind)| {
                                button(("combine-relative", index), kind.label(), None, combine.kind == kind)
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.edit_combine_import(|draft| draft.kind = kind, cx)
                                    }))
                            })))
                        .when(combine.kind != RelativeKind::Partner, |body| {
                            body.child(
                                div().flex().flex_wrap().gap_1()
                                    .children(ParentKind::ALL.into_iter().enumerate().map(|(index, kind)| {
                                        button(("combine-parent-type", index), kind.label(), None, combine.parent_kind == kind)
                                            .h(px(28.))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                app.edit_combine_import(|draft| draft.parent_kind = kind, cx)
                                            }))
                                    })),
                            )
                        }),
                )
            })
    }

    fn import_suggestions(
        &self,
        incoming: &Incoming,
        combine: &CombineDraft,
        cx: &mut Context<Self>,
    ) -> Div {
        let existing: HashSet<_> = combine.matches.iter().map(|pair| pair.existing).collect();
        let imported: HashSet<_> = combine.matches.iter().map(|pair| pair.incoming).collect();
        let available = || {
            combine
                .suggestions
                .as_deref()
                .unwrap_or_default()
                .iter()
                .filter(|candidate| {
                    !existing.contains(&candidate.pair.existing)
                        && !imported.contains(&candidate.pair.incoming)
                })
        };
        let count = available().count();
        v_flex().child(v_flex().id("import-suggestions").max_h(px(218.)).overflow_y_scroll().gap_2()
                    .when(count == 0, |list| {
                        list.child(label("No suggestions available. Use the profile pickers to match people manually.", 13., SECONDARY))
                    })
                    .children(available().take(combine.suggestion_limit).enumerate().filter_map(|(index, candidate)| {
                        let pair = candidate.pair;
                        let evidence = if candidate.ambiguous {
                            format!("{} · Multiple candidates", candidate.reason)
                        } else {
                            candidate.reason.to_owned()
                        };
                        Some(v_flex().gap_1().p_2().rounded(px(7.)).bg(rgb(BASE))
                            .child(self.match_row(incoming, pair, false, cx)?)
                            .child(h_flex().gap_2().justify_between().px_2()
                                .child(label(evidence, 12., SECONDARY).min_w_0())
                                .child(button(("add-suggested-import-match", index), "Add match", Some(Icon::Plus), false)
                                    .flex_shrink_0().on_click(cx.listener(move |app, _, _, cx| app.accept_suggested_match(pair, cx))))))
                    }))
                    .when(count > combine.suggestion_limit, |list| {
                        list.child(button("show-more-import-suggestions", "Show more", None, false).self_start()
                            .on_click(cx.listener(|app, _, _, cx| app.edit_combine_import(|draft| draft.suggestion_limit += SUGGESTIONS_PER_PAGE, cx))))
                    }))
    }

    fn combined_import_summary(
        &self,
        incoming: &Incoming,
        combine: &CombineDraft,
        review: &TreeImport,
        cx: &mut Context<Self>,
    ) -> Div {
        let choice = combine
            .current
            .and_then(|id| self.family().get(id))
            .zip(combine.imported.and_then(|id| incoming.family.get(id)));
        v_flex().gap_3()
            .child(title("Review changes", 18.))
            .child(label(format!(
                "{} new {} · {} imported {}",
                review.added_people,
                if review.added_people == 1 { "person" } else { "people" },
                review.added_sources,
                if review.added_sources == 1 { "source" } else { "sources" },
            ), 14., SECONDARY))
            .when(combine.mode == Mode::SamePerson, |body| {
                let matches: Vec<_> = combine.matches.iter().copied()
                    .chain(combine.pending_match().ok().flatten()).collect();
                body.child(title(format!("{} {} with current profiles", matches.len(),
                    if matches.len() == 1 { "match" } else { "matches" }), 15.))
                    .children(matches.into_iter().filter_map(|pair| {
                        self.match_row(incoming, pair, false, cx)
                    }))
                    .child(label("Current profiles keep their preferred dates. Conflicting facts stay available in their timelines.", 13., SECONDARY))
            })
            .when(combine.mode == Mode::Relative, |body| {
                body.when_some(choice, |body, (existing, imported)| {
                    body.child(title(format!("Link {} as {} of {}", imported.name, combine.kind.label().to_lowercase(), existing.name), 15.))
                })
            })
            .when_some(review.merge.as_ref(), |body, merge| {
                body.when(merge.alternate_facts > 0, |body| {
                    body.child(label(format!("{} alternate facts retained", merge.alternate_facts), 13., SECONDARY))
                }).when(merge.parent_conflicts > 0, |body| {
                    body.child(label(format!("{} parent links have conflicting types. Review these links after import.", merge.parent_conflicts), 13., ACCENT))
                })
            })
    }

    fn match_row(
        &self,
        incoming: &Incoming,
        pair: ImportMatch,
        removable: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let current = self.family().get(pair.existing)?;
        let imported = incoming.family.get(pair.incoming)?;
        Some(
            h_flex()
                .gap_3()
                .p_2()
                .rounded(px(7.))
                .bg(rgb(BASE))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(eyebrow("Current"))
                        .child(title(person_description(current), 13.)),
                )
                .child(icon(Icon::Back, 15., MUTED))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(eyebrow("Imported"))
                        .child(title(person_description(imported), 13.)),
                )
                .when(removable, |row| {
                    row.child(
                        icon_button(
                            ("remove-import-match", pair.existing as usize),
                            Icon::Close,
                            "Remove this match",
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.edit_combine_import(
                                |draft| {
                                    draft
                                        .matches
                                        .retain(|candidate| candidate.existing != pair.existing);
                                },
                                cx,
                            );
                        })),
                    )
                }),
        )
    }
}

fn combine_person_picker(
    family: &Family,
    counterpart_family: &Family,
    combine: &CombineDraft,
    imported: bool,
    cx: &mut Context<Geyn>,
) -> Div {
    let (heading, input, selection, button_id) = if imported {
        (
            "In the imported file",
            &combine.imported_query,
            combine.imported,
            "combine-imported-person",
        )
    } else {
        (
            "In the current tree",
            &combine.current_query,
            combine.current,
            "combine-current-person",
        )
    };
    let query = search_key(&input.read(cx).value());
    let assigned: std::collections::HashSet<_> = combine
        .matches
        .iter()
        .filter_map(|pair| {
            (combine.mode == Mode::SamePerson).then_some(if imported {
                pair.incoming
            } else {
                pair.existing
            })
        })
        .collect();
    let matches = || {
        family.people.iter().filter(|person| {
            Some(person.id) != selection
                && !assigned.contains(&person.id)
                && matches_person(person, &query)
        })
    };
    let counterpart = if imported {
        combine.current
    } else {
        combine.imported
    };
    let preferred = if combine.mode == Mode::SamePerson && query.is_empty() {
        counterpart
            .and_then(|id| counterpart_family.get(id))
            .map(|person| search_key(&person.name))
    } else {
        None
    };
    let suggested: Vec<_> =
        preferred
            .filter(|name| !name.is_empty())
            .map_or_else(Vec::new, |name| {
                matches()
                    .filter(|person| search_key(&person.name) == name)
                    .take(4)
                    .collect()
            });
    let selected = selection.and_then(|id| family.get(id));
    let remaining = 4_usize.saturating_sub(suggested.len());
    let other = matches()
        .filter(|person| !suggested.iter().any(|candidate| candidate.id == person.id))
        .take(remaining);
    let list: Vec<_> = selected
        .into_iter()
        .chain(suggested.iter().copied())
        .chain(other)
        .collect();
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .p_3()
        .rounded(px(7.))
        .bg(rgb(BASE))
        .child(title(heading, 14.))
        .child(field(input, Some(Icon::Search)))
        .when(list.is_empty(), |body| {
            body.child(label("No matching people.", 13., SECONDARY))
        })
        .children(list.into_iter().map(|person| {
            let id = person.id;
            button(
                (button_id, id as usize),
                person_description(person),
                (selection == Some(id)).then_some(Icon::Check),
                selection == Some(id),
            )
            .justify_start()
            .overflow_hidden()
            .h(px(31.))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.edit_combine_import(
                    |draft| {
                        if imported {
                            draft.imported = Some(id);
                        } else {
                            draft.current = Some(id);
                        }
                    },
                    cx,
                )
            }))
        }))
}

fn person_description(person: &Person) -> String {
    if person.place.is_empty() {
        format!("{} · {}", person.name, person.lifespan())
    } else {
        format!("{} · {} · {}", person.name, person.lifespan(), person.place)
    }
}

fn matches_person(person: &Person, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let details = search_key(&person_description(person));
    if query.split_whitespace().all(|term| details.contains(term)) {
        return true;
    }
    person.searchable_names().any(|(name, _)| {
        let name = search_key(name);
        query
            .split_whitespace()
            .all(|term| details.contains(term) || name.contains(term))
    })
}
