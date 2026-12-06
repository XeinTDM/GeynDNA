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
    life::{DateFilter, TimelineFilter},
    model::PersonId,
    pedigree_view::PedigreeView,
    places::{Place, PlaceKey, PlaceUse, Places},
    profile::ProfileTab,
    profile_edit::ProfileAction,
    review_view::TreeReview,
    ui::*,
};

#[path = "historical_place_view.rs"]
mod historical_place_view;
#[path = "place_map.rs"]
mod place_map;
use historical_place_view::HistoricalPlaceEditor;
use place_map::MapView;

const PLACES_PER_PAGE: usize = 8;
const RECORDS_PER_PAGE: usize = 7;

pub struct PlacesView {
    index: Places,
    visible: Option<Places>,
    context: Option<PlaceContext>,
    scoped: bool,
    chronological: bool,
    dates: DateFilter,
    date_fields: [Entity<InputState>; 2],
    choosing_dates: bool,
    revision: u64,
    query: Entity<InputState>,
    selected: Option<usize>,
    place_page: usize,
    record_page: usize,
    rename: Option<Entity<InputState>>,
    historical_editor: Option<HistoricalPlaceEditor>,
    map: Option<MapView>,
    status: Option<(String, bool)>,
    scroll: ScrollHandle,
}

pub(crate) struct PlaceRecordReturn {
    view: Box<PlacesView>,
    profile_depth: usize,
    tab: ProfileTab,
    filter: TimelineFilter,
    gallery_error: Option<String>,
    review: Option<TreeReview>,
    pedigree: Option<PedigreeView>,
}

enum PlaceContext {
    Profile(PersonId),
    Canvas,
}

impl PlacesView {
    #[cfg(all(test, target_os = "windows"))]
    pub(crate) fn active_dates(&self) -> DateFilter {
        self.dates
    }

    fn results(&self) -> &Places {
        self.visible.as_ref().unwrap_or(&self.index)
    }

    fn select_matching(&mut self, cx: &App) {
        let matches = self.results().find(&self.query.read(cx).value());
        if self
            .selected
            .is_none_or(|selected| !matches.contains(&selected))
        {
            self.selected = matches.first().copied();
            self.record_page = 0;
        }
        self.place_page = self
            .selected
            .and_then(|selected| matches.iter().position(|&index| index == selected))
            .map_or(0, |row| row / PLACES_PER_PAGE);
    }

    fn place(&self) -> Option<&Place> {
        self.selected
            .and_then(|index| self.results().entries.get(index))
    }

    fn original_place(&self) -> Option<&Place> {
        let selected = self.place()?;
        self.index
            .entries
            .iter()
            .find(|place| place.key == selected.key)
    }
}

fn input(
    name: &'static str,
    placeholder: &'static str,
    value: &str,
    window: &mut Window,
    cx: &mut Context<Geyn>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(placeholder);
        input.set_accessibility(
            InputAccessibility::new(Some(Role::TextInput)).with_label(Some(name.into())),
        );
        input.set_value(value, window, cx);
        input
    })
}

