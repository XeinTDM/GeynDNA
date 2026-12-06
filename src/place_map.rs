use std::{collections::BTreeMap, sync::OnceLock};

use super::*;
use crate::{
    life::{LifeEvent, date_order},
    model::Family,
    places::Coordinates,
};

const EVENTS_PER_PAGE: usize = 6;
const WATER: u32 = 0x18272C;
const LAND: u32 = 0x394843;
type Coastlines = Vec<Vec<[f32; 2]>>;

#[derive(Default)]
pub(super) struct MapView {
    page: usize,
    pub(super) selected: Option<PlaceUse>,
    events: Vec<MapEvent>,
}

struct MapEvent {
    record: PlaceUse,
    person: PersonId,
    event: LifeEvent,
    coordinates: Option<Coordinates>,
}

impl MapView {
    fn events(family: &Family, scope: &HashSet<PersonId>, dates: DateFilter) -> Vec<MapEvent> {
        let mut events = Vec::new();
        let mut push = |record: PlaceUse, event: LifeEvent| {
            if dates != DateFilter::default() && !dates.contains(&event.date) {
                return;
            }
            if let Some(person) = record
                .person(family, Some(scope))
                .filter(|id| scope.contains(id))
            {
                let coordinates = family
                    .historical_place_for(&event)
                    .and_then(|(_, place)| place.coordinates);
                events.push(MapEvent {
                    record,
                    person,
                    event,
                    coordinates,
                });
            }
        };
        for (person, profile) in family
            .people
            .iter()
            .enumerate()
            .filter(|(_, profile)| scope.contains(&profile.id))
        {
            for (event, value) in profile.timeline() {
                push(PlaceUse::Personal { person, event }, value);
            }
        }
        for (index, record) in family.relationship_events.iter().enumerate() {
            if record.participants.iter().any(|id| scope.contains(id)) {
                push(PlaceUse::Shared(index), record.event.clone());
            }
        }
        events.sort_by_cached_key(|row| date_order(&row.event.date));
        events
    }

    fn select(&mut self, index: usize) {
        if let Some(event) = self.events.get(index) {
            self.selected = Some(event.record);
            self.page = index / EVENTS_PER_PAGE;
        }
    }
}

#[derive(Clone, Copy)]
struct MapExtent {
    west: f64,
    north: f64,
    width: f64,
}

impl MapExtent {
    fn fit(events: &[MapEvent]) -> Self {
        let mut points = events
            .iter()
            .filter_map(|row| row.coordinates.map(Coordinates::degrees));
        let Some((latitude, longitude)) = points.next() else {
            return Self {
                west: -180.,
                north: 90.,
                width: 360.,
            };
        };
        let (south, north, west, east) = points.fold(
            (latitude, latitude, longitude, longitude),
            |(south, north, west, east), (latitude, longitude)| {
                (
                    south.min(latitude),
                    north.max(latitude),
                    west.min(longitude),
                    east.max(longitude),
                )
            },
        );
        let width = ((east - west).max((north - south) * 2.) * 1.24).clamp(2., 360.);
        let west = ((west + east - width) / 2.).clamp(-180., 180. - width);
        let north = ((south + north) / 2. + width / 4.).clamp(-90. + width / 2., 90.);
        Self { west, north, width }
    }

    fn project(self, latitude: f64, longitude: f64) -> (f32, f32) {
        (
            ((longitude - self.west) / self.width) as f32,
            ((self.north - latitude) * 2. / self.width) as f32,
        )
    }
}

impl Geyn {
    pub fn open_place_map(
        &mut self,
        person: Option<PersonId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some() {
            return;
        }
        self.open_places_for(person, window, cx);
        if person.is_none()
            && self.branch.is_some()
            && let Some(FileWorkflow::Places(view)) = &mut self.file_workflow
        {
            view.context = Some(PlaceContext::Canvas);
        }
        self.show_place_map(window, cx);
    }

