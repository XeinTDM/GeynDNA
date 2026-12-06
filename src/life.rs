use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

use crate::{
    model::{Citation, CitationScope, CitationTarget, Family, Person, PersonId, RelativeKind},
    person_search::search_key,
    photo::{PhotoRotation, Portrait},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileData {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deceased: bool,
    pub events: Vec<LifeEvent>,
    pub tags: Vec<String>,
    pub links: Vec<WebLink>,
    pub photos: Vec<GalleryPhoto>,
    #[serde(skip_serializing_if = "crate::names::NameDetails::is_empty")]
    pub preferred_name: crate::names::NameDetails,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alternate_names: Vec<crate::names::AlternateName>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub research: Vec<crate::research::ResearchTask>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub record_leads: Vec<crate::historical_records::RecordLead>,
}

impl ProfileData {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
            && self.tags.is_empty()
            && self.links.is_empty()
            && self.photos.is_empty()
            && self.preferred_name.is_empty()
            && self.alternate_names.is_empty()
            && self.research.is_empty()
            && self.record_leads.is_empty()
            && !self.deceased
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryPhoto {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scan_id: String,
    pub title: String,
    pub image: Portrait,
    #[serde(default, skip_serializing_if = "PhotoDetails::is_empty")]
    pub details: PhotoDetails,
}

impl GalleryPhoto {
    pub fn oriented_image(&self) -> Result<&Portrait, &str> {
        self.image.oriented(self.details.rotation)
    }

    pub fn display_image(&self) -> &Portrait {
        self.oriented_image().unwrap_or(&self.image)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhotoDetails {
    pub date: String,
    pub place: String,
    pub caption: String,
    #[serde(skip_serializing_if = "PhotoRotation::is_original")]
    pub rotation: PhotoRotation,
}

impl PhotoDetails {
    fn is_empty(&self) -> bool {
        self.date.is_empty()
            && self.place.is_empty()
            && self.caption.is_empty()
            && self.rotation.is_original()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebLink {
    pub title: String,
    pub url: String,
}

pub fn is_web_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Birth,
    Baptism,
    Census,
    Education,
    Employment,
    Occupation,
    Residence,
    Immigration,
    Emigration,
    Military,
    Marriage,
    Divorce,
    Engagement,
    Annulment,
    DivorceFiling,
    MarriageBanns,
    MarriageContract,
    MarriageLicense,
    MarriageSettlement,
    Retirement,
    Death,
    Burial,
    Probate,
    #[default]
    Custom,
    Adoption,
    Christening,
    AdultChristening,
    Confirmation,
    FirstCommunion,
    Ordination,
    Graduation,
    Naturalization,
    Cremation,
    Will,
    Blessing,
    BarMitzvah,
    BatMitzvah,
}

impl EventKind {
    pub fn supports_household(self) -> bool {
        matches!(self, Self::Census | Self::Residence)
    }

    pub const ALL: [Self; 37] = [
        Self::Adoption,
        Self::AdultChristening,
        Self::Annulment,
        Self::Baptism,
        Self::BarMitzvah,
        Self::BatMitzvah,
        Self::Birth,
        Self::Blessing,
        Self::Burial,
        Self::Census,
        Self::Christening,
        Self::Confirmation,
        Self::Cremation,
        Self::Death,
        Self::Divorce,
        Self::DivorceFiling,
        Self::Education,
        Self::Emigration,
        Self::Employment,
        Self::Engagement,
        Self::FirstCommunion,
        Self::Graduation,
        Self::Immigration,
        Self::Marriage,
        Self::MarriageBanns,
        Self::MarriageContract,
        Self::MarriageLicense,
        Self::MarriageSettlement,
        Self::Military,
        Self::Naturalization,
        Self::Occupation,
        Self::Ordination,
        Self::Probate,
        Self::Residence,
        Self::Retirement,
        Self::Will,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Birth => "Birth",
            Self::Baptism => "Baptism",
            Self::Census => "Census",
            Self::Education => "Education",
            Self::Employment => "Employment",
            Self::Occupation => "Occupation",
            Self::Residence => "Residence",
            Self::Immigration => "Immigration",
            Self::Emigration => "Emigration",
            Self::Military => "Military service",
            Self::Marriage => "Marriage",
            Self::Divorce => "Divorce",
            Self::Engagement => "Engagement",
            Self::Annulment => "Annulment",
            Self::DivorceFiling => "Divorce filing",
            Self::MarriageBanns => "Marriage banns",
            Self::MarriageContract => "Marriage contract",
            Self::MarriageLicense => "Marriage license",
            Self::MarriageSettlement => "Marriage settlement",
            Self::Retirement => "Retirement",
            Self::Death => "Death",
            Self::Burial => "Burial",
            Self::Probate => "Probate",
            Self::Custom => "Custom event",
            Self::Adoption => "Adoption",
            Self::Christening => "Christening",
            Self::AdultChristening => "Adult christening",
            Self::Confirmation => "Confirmation",
            Self::FirstCommunion => "First communion",
            Self::Ordination => "Ordination",
            Self::Graduation => "Graduation",
            Self::Naturalization => "Naturalization",
            Self::Cremation => "Cremation",
            Self::Will => "Will",
            Self::Blessing => "Blessing",
            Self::BarMitzvah => "Bar mitzvah",
            Self::BatMitzvah => "Bat mitzvah",
        }
    }

    pub const PRIMARY: [Self; 5] = [
        Self::Birth,
        Self::Death,
        Self::Burial,
        Self::Residence,
        Self::Occupation,
    ];

    pub fn relationship_tag(self) -> Option<&'static str> {
        Some(match self {
            Self::Marriage => "MARR",
            Self::Divorce => "DIV",
            Self::Engagement => "ENGA",
            Self::Annulment => "ANUL",
            Self::DivorceFiling => "DIVF",
            Self::MarriageBanns => "MARB",
            Self::MarriageContract => "MARC",
            Self::MarriageLicense => "MARL",
            Self::MarriageSettlement => "MARS",
            _ => return None,
        })
    }
    pub fn unique(self) -> bool {
        matches!(self, Self::Birth | Self::Death | Self::Burial)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LifeEvent {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) research_ids: Vec<u64>,
    pub kind: EventKind,
    pub primary: bool,
    pub title: String,
    pub date: String,
    pub place: String,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub historical_place: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub citations: Vec<Citation>,
}

impl LifeEvent {
    pub fn name(&self) -> &str {
        if self.title.is_empty() {
            self.kind.label()
        } else {
            &self.title
        }
    }

    pub fn is_empty(&self) -> bool {
        self.title.is_empty()
            && self.date.is_empty()
            && self.place.is_empty()
            && self.note.is_empty()
            && self.citations.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKey {
    Primary(EventKind),
    Additional(usize),
    Relationship(usize),
}

/// One family fact, visible on the profile of every identified participant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationshipEvent {
    pub participants: Vec<PersonId>,
    pub event: LifeEvent,
}

pub enum TimelineEntry<'a> {
    Personal {
        index: usize,
        key: EventKey,
        event: LifeEvent,
    },
    Family {
        person: &'a Person,
        relation: &'static str,
        event: LifeEvent,
    },
}

impl TimelineEntry<'_> {
    pub fn event(&self) -> &LifeEvent {
        match self {
            Self::Personal { event, .. } | Self::Family { event, .. } => event,
        }
    }
}

impl Family {
    pub fn with_household_event(
        &self,
        anchor: PersonId,
        others: &BTreeSet<PersonId>,
        event: LifeEvent,
    ) -> Result<(Self, Vec<CitationTarget>), &'static str> {
        if !event.kind.supports_household() || event.is_empty() || event.primary {
            return Err("Choose a census or residence with a date, place, or note.");
        }
        if others.is_empty() || others.contains(&anchor) {
            return Err("Select at least one other person.");
        }
        let mut candidate = self.clone();
        let mut found = 0;
        let mut targets = Vec::new();
        for person in &mut candidate.people {
            if person.id != anchor && !others.contains(&person.id) {
                continue;
            }
            found += 1;
            let same_event = |existing: &LifeEvent| {
                existing.kind == event.kind
                    && existing.title == event.title
                    && existing.date == event.date
                    && existing.place == event.place
                    && existing.historical_place == event.historical_place
                    && existing.note == event.note
            };
            let primary = EventKey::Primary(event.kind);
            if person
                .profile
                .events
                .iter()
                .any(|entry| !entry.primary && same_event(entry))
                || person
                    .event(primary)
                    .is_some_and(|entry| same_event(&entry))
            {
                continue;
            }
            let key = if event.kind == EventKind::Residence && !person.has_primary_event(event.kind)
            {
                primary
            } else {
                EventKey::Additional(person.profile.events.len())
            };
            person.set_event(key, Some(event.clone()))?;
            targets.push(CitationTarget::event(person.id, key));
        }
        if found != others.len() + 1 {
            return Err("A selected person is no longer in the tree.");
        }
        if targets.is_empty() {
            return Err("Everyone selected already has this event.");
        }
        candidate.validate()?;
        Ok((candidate, targets))
    }

    pub fn relationship_events_for(
        &self,
        person: PersonId,
    ) -> impl Iterator<Item = (usize, &RelationshipEvent)> {
        self.relationship_events
            .iter()
            .enumerate()
            .filter(move |(_, record)| record.participants.contains(&person))
    }

    pub fn relationship_event(&self, person: PersonId, index: usize) -> Option<&RelationshipEvent> {
        self.relationship_events
            .get(index)
            .filter(|record| record.participants.contains(&person))
    }

    pub fn relationship_partner(&self, person: PersonId, index: usize) -> Option<&Person> {
        let record = self.relationship_event(person, index)?;
        record.event.kind.relationship_tag()?;
        self.get(*record.participants.iter().find(|&&id| id != person)?)
    }
    pub fn profile_event(&self, person: &Person, key: EventKey) -> Option<LifeEvent> {
        match key {
            EventKey::Relationship(index) => self
                .relationship_event(person.id, index)
                .map(|record| record.event.clone()),
            _ => person.event(key),
        }
    }

    pub fn profile_timeline(&self, person: &Person) -> Vec<(EventKey, LifeEvent)> {
        let mut events = person.timeline();
        events.extend(
            self.relationship_events_for(person.id)
                .map(|(index, record)| (EventKey::Relationship(index), record.event.clone())),
        );
        events.sort_by_cached_key(|(_, event)| date_order(&event.date));
        events
    }

    pub fn timeline_entries<'a>(
        &'a self,
        person: &Person,
        include_family: bool,
    ) -> Vec<TimelineEntry<'a>> {
        let mut entries: Vec<_> = self
            .profile_timeline(person)
            .into_iter()
            .enumerate()
            .map(|(index, (key, event))| TimelineEntry::Personal { index, key, event })
            .collect();
        if !include_family {
            return entries;
        }
        let partners: HashSet<_> = self
            .partnerships
            .iter()
            .filter_map(|&[left, right]| {
                if left == person.id {
                    Some(right)
                } else if right == person.id {
                    Some(left)
                } else {
                    None
                }
            })
            .collect();
        let born = DatePoint::parse(&person.born);
        let died = DatePoint::parse(&person.died);
        let (earliest, latest) = (
            born.map_or(MIN_DATE, DatePoint::start),
            died.map_or(MAX_DATE, DatePoint::end),
        );
        for relative in self
            .people
            .iter()
            .filter(|relative| relative.id != person.id)
        {
            let relation = if person.parents.contains(&relative.id) {
                RelativeKind::Parent.person_label(relative.gender)
            } else if relative.parents.contains(&person.id) {
                RelativeKind::Child.person_label(relative.gender)
            } else if partners.contains(&relative.id) {
                "Partner"
            } else if let Some(sibling) = person.sibling_relationship(relative) {
                sibling.label()
            } else {
                continue;
            };
            for kind in [EventKind::Birth, EventKind::Death] {
                let Some(event) = relative.event(EventKey::Primary(kind)) else {
                    continue;
                };
                if matches!(event_span(&event.date), Some((start, end)) if start <= end)
                    && !matches!(DatePoint::parse(&event.date), Some(date)
                        if earliest <= latest && (date.end() < earliest || date.start() > latest))
                {
                    entries.push(TimelineEntry::Family {
                        person: relative,
                        relation,
                        event,
                    });
                }
            }
        }
        entries.sort_by_cached_key(|entry| date_order(&entry.event().date));
        entries
    }

    pub fn with_relationship_event(
        &self,
        person: PersonId,
        key: Option<EventKey>,
        partner: Option<PersonId>,
        event: Option<LifeEvent>,
    ) -> Result<Self, &'static str> {
        let mut family = self.clone();
        if let Some(EventKey::Relationship(index)) = key {
            let record = family
                .relationship_events
                .get_mut(index)
                .filter(|record| record.participants.contains(&person))
                .ok_or("This relationship event is no longer available.")?;
            if event
                .as_ref()
                .is_some_and(|event| event.kind != record.event.kind)
            {
                return Err("The shared event type cannot be changed.");
            }
            if record.participants.len() == 1
                && record.event.kind.relationship_tag().is_some()
                && event.is_some()
                && let Some(partner) = partner
            {
                let mut pair = [person, partner];
                pair.sort_unstable();
                record.participants = pair.to_vec();
                if !family.partnerships.contains(&pair) {
                    family.partnerships.push(pair);
                }
            }
            if let Some(mut event) = event {
                event.research_ids = std::mem::take(&mut record.event.research_ids);
                event.citations = std::mem::take(&mut record.event.citations);
                record.event = event;
            } else {
                let record = family.relationship_events.remove(index);
                for person in family
                    .people
                    .iter_mut()
                    .filter(|person| record.participants.contains(&person.id))
                {
                    person
                        .citations
                        .extend(record.event.citations.iter().cloned());
                }
            }
        } else {
            let mut event = event.ok_or("Choose a relationship event.")?;
            if event.kind.relationship_tag().is_none() {
                return Err("Choose a relationship event.");
            }
            if let Some(key) = key {
                let EventKey::Additional(index) = key else {
                    return Err("This event cannot be shared.");
                };
                let profile = family
                    .people
                    .iter_mut()
                    .find(|profile| profile.id == person)
                    .ok_or("This person is no longer in the tree.")?;
                let original = profile
                    .profile
                    .events
                    .get(index)
                    .filter(|original| !original.primary && original.kind == event.kind)
                    .ok_or("This profile event is no longer available.")?;
                event.citations.clone_from(&original.citations);
                event.research_ids.clone_from(&original.research_ids);
                profile.profile.events.remove(index);
            }
            let partner = partner.ok_or("Choose a partner for the event.")?;
            let mut pair = [person, partner];
            pair.sort_unstable();
            if !family.partnerships.contains(&pair) {
                family.partnerships.push(pair);
            }
            family.relationship_events.push(RelationshipEvent {
                participants: pair.to_vec(),
                event,
            });
        }
        family.validate()?;
        Ok(family)
    }
}
impl Person {
    pub fn event(&self, key: EventKey) -> Option<LifeEvent> {
        match key {
            EventKey::Relationship(_) => None,
            EventKey::Additional(index) => self
                .profile
                .events
                .get(index)
                .filter(|event| !event.primary)
                .cloned(),
            EventKey::Primary(kind) => {
                let mut event = self
                    .profile
                    .events
                    .iter()
                    .find(|event| event.primary && event.kind == kind)
                    .cloned()
                    .unwrap_or(LifeEvent {
                        kind,
                        primary: true,
                        ..Default::default()
                    });
                match kind {
                    EventKind::Birth => {
                        event.date.clone_from(&self.born);
                        event.place.clone_from(&self.place);
                    }
                    EventKind::Death => {
                        event.date.clone_from(&self.died);
                        event.place.clone_from(&self.details.death_place);
                    }
                    EventKind::Burial => event.place.clone_from(&self.details.burial_place),
                    EventKind::Residence => event.place.clone_from(&self.details.residence),
                    EventKind::Occupation => event.title.clone_from(&self.details.occupation),
                    _ => return None,
                }
                Some(event)
            }
        }
    }

