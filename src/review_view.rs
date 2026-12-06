use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    life::EventKey,
    person_search::search_key,
    profile::ProfileTab,
    review::{Finding, FindingKind, ReviewCategory, ReviewKey, audit},
    ui::*,
};

const PAGE_SIZE: usize = 32;

pub struct TreeReview {
    pub active: bool,
    return_floor: Option<usize>,
    return_after_editor: bool,
    origin_tab: ProfileTab,
    origin_filter: crate::life::TimelineFilter,
    revision: u64,
    findings: Vec<Finding>,
    category: Option<ReviewCategory>,
    show_dismissed: bool,
    page: usize,
    query: Entity<InputState>,
    scroll: ScrollHandle,
}

impl TreeReview {
    fn set_page(&mut self, page: usize) {
        self.page = page;
        self.scroll.set_offset(Point::default());
    }
}

impl Geyn {
    pub fn open_tree_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.family().people.is_empty() || self.current_load_error().is_some() {
            return;
        }
        let query = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Find by person or finding…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput))
                    .with_label(Some("Search review findings".into())),
            );
            field
        });
        cx.subscribe(&query, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(review) = &mut app.tree_review {
                    review.set_page(0);
                }
                cx.notify();
            }
        })
        .detach();
        self.panel = None;
        self.profile_forward.clear();
        self.tree_review = Some(TreeReview {
            active: true,
            return_floor: None,
            return_after_editor: false,
            origin_tab: self.profile_tab,
            origin_filter: self.profile_filter.clone(),
            revision: self.family_revision,
            findings: audit(self.family()),
            category: None,
            show_dismissed: false,
            page: 0,
            query,
            scroll: ScrollHandle::new(),
        });
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn focus_review_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(review) = &self.tree_review {
            review.query.read(cx).focus_handle(cx).focus(window, cx);
        }
    }
    pub fn review_active(&self) -> bool {
        self.tree_review
            .as_ref()
            .is_some_and(|review| review.active)
    }

    pub fn leave_tree_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(review) = self.tree_review.take() {
            self.profile_tab = review.origin_tab;
            self.profile_filter = review.origin_filter;
        }
        self.panel = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn drill_down_from_review(&mut self) {
        if let Some(review) = &mut self.tree_review
            && review.active
        {
            review.active = false;
            review.return_floor = Some(self.profile_history.len());
        }
    }

    pub fn returns_to_review(&self) -> bool {
        self.tree_review
            .as_ref()
            .and_then(|review| review.return_floor)
            .is_some_and(|floor| self.profile_history.len() <= floor + 1)
    }

    pub fn resume_review_after_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.tree_review
            .as_ref()
            .is_some_and(|review| review.return_after_editor && !review.active)
            && self.handle_review_back(window, cx)
    }
    pub fn handle_review_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.review_active() {
            self.leave_tree_review(window, cx);
            return true;
        }
        let Some(floor) = self
            .tree_review
            .as_ref()
            .and_then(|review| review.return_floor)
        else {
            return false;
        };
        if !self.returns_to_review() {
            return false;
        }
        self.profile_history.truncate(floor);
        self.profile_forward.clear();
        self.reset_profile_view();
        self.refresh_tree_review();
        if let Some(review) = &mut self.tree_review {
            review.active = true;
            review.return_floor = None;
            review.return_after_editor = false;
        }
        self.focus.focus(window, cx);
        cx.notify();
        true
    }

    pub fn refresh_tree_review(&mut self) {
        if self
            .tree_review
            .as_ref()
            .is_some_and(|review| review.revision != self.family_revision)
        {
            let findings = audit(self.family());
            if let Some(review) = &mut self.tree_review {
                review.revision = self.family_revision;
                review.findings = findings;
            }
        }
    }

    fn toggle_review_finding(
        &mut self,
        key: &ReviewKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut candidate = self.family().clone();
        if let Some(index) = candidate
            .review_dismissals
            .iter()
            .position(|saved| saved == key)
        {
            candidate.review_dismissals.remove(index);
        } else {
            candidate.review_dismissals.push(key.clone());
        }
        match self.store_family(candidate, "review decision") {
            Ok(()) => {
                if let Some(review) = &mut self.tree_review {
                    review.revision = self.family_revision;
                }
                cx.notify();
            }
            Err(error) => self.file_message("Could not save your review", error, window, cx),
        }
    }

    pub fn tree_review_page(&self, review: &TreeReview, cx: &mut Context<Self>) -> Div {
        use std::collections::{HashMap, HashSet};
        let people: HashMap<_, _> = self
            .family()
            .people
            .iter()
            .map(|person| (person.id, person))
            .collect();
        let hidden: HashSet<_> = self.family().review_dismissals.iter().collect();
        let query = search_key(review.query.read(cx).value().trim());
        let mut counts = [0; 3];
        let mut matching = Vec::new();
        let mut dismissed = 0;
        for finding in &review.findings {
            let is_dismissed = hidden.contains(&finding.key);
            dismissed += usize::from(is_dismissed);
            if is_dismissed != review.show_dismissed {
                continue;
            }
            let category = finding.category();
            counts[category as usize] += 1;
            if review.category.is_some_and(|selected| selected != category) {
                continue;
            }
            if query.is_empty()
                || search_key(&people[&finding.key.person].name).contains(&query)
                || search_key(&finding.title).contains(&query)
                || search_key(&finding.detail).contains(&query)
            {
                matching.push(finding);
            }
        }
        let total: usize = counts.iter().sum();
        let page_count = matching.len().div_ceil(PAGE_SIZE).max(1);
        let page = review.page.min(page_count - 1);
        let header = v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(title("Tree review", 27.))
                    .child(
                        h_flex().gap_1().children(
                            [
                                (false, "Active".to_owned()),
                                (true, format!("Dismissed · {dismissed}")),
                            ]
                            .into_iter()
                            .map(|(show, name)| {
                                button(
                                    ("review-status", usize::from(show)),
                                    name,
                                    None,
                                    review.show_dismissed == show,
                                )
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if let Some(review) = &mut app.tree_review {
                                            review.show_dismissed = show;
                                            review.set_page(0);
                                            cx.notify();
                                        }
                                    },
                                ))
                            }),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex().gap_1().children(
                            std::iter::once((None, format!("All · {total}")))
                                .chain(ReviewCategory::ALL.into_iter().map(|category| {
                                    (
                                        Some(category),
                                        format!(
                                            "{} · {}",
                                            category.label(),
                                            counts[category as usize]
                                        ),
                                    )
                                }))
                                .enumerate()
                                .map(|(index, (category, name))| {
                                    button(
                                        ("review-category", index),
                                        name,
                                        None,
                                        review.category == category,
                                    )
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| {
                                            if let Some(review) = &mut app.tree_review {
                                                review.category = category;
                                                review.set_page(0);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                }),
                        ),
                    )
                    .child(field(&review.query, Some(Icon::Search)).w(px(265.))),
            );
        let navigation = h_flex()
            .justify_between()
            .gap_2()
            .flex_shrink_0()
            .py_2()
            .child(label(format!("{} findings", matching.len()), 12., MUTED))
            .when(page_count > 1, |navigation| {
                navigation.child(
                    h_flex()
                        .gap_1()
                        .when(page > 0, |row| {
                            row.child(
                                icon_button(
                                    "previous-review-page",
                                    Icon::Back,
                                    "Previous findings",
                                )
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if let Some(review) = &mut app.tree_review {
                                            review.set_page(page - 1);
                                            cx.notify();
                                        }
                                    },
                                )),
                            )
                        })
                        .child(label(
                            format!("{} of {page_count}", page + 1),
                            12.,
                            SECONDARY,
                        ))
                        .when(page + 1 < page_count, |row| {
                            row.child(
                                icon_button("next-review-page", Icon::Arrow, "Next findings")
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if let Some(review) = &mut app.tree_review {
                                            review.set_page(page + 1);
                                            cx.notify();
                                        }
                                    })),
                            )
                        }),
                )
            });
        v_flex().flex_1().min_h_0().items_center().child(
            v_flex()
                .w_full()
                .h_full()
                .max_w(px(1120.))
                .px_5()
                .pt_4()
                .gap_2()
                .child(header)
                .child(navigation)
                .child(
                    div()
                        .id(("review-list", page))
                        .min_h_0()
                        .flex_1()
                        .overflow_y_scroll()
                        .track_scroll(&review.scroll)
                        .child(
                            v_flex()
                                .gap_2()
                                .pb_4()
                                .when(matching.is_empty(), |body| {
                                    body.child(
                                        label("No findings match this view.", 14., SECONDARY)
                                            .py_4(),
                                    )
                                })
                                .children(
                                    matching
                                        .into_iter()
                                        .skip(page * PAGE_SIZE)
                                        .take(PAGE_SIZE)
                                        .enumerate()
                                        .filter_map(|(index, finding)| {
                                            let person = people.get(&finding.key.person)?;
                                            let key = finding.key.clone();
                                            let open_key = key.clone();
                                            let marriage_key = key.clone();
                                            let kind = key.kind;
                                            let alternate_vital = finding.alternate_vital;
                                            let event = finding.event;
                                            Some(
                                                h_flex()
                                                    .gap_3()
                                                    .p_3()
                                                    .bg(rgb(PANEL))
                                                    .border_1()
                                                    .border_color(rgb(LINE))
                                                    .rounded(px(8.))
                                                    .child(person_avatar(person, 43., false))
                                                    .child(
                                                        v_flex()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .gap_1()
                                                            .child(eyebrow(person.name.clone()))
                                                            .child(title(
                                                                finding.title.clone(),
                                                                14.,
                                                            ))
                                                            .child(label(
                                                                finding.detail.clone(),
                                                                13.,
                                                                SECONDARY,
                                                            )),
                                                    )
                                                    .child(
                                                        button(
                                                            ("inspect-review-finding", index),
                                                            match kind {
                                                                FindingKind::PossibleDuplicate
                                                                | FindingKind::ConflictingVitalDates => {
                                                                    "Compare"
                                                                }
                                                                FindingKind::MissingBirthDate => {
                                                                    "Record birth"
                                                                }
                                                                FindingKind::NoCitations => {
                                                                    "Add citation"
                                                                }
                                                                _ if finding.event.is_some() => "Open record",
                                                                _ => "Open profile",
                                                            },
                                                            Some(Icon::Arrow),
                                                            false,
                                                        )
                                                        .flex_shrink_0()
                                                        .on_click(cx.listener(
                                                            move |app, _, window, cx| {
                                                                app.open_review_finding(
                                                                    &open_key, alternate_vital, event,
                                                                    window, cx,
                                                                );
                                                            },
                                                        )),
                                                    )
                                                    .when_some(finding.marriage_record, |row, marriage| {
                                                        row.child(button(
                                                            ("inspect-review-marriage", index),
                                                            "Open marriage",
                                                            None,
                                                            false,
                                                        ).flex_shrink_0().on_click(cx.listener(
                                                            move |app, _, window, cx| {
                                                                app.open_review_finding(&marriage_key, None, Some(marriage), window, cx);
                                                            }
                                                        )))
                                                    })
                                                    .child(
                                                        button(
                                                            ("dismiss-review-finding", index),
                                                            if review.show_dismissed {
                                                                "Restore"
                                                            } else {
                                                                "Dismiss"
                                                            },
                                                            None,
                                                            false,
                                                        )
                                                        .flex_shrink_0()
                                                        .on_click(cx.listener(
                                                            move |app, _, window, cx| {
                                                                app.toggle_review_finding(
                                                                    &key, window, cx,
                                                                )
                                                            },
                                                        )),
                                                    ),
                                            )
                                        }),
                                ),
                        ),
                ),
        )
    }

    fn open_review_finding(
        &mut self,
        key: &ReviewKey,
        alternate_vital: Option<usize>,
        event: Option<EventKey>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ReviewKey {
            person,
            kind,
            related,
            ..
        } = *key;
        if kind == FindingKind::PossibleDuplicate
            && let Some(other) = related
        {
            self.open_merge_pair(person, other, window, cx);
            return;
        }
        self.open_profile(person, window, cx);
        if let Some(key) = event
            && let Some(record) = self
                .current_profile()
                .and_then(|person| self.family().profile_event(person, key))
        {
            self.profile_tab = ProfileTab::Timeline;
            self.profile_filter = Default::default();
            self.open_profile_action(
                crate::profile_edit::ProfileAction::Event(record.kind, Some(key)),
                window,
                cx,
            );
        } else {
            match kind {
                FindingKind::ConflictingVitalDates => {
                    self.profile_tab = ProfileTab::Timeline;
                    self.profile_filter = Default::default();
                    if let Some(index) = alternate_vital {
                        self.open_profile_action(
                            crate::profile_edit::ProfileAction::PreferVital(index),
                            window,
                            cx,
                        );
                    }
                }
                FindingKind::EventBeforeBirth
                | FindingKind::EventAfterDeath
                | FindingKind::EventBeforeDeath => {
                    self.profile_tab = ProfileTab::Timeline;
                    cx.notify();
                }
                FindingKind::MissingBirthDate => self.open_profile_action(
                    crate::profile_edit::ProfileAction::Event(crate::life::EventKind::Birth, None),
                    window,
                    cx,
                ),
                FindingKind::NoCitations => self.open_citation(
                    crate::model::CitationTarget::person(person),
                    None,
                    window,
                    cx,
                ),
                _ => {}
            }
        }
        if (self.profile_editor.is_some() || self.citation_editor.is_some())
            && let Some(review) = &mut self.tree_review
            && review.return_floor.is_some()
        {
            review.return_after_editor = true;
        }
    }
}
