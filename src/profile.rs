use std::{cell::Cell, rc::Rc, time::Duration};

use gpui::{prelude::*, *};
use gpui_base::{h_flex, v_flex};

use crate::{
    Geyn,
    citations::citation_web_button,
    gallery::GalleryItem,
    life::{
        DatePoint, EventKey, EventKind, LifeEvent, TimelineEntry, TimelineFilter, is_web_url,
        timeline_age,
    },
    model::{CitationTarget, Person, PersonId, RelativeKind},
    photo::{Portrait, append_images, read_images},
    profile_edit::ProfileAction,
    relationships::{BiologicalSibling, ParentKind},
    ui::*,
};

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileTab {
    #[default]
    Facts,
    Gallery,
    Timeline,
    Explore,
}

pub struct RecordJump {
    key: EventKey,
    pending: Rc<Cell<bool>>,
}

impl ProfileTab {
    const ALL: [Self; 4] = [Self::Facts, Self::Gallery, Self::Timeline, Self::Explore];

    fn label(self) -> &'static str {
        match self {
            Self::Facts => "Facts",
            Self::Gallery => "Gallery",
            Self::Timeline => "Timeline",
            Self::Explore => "Explore",
        }
    }
}

impl Geyn {
    fn select_profile_tab(&mut self, tab: ProfileTab, window: &mut Window, cx: &mut Context<Self>) {
        self.profile_tab = tab;
        self.profile_tab_focus[tab as usize].focus(window, cx);
        cx.notify();
    }

    pub(crate) fn open_timeline_record(
        &mut self,
        id: PersonId,
        key: EventKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(person) = self.family().get(id) else {
            return;
        };
        if self.family().profile_event(person, key).is_none() {
            return;
        }
        self.open_profile(id, window, cx);
        self.profile_tab = ProfileTab::Timeline;
        self.profile_filter = TimelineFilter::default();
        if let Some(visit) = self.profile_history.last_mut() {
            visit.record_jump = Some(RecordJump {
                key,
                pending: Rc::new(Cell::new(true)),
            });
        }
    }

    fn profile_facts(&self, person: &Person, width: Pixels, cx: &mut Context<Self>) -> Div {
        let timeline = self.profile_timeline(person, cx).flex_1().min_w_0();
        let sources = self.profile_sources(person, cx);
        let relationships = self.profile_relationships(person, cx);
        #[cfg(all(test, target_os = "windows"))]
        let (timeline, sources, relationships) = (
            timeline
                .relative()
                .child(crate::windows_ui_tests::target("facts-timeline".into())),
            sources
                .relative()
                .child(crate::windows_ui_tests::target("facts-sources".into())),
            relationships
                .relative()
                .child(crate::windows_ui_tests::target(
                    "facts-relationships".into(),
                )),
        );
        let row = h_flex().items_start().gap_3().child(timeline);
        if width >= px(1080.) {
            row.child(sources.w(relative(0.275)).min_w_0().flex_shrink_0())
                .child(relationships.w(relative(0.255)).min_w_0().flex_shrink_0())
        } else {
            row.child(
                v_flex()
                    .w(relative(0.37))
                    .min_w_0()
                    .flex_shrink_0()
                    .gap_3()
                    .child(sources)
                    .child(relationships),
            )
        }
    }

