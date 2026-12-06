use super::*;
use crate::{
    person_search::search_key,
    places::{Coordinates, HistoricalPlace, NameUsage},
};

const PLACE_FIELDS: [(&str, &str); 6] = [
    ("Place name", "Preferred name"),
    ("Town", "Town or city"),
    ("Parish", "Parish or municipality"),
    ("Region", "County, region or country"),
    ("Latitude", "Decimal degrees"),
    ("Longitude", "Decimal degrees"),
];

pub(super) struct HistoricalPlaceEditor {
    id: Option<u64>,
    records: Vec<PlaceUse>,
    recorded_spelling: Option<String>,
    editing_name: bool,
    editing_place: bool,
    search: Entity<InputState>,
    fields: [Entity<InputState>; 6],
    spelling: Entity<InputState>,
    dates: [Entity<InputState>; 2],
}

impl HistoricalPlaceEditor {
    fn load(
        &mut self,
        id: Option<u64>,
        place: &HistoricalPlace,
        window: &mut Window,
        cx: &mut Context<Geyn>,
    ) {
        self.id = id;
        let (latitude, longitude) = place.coordinates.map_or_else(
            || (String::new(), String::new()),
            |coordinates| {
                let (latitude, longitude) = coordinates.degrees();
                (latitude.to_string(), longitude.to_string())
            },
        );
        for (field, value) in self.fields.iter().zip([
            &place.name,
            &place.town,
            &place.parish,
            &place.region,
            &latitude,
            &longitude,
        ]) {
            field.update(cx, |field, cx| field.set_value(value, window, cx));
        }
        let name = self.spelling.read(cx).value();
        let usage = place.names.get(name.as_str()).cloned().unwrap_or_default();
        for (field, value) in self.dates.iter().zip([usage.from, usage.through]) {
            field.update(cx, |field, cx| field.set_value(&value, window, cx));
        }
    }
}

impl Geyn {
    pub(super) fn link_place_records(
        &mut self,
        record: Option<PlaceUse>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(FileWorkflow::Places(view)) = &self.file_workflow else {
            return;
        };
        let records = if let Some(record) = record {
            vec![record]
        } else {
            let Some(place) = view.place() else { return };
            place.records.clone()
        };
        let Some(event) = records
            .first()
            .and_then(|record| record.event(self.family()))
        else {
            return;
        };
        let linked = self.family().historical_place_for(&event).map(|(id, _)| id);
        self.start_historical_editor(
            linked,
            records,
            Some(event.place.trim().into()),
            true,
            false,
            window,
            cx,
        );
    }

    pub(super) fn edit_historical_place(
        &mut self,
        id: Option<u64>,
        spelling: Option<String>,
        editing_name: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_historical_editor(id, Vec::new(), spelling, editing_name, true, window, cx);
    }