    pub fn timeline(&self) -> Vec<(EventKey, LifeEvent)> {
        let mut events: Vec<_> = EventKind::PRIMARY
            .into_iter()
            .map(EventKey::Primary)
            .filter_map(|key| {
                self.event(key)
                    .filter(|event| self.has_primary_event_data(key, event))
                    .map(|event| (key, event))
            })
            .collect();
        events.extend(
            self.profile
                .events
                .iter()
                .enumerate()
                .filter(|(_, event)| !event.primary)
                .map(|(index, event)| (EventKey::Additional(index), event.clone())),
        );
        events.sort_by_cached_key(|(_, event)| date_order(&event.date));
        events
    }

    pub fn event_citation_count(&self, key: EventKey, event: &LifeEvent) -> usize {
        match key {
            EventKey::Primary(kind) => self
                .citations
                .iter()
                .filter(|citation| CitationScope::for_primary(kind) == Some(citation.scope))
                .count(),
            EventKey::Additional(_) | EventKey::Relationship(_) => event.citations.len(),
        }
    }

    pub fn has_primary_event(&self, kind: EventKind) -> bool {
        let key = EventKey::Primary(kind);
        self.event(key)
            .is_some_and(|event| self.has_primary_event_data(key, &event))
    }

    fn has_primary_event_data(&self, key: EventKey, event: &LifeEvent) -> bool {
        !event.is_empty()
            || self.event_citation_count(key, event) > 0
            || (event.kind == EventKind::Death && self.profile.deceased)
    }