    pub fn profile_page(
        &self,
        person: &Person,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = person.id;
        let width = match self.profile_tab {
            ProfileTab::Facts => 1380.,
            _ => 1060.,
        };
        let body = match self.profile_tab {
            ProfileTab::Facts => self.profile_facts(person, window.viewport_size().width, cx),
            ProfileTab::Gallery => self.profile_gallery(person, cx),
            ProfileTab::Timeline => self.profile_timeline_page(person, cx),
            ProfileTab::Explore => self.profile_explore(person, cx),
        }
        .w_full();
        #[cfg(all(test, target_os = "windows"))]
        let body = body.relative().child(crate::windows_ui_tests::target(
            "profile-tab-content".into(),
        ));
        v_flex()
            .id(("profile-page", id))
            .flex_1()
            .min_h_0()
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(1380.))
                    .px_5()
                    .pt_4()
                    .gap_3()
                    .flex_shrink_0()
                    .child(self.profile_header(person, cx))
                    .child(
                        h_flex()
                            .id("profile-tabs")
                            .role(Role::TabList)
                            .aria_label("Profile sections")
                            .aria_orientation(accesskit::Orientation::Horizontal)
                            .gap_2()
                            .justify_center()
                            .children(ProfileTab::ALL.into_iter().map(|tab| {
                                let active = self.profile_tab == tab;
                                let text = div().child(tab.label());
                                #[cfg(all(test, target_os = "windows"))]
                                let text = text.relative().child(crate::windows_ui_tests::target(
                                    format!("profile-tab-label-{}", tab as usize),
                                ));
                                let caption = v_flex()
                                    .relative()
                                    .h_full()
                                    .px(px(6.))
                                    .items_center()
                                    .justify_center()
                                    .child(text)
                                    .when(active, |caption| {
                                        let underline = div()
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .bottom_0()
                                            .h(px(2.))
                                            .bg(rgb(ACCENT));
                                        #[cfg(all(test, target_os = "windows"))]
                                        let underline =
                                            underline.child(crate::windows_ui_tests::target(
                                                "active-profile-tab-underline".into(),
                                            ));
                                        caption.child(underline)
                                    });
                                let tab_button = h_flex()
                                    .id(("profile-tab", tab as usize))
                                    .role(Role::Tab)
                                    .track_focus(&self.profile_tab_focus[tab as usize])
                                    .tab_stop(active)
                                    .aria_label(tab.label())
                                    .aria_selected(active)
                                    .aria_keyshortcuts("Left Right Home End")
                                    .h(px(36.))
                                    .flex_1()
                                    .max_w(px(104.))
                                    .relative()
                                    .justify_center()
                                    .text_size(crate::settings::text_size(13.))
                                    .text_color(rgb(if active { ACCENT } else { SECONDARY }))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(|style| style.text_color(rgb(TEXT)))
                                    .focus_visible(|style| style.bg(rgb(0x3B342E)))
                                    .tooltip(control_tooltip(tab.label()))
                                    .child(caption)
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.select_profile_tab(tab, window, cx);
                                    }))
                                    .on_key_down(cx.listener(
                                        move |app, event: &KeyDownEvent, window, cx| {
                                            if event.keystroke.modifiers.modified() {
                                                return;
                                            }
                                            let index = tab as usize;
                                            let count = ProfileTab::ALL.len();
                                            let next = match event.keystroke.key.as_str() {
                                                "left" => (index + count - 1) % count,
                                                "right" => (index + 1) % count,
                                                "home" => 0,
                                                "end" => count - 1,
                                                _ => return,
                                            };
                                            app.select_profile_tab(
                                                ProfileTab::ALL[next],
                                                window,
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        },
                                    ));
                                #[cfg(all(test, target_os = "windows"))]
                                let tab_button = tab_button.child(crate::windows_ui_tests::target(
                                    format!("profile-tab-{}", tab as usize),
                                ));
                                tab_button
                            })),
                    ),
            )
            .child(
                div()
                    .id(("profile-scroll", self.profile_tab as usize))
                    .role(Role::TabPanel)
                    .aria_label(self.profile_tab.label())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .when_some(self.profile_history.last(), |viewport, visit| {
                        viewport.track_scroll(&visit.scroll[self.profile_tab as usize])
                    })
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .w_full()
                            .child(v_flex().w_full().max_w(px(width)).px_5().py_4().child(body)),
                    ),
            )
    }

    fn profile_header(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        let id = person.id;
        let arrival = Animation::new(Duration::from_millis(240))
            .with_easing(|progress| 1. - (1. - progress).powi(2));
        let portrait = framed_avatar(person, 98., 5., false).with_animation(
            ("profile-portrait-arrival", id),
            arrival.clone(),
            |portrait, progress| {
                portrait.border_color(rgb(LINE).blend(rgb(ACCENT).alpha(1. - progress)))
            },
        );
        let name = serif_title(person.name.clone(), 32.)
            .line_height(crate::settings::line_height(38.))
            .with_animation(
                ("profile-name-arrival", id),
                arrival,
                move |name, progress| {
                    let name = name.text_color(rgb(TEXT).blend(rgb(ACCENT).alpha(1. - progress)));
                    #[cfg(all(test, target_os = "windows"))]
                    let name = name.when(progress < 1., |name| {
                        name.relative()
                            .child(crate::windows_ui_tests::target(format!(
                                "profile-arrival-{id}",
                            )))
                    });
                    name
                },
            );
        h_flex()
            .gap_5()
            .items_start()
            .px_1()
            .py_2()
            .child(portrait)
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_2()
                    .child(
                        div()
                            .id("profile-page-name")
                            .role(Role::Heading)
                            .aria_level(1)
                            .track_focus(&self.profile_heading_focus)
                            .aria_label(person.name.clone())
                            .child(name),
                    )
                    .child(h_flex().gap_4().child(vital("Born", &person.born)).child(
                        if person.died.is_empty() && person.profile.deceased {
                            vital("Deceased", "Date unknown")
                        } else {
                            vital("Died", &person.died)
                        },
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .children(person.profile.tags.iter().take(5).enumerate().map(
                                |(index, tag)| {
                                    let tag = tag.clone();
                                    let chip = h_flex()
                                        .id(("profile-tag-chip", index))
                                        .role(Role::Button)
                                        .tab_stop(true)
                                        .aria_label(format!("Browse {tag} tag"))
                                        .px_2()
                                        .py_1()
                                        .rounded(px(3.))
                                        .bg(rgb(TINT))
                                        .cursor_pointer()
                                        .hover(|style| style.bg(rgb(SURFACE)))
                                        .focus(|style| style.bg(rgb(SURFACE)))
                                        .child(label(tag.clone(), 12., ACCENT))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.open_tags(Some(&tag), window, cx);
                                        }));
                                    #[cfg(all(test, target_os = "windows"))]
                                    let chip = chip.child(crate::windows_ui_tests::target(
                                        format!("profile-tag-chip-{index}"),
                                    ));
                                    chip
                                },
                            ))
                            .child(
                                button(
                                    "profile-tags",
                                    match person.profile.tags.len() {
                                        0 => "Add tag".into(),
                                        1..=5 => "Manage tags".into(),
                                        count => format!("{} more · Manage tags", count - 5),
                                    },
                                    Some(Icon::Plus),
                                    false,
                                )
                                .h(px(28.))
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.open_profile_action(ProfileAction::Tags, window, cx);
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        icon_button(
                            "profile-tree-actions",
                            Icon::Tree,
                            "Tree and relative actions",
                        )
                        .on_click(cx.listener(
                            move |app, event: &ClickEvent, window, cx| {
                                app.open_card_menu(id, event.position(), window, cx);
                            },
                        )),
                    )
                    .child(
                        button("page-edit", "Edit profile", Some(Icon::Edit), false)
                            .flex_shrink_0()
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.open_editor(Some(id), window, cx)
                            })),
                    ),
            )
    }

    fn profile_timeline(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        let filter = &self.profile_filter;
        let full_timeline = self.profile_tab == ProfileTab::Timeline;
        let jump = self
            .profile_history
            .last()
            .filter(|_| full_timeline)
            .and_then(|visit| {
                visit
                    .record_jump
                    .as_ref()
                    .map(|jump| (jump, &visit.scroll[ProfileTab::Timeline as usize]))
            });
        let include_family = full_timeline && self.timeline_family;
        let events = self.family().timeline_entries(person, include_family);
        let query = crate::person_search::search_key(&filter.query);
        let terms: Vec<_> = query.split_whitespace().collect();
        let visible: Vec<_> = events
            .iter()
            .filter(|entry| filter.matches(entry.event()))
            .filter(|entry| self.family().timeline_matches_text(person, entry, &terms))
            .collect();
        let visible_count = visible.len();
        profile_panel()
            .child(
                h_flex()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(serif_title("Timeline", 20.))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .when(full_timeline, |row| {
                                row.child(
                                    button(
                                        "timeline-family",
                                        "Family events",
                                        self.timeline_family.then_some(Icon::Check),
                                        self.timeline_family,
                                    )
                                    .h(px(32.))
                                    .aria_label(if self.timeline_family {
                                        "Hide family events"
                                    } else {
                                        "Show family events"
                                    })
                                    .on_click(cx.listener(
                                        |app, _, _, cx| {
                                            app.timeline_family = !app.timeline_family;
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .child(
                                button("timeline-filter", "Filter", Some(Icon::Calendar), false)
                                    .h(px(32.))
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.open_profile_action(
                                            ProfileAction::FilterTimeline,
                                            window,
                                            cx,
                                        )
                                    })),
                            )
                            .child(
                                button("add-event", "Add event", Some(Icon::Plus), true)
                                    .h(px(32.))
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.open_profile_action(
                                            ProfileAction::SelectEvent,
                                            window,
                                            cx,
                                        )
                                    })),
                            ),
                    ),
            )
            .when(filter.is_active(), |panel| {
                panel.child(
                    h_flex()
                        .gap_2()
                        .child(label(filter.summary(), 12., SECONDARY).flex_1().min_w_0())
                        .child(label(
                            format!("{visible_count} of {}", events.len()),
                            12.,
                            MUTED,
                        ))
                        .child(
                            icon_button(
                                "clear-timeline-filter",
                                Icon::Close,
                                "Clear timeline filters",
                            )
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.profile_filter = TimelineFilter::default();
                                cx.notify();
                            })),
                        ),
                )
            })
            .when(visible.is_empty(), |panel| {
                panel.child(label(
                    if filter.is_active() {
                        "No events match these filters."
                    } else {
                        "No events recorded."
                    },
                    13.,
                    MUTED,
                ))
            })
            .when(visible_count > 0, |panel| {
                panel.child(v_flex().children(visible.into_iter().enumerate().map(
                    |(position, entry)| {
                        let first = position == 0;
                        let last = position + 1 == visible_count;
                        match entry {
                            TimelineEntry::Personal { index, key, event } => {
                                let shared_with = match key {
                                    EventKey::Relationship(_)
                                        if event.kind == EventKind::Census =>
                                    {
                                        self.family().shared_census(person.id, *key).map(|record| {
                                            format!("Household · {}", record.participants.len())
                                        })
                                    }
                                    EventKey::Relationship(index) => Some(
                                        self.family()
                                            .relationship_partner(person.id, *index)
                                            .map(|partner| format!("With {}", partner.name))
                                            .unwrap_or_else(|| "Partner not recorded".into()),
                                    ),
                                    _ => None,
                                };
                                let age = (full_timeline
                                    && !matches!(event.kind, EventKind::Birth | EventKind::Burial))
                                .then(|| timeline_age(person, &event.date))
                                .flatten();
                                let date = timeline_date(&event.date, age);
                                #[cfg(all(test, target_os = "windows"))]
                                let date = date.relative().child(crate::windows_ui_tests::target(
                                    format!("timeline-date-{index}"),
                                ));
                                let row = timeline_entry(
                                    date,
                                    timeline_row(*index, person, *key, event, shared_with, cx),
                                    first,
                                    last,
                                    ACCENT,
                                );
                                row.when_some(
                                    jump.filter(|(jump, _)| jump.key == *key),
                                    |row, (jump, scroll)| {
                                        let row = row.relative().bg(rgb(TINT)).rounded_r(px(6.));
                                        let row = row.when(jump.pending.get(), |row| {
                                            row.child(record_scroll_target(
                                                Rc::clone(&jump.pending),
                                                scroll.clone(),
                                                cx.entity().entity_id(),
                                            ))
                                        });
                                        #[cfg(all(test, target_os = "windows"))]
                                        let row = row.child(crate::windows_ui_tests::target(
                                            "jumped-timeline-record".into(),
                                        ));
                                        row
                                    },
                                )
                            }
                            TimelineEntry::Family {
                                person: relative,
                                relation,
                                event,
                            } => timeline_entry(
                                timeline_date(&event.date, timeline_age(person, &event.date)),
                                family_milestone(relative, relation, event, cx),
                                first,
                                last,
                                MUTED,
                            ),
                        }
                    },
                )))
            })
    }

    fn profile_timeline_page(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_3()
            .child(self.profile_timeline(person, cx))
            .child(profile_panel().child(self.profile_names(person, cx)))
            .child(
                profile_panel()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .child(serif_title("Biography", 17.))
                            .child(
                                button(
                                    "edit-biography",
                                    if person.notes.is_empty() {
                                        "Add details"
                                    } else {
                                        "Edit"
                                    },
                                    Some(Icon::Edit),
                                    false,
                                )
                                .h(px(28.))
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.open_profile_action(
                                            ProfileAction::Biography,
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    )
                    .when(!person.notes.is_empty(), |details| {
                        details.child(
                            label(person.notes.clone(), 13., SECONDARY)
                                .line_height(crate::settings::line_height(21.)),
                        )
                    }),
            )
    }

    fn profile_names(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        let id = person.id;
        let display = &person.profile.preferred_name;
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(title("Other names", 14.))
                    .child(
                        button("add-alternate-name", "Add name", Some(Icon::Plus), false)
                            .h(px(28.))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.open_profile_action(
                                    ProfileAction::AlternateName(None),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .when(!person.details.birth_name.is_empty(), |section| {
                section.child(v_flex().gap_1().child(eyebrow("Birth name")).child(label(
                    person.details.birth_name.clone(),
                    13.,
                    TEXT,
                )))
            })
            .when(!display.is_empty(), |section| {
                section.child(
                    v_flex()
                        .gap_1()
                        .child(eyebrow("Display name details"))
                        .when(display.kind != crate::names::NameKind::Other, |row| {
                            row.child(label(display.kind.label(), 12., SECONDARY))
                        })
                        .when(!display.detail.is_empty(), |row| {
                            row.child(label(display.detail.clone(), 12., SECONDARY))
                        })
                        .when(!display.note.is_empty(), |row| {
                            row.child(label(display.note.clone(), 12., SECONDARY))
                        }),
                )
            })
            .children(
                person
                    .profile
                    .alternate_names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| {
                        h_flex()
                            .items_start()
                            .gap_2()
                            .rounded(px(7.))
                            .bg(rgb(BASE))
                            .p_2()
                            .child({
                                let edit_name = v_flex()
                                    .id(("edit-alternate-name", index))
                                    .role(Role::Button)
                                    .tab_stop(true)
                                    .aria_label(format!("Edit {} · {}", name.label(), name.name))
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .px_1()
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(SURFACE)))
                                    .focus(|style| style.bg(rgb(TINT)))
                                    .child(eyebrow(name.label()))
                                    .child(title(name.name.clone(), 13.))
                                    .when(!name.note.is_empty(), |row| {
                                        row.child(label(name.note.clone(), 12., SECONDARY))
                                    })
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.open_profile_action(
                                            ProfileAction::AlternateName(Some(index)),
                                            window,
                                            cx,
                                        );
                                    }));
                                #[cfg(all(test, target_os = "windows"))]
                                let edit_name =
                                    edit_name.relative().child(crate::windows_ui_tests::target(
                                        format!("edit-alternate-name-{index}"),
                                    ));
                                edit_name
                            })
                            .child(
                                v_flex()
                                    .items_end()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .child(
                                        button(("cite-alternate-name", index), "Cite", None, false)
                                            .h(px(28.))
                                            .aria_label(format!("Add citation for {}", name.name))
                                            .on_click(cx.listener(move |app, _, window, cx| {
                                                app.open_citation(
                                                    CitationTarget::alternate_name(id, index),
                                                    None,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .when(!name.citations.is_empty(), |row| {
                                        row.child(label(
                                            if name.citations.len() == 1 {
                                                "1 citation".into()
                                            } else {
                                                format!("{} citations", name.citations.len())
                                            },
                                            12.,
                                            MUTED,
                                        ))
                                    }),
                            )
                    }),
            )
    }

    fn profile_relationships(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        let id = person.id;
        let family = self.family();
        let family_label = |relative: &Person, role: RelativeKind, kind: ParentKind| {
            let role = role.person_label(relative.gender);
            Some(if kind == ParentKind::Unspecified {
                role.to_owned()
            } else {
                format!("{role} · {}", kind.label())
            })
        };
        let relatives = [
            (
                "Parents",
                person
                    .parents
                    .iter()
                    .filter_map(|&id| family.get(id))
                    .map(|parent| {
                        (
                            parent,
                            family_label(
                                parent,
                                RelativeKind::Parent,
                                person.parent_kind(parent.id),
                            ),
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
            (
                "Siblings",
                family
                    .people
                    .iter()
                    .filter_map(|other| {
                        let sibling = person.sibling_relationship(other)?;
                        let description = match sibling.biological {
                            Some(BiologicalSibling::Full) => sibling.label().to_owned(),
                            Some(BiologicalSibling::Half(parent)) => {
                                family.get(parent).map_or_else(
                                    || sibling.label().to_owned(),
                                    |parent| format!("{} · via {}", sibling.label(), parent.name),
                                )
                            }
                            None if sibling.shared_count == 1 => {
                                family.get(sibling.shared_parent).map_or_else(
                                    || "1 shared parent".into(),
                                    |parent| format!("Shared parent · {}", parent.name),
                                )
                            }
                            None => format!("{} shared parents", sibling.shared_count),
                        };
                        Some((other, Some(description)))
                    })
                    .collect(),
            ),
            (
                "Partners",
                family
                    .partners_of(id)
                    .map(|partner| (partner, None))
                    .collect(),
            ),
            (
                "Children",
                family
                    .children_of(id)
                    .map(|child| {
                        (
                            child,
                            family_label(child, RelativeKind::Child, child.parent_kind(id)),
                        )
                    })
                    .collect(),
            ),
        ];
        let has_relatives = relatives.iter().any(|(_, people)| !people.is_empty());
        profile_panel()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(serif_title("Relationships", 20.))
                    .child(
                        h_flex()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                icon_button(
                                    "manage-profile-relationships",
                                    Icon::Edit,
                                    "Manage relationships",
                                )
                                .on_click(cx.listener(
                                    move |app, _, window, cx| app.open_relationships(id, window, cx),
                                )),
                            )
                            .child(
                                icon_button("page-add-relative", Icon::Plus, "Add relative")
                                    .track_focus(&self.profile_add_relative_focus)
                                    .aria_expanded(matches!(self.panel, Some(crate::Panel::AddRelative(person, _)) if person == id))
                                    .on_click(cx.listener(
                                        move |app, event: &ClickEvent, window, cx| {
                                            app.open_add_relative_menu(id, event.position(), window, cx);
                                        },
                                    )),
                            ),
                    ),
            )
            .when(!has_relatives, |panel| {
                panel.child(label("No relatives linked yet.", 13., MUTED))
            })
            .children(
                relatives
                    .into_iter()
                    .filter(|(_, people)| !people.is_empty())
                    .map(|(group, people)| {
                        v_flex()
                            .gap_1()
                            .child(eyebrow(group))
                            .children(people.into_iter().map(|(relative, description)| {
                                let id = relative.id;
                                relative_link(group, relative, description)
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.open_profile(id, window, cx);
                                    }))
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(
                                            move |app, event: &MouseDownEvent, window, cx| {
                                                app.open_card_menu(id, event.position, window, cx);
                                            },
                                        ),
                                    )
                            }))
                    }),
            )
    }

    fn profile_gallery(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        let id = person.id;
        profile_panel()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(serif_title("Gallery", 20.))
                    .child(
                        button(
                            "gallery-add",
                            if self.gallery_pending {
                                "Opening photos…"
                            } else {
                                "Add photos"
                            },
                            Some(Icon::Plus),
                            true,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| app.add_gallery_photos(id, cx))),
                    ),
            )
            .when_some(self.gallery_error.clone(), |panel, error| {
                panel.child(label(error, 13., ACCENT))
            })
            .when(
                person.portrait.is_none() && person.profile.photos.is_empty(),
                |panel| panel.child(label("No photos yet.", 13., MUTED)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .when_some(person.portrait.as_ref(), |grid, photo| {
                        let tile = photo_tile("Profile photo", "", photo)
                            .id("gallery-profile-photo")
                            .role(Role::Button)
                            .tab_stop(true)
                            .aria_label("Open profile photo")
                            .hover(|style| style.bg(rgb(SURFACE)))
                            .focus(|style| style.border_color(rgb(ACCENT)))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.open_gallery_item(id, GalleryItem::Portrait, window, cx)
                            }));
                        #[cfg(all(test, target_os = "windows"))]
                        let tile = tile.child(crate::windows_ui_tests::target(
                            "gallery-profile-photo".into(),
                        ));
                        grid.child(tile)
                    })
                    .children(
                        person
                            .profile
                            .photos
                            .iter()
                            .enumerate()
                            .map(|(index, photo)| {
                                let tile = photo_tile(
                                    &photo.title,
                                    &photo.details.date,
                                    photo.display_image(),
                                )
                                .id(("gallery-photo", index))
                                .role(Role::Button)
                                .tab_stop(true)
                                .aria_label(format!("Open {}", photo.title))
                                .hover(|style| style.bg(rgb(SURFACE)))
                                .focus(|style| style.border_color(rgb(ACCENT)))
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.open_gallery_item(
                                            id,
                                            GalleryItem::Photo(index),
                                            window,
                                            cx,
                                        );
                                    },
                                ));
                                #[cfg(all(test, target_os = "windows"))]
                                let tile = tile.child(crate::windows_ui_tests::target(format!(
                                    "gallery-photo-{index}"
                                )));
                                tile
                            }),
                    ),
            )
    }

    fn profile_explore(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        let id = person.id;
        let linked_parents = person.parents.len();
        profile_panel()
            .child(self.profile_record_leads(person, cx))
            .child(self.profile_research(person, cx))
            .child(
                h_flex()
                    .pt_2()
                    .justify_between()
                    .gap_3()
                    .child(serif_title("Profile review", 20.))
                    .child(
                        button(
                            "review-all-profiles",
                            "Tree review",
                            Some(Icon::Check),
                            false,
                        )
                        .on_click(
                            cx.listener(|app, _, window, cx| app.open_tree_review(window, cx)),
                        ),
                    )
                    .child(
                        button(
                            "review-duplicates",
                            "Compare duplicate…",
                            Some(Icon::Person),
                            false,
                        )
                        .on_click(
                            cx.listener(move |app, _, window, cx| app.open_merge(id, window, cx)),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(serif_title("Family reports", 20.))
                    .child(
                        button(
                            "profile-export-branch",
                            "Export branch…",
                            Some(Icon::Arrow),
                            false,
                        )
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                app.open_branch_export(
                                    crate::branch_export_view::Origin::Profile(id),
                                    window,
                                    cx,
                                );
                            },
                        )),
                    )
                    .child(
                        button(
                            "profile-printable-report",
                            "Printable reports…",
                            Some(Icon::Tree),
                            false,
                        )
                        .on_click(cx.listener(
                            move |app, _, window, cx| app.open_report(Some(id), window, cx),
                        )),
                    ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .flex_wrap()
                    .child(serif_title("Family connections", 20.).flex_1())
                    .child(
                        button("profile-places", "Places…", Some(Icon::Pin), false).on_click(
                            cx.listener(move |app, _, window, cx| {
                                app.open_places_for(Some(id), window, cx)
                            }),
                        ),
                    )
                    .child(
                        button("profile-place-map", "Event map…", Some(Icon::Pin), false).on_click(
                            cx.listener(move |app, _, window, cx| {
                                app.open_place_map(Some(id), window, cx)
                            }),
                        ),
                    )
                    .child(
                        button("profile-pedigree", "Pedigree view", Some(Icon::Tree), false)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.show_pedigree(id, window, cx)
                            })),
                    )
                    .when(self.family().people.len() > 1, |row| {
                        row.child(
                            button(
                                "profile-kinship",
                                "Find relationship…",
                                Some(Icon::Person),
                                false,
                            )
                            .on_click(cx.listener(
                                move |app, _, window, cx| app.open_kinship(Some(id), window, cx),
                            )),
                        )
                    }),
            )
            .child(serif_title("Research checklist", 20.).pt_2())
            .child(research_item(
                "Birth date",
                !person.born.is_empty(),
                button("explore-birth", "Record birth", None, false).on_click(cx.listener(
                    |app, _, window, cx| {
                        app.open_profile_action(
                            ProfileAction::Event(EventKind::Birth, None),
                            window,
                            cx,
                        );
                    },
                )),
            ))
            .child(research_item(
                "Parents",
                linked_parents >= 2,
                button("explore-parents", "Add parent", None, false).on_click(cx.listener(
                    move |app, _, window, cx| {
                        app.open_relative(
                            crate::model::Relative {
                                person: id,
                                kind: crate::model::RelativeKind::Parent,
                            },
                            window,
                            cx,
                        );
                    },
                )),
            ))
            .child(research_item(
                "Supporting sources",
                person.all_citations().next().is_some()
                    || self
                        .family()
                        .relationship_events_for(id)
                        .any(|(_, record)| !record.event.citations.is_empty()),
                button("explore-citation", "Add citation", None, false).on_click(cx.listener(
                    move |app, _, window, cx| {
                        app.open_citation(CitationTarget::person(id), None, window, cx);
                    },
                )),
            ))
            .child(research_item(
                "Profile photo",
                person.portrait.is_some(),
                button("explore-portrait", "Add portrait", None, false).on_click(cx.listener(
                    move |app, _, window, cx| {
                        app.open_editor(Some(id), window, cx);
                    },
                )),
            ))
    }

    fn add_gallery_photos(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.gallery_pending || self.current_load_error().is_some() {
            return;
        }
        self.gallery_pending = true;
        self.gallery_error = None;
        let workspace = self.workspace;
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add gallery photos".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn(async move |entity, cx| {
            let (photos, mut notice) = match pick.await {
                Ok(Ok(Some(paths))) => background.spawn(async move { read_images(paths) }).await,
                Ok(Err(error)) => (Vec::new(), Some(error.to_string())),
                _ => (Vec::new(), None),
            };
            let _ = entity.update(cx, |app, cx| {
                app.gallery_pending = false;
                if app.workspace == workspace {
                    if !photos.is_empty() {
                        let mut duplicates = 0;
                        if let Err(error) = app.update_profile(id, "photo import", |person| {
                            duplicates = append_images(&mut person.profile.photos, photos);
                            Ok(())
                        }) {
                            notice = Some(error);
                        } else if duplicates > 0 {
                            let skipped = if duplicates == 1 {
                                "Skipped 1 photo already in the gallery.".to_owned()
                            } else {
                                format!("Skipped {duplicates} photos already in the gallery.")
                            };
                            notice = Some(notice.map_or(skipped.clone(), |message| {
                                format!("{message}\n{skipped}")
                            }));
                        }
                    }
                    if app.current_profile().is_some_and(|person| person.id == id) {
                        app.gallery_error = notice;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn profile_sources(&self, person: &Person, cx: &mut Context<Self>) -> Div {
        let id = person.id;
        let event_citations = person
            .profile
            .events
            .iter()
            .enumerate()
            .filter(|(_, event)| !event.primary)
            .map(|(index, event)| (EventKey::Additional(index), event))
            .chain(
                self.family()
                    .relationship_events_for(id)
                    .map(|(index, record)| (EventKey::Relationship(index), &record.event)),
            )
            .flat_map(|(key, event)| {
                event
                    .citations
                    .iter()
                    .enumerate()
                    .map(move |(index, citation)| {
                        let name = if matches!(key, EventKey::Relationship(_)) {
                            event.kind.label()
                        } else {
                            event.name()
                        };
                        let scope = if event.date.is_empty() {
                            name.to_owned()
                        } else {
                            format!("{name} · {}", event.date)
                        };
                        (CitationTarget::event(id, key), index, citation, scope)
                    })
            });
        let name_citations =
            person
                .profile
                .alternate_names
                .iter()
                .enumerate()
                .flat_map(|(name_index, name)| {
                    name.citations
                        .iter()
                        .enumerate()
                        .map(move |(index, citation)| {
                            (
                                CitationTarget::alternate_name(id, name_index),
                                index,
                                citation,
                                format!("{} · {}", name.label(), name.name),
                            )
                        })
                });
        let citations = person
            .citations
            .iter()
            .enumerate()
            .map(|(index, citation)| {
                (
                    CitationTarget::person(id),
                    index,
                    citation,
                    citation.scope.label().to_owned(),
                )
            })
            .chain(name_citations)
            .chain(event_citations);
        profile_panel()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(serif_title("Sources", 20.))
                    .child(
                        icon_button("profile-source-library", Icon::Search, "Source library")
                            .ml_auto()
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.open_source_library(window, cx);
                            })),
                    )
                    .child(
                        button(
                            "add-profile-citation",
                            "Add source",
                            Some(Icon::Plus),
                            false,
                        )
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                app.open_citation(CitationTarget::person(id), None, window, cx);
                            },
                        )),
                    ),
            )
            .children(citations.enumerate().filter_map(
                |(row, (target, index, citation, scope))| {
                    let source = self.family().source(citation.source)?;
                    let reference = if citation.locator.is_empty() {
                        &source.publication
                    } else {
                        &citation.locator
                    };
                    let source_id = source.id;
                    let details = h_flex()
                        .id(("profile-citation", row))
                        .role(Role::Button)
                        .tab_stop(true)
                        .aria_label(format!("Edit citation for {} · {}", source.title, scope))
                        .gap_2()
                        .p_2()
                        .flex_1()
                        .min_w_0()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(SURFACE)))
                        .focus(|style| style.bg(rgb(TINT)))
                        .child(
                            v_flex()
                                .gap_1()
                                .min_w_0()
                                .flex_1()
                                .child(title(source.title.clone(), 13.))
                                .child(eyebrow(scope))
                                .when(!reference.is_empty(), |row| {
                                    row.child(label(reference.clone(), 12., SECONDARY))
                                }),
                        )
                        .child(icon(Icon::Arrow, 13., MUTED))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.open_citation(target, Some(index), window, cx);
                        }));
                    Some(
                        h_flex()
                            .gap_1()
                            .child(details)
                            .when_some(
                                citation_web_button(
                                    ("open-cited-web", row),
                                    citation,
                                    Some(source),
                                ),
                                |row, link| row.child(link),
                            )
                            .when_some(source.citation_scan(citation), |row_actions, scan| {
                                row_actions.child(
                                    icon_button(
                                        ("open-cited-document", row),
                                        Icon::Document,
                                        format!("Open documents for {}", source.title),
                                    )
                                    .on_click(cx.listener(
                                        move |app, _, window, cx| {
                                            app.open_source_document(source_id, scan, window, cx);
                                        },
                                    )),
                                )
                            }),
                    )
                },
            ))
            .when(!person.details.sources.is_empty(), |sources| {
                sources.child(
                    v_flex()
                        .pt_1()
                        .gap_1()
                        .child(eyebrow("Source notes"))
                        .child(
                            label(person.details.sources.clone(), 13., SECONDARY)
                                .line_height(crate::settings::line_height(22.)),
                        ),
                )
            })
            .child(
                h_flex()
                    .pt_2()
                    .justify_between()
                    .gap_2()
                    .child(title("Web links", 14.))
                    .child(
                        icon_button("add-profile-link", Icon::Plus, "Add web link").on_click(
                            cx.listener(|app, _, window, cx| {
                                app.open_profile_action(ProfileAction::Link(None), window, cx);
                            }),
                        ),
                    ),
            )
            .when(person.profile.links.is_empty(), |panel| {
                panel.child(label("No web links added.", 12., MUTED))
            })
            .children(
                person
                    .profile
                    .links
                    .iter()
                    .enumerate()
                    .map(|(index, link)| {
                        let url = link.url.clone();
                        h_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .id(("open-profile-link", index))
                                    .role(Role::Button)
                                    .tab_stop(true)
                                    .aria_label(format!("Open {}", link.title))
                                    .cursor_pointer()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .p_1()
                                    .rounded(px(5.))
                                    .hover(|style| style.bg(rgb(SURFACE)))
                                    .focus(|style| style.bg(rgb(TINT)))
                                    .child(
                                        label(link.title.clone(), 13., ACCENT)
                                            .truncate()
                                            .flex_1()
                                            .min_w_0(),
                                    )
                                    .child(icon(Icon::Arrow, 13., ACCENT))
                                    .on_click(move |_, _, cx| {
                                        if is_web_url(&url) {
                                            cx.open_url(&url);
                                        }
                                    }),
                            )
                            .child(
                                icon_button(
                                    ("edit-profile-link", index),
                                    Icon::Edit,
                                    "Edit web link",
                                )
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.open_profile_action(
                                            ProfileAction::Link(Some(index)),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                    }),
            )
    }
}