    fn start_historical_editor(
        &mut self,
        id: Option<u64>,
        records: Vec<PlaceUse>,
        spelling: Option<String>,
        editing_name: bool,
        editing_place: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default = HistoricalPlace {
            name: spelling.clone().unwrap_or_default(),
            ..Default::default()
        };
        let place = id
            .and_then(|id| self.family().historical_places.get(&id))
            .unwrap_or(&default);
        let mut editor = HistoricalPlaceEditor {
            id,
            records,
            recorded_spelling: spelling.clone(),
            editing_name,
            editing_place,
            search: input(
                "Find a saved place",
                "Search names or regions…",
                "",
                window,
                cx,
            ),
            fields: PLACE_FIELDS
                .map(|(label, placeholder)| input(label, placeholder, "", window, cx)),
            spelling: input(
                "Historical name or spelling",
                "Name used in records",
                spelling.as_deref().unwrap_or(""),
                window,
                cx,
            ),
            dates: [
                input("Name used from", "Year or date", "", window, cx),
                input("Name used through", "Year or date", "", window, cx),
            ],
        };
        editor.load(id, place, window, cx);
        cx.subscribe(&editor.search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let focus = if !editing_place {
            &editor.search
        } else if editing_name && spelling.is_none() {
            &editor.spelling
        } else if editing_name {
            &editor.dates[0]
        } else {
            &editor.fields[0]
        };
        focus.read(cx).focus_handle(cx).focus(window, cx);
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
            view.historical_editor = Some(editor);
            view.status = None;
            view.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    }

    fn choose_historical_place(
        &mut self,
        id: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = id
            .and_then(|id| self.family().historical_places.get(&id))
            .cloned();
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow
            && let Some(editor) = &mut view.historical_editor
        {
            if editor.id == id {
                return;
            }
            let place = place.unwrap_or_else(|| HistoricalPlace {
                name: editor.recorded_spelling.clone().unwrap_or_default(),
                ..Default::default()
            });
            editor.load(id, &place, window, cx);
            view.status = None;
            cx.notify();
        }
    }

    fn cancel_historical_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
            view.historical_editor = None;
            view.status = None;
            if view.map.is_some() {
                self.file_focus.focus(window, cx);
            } else {
                view.query.read(cx).focus_handle(cx).focus(window, cx);
            }
            cx.notify();
        }
    }

    fn save_historical_place(&mut self, unlink: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Places(view)) = &self.file_workflow else {
            return;
        };
        let Some(editor) = &view.historical_editor else {
            return;
        };
        if view.revision != self.family_revision {
            return;
        }
        let spelling = editor.spelling.read(cx).value().trim().to_owned();
        let result = if unlink {
            let [record] = editor.records.as_slice() else {
                return;
            };
            let family = self.family().with_unlinked_place(*record);
            self.store_family(family, "unlink historical place")
                .map(|()| PlaceKey::Recorded(spelling))
        } else {
            let mut place = editor
                .id
                .and_then(|id| self.family().historical_places.get(&id))
                .cloned()
                .unwrap_or_default();
            if editor.editing_place
                && editor.editing_name
                && editor.recorded_spelling.is_none()
                && place.names.contains_key(&spelling)
            {
                if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
                    view.status = Some((
                        "This name already exists. Open it to edit its dates.".into(),
                        true,
                    ));
                }
                cx.notify();
                return;
            }
            let [name, town, parish, region, latitude, longitude] = editor
                .fields
                .each_ref()
                .map(|field| field.read(cx).value().trim().to_owned());
            let [from, through] = editor
                .dates
                .each_ref()
                .map(|field| field.read(cx).value().trim().to_owned());
            let name_usage = editor
                .editing_name
                .then_some((spelling.as_str(), NameUsage { from, through }));
            Coordinates::parse(&latitude, &longitude)
                .and_then(|coordinates| {
                    place.name = name;
                    place.town = town;
                    place.parish = parish;
                    place.region = region;
                    place.coordinates = coordinates;
                    self.family().with_historical_place(
                        editor.id,
                        place,
                        name_usage,
                        &editor.records,
                    )
                })
                .map_err(str::to_owned)
                .and_then(|(family, id)| {
                    self.store_family(family, "historical place")?;
                    Ok(PlaceKey::Historical(id))
                })
        };
        match result {
            Ok(key) => {
                self.refresh_places(cx);
                self.cancel_historical_place(window, cx);
                if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
                    view.query
                        .update(cx, |field, cx| field.set_value("", window, cx));
                    view.status = Some((
                        if unlink {
                            "Place link removed"
                        } else {
                            "Historical place saved"
                        }
                        .into(),
                        false,
                    ));
                }
                self.rebuild_places_results(Some(key), cx);
            }
            Err(error) => {
                if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow {
                    view.status = Some((error, true));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn historical_place_details(
        &self,
        place: &Place,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let PlaceKey::Historical(id) = place.key else {
            return None;
        };
        let historical = self.family().historical_places.get(&id)?;
        Some(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            button(
                                "edit-historical-place",
                                "Edit place…",
                                Some(Icon::Edit),
                                false,
                            )
                            .on_click(cx.listener(
                                move |app, _, window, cx| {
                                    app.edit_historical_place(Some(id), None, false, window, cx)
                                },
                            )),
                        )
                        .child(
                            button(
                                "add-place-name",
                                "Add historical name…",
                                Some(Icon::Plus),
                                false,
                            )
                            .on_click(cx.listener(
                                move |app, _, window, cx| {
                                    app.edit_historical_place(Some(id), None, true, window, cx)
                                },
                            )),
                        ),
                )
                .children(
                    historical
                        .names
                        .iter()
                        .enumerate()
                        .map(|(index, (name, usage))| {
                            let name = name.clone();
                            let used = usage.display();
                            let text = if used.is_empty() {
                                name.clone()
                            } else {
                                format!("{name} · {used}")
                            };
                            button(
                                ("edit-place-name", index),
                                text,
                                Some(Icon::Calendar),
                                false,
                            )
                            .justify_start()
                            .on_click(cx.listener(
                                move |app, _, window, cx| {
                                    app.edit_historical_place(
                                        Some(id),
                                        Some(name.clone()),
                                        true,
                                        window,
                                        cx,
                                    )
                                },
                            ))
                        }),
                ),
        )
    }

    pub(super) fn historical_place_editor(
        &self,
        editor: &HistoricalPlaceEditor,
        cx: &mut Context<Self>,
    ) -> Div {
        let choosing = !editor.editing_place;
        let place = editor
            .id
            .and_then(|id| self.family().historical_places.get(&id));
        let can_unlink = match editor.records.as_slice() {
            [record] => record
                .event(self.family())
                .and_then(|event| self.family().historical_place_for(&event))
                .is_some(),
            _ => false,
        };
        let query = search_key(&editor.search.read(cx).value());
        let mut choices: Vec<_> = self
            .family()
            .historical_places
            .iter()
            .filter(|(_, place)| {
                let names = place
                    .names
                    .keys()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" ");
                let search = search_key(&format!("{} {names}", place.label()));
                query.split_whitespace().all(|term| search.contains(term))
            })
            .collect();
        choices.sort_by_cached_key(|(_, place)| place.label());
        v_flex()
            .p_4()
            .gap_3()
            .child(title(
                if choosing {
                    "Link to a historical place"
                } else if editor.editing_name {
                    "Historical name"
                } else {
                    "Historical place"
                },
                17.,
            ))
            .when_some(editor.recorded_spelling.as_ref(), |body, spelling| {
                body.child(label(
                    if choosing {
                        format!("“{spelling}” · {}", record_count(editor.records.len()))
                    } else {
                        spelling.clone()
                    },
                    14.,
                    SECONDARY,
                ))
            })
            .when(choosing, |body| {
                body.child(field(&editor.search, Some(Icon::Search)))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                button(
                                    "create-historical-place",
                                    "New place",
                                    Some(Icon::Plus),
                                    editor.id.is_none(),
                                )
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.choose_historical_place(None, window, cx)
                                    },
                                )),
                            )
                            .children(choices.iter().copied().take(6).map(|(&id, place)| {
                                button(
                                    ("choose-historical-place", id as usize),
                                    place.label(),
                                    Some(Icon::Pin),
                                    editor.id == Some(id),
                                )
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.choose_historical_place(Some(id), window, cx)
                                    },
                                ))
                            })),
                    )
                    .when(choices.len() > 6, |body| {
                        body.child(label("Search to see more saved places.", 12., SECONDARY))
                    })
            })
            .when(
                editor.id.is_none() || editor.editing_place && !editor.editing_name,
                |body| {
                    body.child(field_label(
                        PLACE_FIELDS[0].0,
                        field(&editor.fields[0], None),
                    ))
                    .child(h_flex().gap_2().children((1..4).map(|index| {
                        field_label(PLACE_FIELDS[index].0, field(&editor.fields[index], None))
                            .flex_1()
                            .min_w_0()
                    })))
                    .child(h_flex().gap_2().children((4..6).map(|index| {
                        field_label(PLACE_FIELDS[index].0, field(&editor.fields[index], None))
                            .flex_1()
                            .min_w_0()
                    })))
                },
            )
            .when_some(place.filter(|_| choosing), |body, place| {
                body.child(label(place.label(), 14., TEXT))
            })
            .when(editor.editing_name, |body| {
                body.when(editor.recorded_spelling.is_none(), |body| {
                    body.child(field_label(
                        "Name or spelling",
                        field(&editor.spelling, None),
                    ))
                })
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            field_label("Name used from", field(&editor.dates[0], None))
                                .flex_1()
                                .min_w_0(),
                        )
                        .child(
                            field_label("Name used through", field(&editor.dates[1], None))
                                .flex_1()
                                .min_w_0(),
                        ),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .when(can_unlink, |row| {
                        row.child(
                            button("unlink-event-place", "Remove link", None, false).on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.save_historical_place(true, window, cx)
                                }),
                            ),
                        )
                    })
                    .child(
                        button("cancel-historical-place", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| {
                                app.cancel_historical_place(window, cx)
                            }),
                        ),
                    )
                    .child(
                        button(
                            "save-historical-place",
                            if choosing { "Save link" } else { "Save" },
                            None,
                            true,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.save_historical_place(false, window, cx)
                        })),
                    ),
            )
    }

    pub(super) fn new_historical_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_historical_place(None, None, false, window, cx);
    }
}