    pub fn prefer_vital_record(&mut self, index: usize) -> Result<(), &'static str> {
        let mut preferred = self
            .event(EventKey::Additional(index))
            .filter(|event| event.kind.unique() && !event.is_empty())
            .ok_or("This alternate vital record is no longer available.")?;
        let kind = preferred.kind;
        let key = EventKey::Primary(kind);
        let scope =
            CitationScope::for_primary(kind).ok_or("This event has no preferred record.")?;
        let mut previous = self
            .event(key)
            .ok_or("This event has no preferred record.")?;
        previous.citations.extend(
            self.citations
                .extract_if(.., |citation| citation.scope == scope)
                .map(|mut citation| {
                    citation.scope = CitationScope::General;
                    citation
                }),
        );
        for mut citation in std::mem::take(&mut preferred.citations) {
            citation.scope = scope;
            self.citations.push(citation);
        }
        self.profile.events.remove(index);
        self.profile
            .events
            .retain(|event| !event.primary || event.kind != kind);
        self.set_event(key, Some(preferred))?;
        if !previous.is_empty() || !previous.research_ids.is_empty() {
            previous.primary = false;
            self.profile
                .events
                .insert(index.min(self.profile.events.len()), previous);
        }
        Ok(())
    }
    pub fn set_event(
        &mut self,
        key: EventKey,
        event: Option<LifeEvent>,
    ) -> Result<(), &'static str> {
        match key {
            EventKey::Primary(kind) => {
                if kind == EventKind::Death && event.is_none() {
                    self.profile.deceased = false;
                }
                if event.is_none()
                    && let Some(scope) = CitationScope::for_primary(kind)
                {
                    for citation in self
                        .citations
                        .iter_mut()
                        .filter(|citation| citation.scope == scope)
                    {
                        citation.scope = CitationScope::General;
                    }
                }
                let mut event = event.unwrap_or_default();
                if event.research_ids.is_empty()
                    && let Some(previous) = self
                        .profile
                        .events
                        .iter()
                        .find(|stored| stored.primary && stored.kind == kind)
                    && (!event.is_empty() || self.profile.deceased && kind == EventKind::Death)
                {
                    event.research_ids.clone_from(&previous.research_ids);
                }
                event.kind = kind;
                event.primary = true;
                match kind {
                    EventKind::Birth => {
                        self.born = std::mem::take(&mut event.date);
                        self.place = std::mem::take(&mut event.place);
                    }
                    EventKind::Death => {
                        self.died = std::mem::take(&mut event.date);
                        self.details.death_place = std::mem::take(&mut event.place);
                    }
                    EventKind::Burial => {
                        self.details.burial_place = std::mem::take(&mut event.place)
                    }
                    EventKind::Residence => {
                        self.details.residence = std::mem::take(&mut event.place)
                    }
                    EventKind::Occupation => {
                        self.details.occupation = std::mem::take(&mut event.title)
                    }
                    _ => return Err("This event has no primary entry."),
                }
                self.profile
                    .events
                    .retain(|stored| !stored.primary || stored.kind != kind);
                if !event.is_empty()
                    || !event.research_ids.is_empty()
                    || event.historical_place.is_some()
                {
                    self.profile.events.push(event);
                }
            }
            EventKey::Relationship(_) => return Err("Edit this event through the relationship."),
            EventKey::Additional(index) => {
                if index > self.profile.events.len()
                    || self
                        .profile
                        .events
                        .get(index)
                        .is_some_and(|event| event.primary)
                {
                    return Err("This event is no longer available.");
                }
                match (index == self.profile.events.len(), event) {
                    (true, Some(event)) => self.profile.events.push(event),
                    (false, Some(mut event)) => {
                        event.research_ids =
                            std::mem::take(&mut self.profile.events[index].research_ids);
                        event.citations = std::mem::take(&mut self.profile.events[index].citations);
                        self.profile.events[index] = event;
                    }
                    (false, None) => {
                        self.citations
                            .extend(self.profile.events.remove(index).citations);
                    }
                    (true, None) => return Err("This event is no longer available."),
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct DateFilter {
    from: Option<DatePoint>,
    through: Option<DatePoint>,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct TimelineFilter {
    pub dates: DateFilter,
    pub kind: Option<EventKind>,
    pub include_undated: bool,
    pub query: String,
}

impl TimelineFilter {
    pub fn matches(&self, event: &LifeEvent) -> bool {
        self.kind.is_none_or(|kind| event.kind == kind)
            && (self.dates.contains(&event.date)
                || (self.include_undated && event_span(&event.date).is_none()))
    }

    pub fn is_active(&self) -> bool {
        self.kind.is_some() || self.dates != DateFilter::default() || !self.query.is_empty()
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(kind) = self.kind {
            parts.push(kind.label().to_owned());
        }
        if self.dates != DateFilter::default() {
            parts.push(self.dates.label());
        }
        if !self.query.is_empty() {
            parts.push(self.query.clone());
        }
        parts.join(" · ")
    }
}

impl Family {
    pub fn timeline_matches_text(
        &self,
        subject: &Person,
        entry: &TimelineEntry<'_>,
        terms: &[&str],
    ) -> bool {
        if terms.is_empty() {
            return true;
        }
        let event = entry.event();
        let (person, primary_scope, related) = match entry {
            TimelineEntry::Personal { key, .. } => match key {
                EventKey::Primary(kind) => (subject, CitationScope::for_primary(*kind), None),
                EventKey::Relationship(_) => (subject, None, None),
                EventKey::Additional(_) => (subject, None, None),
            },
            TimelineEntry::Family {
                person, relation, ..
            } => (
                *person,
                CitationScope::for_primary(event.kind),
                Some(*relation),
            ),
        };
        let family_role = match related {
            Some("Mother" | "Father") => "parent",
            Some("Daughter" | "Son") => "child",
            _ => "",
        };
        let mut text = format!(
            "{} {} {} {} {} {} {} {family_role}",
            event.kind.label(),
            event.title,
            event.date,
            event.place,
            event.note,
            person.name,
            related.unwrap_or_default()
        );
        if let TimelineEntry::Personal {
            key: EventKey::Relationship(index),
            ..
        } = entry
            && let Some(record) = self.relationship_event(subject.id, *index)
        {
            for other in record
                .participants
                .iter()
                .filter(|&&id| id != subject.id)
                .filter_map(|&id| self.get(id))
            {
                text.push(' ');
                text.push_str(&other.name);
            }
        }
        let references = event.citations.iter().chain(
            person
                .citations
                .iter()
                .filter(|citation| Some(citation.scope) == primary_scope),
        );
        for citation in references {
            for value in [
                citation.locator.as_str(),
                &citation.record_url,
                &citation.transcription,
                &citation.note,
            ] {
                text.push(' ');
                text.push_str(value);
            }
            if let Some(source) = self.source(citation.source) {
                text.push(' ');
                text.push_str(&source.title);
            }
        }
        let text = search_key(&text);
        terms.iter().all(|term| text.contains(term))
    }
}

type CalendarPosition = (u16, u8, u8);
const MIN_DATE: CalendarPosition = (1, 1, 1);
const MAX_DATE: CalendarPosition = (9999, 12, 31);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct DatePoint {
    year: u16,
    month: Option<u8>,
    day: Option<u8>,
}

impl DatePoint {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let (year, month, day) = Self::written_parts(value)?;
        if let Some(month) = month
            && (!(1..=12).contains(&month)
                || day.is_some_and(|day| {
                    !(1..=u16::from(days_in_month(year, month as u8))).contains(&day)
                }))
        {
            return None;
        }
        Some(Self {
            year,
            month: month.map(|month| month as u8),
            day: day.map(|day| day as u8),
        })
    }

    fn written_parts(value: &str) -> Option<(u16, Option<u16>, Option<u16>)> {
        const MONTHS: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let month_number = |month: &str| {
            let name = month.trim_end_matches('.');
            if name.eq_ignore_ascii_case("Sept") {
                return Some(9);
            }
            MONTHS
                .iter()
                .position(|month| {
                    month.eq_ignore_ascii_case(name) || month[..3].eq_ignore_ascii_case(name)
                })
                .map(|index| index as u16 + 1)
        };
        let year_only = |year: &str| {
            year.parse::<u16>()
                .ok()
                .filter(|year| (1..=9999).contains(year))
        };
        let parts: Vec<_> = value.split_whitespace().take(4).collect();
        let (year, month, day) = match parts.as_slice() {
            [value] if value.contains('-') => {
                let (year, date) = value.split_once('-')?;
                let (month, day) = date
                    .split_once('-')
                    .map_or((date, None), |(month, day)| (month, Some(day)));
                (
                    year_only(year)?,
                    Some(month.parse().ok()?),
                    day.map(str::parse).transpose().ok()?,
                )
            }
            [year] => (year_only(year)?, None, None),
            [month, year] => (year_only(year)?, Some(month_number(month)?), None),
            [day, month, year] => (
                year_only(year)?,
                Some(month_number(month)?),
                Some(day.parse().ok()?),
            ),
            _ => return None,
        };
        Some((year, month, day))
    }

    pub(crate) fn start(self) -> CalendarPosition {
        (self.year, self.month.unwrap_or(1), self.day.unwrap_or(1))
    }

    pub(crate) fn parts(self) -> (u16, Option<u8>, Option<u8>) {
        (self.year, self.month, self.day)
    }

    pub(crate) fn end(self) -> CalendarPosition {
        let month = self.month.unwrap_or(12);
        (
            self.year,
            month,
            self.day.unwrap_or_else(|| days_in_month(self.year, month)),
        )
    }

    fn label(self) -> String {
        match (self.month, self.day) {
            (Some(month), Some(day)) => format!("{:04}-{month:02}-{day:02}", self.year),
            (Some(month), None) => format!("{:04}-{month:02}", self.year),
            _ => self.year.to_string(),
        }
    }
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn impossible_calendar_point(value: &str) -> bool {
    let Some((year, Some(month), day)) = DatePoint::written_parts(value) else {
        return false;
    };
    if !(1..=12).contains(&month) {
        return true;
    }
    // A year divisible by four could have a leap day in a Julian record.
    let max_day = if month == 2 && year.is_multiple_of(4) {
        29
    } else {
        days_in_month(year, month as u8)
    };
    day.is_some_and(|day| !(1..=u16::from(max_day)).contains(&day))
}

pub(crate) fn impossible_calendar_date(value: &str) -> bool {
    let date = value.trim().to_ascii_uppercase();
    let (prefix, rest) = date.split_once(char::is_whitespace).unwrap_or(("", &date));
    if let Some((start, end)) = match prefix {
        "BET" | "BETWEEN" => rest.split_once(" AND "),
        "FROM" => rest.split_once(" TO "),
        _ => None,
    } {
        return impossible_calendar_point(start) || impossible_calendar_point(end);
    }
    if matches!(
        prefix,
        "ABT"
            | "ABOUT"
            | "BEF"
            | "BEFORE"
            | "AFT"
            | "AFTER"
            | "FROM"
            | "TO"
            | "CAL"
            | "EST"
            | "CIRCA"
            | "C."
    ) {
        impossible_calendar_point(rest)
    } else {
        impossible_calendar_point(&date)
    }
}

impl DateFilter {
    pub fn parse(from: &str, through: &str) -> Result<Self, &'static str> {
        fn bound(value: &str) -> Result<Option<DatePoint>, &'static str> {
            if value.is_empty() {
                return Ok(None);
            }
            DatePoint::parse(value)
                .map(Some)
                .ok_or("Enter a year or a date such as 1914-03-12.")
        }
        let filter = Self {
            from: bound(from)?,
            through: bound(through)?,
        };
        if matches!((filter.from, filter.through), (Some(a), Some(b)) if a.start() > b.end()) {
            return Err("The start date must come before or match the end date.");
        }
        Ok(filter)
    }

    pub fn fields(self) -> [String; 2] {
        [self.from, self.through].map(|date| date.map(DatePoint::label).unwrap_or_default())
    }

    pub fn contains(self, date: &str) -> bool {
        if self == Self::default() {
            return true;
        }
        let Some((start, end)) = event_span(date) else {
            return false;
        };
        end >= self.from.map_or(MIN_DATE, DatePoint::start)
            && start <= self.through.map_or(MAX_DATE, DatePoint::end)
    }

    pub fn label(self) -> String {
        match (self.from, self.through) {
            (Some(from), Some(through)) if from == through => from.label(),
            (Some(from), Some(through)) => format!("{} – {}", from.label(), through.label()),
            (Some(from), None) => format!("From {}", from.label()),
            (None, Some(through)) => format!("Through {}", through.label()),
            _ => "All dates".into(),
        }
    }
}

pub(crate) fn event_span(date: &str) -> Option<(CalendarPosition, CalendarPosition)> {
    let date = date.trim().to_ascii_uppercase();
    let point = |text| {
        DatePoint::parse(text).or_else(|| {
            if impossible_calendar_point(text) {
                return None;
            }
            text.split(|c: char| !c.is_ascii_digit())
                .find(|token| token.len() == 4)
                .and_then(DatePoint::parse)
        })
    };
    let (prefix, rest) = date.split_once(' ').unwrap_or(("", &date));
    if let Some((left, right)) = match prefix {
        "BET" | "BETWEEN" => rest.split_once(" AND "),
        "FROM" => rest.split_once(" TO "),
        _ => None,
    } {
        return Some((point(left)?.start(), point(right)?.end()));
    }
    let previous_day = |(year, month, day): CalendarPosition| match (month, day) {
        (1, 1) => (year.saturating_sub(1), 12, 31),
        (_, 1) => (year, month - 1, days_in_month(year, month - 1)),
        _ => (year, month, day - 1),
    };
    let following_day = |(year, month, day): CalendarPosition| match (month, day) {
        (12, 31) => (year + 1, 1, 1),
        _ if day == days_in_month(year, month) => (year, month + 1, 1),
        _ => (year, month, day + 1),
    };
    match prefix {
        "BEF" | "BEFORE" => Some((MIN_DATE, previous_day(point(rest)?.start()))),
        "AFT" | "AFTER" => Some((following_day(point(rest)?.end()), MAX_DATE)),
        "FROM" => Some((point(rest)?.start(), MAX_DATE)),
        "TO" => Some((MIN_DATE, point(rest)?.end())),
        "ABT" | "ABOUT" | "CAL" | "EST" | "CIRCA" | "C." => {
            let date = point(rest)?;
            Some((date.start(), date.end()))
        }
        _ => {
            let date = point(&date)?;
            Some((date.start(), date.end()))
        }
    }
}

pub(crate) fn date_order(date: &str) -> CalendarPosition {
    event_span(date).map_or((u16::MAX, 0, 0), |(start, end)| {
        if start == MIN_DATE { end } else { start }
    })
}

pub(crate) fn recorded_year(date: &str) -> Option<u16> {
    DatePoint::parse(date.trim()).map(|date| date.year)
}

pub(crate) fn historical_birth(date: &str, year: i32) -> bool {
    const HISTORICAL_AGE: i32 = 100;
    event_span(date)
        .is_some_and(|(_, (latest_year, _, _))| year - i32::from(latest_year) >= HISTORICAL_AGE)
}

pub(crate) fn whole_years_between(birthday: CalendarPosition, event: CalendarPosition) -> i32 {
    let (year, month, day) = event;
    let (birth_year, birth_month, birth_day) = birthday;
    i32::from(year) - i32::from(birth_year) - i32::from((month, day) < (birth_month, birth_day))
}

pub fn timeline_age(person: &Person, event_date: &str) -> Option<String> {
    let born = DatePoint::parse(&person.born)?;
    let event = DatePoint::parse(event_date)?;
    if DatePoint::parse(&person.died).is_some_and(|death| event.end() > death.end()) {
        return None;
    }
    let youngest = whole_years_between(born.end(), event.start());
    if youngest < 0 {
        return None;
    }
    let oldest = whole_years_between(born.start(), event.end());
    Some(if youngest == oldest {
        format!("Age {youngest}")
    } else {
        format!("Age {youngest}–{oldest}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impossible_dates_do_not_become_a_calendar_year() {
        for date in [
            "31 APR 1900",
            "1900-13-05",
            "1900-02-00",
            "ABT 29 FEB 1901",
            "BET 1 JAN 1900 AND 31 APR 1900",
        ] {
            assert!(impossible_calendar_date(date), "{date}");
            assert!(
                !DateFilter::parse("1900", "1901").unwrap().contains(date),
                "{date}"
            );
        }
        for date in [
            "",
            "APR 1900",
            "30 APR 1900",
            "29 FEB 1900",
            "29 FEB 1904",
            "Winter of 1900",
            "@#DHEBREW@ 30 TSH 5660",
        ] {
            assert!(!impossible_calendar_date(date), "{date}");
        }
        assert!(
            DateFilter::parse("1900", "1900")
                .unwrap()
                .contains("Winter of 1900")
        );
    }

    #[test]
    fn records_household_events_without_overwriting_residences_or_adding_duplicates() {
        let mut family = Family::sample();
        family.people[2].details.residence.clear();
        let entry = LifeEvent {
            kind: EventKind::Residence,
            date: "1960".into(),
            place: "Leeds, England".into(),
            ..Default::default()
        };
        let recipients = BTreeSet::from([2, 3]);
        let (updated, targets) = family
            .with_household_event(1, &recipients, entry.clone())
            .unwrap();
        for id in [1, 2, 3] {
            let person = updated.get(id).unwrap();
            let previous = &family.get(id).unwrap().details.residence;
            if !previous.is_empty() {
                assert_eq!(&person.details.residence, previous);
            }
            assert_eq!(
                person
                    .timeline()
                    .iter()
                    .filter(|(_, row)| row.kind == entry.kind
                        && row.date == entry.date
                        && row.place == entry.place)
                    .count(),
                1
            );
        }
        assert_eq!(updated.get(4), family.get(4));
        assert_eq!(
            targets
                .iter()
                .map(|target| target.person)
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
        let citation = Citation {
            source: 1,
            locator: "Page 7".into(),
            ..Default::default()
        };
        let cited = updated
            .with_citations_for_events(&targets, citation.clone(), None)
            .unwrap();
        for target in &targets {
            let crate::model::CitationFact::Event(key) = target.fact else {
                panic!("Expected an event");
            };
            let entry = cited.event_citations(target.person, key).next().unwrap().1;
            assert_eq!(entry.locator, citation.locator);
            assert_eq!(
                entry.scope,
                if target.person == 3 {
                    CitationScope::Residence
                } else {
                    CitationScope::General
                }
            );
        }
        let mut stale_targets = targets;
        stale_targets.push(CitationTarget::event(1, EventKey::Additional(999)));
        assert!(
            updated
                .with_citations_for_events(&stale_targets, citation, None)
                .is_err()
        );
        assert!(
            updated
                .with_household_event(1, &recipients, entry.clone())
                .is_err()
        );
        let (extended, targets) = updated
            .with_household_event(1, &BTreeSet::from([2, 3, 4]), entry.clone())
            .unwrap();
        assert_eq!(extended.get(1), updated.get(1));
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].person, 4);
        assert_ne!(extended.get(4), updated.get(4));
        assert!(
            family
                .with_household_event(1, &BTreeSet::from([2, 999]), entry)
                .is_err()
        );
    }

    #[test]
    fn family_entries_interleave_preferred_dated_milestones_inside_the_lifespan() {
        let mut family = Family::sample();
        let child = family
            .people
            .iter_mut()
            .find(|person| person.id == 3)
            .unwrap();
        child.died = "2017".into();
        child.profile.events.push(LifeEvent {
            kind: EventKind::Birth,
            date: "1957".into(),
            ..Default::default()
        });
        let person = family.get(2).unwrap();
        let entries = family.timeline_entries(person, true);
        let milestones: Vec<_> = entries
            .iter()
            .filter_map(|entry| match entry {
                TimelineEntry::Family {
                    person,
                    relation,
                    event,
                } => Some((person.id, *relation, event.kind, event.date.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(
            milestones,
            [
                (3, "Son", EventKind::Birth, "1958"),
                (5, "Daughter", EventKind::Birth, "1964"),
                (1, "Partner", EventKind::Death, "2006"),
            ]
        );
        assert!(
            entries
                .windows(2)
                .all(|pair| date_order(&pair[0].event().date) <= date_order(&pair[1].event().date))
        );
        assert!(
            family
                .timeline_entries(person, false)
                .iter()
                .all(|entry| matches!(entry, TimelineEntry::Personal { .. }))
        );

        let child_entries = family.timeline_entries(family.get(3).unwrap(), true);
        assert!(child_entries.iter().any(|entry| matches!(
            entry, TimelineEntry::Family { person, relation: "Mother", event }
                if person.id == 2 && event.kind == EventKind::Death
        )));
        assert!(entries.iter().any(|entry| {
            matches!(
                entry,
                TimelineEntry::Family {
                    relation: "Son",
                    ..
                }
            ) && family.timeline_matches_text(person, entry, &["child"])
        }));
        assert!(child_entries.iter().any(|entry| matches!(
            entry, TimelineEntry::Family { person, relation: "Sibling", event }
                if person.id == 5 && event.kind == EventKind::Birth
        )));
    }

    #[test]
    fn timeline_ages_respect_anniversaries_and_date_precision() {
        let mut person = Person {
            born: "2 MAY 1900".into(),
            died: "1950-06-05".into(),
            ..Default::default()
        };
        assert_eq!(
            timeline_age(&person, "1940-05-01").as_deref(),
            Some("Age 39")
        );
        assert_eq!(
            timeline_age(&person, "2 MAY 1940").as_deref(),
            Some("Age 40")
        );
        assert_eq!(timeline_age(&person, "1940").as_deref(), Some("Age 39–40"));
        assert_eq!(
            timeline_age(&person, "1950-06-05").as_deref(),
            Some("Age 50")
        );
        assert!(timeline_age(&person, "1950-06-06").is_none());
        assert!(timeline_age(&person, "ABT 1940").is_none());
        assert!(timeline_age(&person, "1900").is_none());
        person.born = "ABT 1900".into();
        assert!(timeline_age(&person, "1940").is_none());
    }

    #[test]
    fn filters_year_ranges_and_orders_dates() {
        let filter = DateFilter::parse("1910", "1919").unwrap();
        assert!(filter.contains("12 MAR 1914"));
        assert!(filter.contains("BET 1900 AND 1914"));
        assert!(filter.contains("1914-03-12"));
        assert!(!filter.contains("BEF 1905"));
        assert!(!filter.contains("Died at sea"));
        assert!(DateFilter::parse("1920", "1900").is_err());
        assert!(DateFilter::parse("1900-02-29", "").is_err());
        let week = DateFilter::parse("1914-03-10", "15 MAR 1914").unwrap();
        assert!(week.contains("12 MAR 1914"));
        assert!(!week.contains("1914-03-16"));
        assert!(week.contains("MAR 1914"));
        assert!(week.contains("FROM 1913 TO 1915"));
        assert!(!week.contains("BEF 10 MAR 1914"));
        assert!(date_order("24 FEB 1915") < date_order("1915-03-02"));
    }

    #[test]
    fn timeline_filters_intersect_kind_and_dates_and_keep_undated_opt_in() {
        let census = |date: &str| LifeEvent {
            kind: EventKind::Census,
            date: date.into(),
            ..LifeEvent::default()
        };
        let filter = TimelineFilter {
            dates: DateFilter::parse("1910", "1919").unwrap(),
            kind: Some(EventKind::Census),
            include_undated: false,
            ..TimelineFilter::default()
        };
        assert!(filter.matches(&census("BET 1905 AND 1912")));
        assert!(!filter.matches(&census("1920")));
        assert!(!filter.matches(&census("")));
        assert!(!filter.matches(&LifeEvent {
            kind: EventKind::Birth,
            ..census("1914")
        }));
        let with_undated = TimelineFilter {
            include_undated: true,
            ..filter
        };
        assert!(with_undated.matches(&census("")));
        assert!(with_undated.matches(&census("date unknown")));
        assert!(!with_undated.matches(&census("1920")));
        assert!(!with_undated.matches(&LifeEvent {
            kind: EventKind::Birth,
            ..census("")
        }));
    }

    #[test]
    fn timeline_search_finds_record_citations_and_family_names() {
        let mut family = Family::sample();
        family.people[0].citations.push(Citation {
            source: 1,
            scope: CitationScope::Birth,
            locator: "Volume 27".into(),
            transcription: "Entry from the parish archive".into(),
            ..Citation::default()
        });
        let subject = &family.people[0];
        let entries = family.timeline_entries(subject, true);
        let find = |terms: &[&str]| {
            entries
                .iter()
                .filter(|entry| family.timeline_matches_text(subject, entry, terms))
                .collect::<Vec<_>>()
        };
        assert!(matches!(
            find(&["york", "volume", "27", "parish"]).as_slice(),
            [TimelineEntry::Personal {
                key: EventKey::Primary(EventKind::Birth),
                ..
            }]
        ));
        assert!(find(&["volume", "27", "death"]).is_empty());
        assert!(matches!(
            find(&["daniel", "birth"]).as_slice(),
            [TimelineEntry::Family { person, .. }] if person.id == 3
        ));
    }

    #[test]
    fn timeline_keeps_primary_dates_in_sync_and_loads_legacy_facts() {
        let mut person = Person {
            born: "1901".into(),
            ..Default::default()
        };
        assert_eq!(person.timeline()[0].1.date, "1901");
        let key = EventKey::Primary(EventKind::Birth);
        person
            .set_event(
                key,
                Some(LifeEvent {
                    date: "1902".into(),
                    note: "Register".into(),
                    ..Default::default()
                }),
            )
            .unwrap();
        assert_eq!(person.born, "1902");
        assert_eq!(person.event(key).unwrap().note, "Register");
        person.set_event(key, None).unwrap();
        assert!(person.timeline().is_empty());
    }

    #[test]
    fn preferred_vital_record_swaps_profile_details_and_record_specific_citations() {
        let citation = |source, scope, locator: &str| Citation {
            source,
            scope,
            locator: locator.into(),
            ..Default::default()
        };
        let register = citation(1, CitationScope::Birth, "Register A");
        let death = citation(3, CitationScope::Death, "Death register");
        let alternate = LifeEvent {
            kind: EventKind::Birth,
            date: "1902".into(),
            place: "Leeds".into(),
            note: "Indexed entry".into(),
            citations: vec![citation(2, CitationScope::General, "Register B")],
            ..Default::default()
        };
        let mut person = Person {
            born: "1901".into(),
            place: "York".into(),
            citations: vec![register.clone(), death.clone()],
            ..Default::default()
        };
        person.profile.events.push(alternate.clone());
        let primary = EventKey::Primary(EventKind::Birth);
        let additional = EventKey::Additional(0);

        person.prefer_vital_record(0).unwrap();
        assert_eq!(person.born, "1902");
        assert_eq!(person.place, "Leeds");
        assert_eq!(person.event(primary).unwrap().note, "Indexed entry");
        assert_eq!(
            person.citations,
            vec![
                death.clone(),
                citation(2, CitationScope::Birth, "Register B")
            ]
        );
        let previous = person.event(additional).unwrap();
        assert_eq!(previous.date, "1901");
        assert_eq!(previous.place, "York");
        assert_eq!(
            previous.citations,
            vec![citation(1, CitationScope::General, "Register A")]
        );

        person.prefer_vital_record(0).unwrap();
        assert_eq!(person.born, "1901");
        assert_eq!(person.place, "York");
        assert_eq!(person.citations, vec![death, register]);
        assert_eq!(person.event(additional).unwrap(), alternate);
        assert!(person.prefer_vital_record(10).is_err());
    }
}