fn vital(name: &'static str, date: &str) -> Div {
    v_flex().gap_1().min_w_0().child(eyebrow(name)).child(label(
        if date.is_empty() {
            "Unknown".into()
        } else {
            date.to_owned()
        },
        13.,
        SECONDARY,
    ))
}

fn timeline_row(
    index: usize,
    person: &Person,
    key: EventKey,
    event: &LifeEvent,
    shared_with: Option<String>,
    cx: &mut Context<Geyn>,
) -> Div {
    let kind = event.kind;
    let count = person.event_citation_count(key, event);
    let alternate = match key {
        EventKey::Additional(index) if kind.unique() => Some(index),
        _ => None,
    };
    let preferred = matches!(key, EventKey::Primary(_))
        && kind.unique()
        && person
            .profile
            .events
            .iter()
            .any(|entry| !entry.primary && entry.kind == kind);
    let name = if shared_with.is_some() {
        kind.label()
    } else {
        event.name()
    };
    let target = CitationTarget::event(person.id, key);
    let edit_button = h_flex()
        .id(("timeline-event", index))
        .role(Role::Button)
        .tab_stop(true)
        .aria_label(format!("Edit {name}"))
        .items_start()
        .gap_2()
        .px_2()
        .py_1()
        .rounded(px(5.))
        .w_full()
        .min_w_0()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(SURFACE)))
        .focus(|style| style.bg(rgb(TINT)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(title(name.to_owned(), 15.))
                        .when(preferred, |row| {
                            row.child(eyebrow("Preferred").text_color(rgb(ACCENT)))
                        })
                        .when(alternate.is_some(), |row| row.child(eyebrow("Alternate"))),
                )
                .when_some(shared_with, |row, partner| {
                    row.child(label(partner, 13., SECONDARY))
                })
                .when(
                    matches!(key, EventKey::Relationship(_)) && !event.title.is_empty(),
                    |row| row.child(label(event.title.clone(), 12., MUTED)),
                )
                .when(
                    kind == EventKind::Occupation && !event.title.is_empty(),
                    |row| row.child(eyebrow("Occupation")),
                )
                .when(!event.place.is_empty(), |row| {
                    row.child(label(event.place.clone(), 13., SECONDARY))
                })
                .when(!event.note.is_empty(), |row| {
                    row.child(
                        label(event.note.clone(), 13., SECONDARY)
                            .line_height(crate::settings::line_height(20.)),
                    )
                }),
        )
        .child(div().mt(px(3.)).child(icon(Icon::Edit, 13., MUTED)))
        .on_click(cx.listener(move |app, _, window, cx| {
            if kind == EventKind::Census && matches!(key, EventKey::Relationship(_)) {
                app.open_census_record(target.person, Some(key), window, cx);
            } else {
                app.open_profile_action(ProfileAction::Event(kind, Some(key)), window, cx);
            }
        }));
    #[cfg(all(test, target_os = "windows"))]
    let edit_button = edit_button
        .relative()
        .child(crate::windows_ui_tests::target(format!(
            "edit-timeline-event-{index}"
        )));
    v_flex().min_w_0().child(edit_button).child(
        h_flex()
            .flex_wrap()
            .gap_1()
            .child(
                timeline_action(("add-event-citation", index), "Cite")
                    .aria_label(format!("Add citation for {name}"))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_citation(target, None, window, cx);
                    })),
            )
            .when_some(alternate, |row, alternate| {
                row.child(
                    timeline_action(("compare-vital-record", alternate), "Compare")
                        .aria_label(format!(
                            "Compare this {} record",
                            kind.label().to_lowercase()
                        ))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.open_profile_action(
                                ProfileAction::PreferVital(alternate),
                                window,
                                cx,
                            );
                        })),
                )
            })
            .when(count > 0, |row| {
                let caption = if count == 1 {
                    "1 citation".into()
                } else {
                    format!("{count} citations")
                };
                row.child(
                    timeline_action(("view-event-evidence", index), caption)
                        .aria_label(format!("View citations for {name}"))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.open_event_evidence(target.person, key, window, cx);
                        })),
                )
            }),
    )
}

