use std::collections::{BTreeMap, BTreeSet};

use gpui::{prelude::*, *};
use gpui_base::{
    FocusTrapElement, h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::{
    Geyn, Panel,
    life::DateFilter,
    model::{Family, Person},
    ui::*,
};

actions!(person_search, [PreviousMatch, NextMatch]);

const PAGE: usize = 60;

pub(crate) fn search_key(value: &str) -> String {
    let mut key = String::new();
    let mut space = false;
    let mut fold_marks = false;
    for character in value.nfd() {
        if character.is_alphanumeric() {
            if space {
                key.push(' ');
            }
            key.extend(character.to_lowercase());
            space = false;
            fold_marks = character.is_ascii_alphabetic();
        } else if is_combining_mark(character) {
            if !fold_marks && !space && !key.is_empty() {
                key.push(character);
            }
        } else {
            space = !key.is_empty();
            fold_marks = false;
        }
    }
    key
}

#[derive(Default)]
struct Index {
    records: Vec<SearchEntry>,
}

struct SearchEntry {
    person: usize,
    name: String,
    alternates: Vec<SearchAlias>,
    places: Vec<(String, String)>,
    tags: Vec<String>,
}

struct SearchAlias {
    key: String,
    name: String,
    label: String,
}

struct Hit {
    entry: usize,
    alias: Option<usize>,
    place: Option<usize>,
    score: usize,
    similar: bool,
}

struct Term<'a> {
    text: &'a str,
    date: Option<DateFilter>,
    name_len: Option<usize>,
}

struct Query<'a> {
    text: &'a str,
    terms: Vec<Term<'a>>,
    place: Vec<&'a str>,
    birth: Option<DateFilter>,
    death: Option<DateFilter>,
}

impl Index {
    fn new(family: &Family) -> Self {
        let mut shared: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for event in &family.relationship_events {
            for id in &event.participants {
                shared
                    .entry(*id)
                    .or_default()
                    .push(event.event.place.as_str());
            }
        }
        let records = family
            .people
            .iter()
            .enumerate()
            .map(|(index, person)| {
                let places = [
                    person.place.as_str(),
                    person.details.residence.as_str(),
                    person.details.death_place.as_str(),
                    person.details.burial_place.as_str(),
                ]
                .into_iter()
                .chain(
                    person
                        .profile
                        .events
                        .iter()
                        .map(|event| event.place.as_str()),
                )
                .chain(shared.get(&person.id).into_iter().flatten().copied());
                let mut seen = BTreeSet::new();
                SearchEntry {
                    person: index,
                    name: search_key(&person.name),
                    alternates: person
                        .searchable_names()
                        .map(|(name, label)| SearchAlias {
                            key: search_key(name),
                            name: name.to_owned(),
                            label: label.to_owned(),
                        })
                        .filter(|alias| !alias.key.is_empty())
                        .collect(),
                    places: places
                        .filter_map(|place| {
                            let key = search_key(place);
                            (!key.is_empty() && seen.insert(key.clone()))
                                .then(|| (key, place.to_owned()))
                        })
                        .collect(),
                    tags: person
                        .profile
                        .tags
                        .iter()
                        .map(|tag| search_key(tag))
                        .collect(),
                }
            })
            .collect();
        Self { records }
    }

