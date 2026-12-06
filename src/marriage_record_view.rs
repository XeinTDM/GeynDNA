use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    life::{EventKind, LifeEvent},
    marriage_record::{FactAction, MarriageRecord, MarriageReview},
    model::{Person, PersonId},
    person_search::search_key,
    ui::*,
    views::person_row,
};

pub(crate) struct MarriageDraft {
    spouses: [SpouseDraft; 2],
    date: Entity<InputState>,
    place: Entity<InputState>,
    locator: Entity<InputState>,
    pub review: Option<(u64, MarriageReview)>,
}

struct SpouseDraft {
    person: Option<PersonId>,
    query: Entity<InputState>,
    residence: Entity<InputState>,
    limit: usize,
}

const SPOUSE_MATCH_PAGE: usize = 8;

fn input(
    name: &'static str,
    placeholder: &'static str,
    value: &str,
    window: &mut Window,
    cx: &mut Context<Geyn>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut field = InputState::new(window, cx).placeholder(placeholder);
        field.set_accessibility(
            InputAccessibility::new(Some(Role::TextInput)).with_label(Some(name.into())),
        );
        field.set_value(value, window, cx);
        field
    })
}

fn recorded_details(event: &LifeEvent) -> String {
    match (event.date.as_str(), event.place.as_str()) {
        ("", "") => "Date and place unspecified".into(),
        ("", place) => format!("Date unspecified · {place}"),
        (date, "") => format!("{date} · Place unspecified"),
        (date, place) => format!("{date} · {place}"),
    }
}

fn profile_details(person: &Person) -> String {
    [person.born.as_str(), person.place.as_str()]
        .into_iter()
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

impl MarriageDraft {
    pub fn new(locator: &str, window: &mut Window, cx: &mut Context<Geyn>) -> Self {
        let spouses = [
            (0, "Find first spouse", "First spouse residence"),
            (1, "Find second spouse", "Second spouse residence"),
        ]
        .map(|(index, name, residence)| {
            let query = input(name, "Search by name…", "", window, cx);
            cx.subscribe(&query, move |app, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(draft) = app.marriage_draft() {
                        draft.spouses[index].limit = SPOUSE_MATCH_PAGE;
                    }
                    cx.notify();
                }
            })
            .detach();
            SpouseDraft {
                person: None,
                query,
                residence: input(residence, "Address or place", "", window, cx),
                limit: SPOUSE_MATCH_PAGE,
            }
        });
        Self {
            spouses,
            date: input("Marriage date", "e.g. 3 May 1910", "", window, cx),
            place: input("Marriage place", "Parish or town", "", window, cx),
            locator: input(
                "Record reference",
                "Page or entry number",
                locator,
                window,
                cx,
            ),
            review: None,
        }
    }

    pub fn focus_spouse(&self, index: usize, window: &mut Window, cx: &mut App) {
        self.spouses[index]
            .query
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
    }

    fn focus_next_spouse_or_date(&self, window: &mut Window, cx: &mut App) {
        if let Some(index) = self
            .spouses
            .iter()
            .position(|spouse| spouse.person.is_none())
        {
            self.focus_spouse(index, window, cx);
        } else {
            self.date.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    pub fn select(&mut self, index: usize, person: Option<PersonId>) {
        self.spouses[index].person = person;
    }

    pub fn read(&self, cx: &App) -> Result<MarriageRecord, &'static str> {
        let [first, second] = &self.spouses;
        let read = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        Ok(MarriageRecord {
            spouses: [
                first.person.ok_or("Match the first spouse to a profile.")?,
                second
                    .person
                    .ok_or("Match the second spouse to a profile.")?,
            ],
            date: read(&self.date),
            place: read(&self.place),
            residences: [read(&first.residence), read(&second.residence)],
            locator: read(&self.locator),
        })
    }
}