fn timeline_action(id: (&'static str, usize), caption: impl Into<SharedString>) -> Stateful<Div> {
    let caption = caption.into();
    let button = h_flex()
        .id(id)
        .role(Role::Button)
        .tab_stop(true)
        .h(px(26.))
        .px_2()
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(SURFACE)))
        .focus(|style| style.bg(rgb(TINT)))
        .child(label(caption, 12., SECONDARY));
    #[cfg(all(test, target_os = "windows"))]
    let button = button.child(crate::windows_ui_tests::target(
        ElementId::from(id).to_string(),
    ));
    button
}

fn timeline_entry(date: Div, content: Div, first: bool, last: bool, dot: u32) -> Div {
    h_flex()
        .relative()
        .items_start()
        .child(date)
        .when(!(first && last), |row| {
            row.child(
                div()
                    .absolute()
                    .left(px(85.))
                    .top(px(if first { 22. } else { 0. }))
                    .when(!last, |line| line.bottom_0())
                    .when(last && !first, |line| line.h(px(22.)))
                    .w(px(1.))
                    .bg(rgb(LINE)),
            )
        })
        .child(
            div()
                .absolute()
                .left(px(82.))
                .top(px(19.))
                .size(px(7.))
                .rounded_full()
                .bg(rgb(dot)),
        )
        .child(div().ml(px(14.)).flex_1().min_w_0().py_3().child(content))
}