    fn find(
        &self,
        family: &Family,
        query: &str,
        place: &str,
        birth: &str,
        death: &str,
    ) -> Result<Vec<Hit>, &'static str> {
        let query = search_key(query);
        let place = search_key(place);
        let query = Query {
            text: &query,
            terms: query
                .split_whitespace()
                .map(|text| {
                    let len = text.chars().count();
                    Term {
                        text,
                        date: year_filter(text).ok().flatten(),
                        name_len: ((4..=48).contains(&len)
                            && text
                                .chars()
                                .all(|ch| ch.is_alphabetic() || is_combining_mark(ch)))
                        .then_some(len),
                    }
                })
                .collect(),
            place: place.split_whitespace().collect(),
            birth: year_filter(birth)?,
            death: year_filter(death)?,
        };
        let mut hits = self.collect_hits(family, &query, false);
        if hits.is_empty() && query.terms.iter().any(|term| term.name_len.is_some()) {
            hits = self.collect_hits(family, &query, true);
        }
        hits.sort_by(|left, right| {
            let left_entry = &self.records[left.entry];
            let right_entry = &self.records[right.entry];
            left.score
                .cmp(&right.score)
                .then(left_entry.name.cmp(&right_entry.name))
                .then(left_entry.person.cmp(&right_entry.person))
        });
        Ok(hits)
    }

    fn collect_hits(&self, family: &Family, query: &Query<'_>, allow_similar: bool) -> Vec<Hit> {
        let mut hits = Vec::new();
        for (index, entry) in self.records.iter().enumerate() {
            let person = &family.people[entry.person];
            if query
                .birth
                .is_some_and(|filter| !filter.contains(&person.born))
                || query
                    .death
                    .is_some_and(|filter| !filter.contains(&person.died))
            {
                continue;
            }
            let mut matched_place = if query.place.is_empty() {
                None
            } else {
                let Some(place_index) = entry
                    .places
                    .iter()
                    .position(|(key, _)| query.place.iter().all(|term| key.contains(term)))
                else {
                    continue;
                };
                Some(place_index)
            };
            let mut score = 0;
            let exact_alias = entry
                .alternates
                .iter()
                .position(|name| name.key == query.text);
            let mut alias = exact_alias.filter(|_| entry.name != query.text);
            let mut matched = true;
            let mut similar = false;
            for term in &query.terms {
                let text = term.text;
                if entry.name.contains(text) {
                    score += 1;
                } else if let Some(index) = entry
                    .alternates
                    .iter()
                    .position(|name| name.key.contains(text))
                {
                    alias.get_or_insert(index);
                    score += 2;
                } else if term
                    .date
                    .is_some_and(|date| date.contains(&person.born) || date.contains(&person.died))
                {
                    score += 3;
                } else if let Some(place) =
                    entry.places.iter().position(|(key, _)| key.contains(text))
                {
                    matched_place.get_or_insert(place);
                    score += 4;
                } else if entry.tags.iter().any(|tag| tag.contains(text)) {
                    score += 5;
                } else if allow_similar
                    && !similar
                    && let Some(len) = term.name_len
                {
                    if similar_word(text, len, &entry.name) {
                        score += 6;
                    } else if let Some(index) = entry
                        .alternates
                        .iter()
                        .position(|name| similar_word(text, len, &name.key))
                    {
                        alias = Some(index);
                        score += 7;
                    } else {
                        matched = false;
                        break;
                    }
                    similar = true;
                } else {
                    matched = false;
                    break;
                }
            }
            if matched {
                let rank = if query.text.is_empty() || entry.name == query.text {
                    0
                } else if entry.name.starts_with(query.text) || exact_alias.is_some() {
                    1
                } else if entry.name.contains(query.text)
                    || entry
                        .alternates
                        .iter()
                        .any(|name| name.key.starts_with(query.text))
                {
                    2
                } else {
                    3
                };
                hits.push(Hit {
                    entry: index,
                    alias,
                    place: matched_place,
                    score: rank * (query.terms.len() * 7 + 1) + score,
                    similar,
                });
            }
        }
        hits
    }
}

fn similar_word(term: &str, term_len: usize, name: &str) -> bool {
    name.split_whitespace().any(|word| {
        let word_len = word.chars().count();
        if term_len.abs_diff(word_len) > 1 {
            return false;
        }
        let mut a = term.chars();
        let mut b = word.chars();
        loop {
            let left = a.next();
            let right = b.next();
            if left.is_none() || right.is_none() {
                return left != right;
            }
            if left == right {
                continue;
            }
            return match term_len.cmp(&word_len) {
                std::cmp::Ordering::Less => left.into_iter().chain(a).eq(b),
                std::cmp::Ordering::Greater => a.eq(right.into_iter().chain(b)),
                std::cmp::Ordering::Equal => {
                    a.clone().eq(b.clone()) || (a.next() == right && b.next() == left && a.eq(b))
                }
            };
        }
    })
}

