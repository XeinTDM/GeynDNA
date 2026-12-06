use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    life::{DateFilter, EventKey, EventKind, LifeEvent, date_order},
    model::{Family, Person, PersonId},
    person_search::search_key,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlaceUse {
    Personal { person: usize, event: EventKey },
    Shared(usize),
}

impl PlaceUse {
    pub fn participants(self, family: &Family) -> &[PersonId] {
        match self {
            Self::Personal { person, .. } => std::slice::from_ref(&family.people[person].id),
            Self::Shared(index) => &family.relationship_events[index].participants,
        }
    }

    pub fn key(self) -> EventKey {
        match self {
            Self::Personal { event, .. } => event,
            Self::Shared(index) => EventKey::Relationship(index),
        }
    }

    pub fn event(self, family: &Family) -> Option<LifeEvent> {
        match self {
            Self::Personal { person, event } => family.people.get(person)?.event(event),
            Self::Shared(index) => Some(family.relationship_events.get(index)?.event.clone()),
        }
    }

    pub fn person(self, family: &Family, scope: Option<&HashSet<PersonId>>) -> Option<PersonId> {
        let participants = self.participants(family);
        participants
            .iter()
            .find(|id| scope.is_some_and(|scope| scope.contains(id)))
            .or_else(|| participants.first())
            .copied()
    }

    fn set_historical_place(self, family: &mut Family, id: Option<u64>) {
        match self {
            Self::Shared(index) => family.relationship_events[index].event.historical_place = id,
            Self::Personal { person, event } => {
                let events = &mut family.people[person].profile.events;
                match event {
                    EventKey::Additional(index) => events[index].historical_place = id,
                    EventKey::Primary(kind) => {
                        if let Some(event) = events.iter_mut().find(|e| e.primary && e.kind == kind)
                        {
                            event.historical_place = id;
                        } else if id.is_some() {
                            events.push(LifeEvent {
                                kind,
                                primary: true,
                                historical_place: id,
                                ..LifeEvent::default()
                            });
                        }
                    }
                    EventKey::Relationship(_) => unreachable!(),
                }
            }
        }
    }

    fn place_mut(self, family: &mut Family) -> Option<&mut String> {
        match self {
            Self::Personal { person, event } => {
                personal_place_mut(family.people.get_mut(person)?, event)
            }
            Self::Shared(index) => {
                Some(&mut family.relationship_events.get_mut(index)?.event.place)
            }
        }
    }
}