fn timeline_date(date: &str, age: Option<String>) -> Div {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut column = v_flex()
        .w(px(78.))
        .flex_shrink_0()
        .items_end()
        .text_right()
        .pt_4()
        .gap_1();
    if let Some(date) = DatePoint::parse(date) {
        let (year, month, day) = date.parts();
        column = column
            .child(
                serif_title(year.to_string(), 16.).line_height(crate::settings::line_height(17.)),
            )
            .when_some(month, |column, month| {
                let month = MONTHS[usize::from(month - 1)];
                let detail = day.map_or_else(|| month.to_owned(), |day| format!("{day} {month}"));
                column.child(
                    label(detail, 12., SECONDARY).line_height(crate::settings::line_height(15.)),
                )
            });
    } else {
        column = column.child(
            label(
                if date.trim().is_empty() {
                    "Undated"
                } else {
                    date
                }
                .to_owned(),
                12.,
                SECONDARY,
            )
            .line_height(crate::settings::line_height(15.)),
        );
    }
    column.when_some(age, |row, age| row.child(label(age, 11., SECONDARY)))
}

fn record_scroll_target(
    pending: Rc<Cell<bool>>,
    scroll: ScrollHandle,
    view: EntityId,
) -> impl IntoElement {
    canvas(
        move |bounds, _, cx| {
            let top = bounds.top() - scroll.offset().y;
            cx.defer(move |cx| {
                if pending.replace(false) {
                    let offset = (scroll.bounds().top() + px(12.) - top)
                        .clamp(-scroll.max_offset().y, px(0.));
                    scroll.set_offset(point(px(0.), offset));
                    cx.notify(view);
                }
            });
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

fn family_milestone(
    relative: &Person,
    relation: &str,
    event: &LifeEvent,
    cx: &mut Context<Geyn>,
) -> Div {
    let id = relative.id;
    let key = EventKey::Primary(event.kind);
    let description = format!("{} · {}", relation, event.kind.label());
    let row_id = format!("family-timeline-event-{id}-{}", event.kind as usize);
    let row = h_flex()
        .id(row_id.clone())
        .role(Role::Button)
        .tab_stop(true)
        .aria_label(format!(
            "{description} for {}. Open this record",
            relative.name
        ))
        .gap_2()
        .px_2()
        .py_1()
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(SURFACE)))
        .focus(|style| style.bg(rgb(TINT)))
        .child(person_avatar(relative, 34., false))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(title(relative.name.clone(), 14.))
                .child(label(description, 12., SECONDARY))
                .when(!event.place.is_empty(), |row| {
                    row.child(label(event.place.clone(), 12., MUTED))
                }),
        )
        .child(icon(Icon::Arrow, 13., MUTED))
        .on_click(cx.listener(move |app, _, window, cx| {
            app.open_timeline_record(id, key, window, cx);
        }));
    #[cfg(all(test, target_os = "windows"))]
    let row = row.child(crate::windows_ui_tests::target(row_id));
    div().child(row)
}