impl Geyn {
    fn set_places_page(&mut self, page: usize, records: bool, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
            if records {
                view.record_page = page;
            } else {
                view.place_page = page;
            }
            cx.notify();
        }
    }

    pub fn open_places(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_places_for(None, window, cx);
    }

    pub fn open_places_for(
        &mut self,
        person: Option<PersonId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some() || self.current_load_error().is_some() {
            return;
        }
        let context = person
            .or_else(|| self.current_profile().map(|person| person.id))
            .map(PlaceContext::Profile)
            .or_else(|| {
                (self.branch.is_some()
                    || self.group_anchor.is_some()
                    || self.relationship_trace.is_some())
                .then_some(PlaceContext::Canvas)
            });
        let query = input("Find a place", "Search places…", "", window, cx);
        cx.subscribe(&query, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(FileWorkflow::Places(view)) = &mut app.file_workflow
                && view.rename.is_none()
                && view.historical_editor.is_none()
            {
                view.select_matching(cx);
                cx.notify();
            }
        })
        .detach();
        let index = Places::new(self.family());
        let selected = (!index.entries.is_empty()).then_some(0);
        query.read(cx).focus_handle(cx).focus(window, cx);
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Places(Box::new(PlacesView {
            index,
            visible: None,
            context,
            scoped: person.is_some(),
            chronological: person.is_some(),
            dates: DateFilter::default(),
            date_fields: [
                input("Places from date", "Year or date", "", window, cx),
                input("Places through date", "Year or date", "", window, cx),
            ],
            choosing_dates: false,
            revision: self.family_revision,
            query,
            selected,
            place_page: 0,
            record_page: 0,
            rename: None,
            historical_editor: None,
            map: None,
            status: None,
            scroll: ScrollHandle::new(),
        })));
        self.rebuild_places_results(None, cx);
        cx.notify();
    }

    fn rebuild_places_results(&mut self, preferred: Option<PlaceKey>, cx: &App) {
        let Some(FileWorkflow::Places(view)) = &self.file_workflow else {
            return;
        };
        let scope = match &view.context {
            Some(PlaceContext::Profile(id)) if view.scoped => Some(HashSet::from([*id])),
            Some(PlaceContext::Canvas) if view.scoped => Some(
                self.graph_row_indices()
                    .iter()
                    .flatten()
                    .map(|&index| self.family().people[index].id)
                    .collect(),
            ),
            _ => None,
        };
        let visible = (scope.is_some()
            || view.dates != DateFilter::default()
            || view.chronological)
            .then(|| {
                view.index.filtered(
                    self.family(),
                    scope.as_ref(),
                    view.dates,
                    view.chronological,
                )
            });
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
            view.visible = visible;
            view.selected = preferred.as_ref().and_then(|name| {
                view.results()
                    .entries
                    .iter()
                    .position(|place| &place.key == name)
            });
            view.record_page = 0;
            view.select_matching(cx);
        }
        self.refresh_place_map();
    }

    fn update_places_filter(
        &mut self,
        change: impl FnOnce(&mut PlacesView),
        cx: &mut Context<Self>,
    ) {
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
            let preferred = view.place().map(|place| place.key.clone());
            view.status = None;
            change(view);
            self.rebuild_places_results(preferred, cx);
            cx.notify();
        }
    }

    fn apply_places_dates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Places(view)) = &mut self.file_workflow else {
            return;
        };
        let [from, through] = view
            .date_fields
            .each_ref()
            .map(|input| input.read(cx).value());
        match DateFilter::parse(from.trim(), through.trim()) {
            Ok(dates) => {
                view.query.read(cx).focus_handle(cx).focus(window, cx);
                self.update_places_filter(
                    |view| {
                        view.dates = dates;
                        view.choosing_dates = false;
                    },
                    cx,
                );
            }
            Err(error) => {
                view.status = Some((error.into(), true));
                cx.notify();
            }
        }
    }

    pub fn refresh_places(&mut self, cx: &App) {
        let Some(FileWorkflow::Places(view)) = &self.file_workflow else {
            return;
        };
        if view.revision == self.family_revision {
            return;
        }
        let preferred = view.place().map(|place| place.key.clone());
        let index = Places::new(self.family());
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
            view.index = index;
            view.revision = self.family_revision;
            view.rename = None;
            view.historical_editor = None;
            if let Some(map) = &mut view.map {
                map.selected = None;
            }
        }
        self.rebuild_places_results(preferred, cx);
    }

    fn rename_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Places(view)) = &mut self.file_workflow else {
            return;
        };
        let Some(place) = view.original_place() else {
            return;
        };
        let field = input(
            "Replacement place name",
            "Place name",
            &place.name,
            window,
            cx,
        );
        cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        field.read(cx).focus_handle(cx).focus(window, cx);
        view.status = None;
        view.rename = Some(field);
        cx.notify();
    }

    fn cancel_place_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
            view.rename = None;
            view.status = None;
            view.query.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    fn save_place_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Places(view)) = &self.file_workflow else {
            return;
        };
        let Some(place) = view.original_place() else {
            return;
        };
        let Some(field) = &view.rename else { return };
        let replacement = field.read(cx).value().trim().to_owned();
        let count = place.records.len();
        let result = if view.revision == self.family_revision {
            self.family()
                .with_renamed_place(place, &replacement)
                .map_err(str::to_owned)
                .and_then(|family| self.store_family(family, "place rename"))
        } else {
            Err("The tree changed. Reopen Places and try again.".into())
        };
        match result {
            Ok(()) => {
                self.refresh_places(cx);
                if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
                    view.selected = view
                        .results()
                        .entries
                        .iter()
                        .position(|place| place.key == PlaceKey::Recorded(replacement.clone()));
                    view.query
                        .update(cx, |input, cx| input.set_value(&replacement, window, cx));
                    view.select_matching(cx);
                    view.status = Some((format!("Updated {}", record_count(count)), false));
                    view.query.read(cx).focus_handle(cx).focus(window, cx);
                }
            }
            Err(error) => {
                if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
                    view.status = Some((error, true));
                }
            }
        }
        cx.notify();
    }

    fn open_place_record(
        &mut self,
        record: PlaceUse,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if revision != self.family_revision
            || !matches!(self.file_workflow, Some(FileWorkflow::Places(_)))
        {
            return;
        }
        let Some(event) = record.event(self.family()) else {
            return;
        };
        let participants = record.participants(self.family());
        let preferred = match &self.file_workflow {
            Some(FileWorkflow::Places(view)) if view.scoped => match view.context {
                Some(PlaceContext::Profile(id)) if participants.contains(&id) => Some(id),
                Some(PlaceContext::Canvas) => self
                    .graph_row_indices()
                    .iter()
                    .flatten()
                    .map(|&index| self.family().people[index].id)
                    .find(|id| participants.contains(id)),
                _ => None,
            },
            _ => None,
        };
        let Some(id) = preferred.or_else(|| participants.first().copied()) else {
            return;
        };
        let Some(FileWorkflow::Places(view)) = self.file_workflow.take() else {
            return;
        };
        let origin = PlaceRecordReturn {
            view,
            profile_depth: self.profile_history.len(),
            tab: self.profile_tab,
            filter: self.profile_filter.clone(),
            gallery_error: self.gallery_error.take(),
            review: self.tree_review.take(),
            pedigree: self.pedigree.take(),
        };
        self.open_profile(id, window, cx);
        self.profile_tab = ProfileTab::Timeline;
        self.open_profile_action(
            ProfileAction::Event(event.kind, Some(record.key())),
            window,
            cx,
        );
        if let Some(editor) = &mut self.profile_editor {
            editor.places_origin = Some(origin);
        } else {
            self.restore_place_record(origin, window, cx);
        }
    }

    pub(crate) fn restore_place_record(
        &mut self,
        origin: PlaceRecordReturn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.profile_history.truncate(origin.profile_depth);
        self.profile_tab = origin.tab;
        self.profile_filter = origin.filter;
        self.gallery_error = origin.gallery_error;
        self.tree_review = origin.review;
        self.pedigree = origin.pedigree;
        let page = origin.view.record_page;
        let selected = origin.view.place().map(|place| place.key.clone());
        self.file_workflow = Some(FileWorkflow::Places(origin.view));
        self.refresh_places(cx);
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
            if view.place().map(|place| &place.key) == selected.as_ref() {
                view.record_page = page;
            }
            if view.map.is_some() {
                self.file_focus.focus(window, cx);
            } else {
                view.query.read(cx).focus_handle(cx).focus(window, cx);
            }
        }
        cx.notify();
    }

    pub fn places_content(&self, view: &PlacesView, cx: &mut Context<Self>) -> Div {
        let content = if let Some(editor) = &view.historical_editor {
            self.historical_place_editor(editor, cx)
        } else if let Some(map) = &view.map {
            self.place_map(view, map, cx)
        } else {
            match (&view.rename, view.original_place()) {
                (Some(field), Some(place)) => {
                    let replacement = field.read(cx).value();
                    let merges = replacement.trim() != place.name
                        && view.index.entries.iter().any(|entry| {
                            entry.key == PlaceKey::Recorded(replacement.trim().into())
                        });
                    v_flex()
                    .p_4()
                    .gap_3()
                    .child(title(place.name.clone(), 17.))
                    .child(field_label("Replace with", crate::ui::field(field, Some(Icon::Pin))))
                    .when(merges, |body| {
                        body.child(label("The new name already exists. Its place entry will include these events.", 13., SECONDARY))
                    })
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(button("cancel-place-rename", "Cancel", None, false)
                                .on_click(cx.listener(|app, _, window, cx| app.cancel_place_rename(window, cx))))
                            .child(button(
                                "save-place-rename",
                                format!("Update {}", record_count(place.records.len())),
                                None,
                                true,
                            ).on_click(cx.listener(|app, _, window, cx| app.save_place_rename(window, cx)))),
                    )
                }
                _ => self.places_browser(view, cx),
            }
        };
        v_flex()
            .min_h_0()
            .when_some(view.status.as_ref(), |body, (message, error)| {
                body.child(
                    label(
                        message.clone(),
                        13.,
                        if *error { ACCENT } else { SECONDARY },
                    )
                    .px_4()
                    .pt_3(),
                )
            })
            .child(
                div()
                    .id("places-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&view.scroll)
                    .child(content),
            )
            .when(
                view.rename.is_none() && view.historical_editor.is_none(),
                |body| {
                    body.child(
                        h_flex()
                            .flex_shrink_0()
                            .justify_end()
                            .p_3()
                            .border_t_1()
                            .border_color(rgb(LINE))
                            .child(button("close-places", "Done", None, false).on_click(
                                cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                            )),
                    )
                },
            )
    }

    fn places_browser(&self, view: &PlacesView, cx: &mut Context<Self>) -> Div {
        let matching = view.results().find(&view.query.read(cx).value());
        let pages = matching.len().div_ceil(PLACES_PER_PAGE).max(1);
        let page = view.place_page.min(pages - 1);
        let locations = v_flex()
            .w(px(286.))
            .flex_shrink_0()
            .min_w_0()
            .border_r_1()
            .border_color(rgb(LINE))
            .p_3()
            .gap_2()
            .child(field(&view.query, Some(Icon::Search)))
            .when(matching.is_empty(), |body| {
                body.child(
                    label(
                        if view.index.entries.is_empty() {
                            "No places recorded yet."
                        } else {
                            "No places match these filters."
                        },
                        13.,
                        SECONDARY,
                    )
                    .p_2(),
                )
            })
            .children(
                matching
                    .into_iter()
                    .skip(page * PLACES_PER_PAGE)
                    .take(PLACES_PER_PAGE)
                    .enumerate()
                    .map(|(row, index)| {
                        let place = &view.results().entries[index];
                        button(
                            ("place-result", row),
                            place.name.clone(),
                            Some(Icon::Pin),
                            view.selected == Some(index),
                        )
                        .justify_start()
                        .overflow_hidden()
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(FileWorkflow::Places(view)) = &mut app.file_workflow {
                                view.selected = Some(index);
                                view.record_page = 0;
                                view.status = None;
                                cx.notify();
                            }
                        }))
                    }),
            )
            .child(places_pager(page, pages, false, cx));
        let records =
            v_flex()
                .flex_1()
                .min_w_0()
                .p_4()
                .gap_2()
                .when_some(view.place(), |body, place| {
                    let pages = place.records.len().div_ceil(RECORDS_PER_PAGE).max(1);
                    let page = view.record_page.min(pages - 1);
                    body.child(
                        h_flex()
                            .gap_2()
                            .justify_between()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(title(place.name.clone(), 17.))
                                    .child(label(
                                        format!(
                                            "{} · {} {}",
                                            record_count(place.records.len()),
                                            place.people,
                                            if place.people == 1 {
                                                "person"
                                            } else {
                                                "people"
                                            },
                                        ),
                                        12.,
                                        SECONDARY,
                                    )),
                            )
                            .when(matches!(place.key, PlaceKey::Recorded(_)), |row| {
                                row.child(
                                    button(
                                        "link-place-spelling",
                                        "Link spelling…",
                                        Some(Icon::Pin),
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        |app, _, window, cx| {
                                            app.link_place_records(None, window, cx)
                                        },
                                    )),
                                )
                            })
                            .when(matches!(place.key, PlaceKey::Recorded(_)), |row| {
                                row.child(
                                    button(
                                        "rename-place",
                                        if view.scoped || view.dates != DateFilter::default() {
                                            "Rename everywhere"
                                        } else {
                                            "Rename place"
                                        },
                                        Some(Icon::Edit),
                                        false,
                                    )
                                    .flex_shrink_0()
                                    .on_click(cx.listener(
                                        |app, _, window, cx| app.rename_place(window, cx),
                                    )),
                                )
                            }),
                    )
                    .when_some(self.historical_place_details(place, cx), |body, details| {
                        body.child(details)
                    })
                    .children(
                        place
                            .records
                            .iter()
                            .copied()
                            .skip(page * RECORDS_PER_PAGE)
                            .take(RECORDS_PER_PAGE)
                            .enumerate()
                            .filter_map(|(row, record)| {
                                let event = record.event(self.family())?;
                                let names: Vec<_> = record
                                    .participants(self.family())
                                    .iter()
                                    .filter_map(|&id| {
                                        self.family().get(id).map(|person| person.name.as_str())
                                    })
                                    .collect();
                                let date = if event.date.is_empty() {
                                    "Date unknown"
                                } else {
                                    &event.date
                                };
                                let revision = view.revision;
                                Some(
                                    h_flex()
                                        .gap_2()
                                        .p_2()
                                        .rounded(px(7.))
                                        .bg(rgb(BASE))
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_1()
                                                .child(title(names.join(" & "), 13.).truncate())
                                                .child(
                                                    label(
                                                        format!(
                                                            "{} · {date} · {}",
                                                            event.name(),
                                                            event.place
                                                        ),
                                                        12.,
                                                        SECONDARY,
                                                    )
                                                    .truncate(),
                                                ),
                                        )
                                        .child(
                                            icon_button(
                                                ("link-place-record", row),
                                                Icon::Pin,
                                                "Link this event to a place",
                                            )
                                            .on_click(
                                                cx.listener(move |app, _, window, cx| {
                                                    app.link_place_records(Some(record), window, cx)
                                                }),
                                            ),
                                        )
                                        .child(
                                            icon_button(
                                                ("open-place-record", row),
                                                Icon::Arrow,
                                                "Open event",
                                            )
                                            .on_click(
                                                cx.listener(move |app, _, window, cx| {
                                                    app.open_place_record(
                                                        record, revision, window, cx,
                                                    )
                                                }),
                                            ),
                                        ),
                                )
                            }),
                    )
                    .child(places_pager(page, pages, true, cx))
                });
        v_flex()
            .child(self.places_filters(view, cx))
            .child(h_flex().items_start().child(locations).child(records))
    }

    fn places_filters(&self, view: &PlacesView, cx: &mut Context<Self>) -> Div {
        let scope = match view.context {
            Some(PlaceContext::Profile(_)) => Some("This profile"),
            Some(PlaceContext::Canvas) => Some("Visible people"),
            None => None,
        };
        v_flex()
            .min_w_0()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .when_some(scope, |row, scope| {
                        row.child(
                            button(
                                "places-scope",
                                scope,
                                view.scoped.then_some(Icon::Check),
                                view.scoped,
                            )
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.update_places_filter(|view| view.scoped = !view.scoped, cx)
                            })),
                        )
                    })
                    .when(scope.is_some(), |row| {
                        row.child(
                            button("places-map", "Event map", Some(Icon::Pin), false).on_click(
                                cx.listener(|app, _, window, cx| app.show_place_map(window, cx)),
                            ),
                        )
                    })
                    .child(
                        button(
                            "new-historical-place",
                            "New place…",
                            Some(Icon::Plus),
                            false,
                        )
                        .on_click(
                            cx.listener(|app, _, window, cx| app.new_historical_place(window, cx)),
                        ),
                    )
                    .child(
                        button(
                            "places-order",
                            if view.chronological {
                                "Earliest event"
                            } else {
                                "Place name"
                            },
                            Some(Icon::ChevronDown),
                            false,
                        )
                        .aria_label(if view.chronological {
                            "Sort by place name"
                        } else {
                            "Sort by earliest event"
                        })
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.update_places_filter(
                                |view| view.chronological = !view.chronological,
                                cx,
                            )
                        })),
                    )
                    .child(
                        button(
                            "choose-places-dates",
                            view.dates.label(),
                            Some(Icon::Calendar),
                            view.choosing_dates,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            if let Some(FileWorkflow::Places(view)) = &mut app.file_workflow {
                                view.choosing_dates = !view.choosing_dates;
                                view.status = None;
                                if view.choosing_dates {
                                    for (field, value) in
                                        view.date_fields.iter().zip(view.dates.fields())
                                    {
                                        field.update(cx, |input, cx| {
                                            input.set_value(value, window, cx)
                                        });
                                    }
                                    view.date_fields[0]
                                        .read(cx)
                                        .focus_handle(cx)
                                        .focus(window, cx);
                                }
                                cx.notify();
                            }
                        })),
                    )
                    .when(view.dates != DateFilter::default(), |row| {
                        row.child(
                            icon_button("clear-places-dates", Icon::Close, "Clear date range")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.update_places_filter(
                                        |view| {
                                            view.dates = DateFilter::default();
                                            view.choosing_dates = false;
                                        },
                                        cx,
                                    )
                                })),
                        )
                    }),
            )
            .when(view.choosing_dates, |body| {
                let through = field(&view.date_fields[1], None).relative();
                #[cfg(all(test, target_os = "windows"))]
                let through = through.child(crate::windows_ui_tests::target(
                    "places-through-date".into(),
                ));
                body.child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(field_label("From", field(&view.date_fields[0], None))),
                        )
                        .child(field_label("Through", through).flex_1().min_w_0())
                        .child(
                            button("apply-places-dates", "Apply dates", None, true).on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.apply_places_dates(window, cx)
                                }),
                            ),
                        ),
                )
            })
    }
}

fn record_count(count: usize) -> String {
    format!("{count} {}", if count == 1 { "event" } else { "events" })
}

fn places_pager(page: usize, pages: usize, records: bool, cx: &mut Context<Geyn>) -> Div {
    h_flex().justify_end().gap_1().when(pages > 1, |row| {
        row.when(page > 0, |row| {
            row.child(
                icon_button(
                    ("previous-places-page", usize::from(records)),
                    Icon::Back,
                    if records {
                        "Previous events"
                    } else {
                        "Previous places"
                    },
                )
                .on_click(
                    cx.listener(move |app, _, _, cx| app.set_places_page(page - 1, records, cx)),
                ),
            )
        })
        .child(label(format!("{} of {pages}", page + 1), 12., SECONDARY))
        .when(page + 1 < pages, |row| {
            row.child(
                icon_button(
                    ("next-places-page", usize::from(records)),
                    Icon::Arrow,
                    if records {
                        "Next events"
                    } else {
                        "Next places"
                    },
                )
                .on_click(
                    cx.listener(move |app, _, _, cx| app.set_places_page(page + 1, records, cx)),
                ),
            )
        })
    })
}