fn personal_place_mut(person: &mut Person, key: EventKey) -> Option<&mut String> {
    match key {
        EventKey::Primary(EventKind::Birth) => Some(&mut person.place),
        EventKey::Primary(EventKind::Death) => Some(&mut person.details.death_place),
        EventKey::Primary(EventKind::Burial) => Some(&mut person.details.burial_place),
        EventKey::Primary(EventKind::Residence) => Some(&mut person.details.residence),
        EventKey::Primary(EventKind::Occupation) => person
            .profile
            .events
            .iter_mut()
            .find(|event| event.primary && event.kind == EventKind::Occupation)
            .map(|event| &mut event.place),
        EventKey::Additional(index) => person
            .profile
            .events
            .get_mut(index)
            .filter(|event| !event.primary)
            .map(|event| &mut event.place),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameUsage {
    pub from: String,
    pub through: String,
}

impl NameUsage {
    pub fn display(&self) -> String {
        match (self.from.as_str(), self.through.as_str()) {
            ("", "") => String::new(),
            (from, "") => format!("from {from}"),
            ("", through) => format!("through {through}"),
            (from, through) => format!("{from}–{through}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coordinates {
    latitude: i32,
    longitude: i32,
}

impl Coordinates {
    pub fn parse(latitude: &str, longitude: &str) -> Result<Option<Self>, &'static str> {
        if latitude.is_empty() && longitude.is_empty() {
            return Ok(None);
        }
        fn degrees(value: &str, limit: f64) -> Option<i32> {
            let value: f64 = value.parse().ok()?;
            (-limit..=limit)
                .contains(&value)
                .then(|| (value * 1_000_000.).round() as i32)
        }
        Ok(Some(Self {
            latitude: degrees(latitude, 90.).ok_or("Enter a latitude from −90 to 90.")?,
            longitude: degrees(longitude, 180.).ok_or("Enter a longitude from −180 to 180.")?,
        }))
    }

    pub fn degrees(self) -> (f64, f64) {
        (
            f64::from(self.latitude) / 1_000_000.,
            f64::from(self.longitude) / 1_000_000.,
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoricalPlace {
    pub name: String,
    pub town: String,
    pub parish: String,
    pub region: String,
    pub coordinates: Option<Coordinates>,
    pub names: BTreeMap<String, NameUsage>,
}

impl HistoricalPlace {
    pub fn context(&self) -> String {
        [&self.town, &self.parish, &self.region]
            .into_iter()
            .filter(|value| !value.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn label(&self) -> String {
        let context = self.context();
        if context.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {context}", self.name)
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlaceKey {
    Recorded(String),
    Historical(u64),
}

pub struct Place {
    pub key: PlaceKey,
    pub name: String,
    pub records: Vec<PlaceUse>,
    pub people: usize,
    search: String,
}

pub struct Places {
    pub entries: Vec<Place>,
}

impl Places {
    pub fn new(family: &Family) -> Self {
        let mut grouped = BTreeMap::<PlaceKey, Vec<_>>::new();
        for &id in family.historical_places.keys() {
            grouped.insert(PlaceKey::Historical(id), Vec::new());
        }
        let mut index = |event: &LifeEvent, record| {
            let place = event.place.trim();
            if !place.is_empty() {
                let key = family.historical_place_for(event).map_or_else(
                    || PlaceKey::Recorded(place.to_owned()),
                    |(id, _)| PlaceKey::Historical(id),
                );
                grouped
                    .entry(key)
                    .or_default()
                    .push((date_order(&event.date), record));
            }
        };
        for (person, record) in family.people.iter().enumerate() {
            for (key, event) in record.timeline() {
                index(&event, PlaceUse::Personal { person, event: key });
            }
        }
        for (key, record) in family.relationship_events.iter().enumerate() {
            index(&record.event, PlaceUse::Shared(key));
        }
        let mut entries: Vec<_> = grouped
            .into_iter()
            .map(|(key, mut uses)| {
                uses.sort_by_key(|(date, _)| *date);
                let records: Vec<_> = uses.into_iter().map(|(_, record)| record).collect();
                let people = records
                    .iter()
                    .flat_map(|record| record.participants(family))
                    .collect::<HashSet<_>>()
                    .len();
                let (name, search) = match &key {
                    PlaceKey::Recorded(name) => (name.clone(), search_key(name)),
                    PlaceKey::Historical(id) => {
                        let place = &family.historical_places[id];
                        let name = place.label();
                        let names = place
                            .names
                            .keys()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join(" ");
                        let search = search_key(&format!("{name} {names}"));
                        (name, search)
                    }
                };
                Place {
                    key,
                    search,
                    name,
                    records,
                    people,
                }
            })
            .collect();
        entries.sort_by(|first, second| {
            first
                .search
                .cmp(&second.search)
                .then(first.name.cmp(&second.name))
        });
        Self { entries }
    }

    pub fn find(&self, query: &str) -> Vec<usize> {
        let query = search_key(query);
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, place)| {
                query
                    .split_whitespace()
                    .all(|term| place.search.contains(term))
                    .then_some(index)
            })
            .collect()
    }

    pub fn filtered(
        &self,
        family: &Family,
        scope: Option<&HashSet<PersonId>>,
        dates: DateFilter,
        chronological: bool,
    ) -> Self {
        let accepts = |id: &PersonId| scope.is_none_or(|people| people.contains(id));
        let mut entries: Vec<_> = self
            .entries
            .iter()
            .filter_map(|place| {
                let records: Vec<_> = place
                    .records
                    .iter()
                    .copied()
                    .filter(|record| {
                        record.participants(family).iter().any(accepts)
                            && (dates == DateFilter::default()
                                || record
                                    .event(family)
                                    .is_some_and(|event| dates.contains(&event.date)))
                    })
                    .collect();
                if records.is_empty() && (scope.is_some() || dates != DateFilter::default()) {
                    return None;
                }
                let people = records
                    .iter()
                    .flat_map(|record| record.participants(family))
                    .filter(|id| accepts(id))
                    .collect::<HashSet<_>>()
                    .len();
                Some(Place {
                    key: place.key.clone(),
                    name: place.name.clone(),
                    search: place.search.clone(),
                    records,
                    people,
                })
            })
            .collect();
        if chronological {
            entries.sort_by_cached_key(|place| {
                place
                    .records
                    .first()
                    .and_then(|record| record.event(family))
                    .map_or((u16::MAX, 0, 0), |event| date_order(&event.date))
            });
        }
        Self { entries }
    }
}

impl Family {
    pub fn historical_place_for(&self, event: &LifeEvent) -> Option<(u64, &HistoricalPlace)> {
        let id = event.historical_place?;
        let place = self.historical_places.get(&id)?;
        place
            .names
            .contains_key(event.place.trim())
            .then_some((id, place))
    }

    fn stored_place_events(&self) -> impl Iterator<Item = &LifeEvent> {
        self.people
            .iter()
            .flat_map(|person| &person.profile.events)
            .chain(self.relationship_events.iter().map(|record| &record.event))
    }

    fn stored_place_events_mut(&mut self) -> impl Iterator<Item = &mut LifeEvent> {
        self.people
            .iter_mut()
            .flat_map(|person| &mut person.profile.events)
            .chain(
                self.relationship_events
                    .iter_mut()
                    .map(|record| &mut record.event),
            )
    }

    pub fn place_references(&self) -> impl Iterator<Item = u64> + '_ {
        self.stored_place_events()
            .filter_map(|event| event.historical_place)
    }

    pub fn validate_historical_places(&self) -> Result<(), &'static str> {
        if self
            .place_references()
            .any(|id| !self.historical_places.contains_key(&id))
        {
            return Err("An event points to a missing historical place.");
        }
        if self.historical_places.values().any(|place| {
            place.coordinates.is_some_and(|coordinates| {
                !(-90_000_000..=90_000_000).contains(&coordinates.latitude)
                    || !(-180_000_000..=180_000_000).contains(&coordinates.longitude)
            })
        }) {
            return Err("A historical place has invalid coordinates.");
        }
        Ok(())
    }

    fn next_place_id(&self) -> Result<u64, &'static str> {
        self.historical_places
            .last_key_value()
            .map_or(0, |(&id, _)| id)
            .checked_add(1)
            .ok_or("The tree has run out of place IDs.")
    }

    pub fn import_historical_places(&mut self, incoming: &mut Family) -> Result<(), &'static str> {
        let mut ids = BTreeMap::new();
        for (old, place) in std::mem::take(&mut incoming.historical_places) {
            let id = match self
                .historical_places
                .iter()
                .find(|(_, existing)| **existing == place)
            {
                Some((&id, _)) => id,
                None => {
                    let id = self.next_place_id()?;
                    self.historical_places.insert(id, place);
                    id
                }
            };
            ids.insert(old, id);
        }
        for event in incoming.stored_place_events_mut() {
            event.historical_place = event.historical_place.map(|id| ids[&id]);
        }
        Ok(())
    }

    pub fn with_historical_place(
        &self,
        id: Option<u64>,
        mut place: HistoricalPlace,
        name: Option<(&str, NameUsage)>,
        records: &[PlaceUse],
    ) -> Result<(Self, u64), &'static str> {
        if place.name.is_empty() {
            return Err("Enter a place name.");
        }
        let id = id.map_or_else(|| self.next_place_id(), Ok)?;
        if let Some((spelling, used)) = name {
            if spelling.is_empty() {
                return Err("Enter the name as it appears in the record.");
            }
            DateFilter::parse(&used.from, &used.through)?;
            place.names.insert(spelling.to_owned(), used);
        }
        let mut family = self.clone();
        for &record in records {
            let event = record
                .event(self)
                .ok_or("This event is no longer available.")?;
            if !place.names.contains_key(event.place.trim()) {
                return Err("These records have changed. Reopen Places and try again.");
            }
            record.set_historical_place(&mut family, Some(id));
        }
        family.historical_places.insert(id, place);
        Ok((family, id))
    }

    pub fn with_unlinked_place(&self, record: PlaceUse) -> Self {
        let mut family = self.clone();
        record.set_historical_place(&mut family, None);
        family
    }

    pub fn with_renamed_place(
        &self,
        place: &Place,
        replacement: &str,
    ) -> Result<Self, &'static str> {
        if !matches!(place.key, PlaceKey::Recorded(_)) {
            return Err("Choose an unlinked place spelling to rename.");
        }
        let replacement = replacement.trim();
        if replacement.is_empty() {
            return Err("Enter a place name.");
        }
        if replacement == place.name {
            return Err("Enter a different place name.");
        }
        let mut family = self.clone();
        for record in &place.records {
            let value = record
                .place_mut(&mut family)
                .filter(|value| value.trim() == place.name)
                .ok_or("These records have changed. Reopen Places and try again.")?;
            replacement.clone_into(value);
            record.set_historical_place(&mut family, None);
        }
        Ok(family)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        life::RelationshipEvent,
        model::{Citation, CitationScope},
    };

    #[test]
    fn historical_places_group_spellings_and_distinguish_same_name_records_after_reload() {
        let family = Family {
            people: ["St. Mary", "Saint Mary", "St. Mary"]
                .into_iter()
                .enumerate()
                .map(|(index, wording)| Person {
                    id: index as u64 + 1,
                    name: format!("Person {index}"),
                    born: "1870".into(),
                    place: wording.into(),
                    ..Person::default()
                })
                .collect(),
            ..Family::default()
        };
        let birth = |person| PlaceUse::Personal {
            person,
            event: EventKey::Primary(EventKind::Birth),
        };
        let (family, north) = family
            .with_historical_place(
                None,
                HistoricalPlace {
                    name: "Saint Mary".into(),
                    parish: "North Parish".into(),
                    ..Default::default()
                },
                Some((
                    "St. Mary",
                    NameUsage {
                        from: "1800".into(),
                        through: "1880".into(),
                    },
                )),
                &[birth(0)],
            )
            .unwrap();
        let (family, _) = family
            .with_historical_place(
                Some(north),
                family.historical_places[&north].clone(),
                Some(("Saint Mary", NameUsage::default())),
                &[birth(1)],
            )
            .unwrap();
        let (family, south) = family
            .with_historical_place(
                None,
                HistoricalPlace {
                    name: "Saint Mary".into(),
                    parish: "South Parish".into(),
                    ..Default::default()
                },
                Some(("St. Mary", NameUsage::default())),
                &[birth(2)],
            )
            .unwrap();
        let reloaded: Family =
            serde_json::from_slice(&serde_json::to_vec(&family).unwrap()).unwrap();
        reloaded.validate().unwrap();
        let places = Places::new(&reloaded);
        assert_eq!(places.find("st mary").len(), 2);
        let northern = &places.entries[places.find("north")[0]];
        assert_eq!(northern.records.len(), 2);
        assert_eq!(
            reloaded.historical_places[&north].names["St. Mary"].display(),
            "1800–1880"
        );
        for (person, (spelling, id)) in [
            ("St. Mary", north),
            ("Saint Mary", north),
            ("St. Mary", south),
        ]
        .into_iter()
        .enumerate()
        {
            let event = birth(person).event(&reloaded).unwrap();
            assert_eq!(event.place, spelling);
            assert_eq!(reloaded.historical_place_for(&event).unwrap().0, id);
        }
        let mut destination = Family {
            historical_places: BTreeMap::from([(
                north,
                HistoricalPlace {
                    name: "Another place".into(),
                    ..Default::default()
                },
            )]),
            ..Default::default()
        };
        let mut incoming = reloaded.clone();
        destination.import_historical_places(&mut incoming).unwrap();
        let event = birth(0).event(&incoming).unwrap();
        assert_eq!(
            destination.historical_place_for(&event).unwrap().1.parish,
            "North Parish"
        );
        assert_ne!(event.historical_place, Some(north));
    }

    #[test]
    fn place_filters_keep_dated_shared_events_and_sort_by_first_event() {
        let family = Family {
            people: vec![
                Person {
                    id: 1,
                    name: "Alex Example".into(),
                    born: "1900".into(),
                    place: "Zurich".into(),
                    ..Person::default()
                },
                Person {
                    id: 2,
                    name: "Sam Example".into(),
                    born: "1899".into(),
                    place: "Berlin".into(),
                    ..Person::default()
                },
            ],
            relationship_events: vec![RelationshipEvent {
                participants: vec![1, 2],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    date: "BET 1920 AND 1922".into(),
                    place: "Athens".into(),
                    ..LifeEvent::default()
                },
            }],
            ..Family::default()
        };
        let places = Places::new(&family);
        let focus = HashSet::from([1]);
        let view = places.filtered(
            &family,
            Some(&focus),
            DateFilter::parse("", "1921").unwrap(),
            true,
        );
        assert_eq!(
            view.entries
                .iter()
                .map(|place| place.name.as_str())
                .collect::<Vec<_>>(),
            ["Zurich", "Athens"]
        );
        let shared = &view.entries[1];
        assert_eq!(shared.people, 1);
        assert_eq!(shared.records[0].participants(&family), [1, 2]);
        assert!(matches!(shared.records[0].key(), EventKey::Relationship(0)));
        let filtered = places.filtered(
            &family,
            None,
            DateFilter::parse("1901", "1919").unwrap(),
            false,
        );
        assert!(filtered.entries.is_empty());
        assert_eq!(places.entries.len(), 3);
    }

    #[test]
    fn bulk_place_rename_preserves_distinct_spellings_and_record_citations() {
        let family = Family {
            people: vec![
                Person {
                    id: 1,
                    name: "Rosa".into(),
                    born: "1920".into(),
                    place: " Québec ".into(),
                    notes: "Born in Québec".into(),
                    details: crate::model::PersonDetails {
                        residence: "Québec".into(),
                        ..Default::default()
                    },
                    citations: vec![Citation {
                        source: 1,
                        scope: CitationScope::Birth,
                        ..Default::default()
                    }],
                    profile: crate::life::ProfileData {
                        events: vec![LifeEvent {
                            kind: EventKind::Census,
                            place: "Québec".into(),
                            date: "1951".into(),
                            citations: vec![Citation {
                                source: 2,
                                ..Default::default()
                            }],
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Person {
                    id: 2,
                    name: "Noé".into(),
                    place: "Quebec".into(),
                    ..Default::default()
                },
            ],
            relationship_events: vec![RelationshipEvent {
                participants: vec![1, 2],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    date: "1944".into(),
                    place: "Québec".into(),
                    citations: vec![Citation {
                        source: 2,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let places = Places::new(&family);
        assert_eq!(places.find("quebec").len(), 2);
        let place = places
            .entries
            .iter()
            .find(|place| place.name == "Québec")
            .unwrap();
        assert_eq!(place.records.len(), 4);
        assert_eq!(place.people, 2);
        assert_eq!(
            place
                .records
                .iter()
                .map(|record| record.event(&family).unwrap().kind)
                .collect::<Vec<_>>(),
            [
                EventKind::Birth,
                EventKind::Marriage,
                EventKind::Census,
                EventKind::Residence
            ]
        );
        let revised = family.with_renamed_place(place, "Quebec").unwrap();
        let after = Places::new(&revised);
        assert_eq!(after.entries.len(), 1);
        assert_eq!(after.entries[0].records.len(), 5);
        assert_eq!(revised.people[0].notes, family.people[0].notes);
        assert_eq!(revised.people[0].citations, family.people[0].citations);
        assert_eq!(
            revised.people[0].profile.events[0].citations,
            family.people[0].profile.events[0].citations
        );
        assert_eq!(
            revised.relationship_events[0].event.citations,
            family.relationship_events[0].event.citations
        );
        assert!(revised.with_renamed_place(place, "Other").is_err());
    }
}