fn year_filter(value: &str) -> Result<Option<DateFilter>, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() != 4 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Enter a four-digit birth or death year.");
    }
    DateFilter::parse(value, value)
        .map(Some)
        .map_err(|_| "Enter a year from 0001 to 9999.")
}

pub struct PersonSearch {
    query: Entity<InputState>,
    place: Entity<InputState>,
    birth: Entity<InputState>,
    death: Entity<InputState>,
    index: Index,
    revision: Option<u64>,
    hits: Vec<Hit>,
    error: Option<&'static str>,
    selected: usize,
    limit: usize,
    filters: bool,
    scroll: ScrollHandle,
}

impl PersonSearch {
    pub fn new(window: &mut Window, cx: &mut Context<Geyn>) -> Self {
        let mut input = |label: &'static str, hint, role| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(hint);
                input.set_accessibility(
                    InputAccessibility::new(Some(role)).with_label(Some(label.into())),
                );
                input
            })
        };
        let search = Self {
            query: input(
                "Find a person",
                "Name, place, year, or tag…",
                Role::SearchInput,
            ),
            place: input("Place", "City, region, country", Role::TextInput),
            birth: input("Birth year", "YYYY", Role::TextInput),
            death: input("Death year", "YYYY", Role::TextInput),
            index: Index::default(),
            revision: None,
            hits: Vec::new(),
            error: None,
            selected: 0,
            limit: PAGE,
            filters: false,
            scroll: ScrollHandle::new(),
        };
        for field in [&search.query, &search.place, &search.birth, &search.death] {
            cx.subscribe_in(field, window, |app, _, event: &InputEvent, window, cx| {
                if app.panel != Some(Panel::Search) {
                    return;
                }
                match event {
                    InputEvent::Change => app.recompute_person_search(cx),
                    InputEvent::PressEnter { secondary, .. } => {
                        app.open_selected_match(*secondary, window, cx)
                    }
                    _ => {}
                }
            })
            .detach();
        }
        search
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Geyn>) {
        self.filters = false;
        for field in [&self.query, &self.place, &self.birth, &self.death] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn has_filters(&self, cx: &App) -> bool {
        [&self.place, &self.birth, &self.death]
            .iter()
            .any(|input| !input.read(cx).value().trim().is_empty())
    }
}

impl Geyn {
    #[cfg(all(windows, feature = "desktop-comparison"))]
    pub(crate) fn benchmark_search_input(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search
            .query
            .update(cx, |input, cx| input.set_value(name, window, cx));
        self.recompute_person_search(cx);
    }

    #[cfg(all(windows, feature = "desktop-comparison"))]
    pub(crate) fn benchmark_search_first(&self) -> Option<&str> {
        let first = self.search.hits.first()?;
        let entry = &self.search.index.records[first.entry];
        Some(&self.family().people[entry.person].name)
    }

    pub fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open() || self.family().people.is_empty() {
            return;
        }
        if self.review_active() {
            self.focus_review_search(window, cx);
            return;
        }
        if self.panel != Some(Panel::Search) {
            self.search.reset(window, cx);
            self.panel = Some(Panel::Search);
            self.recompute_person_search(cx);
        }
        self.search
            .query
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub fn refresh_person_search(&mut self, cx: &mut Context<Self>) {
        if self.panel == Some(Panel::Search) && self.search.revision != Some(self.family_revision) {
            self.recompute_person_search(cx);
        }
    }