fn photo_tile(name: &str, date: &str, photo: &Portrait) -> Div {
    v_flex()
        .w(px(224.))
        .min_w_0()
        .p_2()
        .gap_2()
        .rounded(px(8.))
        .bg(rgb(BASE))
        .cursor_pointer()
        .child(
            img(photo.image())
                .w_full()
                .h(px(176.))
                .object_fit(ObjectFit::Contain)
                .rounded(px(6.)),
        )
        .child(title(name.to_owned(), 13.).truncate())
        .when(!date.is_empty(), |tile| {
            tile.child(label(date.to_owned(), 12., SECONDARY))
        })
}

fn research_item(name: &str, complete: bool, action: Stateful<Div>) -> Div {
    h_flex()
        .justify_between()
        .px_3()
        .py_2()
        .gap_2()
        .bg(rgb(BASE))
        .rounded(px(7.))
        .child(title(name.to_owned(), 14.))
        .when(complete, |row| {
            row.child(
                h_flex()
                    .gap_2()
                    .child(icon(Icon::Check, 14., ACCENT))
                    .child(label("Recorded", 12., SECONDARY)),
            )
        })
        .when(!complete, |row| row.child(action))
}

fn profile_panel() -> Div {
    v_flex().gap_3().p_3().rounded(px(4.)).bg(rgb(PANEL))
}

fn relative_link(group: &'static str, person: &Person, detail: Option<String>) -> Stateful<Div> {
    let name = &person.name;
    let accessible = detail.as_ref().map_or_else(
        || format!("Open profile for {name}"),
        |detail| format!("Open profile for {name} · {detail}"),
    );
    let row = h_flex()
        .id((group, person.id))
        .role(Role::Button)
        .tab_stop(true)
        .aria_label(accessible)
        .gap_3()
        .h(px(45.))
        .px_2()
        .rounded(px(7.))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(SURFACE)))
        .focus(|style| style.bg(rgb(TINT)))
        .child(person_avatar(person, 35., false))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(title(person.name.clone(), 13.).truncate())
                .when_some(detail, |row, detail| {
                    row.child(label(detail, 11., SECONDARY).truncate())
                }),
        )
        .child(icon(Icon::Arrow, 13., MUTED));
    #[cfg(all(test, target_os = "windows"))]
    let row = row.when_some(
        match group {
            "Siblings" => Some("sibling"),
            "Partners" => Some("partner"),
            _ => None,
        },
        |row, prefix| {
            row.child(crate::windows_ui_tests::target(format!(
                "{prefix}-profile-{}",
                person.id
            )))
        },
    );
    row
}