impl Geyn {
    pub(crate) fn marriage_record_form(
        &self,
        draft: &MarriageDraft,
        cx: &mut Context<Self>,
    ) -> Div {
        let (body, footer) = if let Some((_, review)) = &draft.review {
            let included = review.facts.iter().any(|fact| fact.include);
            let mut spouses = review.spouses;
            spouses.sort_unstable();
            let add_partnership = !self.family().partnerships.contains(&spouses);
            let body = v_flex()
                .gap_3()
                .child(title("Review extracted facts", 17.))
                .when(!review.locator.is_empty(), |body| {
                    body.child(label(
                        format!("Citation · {}", review.locator),
                        13.,
                        SECONDARY,
                    ))
                })
                .children(review.facts.iter().enumerate().map(|(index, fact)| {
                    let people = fact
                        .people
                        .iter()
                        .filter_map(|&id| self.family().get(id))
                        .map(|person| person.name.as_str())
                        .collect::<Vec<_>>()
                        .join(" & ");
                    let action = match fact.action {
                        FactAction::Cite(_) => "Cite existing fact",
                        FactAction::Add => "Add fact and citation",
                        FactAction::Alternate => "Save as alternate and cite",
                    };
                    v_flex()
                        .gap_2()
                        .p_3()
                        .rounded(px(7.))
                        .bg(rgb(BASE))
                        .child(title(
                            format!("{} · {people}", fact.recorded.kind.label()),
                            14.,
                        ))
                        .when(
                            add_partnership
                                && fact.include
                                && fact.recorded.kind == EventKind::Marriage
                                && !matches!(fact.action, FactAction::Cite(_)),
                            |fact| {
                                fact.child(label(
                                    "Adds a partner link between these profiles.",
                                    12.,
                                    SECONDARY,
                                ))
                            },
                        )
                        .child(
                            h_flex()
                                .items_start()
                                .gap_3()
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .child(eyebrow("On this scan"))
                                        .child(label(recorded_details(&fact.recorded), 13., TEXT)),
                                )
                                .when(!fact.comparisons.is_empty(), |row| {
                                    row.child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(eyebrow("Already in tree"))
                                            .children(fact.comparisons.iter().map(|event| {
                                                v_flex()
                                                    .when(!event.title.is_empty(), |row| {
                                                        row.child(label(
                                                            event.title.clone(),
                                                            12.,
                                                            SECONDARY,
                                                        ))
                                                    })
                                                    .child(label(
                                                        recorded_details(event),
                                                        13.,
                                                        SECONDARY,
                                                    ))
                                            })),
                                    )
                                }),
                        )
                        .child(
                            button(
                                ("marriage-include-fact", index),
                                if fact.include {
                                    action
                                } else {
                                    "Skipped · Include fact"
                                },
                                fact.include.then_some(Icon::Check),
                                fact.include,
                            )
                            .aria_label(if fact.include {
                                format!("{action} for {people}. Activate to skip.")
                            } else {
                                format!("Include {} for {people}", fact.recorded.kind.label())
                            })
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    if let Some(draft) = app.marriage_draft()
                                        && let Some((_, review)) = &mut draft.review
                                        && let Some(fact) = review.facts.get_mut(index)
                                    {
                                        fact.include = !fact.include;
                                        cx.notify();
                                    }
                                },
                            )),
                        )
                }));
            let footer = h_flex()
                .gap_2()
                .justify_end()
                .child(
                    button("marriage-back-to-fields", "Back to details", None, false).on_click(
                        cx.listener(|app, _, window, cx| {
                            app.edit_marriage_record(window, cx);
                        }),
                    ),
                )
                .child(if included {
                    button("marriage-apply", "Save approved facts", None, true).on_click(
                        cx.listener(|app, _, window, cx| {
                            app.save_marriage_record(window, cx);
                        }),
                    )
                } else {
                    button("marriage-apply", "Save approved facts", None, false).opacity(0.5)
                });
            (body, footer)
        } else {
            let body = v_flex()
                .gap_3()
                .child(title("Extract marriage facts", 17.))
                .child(self.marriage_spouse_picker(draft, 0, cx))
                .child(self.marriage_spouse_picker(draft, 1, cx))
                .child(field_label("Marriage date", field(&draft.date, None)))
                .child(field_label("Marriage place", field(&draft.place, None)))
                .child(field_label("Record reference", field(&draft.locator, None)));
            let footer = h_flex().gap_2().justify_end().child(
                button("marriage-review", "Review facts", None, true).on_click(
                    cx.listener(|app, _, window, cx| app.review_marriage_record(window, cx)),
                ),
            );
            (body, footer)
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                v_flex()
                    .id(if draft.review.is_some() {
                        "marriage-review-scroll"
                    } else {
                        "marriage-form-scroll"
                    })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pr_2()
                    .child(body),
            )
            .child(footer.flex_shrink_0().flex_wrap().pt_2())
    }

    fn marriage_spouse_picker(
        &self,
        draft: &MarriageDraft,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let spouse = &draft.spouses[index];
        let heading = ["First spouse", "Second spouse"][index];
        let mut picker = v_flex().gap_1().child(eyebrow(heading));
        if let Some(person) = spouse.person.and_then(|id| self.family().get(id)) {
            picker = picker.child(
                h_flex()
                    .gap_2()
                    .child(title(person.name.clone(), 13.).flex_1())
                    .child(
                        button(("marriage-change-spouse", index), "Change", None, false).on_click(
                            cx.listener(move |app, _, window, cx| {
                                if let Some(draft) = app.marriage_draft() {
                                    draft.select(index, None);
                                    draft.focus_spouse(index, window, cx);
                                }
                                cx.notify();
                            }),
                        ),
                    ),
            );
        } else {
            let query = search_key(&spouse.query.read(cx).value());
            let excluded = draft.spouses[1 - index].person;
            let matches = self
                .family()
                .people
                .iter()
                .filter(|person| {
                    Some(person.id) != excluded
                        && (search_key(&person.name).contains(&query)
                            || person
                                .searchable_names()
                                .any(|(name, _)| search_key(name).contains(&query)))
                })
                .take(spouse.limit + 1)
                .collect::<Vec<_>>();
            let more_matches = matches.len() > spouse.limit;
            picker = picker.child(field(&spouse.query, Some(Icon::Search))).when(
                !query.is_empty(),
                |picker| {
                    picker
                        .when(matches.is_empty(), |picker| {
                            picker.child(label("No matching profiles.", 12., SECONDARY))
                        })
                        .children(matches.into_iter().take(spouse.limit).map(|person| {
                            let id = person.id;
                            let details = profile_details(person);
                            let row = person_row(
                                ["marriage-first-match", "marriage-second-match"][index],
                                person,
                                false,
                                true,
                            );
                            #[cfg(all(test, target_os = "windows"))]
                            let row = row.child(crate::windows_ui_tests::target(format!(
                                "marriage-spouse-{index}-person-{id}"
                            )));
                            row.aria_label([person.name.as_str(), &details].join(" "))
                                .when(!details.is_empty(), |row| {
                                    row.child(label(details, 11., SECONDARY).truncate())
                                })
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    if let Some(draft) = app.marriage_draft() {
                                        draft.select(index, Some(id));
                                        draft.focus_next_spouse_or_date(window, cx);
                                        cx.notify();
                                    }
                                }))
                        }))
                        .when(more_matches, |picker| {
                            picker.child(
                                button(
                                    ("marriage-more-matches", index),
                                    "Show more matches",
                                    None,
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if let Some(draft) = app.marriage_draft() {
                                            draft.spouses[index].limit += SPOUSE_MATCH_PAGE;
                                            cx.notify();
                                        }
                                    },
                                )),
                            )
                        })
                },
            );
        }
        picker.child(field_label(
            "Residence on this record",
            field(&spouse.residence, None),
        ))
    }
}