    fn recompute_person_search(&mut self, cx: &mut Context<Self>) {
        if self.search.revision != Some(self.family_revision) {
            self.search.index = Index::new(self.family());
            self.search.revision = Some(self.family_revision);
        }
        let search = &self.search;
        let result = search.index.find(
            self.family(),
            search.query.read(cx).value().as_ref(),
            search.place.read(cx).value().as_ref(),
            search.birth.read(cx).value().as_ref(),
            search.death.read(cx).value().as_ref(),
        );
        let search = &mut self.search;
        match result {
            Ok(hits) => {
                search.hits = hits;
                search.error = None;
            }
            Err(error) => {
                search.hits.clear();
                search.error = Some(error);
            }
        }
        search.selected = 0;
        search.limit = PAGE;
        search.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn move_match(&mut self, delta: isize, cx: &mut Context<Self>) {
        let search = &mut self.search;
        let count = search.hits.len().min(search.limit);
        if count == 0 {
            return;
        }
        search.selected = search.selected.saturating_add_signed(delta).min(count - 1);
        search.scroll.scroll_to_item(search.selected);
        cx.notify();
    }

    fn open_selected_match(&mut self, locate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let search = &self.search;
        if search.revision != Some(self.family_revision) {
            self.recompute_person_search(cx);
        }
        let Some(hit) = self.search.hits.get(self.search.selected) else {
            return;
        };
        let entry = &self.search.index.records[hit.entry];
        let id = self.family().people[entry.person].id;
        if locate {
            self.show_person_on_tree(id, window, cx);
        } else {
            self.open_profile(id, window, cx);
        }
    }

    pub fn person_search_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let search = &self.search;
        let filters = search.has_filters(cx);
        v_flex()
            .id("search-popup")
            .key_context("PersonFinder")
            .occlude()
            .absolute()
            .right_4()
            .top(px(super::views::HEADER - 5.))
            .w(px(440.))
            .gap_2()
            .p_3()
            .rounded(px(9.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .on_action(cx.listener(|app, _: &PreviousMatch, _, cx| app.move_match(-1, cx)))
            .on_action(cx.listener(|app, _: &NextMatch, _, cx| app.move_match(1, cx)))
            .child(
                h_flex()
                    .gap_2()
                    .child(field(&search.query, Some(Icon::Search)).flex_1().min_w_0())
                    .child(
                        button("search-filters", "Filters", Some(Icon::ChevronDown), false)
                            .when(filters || search.filters, |button| {
                                button.bg(rgb(TINT)).border_color(rgb(RUST))
                            })
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.search.filters = !app.search.filters;
                                cx.notify();
                            })),
                    ),
            )
            .when(search.filters, |panel| {
                panel.child(
                    v_flex()
                        .gap_2()
                        .p_2()
                        .bg(rgb(BASE))
                        .rounded(px(7.))
                        .child(field_label("Place", field(&search.place, Some(Icon::Pin))))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    field_label("Birth year", field(&search.birth, None))
                                        .flex_1()
                                        .min_w_0(),
                                )
                                .child(
                                    field_label("Death year", field(&search.death, None))
                                        .flex_1()
                                        .min_w_0(),
                                ),
                        )
                        .when(filters, |panel| {
                            panel.child(
                                button("reset-person-filters", "Clear filters", None, false)
                                    .self_end()
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        for field in [
                                            &app.search.place,
                                            &app.search.birth,
                                            &app.search.death,
                                        ] {
                                            field.update(cx, |input, cx| {
                                                input.set_value("", window, cx)
                                            });
                                        }
                                        app.search
                                            .query
                                            .read(cx)
                                            .focus_handle(cx)
                                            .focus(window, cx);
                                        app.recompute_person_search(cx);
                                    })),
                            )
                        }),
                )
            })
            .when_some(search.error, |popup, error| {
                popup.child(label(error, 13., ACCENT).p_2())
            })
            .when(search.hits.is_empty() && search.error.is_none(), |popup| {
                popup.child(label("No matching people.", 13., MUTED).p_2())
            })
            .when(
                search.hits.first().is_some_and(|hit| hit.similar),
                |popup| {
                    let heading = div()
                        .relative()
                        .px_2()
                        .pt_1()
                        .child(eyebrow("Similar spellings"));
                    #[cfg(all(test, target_os = "windows"))]
                    let heading = heading.child(crate::windows_ui_tests::target(
                        "similar-search-results".into(),
                    ));
                    popup.child(heading)
                },
            )
            .child(
                v_flex()
                    .id("search-results")
                    .max_h(px(345.))
                    .overflow_y_scroll()
                    .track_scroll(&search.scroll)
                    .gap_1()
                    .children(search.hits.iter().take(search.limit).enumerate().map(
                        |(index, hit)| {
                            let entry = &search.index.records[hit.entry];
                            let person = &self.family().people[entry.person];
                            let place = hit
                                .place
                                .and_then(|index| entry.places.get(index))
                                .or_else(|| entry.places.first());
                            self.person_match_row(
                                person,
                                place.map(|(_, raw)| raw.as_str()),
                                hit.alias.and_then(|index| entry.alternates.get(index)),
                                index == search.selected,
                                cx,
                            )
                        },
                    ))
                    .when(search.hits.len() > search.limit, |popup| {
                        popup.child(
                            button("person-search-more", "Show more results", None, false)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.search.limit = app.search.limit.saturating_add(PAGE);
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .focus_trap("person-search-focus", &self.panel_focus)
    }

    fn person_match_row(
        &self,
        person: &Person,
        place: Option<&str>,
        alias: Option<&SearchAlias>,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = person.id;
        let dates = person.lifespan();
        let summary = place.map_or_else(|| dates.clone(), |place| format!("{dates} · {place}"));
        h_flex()
            .gap_1()
            .rounded(px(7.))
            .when(selected, |row| row.bg(rgb(TINT)))
            .child(
                h_flex()
                    .id(("search-person", id))
                    .role(Role::Button)
                    .tab_stop(true)
                    .aria_label(format!("Open {} · {summary}", person.name))
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .p_2()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(SURFACE)))
                    .focus(|style| style.bg(rgb(SURFACE)))
                    .child(person_avatar(person, 35., selected))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(title(person.name.clone(), 13.).truncate())
                            .child(label(summary, 12., SECONDARY).truncate())
                            .when_some(alias, |person_row, alias| {
                                person_row.child(
                                    label(
                                        format!("{} · {}", alias.label, alias.name),
                                        12.,
                                        SECONDARY,
                                    )
                                    .truncate(),
                                )
                            }),
                    )
                    .on_click(
                        cx.listener(move |app, _, window, cx| app.open_profile(id, window, cx)),
                    ),
            )
            .child(
                icon_button(
                    ("locate-search-person", id),
                    Icon::Pin,
                    format!("Show {} on the tree", person.name),
                )
                .mr_1()
                .on_click(
                    cx.listener(move |app, _, window, cx| app.show_person_on_tree(id, window, cx)),
                ),
            )
    }
}

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", PreviousMatch, Some("PersonFinder > Input")),
        KeyBinding::new("down", NextMatch, Some("PersonFinder > Input")),
    ]);
}