    pub(super) fn show_place_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Places(view)) = &mut self.file_workflow else {
            return;
        };
        if view.context.is_none() {
            return;
        }
        let preferred = view.place().map(|place| place.key.clone());
        view.scoped = true;
        view.status = None;
        view.map = Some(MapView::default());
        view.scroll.set_offset(point(px(0.), px(0.)));
        self.rebuild_places_results(preferred, cx);
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn refresh_place_map(&mut self) {
        let Some(FileWorkflow::Places(view)) = &self.file_workflow else {
            return;
        };
        if view.map.is_none() {
            return;
        }
        let scope = match view.context {
            Some(PlaceContext::Profile(id)) => HashSet::from([id]),
            Some(PlaceContext::Canvas) => self
                .graph_row_indices()
                .iter()
                .flatten()
                .map(|&index| self.family().people[index].id)
                .collect(),
            None => return,
        };
        let events = MapView::events(self.family(), &scope, view.dates);
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow
            && let Some(map) = &mut view.map
        {
            map.events = events;
        }
    }

    fn open_map_citations(
        &mut self,
        person: PersonId,
        record: PlaceUse,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if revision != self.family_revision
            || !matches!(&self.file_workflow, Some(FileWorkflow::Places(view)) if view.map.is_some())
            || self
                .family()
                .event_citations(person, record.key())
                .next()
                .is_none()
        {
            return;
        }
        if let Some(FileWorkflow::Places(view)) = self.file_workflow.take() {
            self.show_event_evidence(person, record.key(), Some(view), window, cx);
        }
    }

    pub(super) fn place_map(
        &self,
        view: &PlacesView,
        map: &MapView,
        cx: &mut Context<Self>,
    ) -> Div {
        let extent = MapExtent::fit(&map.events);
        let mut pins = BTreeMap::<(i32, i32), Vec<(usize, f32, f32)>>::new();
        for (index, row) in map.events.iter().enumerate() {
            if let Some(coordinates) = row.coordinates {
                let (latitude, longitude) = coordinates.degrees();
                let (x, y) = extent.project(latitude, longitude);
                pins.entry(((x * 25.) as i32, (y * 10.) as i32))
                    .or_default()
                    .push((index, x, y));
            }
        }
        let pages = map.events.len().div_ceil(EVENTS_PER_PAGE).max(1);
        let page = map.page.min(pages - 1);
        let scope = match view.context {
            Some(PlaceContext::Profile(id)) => self
                .family()
                .get(id)
                .map(|person| person.name.clone())
                .unwrap_or_default(),
            Some(PlaceContext::Canvas) => "Visible branch or group".into(),
            None => String::new(),
        };
        v_flex()
            .p_3()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(title(format!("Event map · {scope}"), 17.))
                    .child(
                        button("back-to-places", "Places", Some(Icon::Back), false).on_click(
                            cx.listener(|app, _, window, cx| {
                                if let Some(FileWorkflow::Places(view)) = &mut app.file_workflow {
                                    view.map = None;
                                    view.status = None;
                                    view.scroll.set_offset(point(px(0.), px(0.)));
                                    view.query.read(cx).focus_handle(cx).focus(window, cx);
                                    cx.notify();
                                }
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .h(px(284.))
                    .w_full()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .bg(rgb(WATER))
                    .child(land_canvas(extent))
                    .children(pins.into_values().map(|pin| {
                        let selected = pin.iter().position(|&(index, _, _)| {
                            Some(map.events[index].record) == map.selected
                        });
                        let (shown_index, x, y) = pin[selected.unwrap_or(0)];
                        let next = selected.map_or(0, |selected| (selected + 1) % pin.len());
                        let index = pin[next].0;
                        let row = &map.events[shown_index];
                        let name = self
                            .family()
                            .historical_place_for(&row.event)
                            .map(|(_, place)| place.label())
                            .unwrap_or_default();
                        let count = pin.len();
                        let caption = if count == 1 {
                            "•".into()
                        } else {
                            count.to_string()
                        };
                        let accessibility = format!("{name}, {}", record_count(count));
                        button(("event-map-pin", index), caption, None, selected.is_some())
                            .aria_label(accessibility)
                            .absolute()
                            .left(relative(x.clamp(0.025, 0.975)))
                            .top(relative(y.clamp(0.055, 0.945)))
                            .ml(px(-14.))
                            .mt(px(-14.))
                            .size(px(28.))
                            .px_0()
                            .rounded_full()
                            .justify_center()
                            .on_click(
                                cx.listener(move |app, _, _, cx| app.select_map_event(index, cx)),
                            )
                    }))
                    .child(
                        label("Natural Earth", 10., SECONDARY)
                            .absolute()
                            .bottom(px(4.))
                            .right(px(8.)),
                    ),
            )
            .when(map.events.is_empty(), |body| {
                body.child(label("No events in this view.", 13., SECONDARY))
            })
            .when(!map.events.is_empty(), |body| {
                let unmapped = map
                    .events
                    .iter()
                    .filter(|row| row.coordinates.is_none())
                    .count();
                body.child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .child(title("Events by date", 15.))
                        .when(unmapped > 0, |row| {
                            row.child(label(
                                format!("{} without coordinates", record_count(unmapped)),
                                12.,
                                SECONDARY,
                            ))
                        }),
                )
            })
            .children(
                map.events
                    .iter()
                    .enumerate()
                    .skip(page * EVENTS_PER_PAGE)
                    .take(EVENTS_PER_PAGE)
                    .map(|(index, row)| {
                        let event = &row.event;
                        let date = if event.date.is_empty() {
                            "Date unknown"
                        } else {
                            &event.date
                        };
                        let names = row
                            .record
                            .participants(self.family())
                            .iter()
                            .filter_map(|id| self.family().get(*id))
                            .map(|person| person.name.as_str())
                            .collect::<Vec<_>>()
                            .join(" & ");
                        let record = row.record;
                        let person = row.person;
                        let revision = view.revision;
                        let citations = self.family().event_citations(person, record.key()).count();
                        let selected = map.selected == Some(record);
                        let historical = self.family().historical_place_for(event);
                        let place = historical.map(|(_, place)| place.label());
                        h_flex()
                            .gap_2()
                            .p_2()
                            .rounded(px(7.))
                            .bg(rgb(if selected { TINT } else { BASE }))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        title(format!("{date} · {} · {names}", event.name()), 13.)
                                            .truncate(),
                                    )
                                    .child(
                                        label(
                                            match place {
                                                Some(place) if place != event.place => {
                                                    format!("{} · {place}", event.place)
                                                }
                                                _ if event.place.trim().is_empty() => {
                                                    "Place unknown".into()
                                                }
                                                _ => event.place.clone(),
                                            },
                                            12.,
                                            SECONDARY,
                                        )
                                        .truncate(),
                                    ),
                            )
                            .when(row.coordinates.is_some(), |row| {
                                row.child(
                                    icon_button(
                                        ("select-map-event", index),
                                        Icon::Pin,
                                        "Locate on map",
                                    )
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| app.select_map_event(index, cx),
                                    )),
                                )
                            })
                            .when_some(
                                historical.filter(|(_, place)| place.coordinates.is_none()),
                                |row, (id, _)| {
                                    row.child(
                                        icon_button(
                                            ("edit-map-coordinates", index),
                                            Icon::Edit,
                                            "Set place coordinates",
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, window, cx| {
                                                app.edit_historical_place(
                                                    Some(id),
                                                    None,
                                                    false,
                                                    window,
                                                    cx,
                                                )
                                            }),
                                        ),
                                    )
                                },
                            )
                            .when(
                                historical.is_none() && !event.place.trim().is_empty(),
                                |row| {
                                    row.child(
                                        icon_button(
                                            ("link-map-event", index),
                                            Icon::Edit,
                                            "Link this event to a place",
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, window, cx| {
                                                app.link_place_records(Some(record), window, cx)
                                            }),
                                        ),
                                    )
                                },
                            )
                            .when(citations > 0, |row| {
                                row.child(
                                    button(
                                        ("open-map-citations", index),
                                        format!(
                                            "{citations} {}",
                                            if citations == 1 {
                                                "citation"
                                            } else {
                                                "citations"
                                            }
                                        ),
                                        Some(Icon::Document),
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        move |app, _, window, cx| {
                                            app.open_map_citations(
                                                person, record, revision, window, cx,
                                            )
                                        },
                                    )),
                                )
                            })
                            .child(
                                icon_button(("open-map-event", index), Icon::Arrow, "Open event")
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.open_place_record(record, revision, window, cx)
                                    })),
                            )
                    }),
            )
            .when(pages > 1, |body| {
                body.child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .when(page > 0, |row| {
                            row.child(
                                icon_button("previous-map-page", Icon::Back, "Previous events")
                                    .on_click(
                                        cx.listener(move |app, _, _, cx| {
                                            app.map_page(page - 1, cx)
                                        }),
                                    ),
                            )
                        })
                        .child(label(format!("{} of {pages}", page + 1), 12., SECONDARY))
                        .when(page + 1 < pages, |row| {
                            row.child(
                                icon_button("next-map-page", Icon::Arrow, "Next events").on_click(
                                    cx.listener(move |app, _, _, cx| app.map_page(page + 1, cx)),
                                ),
                            )
                        }),
                )
            })
    }

    fn select_map_event(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow
            && let Some(map) = &mut view.map
        {
            map.select(index);
            cx.notify();
        }
    }

    fn map_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::Places(view)) = &mut self.file_workflow
            && let Some(map) = &mut view.map
        {
            map.page = page;
            cx.notify();
        }
    }
}

fn land_canvas(extent: MapExtent) -> impl IntoElement {
    static LAND_RINGS: OnceLock<Coastlines> = OnceLock::new();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let rings = LAND_RINGS.get_or_init(|| {
                serde_json::from_str(include_str!("../resources/map-land.json"))
                    .expect("Bundled Natural Earth map coordinates")
            });
            for ring in rings {
                let mut path = PathBuilder::fill();
                for (index, &[longitude, latitude]) in ring.iter().enumerate() {
                    let (x, y) = extent.project(f64::from(latitude), f64::from(longitude));
                    let location =
                        bounds.origin + point(bounds.size.width * x, bounds.size.height * y);
                    if index == 0 {
                        path.move_to(location);
                    } else {
                        path.line_to(location);
                    }
                }
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(LAND));
                }
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{Coordinates, DateFilter, Family, LifeEvent, MapView, PlaceUse};
    use crate::{
        life::{EventKind, RelationshipEvent},
        model::Person,
    };

    #[test]
    fn branch_map_orders_events_and_includes_each_shared_record_once() {
        let family = Family {
            people: vec![
                Person {
                    id: 1,
                    born: "1920".into(),
                    ..Person::default()
                },
                Person {
                    id: 2,
                    born: "1922".into(),
                    ..Person::default()
                },
                Person {
                    id: 3,
                    born: "1900".into(),
                    ..Person::default()
                },
            ],
            relationship_events: vec![RelationshipEvent {
                participants: vec![1, 2],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    date: "1944".into(),
                    ..LifeEvent::default()
                },
            }],
            ..Family::default()
        };
        let map = MapView::events(&family, &HashSet::from([1, 2]), DateFilter::default());
        assert_eq!(
            map.iter()
                .map(|row| row.event.date.as_str())
                .collect::<Vec<_>>(),
            ["1920", "1922", "1944"]
        );
        let map = MapView::events(
            &family,
            &HashSet::from([2]),
            DateFilter::parse("1940", "").unwrap(),
        );
        assert_eq!(map.len(), 1);
        assert_eq!(map[0].person, 2);
        assert!(matches!(map[0].record, PlaceUse::Shared(0)));
        assert!(Coordinates::parse("91", "0").is_err());
        assert!(Coordinates::parse("30", "NaN").is_err());
    }
}