#[cfg(test)]
mod tests {
    use super::{Index, search_key, similar_word};
    use crate::{
        life::{EventKind, LifeEvent, RelationshipEvent},
        model::{Family, Person, PersonDetails},
    };

    #[test]
    fn suggests_name_typos_only_after_literal_results_and_keeps_other_filters() {
        use crate::names::{AlternateName, NameKind};
        let family = Family {
            people: vec![
                Person {
                    id: 1,
                    name: "Evelyn Lind".into(),
                    born: "1932".into(),
                    place: "York, England".into(),
                    ..Person::default()
                },
                Person {
                    id: 2,
                    name: "Evelyn Wrad".into(),
                    born: "1912".into(),
                    place: "York, England".into(),
                    ..Person::default()
                },
                Person {
                    id: 3,
                    name: "Evelyn Ward".into(),
                    born: "1932".into(),
                    place: "Oslo, Norway".into(),
                    ..Person::default()
                },
            ],
            ..Family::default()
        };
        let mut family = family;
        family.people[0]
            .profile
            .alternate_names
            .push(AlternateName {
                name: "Evelyn Ward".into(),
                kind: NameKind::Maiden,
                ..AlternateName::default()
            });
        let index = Index::new(&family);
        let literal = index.find(&family, "Evelyn Wrad", "", "", "").unwrap();
        assert_eq!(literal.len(), 1);
        assert_eq!(literal[0].entry, 1);
        assert!(!literal[0].similar);
        let hits = index
            .find(&family, "Evelyn Wrad 1932", "York", "1932", "")
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entry, 0);
        assert!(hits[0].similar);
        assert_eq!(hits[0].alias, Some(0));
        assert!(
            index
                .find(&family, "Evelyn Ward 1933", "", "", "")
                .unwrap()
                .is_empty()
        );
        assert!(
            index
                .find(&family, "Evelny Wrad", "York", "1932", "")
                .unwrap()
                .is_empty()
        );
        assert!(
            index
                .find(&family, "Evelyn Wrd", "York", "1932", "")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn similar_name_words_accept_a_single_edit_or_adjacent_swap() {
        for (term, name) in [
            ("whiatker", "evelyn whitaker"),
            ("whitakr", "evelyn whitaker"),
            ("anderssen", "andersen"),
            ("möller", "möllir"),
        ] {
            assert!(similar_word(term, term.chars().count(), name));
        }
        assert!(!similar_word("evleny", 6, "evelyn"));
        assert!(!similar_word("evelyn", 6, "evelyn"));
    }

    #[test]
    fn finds_namesakes_by_birth_name_places_and_recorded_years() {
        let family = Family {
            people: vec![
                Person {
                    id: 1,
                    name: "Johan Olson".into(),
                    born: "1899".into(),
                    place: "Bristol".into(),
                    ..Person::default()
                },
                Person {
                    id: 2,
                    name: "Johan Olson".into(),
                    born: "ABT 1901".into(),
                    died: "1980".into(),
                    place: "Göteborg".into(),
                    details: PersonDetails {
                        birth_name: "Johan Åberg".into(),
                        ..PersonDetails::default()
                    },
                    ..Person::default()
                },
                Person {
                    id: 3,
                    name: "Olson-Jones, Johan".into(),
                    ..Person::default()
                },
            ],
            relationship_events: vec![RelationshipEvent {
                participants: vec![2, 3],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    place: "Malmö".into(),
                    ..LifeEvent::default()
                },
            }],
            ..Family::default()
        };
        let search = Index::new(&family);
        let hits = search
            .find(&family, "aberg goteborg 1901", "", "", "")
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entry, 1);
        assert!(hits[0].alias.is_some());
        let by_year = search
            .find(&family, "Johan", "malmo", "1901", "1980")
            .unwrap();
        assert_eq!(by_year.len(), 1);
        let hit = &by_year[0];
        assert_eq!(hit.entry, 1);
        assert_eq!(
            search.records[hit.entry].places[hit.place.unwrap()].1,
            "Malmö"
        );
        let all_names = search.find(&family, "johan olson", "", "", "").unwrap();
        assert_eq!(
            all_names
                .into_iter()
                .map(|hit| hit.entry)
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(search.find(&family, "", "", "20", "").is_err());
    }

    #[test]
    fn normalizes_latin_accents_and_preserves_non_latin_marks() {
        assert_eq!(search_key("  Åsa O’Néill "), "asa o neill");
        assert_eq!(search_key("सिंह"), "सिंह");
    }
}

#[cfg(test)]
pub(crate) fn benchmark(family: &Family) -> (f64, f64) {
    use std::{hint::black_box, time::Instant};

    let start = Instant::now();
    let index = Index::new(family);
    let build_ms = start.elapsed().as_secs_f64() * 1_000.;
    let start = Instant::now();
    for query in [
        "a",
        "ann",
        "anna",
        "anna example",
        "anna example 00001",
        "stockholm",
        "linena",
        "zzzz",
    ] {
        black_box(index.find(family, query, "", "", "").unwrap());
    }
    (build_ms, start.elapsed().as_secs_f64() * 1_000. / 8.)
}
