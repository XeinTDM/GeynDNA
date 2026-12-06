use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    life::{
        DatePoint, EventKey, EventKind, LifeEvent, impossible_calendar_date, whole_years_between,
    },
    model::{Family, Person, PersonId},
    person_search::search_key,
    relationships::ParentKind,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReviewCategory {
    Dates,
    Duplicates,
    Evidence,
}

impl ReviewCategory {
    pub const ALL: [Self; 3] = [Self::Dates, Self::Duplicates, Self::Evidence];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dates => "Dates",
            Self::Duplicates => "Duplicates",
            Self::Evidence => "Evidence",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    BirthAfterDeath,
    UnusuallyLongLifespan,
    ParentBornLater,
    BiologicalParentVeryYoung,
    BiologicalParentDiedEarlier,
    EventBeforeBirth,
    EventAfterDeath,
    EventBeforeDeath,
    InvalidCalendarDate,
    RelationshipEndBeforeMarriage,
    ConflictingVitalDates,
    PossibleDuplicate,
    MissingBirthDate,
    NoCitations,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReviewKey {
    pub person: PersonId,
    pub related: Option<PersonId>,
    pub kind: FindingKind,
    pub evidence: String,
}

pub struct Finding {
    pub key: ReviewKey,
    pub title: String,
    pub detail: String,
    pub alternate_vital: Option<usize>,
    pub event: Option<EventKey>,
    pub marriage_record: Option<EventKey>,
}

impl Finding {
    pub fn category(&self) -> ReviewCategory {
        match self.key.kind {
            FindingKind::BirthAfterDeath
            | FindingKind::UnusuallyLongLifespan
            | FindingKind::ParentBornLater
            | FindingKind::BiologicalParentVeryYoung
            | FindingKind::BiologicalParentDiedEarlier
            | FindingKind::EventBeforeBirth
            | FindingKind::EventAfterDeath
            | FindingKind::EventBeforeDeath
            | FindingKind::InvalidCalendarDate
            | FindingKind::RelationshipEndBeforeMarriage
            | FindingKind::ConflictingVitalDates => ReviewCategory::Dates,
            FindingKind::PossibleDuplicate => ReviewCategory::Duplicates,
            FindingKind::MissingBirthDate | FindingKind::NoCitations => ReviewCategory::Evidence,
        }
    }

    fn new(
        person: PersonId,
        related: Option<PersonId>,
        kind: FindingKind,
        title: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        let title = title.into();
        let detail = detail.into();
        let evidence = format!("{title}\n{detail}");
        Self {
            key: ReviewKey {
                person,
                related,
                kind,
                evidence,
            },
            title,
            detail,
            alternate_vital: None,
            event: None,
            marriage_record: None,
        }
    }

    fn at_event(mut self, event: EventKey) -> Self {
        self.event = Some(event);
        self
    }
}

type CalendarPosition = (u16, u8, u8);

#[derive(Clone, Copy, Default)]
struct DateSpan {
    start: Option<CalendarPosition>,
    end: Option<CalendarPosition>,
}

impl DateSpan {
    fn parse(value: &str) -> Self {
        let value = value.trim().to_ascii_uppercase();
        let point = |text: &str| {
            let text = text.trim();
            let year = if text.contains('-') {
                text.split_once('-')?.0
            } else {
                text.split_whitespace().next_back()?
            };
            (year.len() == 4 && year.bytes().all(|ch| ch.is_ascii_digit()))
                .then(|| DatePoint::parse(text))
                .flatten()
        };
        let (prefix, rest) = value.split_once(' ').unwrap_or(("", &value));
        let bounded = match prefix {
            "BET" | "BETWEEN" => rest.split_once(" AND "),
            "FROM" => rest.split_once(" TO "),
            _ => None,
        };
        if let Some((before, after)) = bounded {
            let start = point(before).map(DatePoint::start);
            let end = point(after).map(DatePoint::end);
            if let (Some(a), Some(b)) = (start, end)
                && a <= b
            {
                return Self { start, end };
            }
            return Self::default();
        }
        let (start, end) = match prefix {
            "AFT" | "AFTER" => (point(rest).map(DatePoint::end), None),
            "BEF" | "BEFORE" => (None, point(rest).map(DatePoint::start)),
            "FROM" => (point(rest).map(DatePoint::start), None),
            "TO" => (None, point(rest).map(DatePoint::end)),
            _ => {
                let date = point(&value);
                (date.map(DatePoint::start), date.map(DatePoint::end))
            }
        };
        Self { start, end }
    }

    fn after(self, before: Self) -> bool {
        matches!((self.start, before.end), (Some(earliest), Some(latest)) if earliest > latest)
    }

    fn minimum_years_since(self, before: Self) -> Option<i32> {
        Some(whole_years_between(before.end?, self.start?))
    }

    fn maximum_years_since(self, before: Self) -> Option<i32> {
        Some(whole_years_between(before.start?, self.end?))
    }

    fn contained_year(self) -> Option<u16> {
        let (a, b) = (self.start?.0, self.end?.0);
        (a == b).then_some(a)
    }
}

fn conflicting_vital_finding(
    person: PersonId,
    preferred: &LifeEvent,
    alternate: &LifeEvent,
    index: usize,
) -> Option<Finding> {
    let first = DateSpan::parse(&preferred.date);
    let second = DateSpan::parse(&alternate.date);
    if !first.after(second) && !second.after(first) {
        return None;
    }

    let describe = |record: &LifeEvent| {
        if record.place.is_empty() {
            record.date.clone()
        } else {
            format!("{} · {}", record.date, record.place)
        }
    };
    let mut finding = Finding::new(
        person,
        None,
        FindingKind::ConflictingVitalDates,
        format!(
            "Conflicting {} dates",
            preferred.kind.label().to_lowercase()
        ),
        format!(
            "Preferred {}  /  Alternate {}",
            describe(preferred),
            describe(alternate),
        ),
    );
    // Review the pair of records independently of which one is currently preferred.
    let mut records = [
        (preferred.date.trim(), preferred.place.trim()),
        (alternate.date.trim(), alternate.place.trim()),
    ];
    records.sort_unstable();
    finding.key.evidence = format!("{}\n{records:?}", preferred.kind.label());
    finding.alternate_vital = Some(index);
    Some(finding)
}

impl Family {
    pub fn pending_vital_conflict(&self, id: PersonId, index: usize) -> Option<ReviewKey> {
        let person = self.get(id)?;
        let alternate = person
            .profile
            .events
            .get(index)
            .filter(|event| !event.primary && event.kind.unique())?;
        let preferred = person.event(EventKey::Primary(alternate.kind))?;
        let key = conflicting_vital_finding(id, &preferred, alternate, index)?.key;
        (!self.review_dismissals.contains(&key)).then_some(key)
    }

    pub fn with_preferred_vital(&self, id: PersonId, index: usize) -> Result<Self, &'static str> {
        let mut person = self
            .get(id)
            .cloned()
            .ok_or("This person is no longer in the tree.")?;
        let pending = self.pending_vital_conflict(id, index);
        person.prefer_vital_record(index)?;
        let (mut family, _) = self.with_person(person, None)?;
        family.review_dismissals.extend(pending);
        Ok(family)
    }
}

fn push_event_checks(
    findings: &mut Vec<Finding>,
    person: &Person,
    birth: DateSpan,
    death: DateSpan,
    (key, event): (EventKey, &LifeEvent),
    other: Option<PersonId>,
) {
    let within_life = matches!(
        event.kind,
        EventKind::Adoption
            | EventKind::AdultChristening
            | EventKind::Census
            | EventKind::FirstCommunion
            | EventKind::Graduation
            | EventKind::Naturalization
            | EventKind::Ordination
            | EventKind::Education
            | EventKind::Employment
            | EventKind::Occupation
            | EventKind::Residence
            | EventKind::Immigration
            | EventKind::Emigration
            | EventKind::Military
            | EventKind::Marriage
            | EventKind::Engagement
            | EventKind::MarriageBanns
            | EventKind::MarriageLicense
            | EventKind::Retirement
    );
    let after_death = matches!(
        event.kind,
        EventKind::Burial | EventKind::Cremation | EventKind::Probate
    );
    if !within_life && !after_death {
        return;
    }
    let date = DateSpan::parse(&event.date);
    for (contradiction, kind, vital, label) in [
        (
            birth.after(date),
            FindingKind::EventBeforeBirth,
            &person.born,
            "before birth",
        ),
        (
            within_life && date.after(death),
            FindingKind::EventAfterDeath,
            &person.died,
            "after death",
        ),
        (
            after_death && death.after(date),
            FindingKind::EventBeforeDeath,
            &person.died,
            "before death",
        ),
    ] {
        if contradiction {
            findings.push(
                Finding::new(
                    person.id,
                    other,
                    kind,
                    format!("{} recorded {label}", event.kind.label()),
                    if event.place.is_empty() {
                        format!("{}: {} · Vital date: {}", event.name(), event.date, vital)
                    } else {
                        format!(
                            "{}: {} in {} · Vital date: {}",
                            event.name(),
                            event.date,
                            event.place,
                            vital
                        )
                    },
                )
                .at_event(key),
            );
        }
    }
}

fn check_marriage_order(
    family: &Family,
    people: &HashMap<PersonId, &Person>,
    findings: &mut Vec<Finding>,
) {
    let mut first_marriages = HashMap::<_, Option<(CalendarPosition, usize)>>::new();
    for (index, record) in family.relationship_events.iter().enumerate() {
        let &[first, second] = record.participants.as_slice() else {
            continue;
        };
        if record.event.kind != EventKind::Marriage {
            continue;
        }
        let bound = DateSpan::parse(&record.event.date)
            .start
            .map(|date| (date, index));
        first_marriages
            .entry([first, second])
            .and_modify(|first| {
                // An undated marriage could precede the end record.
                *first = first.zip(bound).map(|(old, new)| old.min(new));
            })
            .or_insert(bound);
    }

    for (index, record) in family.relationship_events.iter().enumerate() {
        if !matches!(
            record.event.kind,
            EventKind::Divorce | EventKind::DivorceFiling | EventKind::Annulment
        ) {
            continue;
        }
        let &[first, second] = record.participants.as_slice() else {
            continue;
        };
        let Some(Some((start, marriage))) = first_marriages.get(&[first, second]).copied() else {
            continue;
        };
        if DateSpan::parse(&record.event.date)
            .end
            .is_some_and(|end| end < start)
        {
            let marriage_date = &family.relationship_events[marriage].event.date;
            let kind = record.event.kind.label();
            let mut finding = Finding::new(
                first,
                Some(second),
                FindingKind::RelationshipEndBeforeMarriage,
                format!("{kind} recorded before marriage"),
                format!(
                    "Partner {} · {kind} {} · First recorded marriage {marriage_date}",
                    people[&second].name, record.event.date
                ),
            )
            .at_event(EventKey::Relationship(index));
            finding.marriage_record = Some(EventKey::Relationship(marriage));
            findings.push(finding);
        }
    }
}

fn invalid_calendar_finding(
    person: PersonId,
    other: Option<PersonId>,
    key: EventKey,
    event: &LifeEvent,
) -> Option<Finding> {
    impossible_calendar_date(&event.date).then(|| {
        Finding::new(
            person,
            other,
            FindingKind::InvalidCalendarDate,
            "Invalid calendar date",
            format!("{} · {}", event.name(), event.date),
        )
        .at_event(key)
    })
}

pub fn audit(family: &Family) -> Vec<Finding> {
    let people: HashMap<_, _> = family
        .people
        .iter()
        .map(|person| (person.id, person))
        .collect();
    let births: HashMap<_, _> = family
        .people
        .iter()
        .map(|person| (person.id, DateSpan::parse(&person.born)))
        .collect();
    let deaths: HashMap<_, _> = family
        .people
        .iter()
        .map(|person| (person.id, DateSpan::parse(&person.died)))
        .collect();
    let mut shared_evidence = HashSet::new();
    let mut findings = Vec::new();
    check_marriage_order(family, &people, &mut findings);
    for (index, record) in family.relationship_events.iter().enumerate() {
        let key = EventKey::Relationship(index);
        if let Some(&id) = record.participants.first() {
            findings.extend(invalid_calendar_finding(
                id,
                record.participants.get(1).copied(),
                key,
                &record.event,
            ));
        }
        for &id in &record.participants {
            let other = record
                .participants
                .iter()
                .copied()
                .find(|&other| other != id);
            push_event_checks(
                &mut findings,
                people[&id],
                births[&id],
                deaths[&id],
                (key, &record.event),
                other,
            );
            if !record.event.citations.is_empty() {
                shared_evidence.insert(id);
            }
        }
    }
    for person in &family.people {
        let id = person.id;
        let birth = births[&id];
        let death = deaths[&id];
        if birth.after(death) {
            findings.push(
                Finding::new(
                    id,
                    None,
                    FindingKind::BirthAfterDeath,
                    "Birth recorded after death",
                    format!("Born {} · Died {}", person.born, person.died),
                )
                .at_event(EventKey::Primary(EventKind::Death)),
            );
        } else if let Some(years) = death.minimum_years_since(birth)
            && years >= 125
        {
            findings.push(
                Finding::new(
                    id,
                    None,
                    FindingKind::UnusuallyLongLifespan,
                    "Unusually long recorded lifespan",
                    format!(
                        "Born {} · Died {} · At least {years} years",
                        person.born, person.died
                    ),
                )
                .at_event(EventKey::Primary(EventKind::Death)),
            );
        }
        for &parent in &person.parents {
            let other = people[&parent];
            let parent_birth = births[&parent];
            let parent_kind = person.parent_kind(parent);
            if matches!(
                parent_kind,
                ParentKind::Unspecified | ParentKind::BirthFamily | ParentKind::Biological
            ) && parent_birth.after(birth)
            {
                findings.push(Finding::new(
                    id,
                    Some(parent),
                    FindingKind::ParentBornLater,
                    "Parent born after child",
                    format!(
                        "{}: {} · {}: {}",
                        other.name, other.born, person.name, person.born
                    ),
                ));
            }
            if parent_kind == ParentKind::Biological {
                if !parent_birth.after(birth)
                    && birth
                        .maximum_years_since(parent_birth)
                        .is_some_and(|years| years < 10)
                {
                    findings.push(Finding::new(
                        id,
                        Some(parent),
                        FindingKind::BiologicalParentVeryYoung,
                        "Biological parent recorded under age 10",
                        format!(
                            "{} born {} · {} born {}",
                            other.name, other.born, person.name, person.born
                        ),
                    ));
                }
                if let Some(years) = birth.minimum_years_since(deaths[&parent])
                    && years >= 1
                {
                    findings.push(Finding::new(
                        id,
                        Some(parent),
                        FindingKind::BiologicalParentDiedEarlier,
                        "Biological parent died at least a year before birth",
                        format!(
                            "{} died {} · {} born {}",
                            other.name, other.died, person.name, person.born
                        ),
                    ));
                }
            }
        }
        for kind in EventKind::PRIMARY {
            let key = EventKey::Primary(kind);
            if let Some(event) = person.event(key) {
                findings.extend(invalid_calendar_finding(id, None, key, &event));
                push_event_checks(&mut findings, person, birth, death, (key, &event), None);
            }
        }
        for kind in [EventKind::Birth, EventKind::Death, EventKind::Burial] {
            let mut alternates = person
                .profile
                .events
                .iter()
                .enumerate()
                .filter(|(_, event)| !event.primary && event.kind == kind)
                .peekable();
            if alternates.peek().is_some()
                && let Some(preferred) = person.event(EventKey::Primary(kind))
            {
                findings.extend(alternates.filter_map(|(index, alternate)| {
                    conflicting_vital_finding(person.id, &preferred, alternate, index)
                }));
            }
        }
        for (index, event) in person
            .profile
            .events
            .iter()
            .enumerate()
            .filter(|(_, event)| !event.primary)
        {
            let key = EventKey::Additional(index);
            findings.extend(invalid_calendar_finding(id, None, key, event));
            push_event_checks(&mut findings, person, birth, death, (key, event), None);
        }
        if person.born.trim().is_empty() {
            findings.push(Finding::new(
                id,
                None,
                FindingKind::MissingBirthDate,
                "Birth date missing",
                "Add an exact or approximate date when you find a record.",
            ));
        }
        if person.all_citations().next().is_none() && !shared_evidence.contains(&id) {
            findings.push(Finding::new(
                id,
                None,
                FindingKind::NoCitations,
                "No citations attached",
                "Link a source to the profile or to an individual fact.",
            ));
        }
    }
    findings.extend(duplicate_findings(family, &people, &births, &deaths));
    let mut seen = HashSet::new();
    findings.retain(|finding| seen.insert(finding.key.clone()));
    findings.sort_by_cached_key(|finding| {
        (
            finding.category() as usize,
            people[&finding.key.person].name.to_lowercase(),
            finding.key.person,
            finding.title.clone(),
            finding.key.related,
        )
    });
    findings
}

#[derive(Clone, Copy)]
struct ReviewName<'a> {
    person: PersonId,
    text: &'a str,
    display: bool,
}

fn duplicate_findings(
    family: &Family,
    people: &HashMap<PersonId, &Person>,
    births: &HashMap<PersonId, DateSpan>,
    deaths: &HashMap<PersonId, DateSpan>,
) -> impl Iterator<Item = Finding> {
    let mut names = BTreeMap::<(String, u16), Vec<ReviewName<'_>>>::new();
    let mut names_by_parent = BTreeMap::<(String, PersonId), Vec<ReviewName<'_>>>::new();
    for person in &family.people {
        let mut unique = HashSet::new();
        let spellings = std::iter::once((person.name.as_str(), true))
            .chain(person.searchable_names().map(|(name, _)| (name, false)));
        for (text, display) in spellings {
            let key = search_key(text);
            if key.is_empty() || !unique.insert(key.clone()) {
                continue;
            }
            let name = ReviewName {
                person: person.id,
                text,
                display,
            };
            if let Some(year) = births[&person.id].contained_year() {
                names.entry((key.clone(), year)).or_default().push(name);
            }
            for &parent in &person.parents {
                names_by_parent
                    .entry((key.clone(), parent))
                    .or_default()
                    .push(name);
            }
        }
    }

    let partnerships: HashSet<_> = family.partnerships.iter().copied().collect();
    let mut duplicates = BTreeMap::new();
    let mut consider = |mut group: Vec<ReviewName<'_>>,
                        key: &str,
                        reason: String,
                        by_year: bool| {
        group.sort_unstable_by_key(|name| name.person);
        // Adjacent pairs keep a large same-name cluster useful without a quadratic list of suggestions.
        let display = group.iter().copied().filter(|name| name.display);
        let display_pairs = display.clone().zip(display.skip(1));
        let alias_pairs = group.windows(2).filter_map(|pair| {
            (!pair[0].display || !pair[1].display).then_some((pair[0], pair[1]))
        });
        for (left, right) in display_pairs.chain(alias_pairs) {
            let (a, b) = (left.person, right.person);
            let (left_birth, right_birth) = (births[&a], births[&b]);
            let display_match = left.display && right.display;
            let incompatible_births = matches!((left_birth.contained_year(), right_birth.contained_year()),
                (Some(first), Some(second)) if first != second);
            let same_birth_day = left_birth.start.is_some_and(|day| {
                left_birth.end == Some(day)
                    && right_birth.start == Some(day)
                    && right_birth.end == Some(day)
            });
            let loose_alias = !display_match && by_year && !key.contains(' ') && !same_birth_day;
            if (!by_year && incompatible_births)
                || loose_alias
                || partnerships.contains(&[a, b])
                || people[&b].parents.contains(&a)
                || people[&a].parents.contains(&b)
                || births[&a].after(deaths[&b])
                || births[&b].after(deaths[&a])
            {
                continue;
            }
            let priority = (display_match, by_year);
            if duplicates
                .get(&[a, b])
                .is_some_and(|(previous, _)| *previous >= priority)
            {
                continue;
            }
            let detail = if display_match {
                let context = if by_year {
                    ""
                } else {
                    "have the same name and "
                };
                format!(
                    "{} and {} {context}{reason}",
                    people[&a].name, people[&b].name
                )
            } else {
                format!(
                    "{} and {} share the recorded name {} and {reason}",
                    people[&a].name,
                    people[&b].name,
                    if left.display { right.text } else { left.text }
                )
            };
            duplicates.insert(
                [a, b],
                (
                    priority,
                    Finding::new(
                        a,
                        Some(b),
                        FindingKind::PossibleDuplicate,
                        "Possible duplicate",
                        detail,
                    ),
                ),
            );
        }
    };
    for ((key, year), group) in names.into_iter().filter(|(_, group)| group.len() > 1) {
        consider(
            group,
            &key,
            format!("share a recorded birth year of {year}."),
            true,
        );
    }
    for ((key, parent), group) in names_by_parent
        .into_iter()
        .filter(|(_, group)| group.len() > 1)
    {
        consider(
            group,
            &key,
            format!("share a parent, {}.", people[&parent].name),
            false,
        );
    }
    duplicates.into_values().map(|(_, finding)| finding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_review_uses_recorded_names_with_supporting_birth_or_parent_evidence() {
        use crate::names::AlternateName;
        let person = |id, name: &str, born: &str, alias: &str, parents| Person {
            id,
            name: name.into(),
            born: born.into(),
            parents,
            profile: crate::life::ProfileData {
                alternate_names: (!alias.is_empty())
                    .then(|| AlternateName {
                        name: alias.into(),
                        ..Default::default()
                    })
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut family = Family {
            people: vec![
                person(1, "Elise Hart", "1890", "Élise Ward", vec![]),
                person(2, "Elise Ward", "1890", "", vec![]),
                person(3, "Elaine Park", "1890", "Lise", vec![]),
                person(4, "Amelia Hart", "1890", "Lise", vec![]),
                person(5, "Morgan Bain", "", "Sophie Bain", vec![7]),
                person(6, "Sophie Bain", "", "", vec![7]),
                person(7, "Anna Bain", "1850", "", vec![]),
                person(8, "Adrian Ford", "1891", "Adrian Ward", vec![]),
                person(9, "Adrian Ward", "1891", "", vec![]),
                person(10, "June Mills", "1902", "Jane River", vec![7]),
                person(11, "Jane River", "1900", "", vec![7]),
            ],
            partnerships: vec![[8, 9]],
            ..Default::default()
        };
        let findings: Vec<_> = audit(&family)
            .into_iter()
            .filter(|finding| finding.key.kind == FindingKind::PossibleDuplicate)
            .collect();
        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.key.person, finding.key.related))
                .collect::<Vec<_>>(),
            [(1, Some(2)), (5, Some(6))]
        );
        assert!(findings[0].detail.contains("recorded name Élise Ward"));
        assert!(findings[0].detail.contains("birth year of 1890"));
        assert!(findings[1].detail.contains("share a parent, Anna Bain"));
        family.people.extend([
            person(12, "Robin Fox", "1889", "", vec![]),
            person(13, "Robin Vale", "1889", "Robin Fox", vec![]),
            person(14, "Robin Fox", "1889", "", vec![]),
        ]);
        assert!(audit(&family).iter().any(|finding| {
            finding.key.kind == FindingKind::PossibleDuplicate
                && finding.key.person == 12
                && finding.key.related == Some(14)
        }));
    }

    #[test]
    fn review_links_invalid_dates_to_birth_personal_and_shared_records() {
        let mut family = Family::sample();
        family.people[0].born = "31 APR 1928".into();
        family.people[1].profile.events.push(LifeEvent {
            kind: EventKind::Census,
            date: "1960-13-01".into(),
            ..Default::default()
        });
        family.relationship_events.push(RelationshipEvent {
            participants: vec![1, 2],
            event: LifeEvent {
                kind: EventKind::Marriage,
                date: "31 SEP 1952".into(),
                ..Default::default()
            },
        });
        let invalid: Vec<_> = audit(&family)
            .into_iter()
            .filter(|finding| finding.key.kind == FindingKind::InvalidCalendarDate)
            .map(|finding| (finding.key.person, finding.event))
            .collect();
        assert_eq!(invalid.len(), 3);
        assert!(invalid.contains(&(1, Some(EventKey::Primary(EventKind::Birth)))));
        assert!(invalid.contains(&(2, Some(EventKey::Additional(0)))));
        assert!(invalid.contains(&(1, Some(EventKey::Relationship(0)))));
    }

    #[test]
    fn flags_only_end_records_definitely_before_the_first_recorded_marriage() {
        let mut family = Family::sample();
        family.partnerships.extend([[5, 6], [7, 8]]);
        let record = |participants: [PersonId; 2], kind, date: &str| RelationshipEvent {
            participants: participants.into(),
            event: LifeEvent {
                kind,
                date: date.into(),
                ..Default::default()
            },
        };
        use EventKind::{Annulment, Divorce, DivorceFiling, Marriage};
        family.relationship_events = vec![
            record([1, 2], Marriage, "1960"),
            record([1, 2], Marriage, "1951"),
            record([1, 2], Divorce, "BET 1945 AND 1950"),
            record([3, 4], Marriage, "1985"),
            record([3, 4], Marriage, "1980"),
            record([3, 4], Annulment, "1982"),
            record([5, 6], Marriage, "2018"),
            record([5, 6], Marriage, ""),
            record([5, 6], DivorceFiling, "2010"),
            record([7, 8], Marriage, "BET 2014 AND 2016"),
            record([7, 8], Divorce, "2015"),
        ];
        let findings: Vec<_> = audit(&family)
            .into_iter()
            .filter(|finding| finding.key.kind == FindingKind::RelationshipEndBeforeMarriage)
            .collect();
        assert_eq!(findings.len(), 1);
        assert_eq!(
            (findings[0].key.person, findings[0].key.related),
            (1, Some(2))
        );
        assert_eq!(findings[0].event, Some(EventKey::Relationship(2)));
        assert_eq!(findings[0].marriage_record, Some(EventKey::Relationship(1)));
    }
    use crate::{
        life::{LifeEvent, RelationshipEvent},
        model::{Citation, SourceRecord},
        storage,
    };

    #[test]
    fn vital_review_flags_disjoint_dates_and_remembers_the_reviewed_pair() {
        let event = |kind, date: &str| LifeEvent {
            kind,
            date: date.into(),
            ..Default::default()
        };
        let mut person = Person {
            id: 1,
            name: "Alex Example".into(),
            born: "1901".into(),
            died: "1960".into(),
            ..Default::default()
        };
        person.profile.events = vec![
            event(EventKind::Birth, "10 JAN 1901"),
            event(EventKind::Birth, "ABT 1902"),
            event(EventKind::Birth, "BET 1900 AND 1902"),
            event(EventKind::Birth, "1903"),
            event(EventKind::Death, "1959"),
            event(EventKind::Burial, "1960"),
        ];
        person
            .set_event(
                EventKey::Primary(EventKind::Burial),
                Some(event(EventKind::Burial, "1961")),
            )
            .unwrap();
        let family = Family {
            people: vec![person],
            ..Default::default()
        };
        let conflicts = |family: &Family| {
            audit(family)
                .into_iter()
                .filter(|finding| finding.key.kind == FindingKind::ConflictingVitalDates)
                .collect::<Vec<_>>()
        };
        let before = conflicts(&family);
        assert_eq!(
            before
                .iter()
                .filter_map(|finding| finding.alternate_vital)
                .collect::<Vec<_>>(),
            vec![3, 5, 4]
        );
        let birth_key = &before[0].key;

        let mut reviewed = family.with_preferred_vital(1, 3).unwrap();
        assert_eq!(reviewed.people[0].born, "1903");
        assert_eq!(reviewed.review_dismissals, vec![birth_key.clone()]);
        assert!(
            conflicts(&reviewed)
                .iter()
                .any(|finding| finding.key == *birth_key && finding.alternate_vital == Some(3))
        );
        assert!(
            conflicts(&reviewed)
                .iter()
                .any(|finding| finding.alternate_vital == Some(0)
                    && !reviewed.review_dismissals.contains(&finding.key))
        );

        reviewed.people[0].profile.events[3].date = "1900".into();
        assert!(
            !conflicts(&reviewed)
                .iter()
                .any(|finding| finding.key == *birth_key)
        );
    }

    #[test]
    fn checks_contradictions_without_assuming_approximate_dates_or_social_parentage() {
        let person = |id, name: &str, born: &str, died: &str| Person {
            id,
            name: name.into(),
            born: born.into(),
            died: died.into(),
            ..Default::default()
        };
        let mut family = Family {
            people: vec![
                person(1, "Conflicting dates", "18 DEC 1910", "1910-01-03"),
                person(2, "Overlapping dates", "BET 1910 AND 1912", "1911"),
                person(3, "Estimated date", "ABT 1930", "1929"),
                person(4, "Late parent", "1900", ""),
                person(5, "Earlier child", "1880", "1940"),
                person(6, "Adopted adult", "1880", ""),
                person(7, "Documented Partner", "1900", ""),
                person(8, "Linked partner", "1901", ""),
            ],
            relationship_events: vec![RelationshipEvent {
                participants: vec![7, 8],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    date: "1922".into(),
                    citations: vec![Citation {
                        source: 1,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            }],
            sources: vec![SourceRecord {
                id: 1,
                title: "Marriage register".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        family.people[4].parents.push(4);
        family.people[5].parents.push(4);
        family.people[5].set_parent_kind(4, ParentKind::Adoptive);
        for (kind, date) in [
            (EventKind::Census, "1870"),
            (EventKind::Occupation, "1950"),
            (EventKind::Probate, "1945"),
        ] {
            family.people[4].profile.events.push(LifeEvent {
                kind,
                date: date.into(),
                ..Default::default()
            });
        }
        let findings = audit(&family);
        let date_findings: Vec<_> = findings
            .iter()
            .filter(|finding| finding.category() == ReviewCategory::Dates)
            .collect();
        assert_eq!(date_findings.len(), 4);
        assert!(
            date_findings
                .iter()
                .any(|finding| finding.key.kind == FindingKind::BirthAfterDeath
                    && finding.key.person == 1)
        );
        assert!(
            date_findings
                .iter()
                .any(|finding| finding.key.kind == FindingKind::ParentBornLater
                    && finding.key.person == 5
                    && finding.key.related == Some(4))
        );
        assert!(
            date_findings
                .iter()
                .any(|finding| finding.key.kind == FindingKind::EventBeforeBirth
                    && finding.key.person == 5)
        );
        assert!(
            date_findings
                .iter()
                .any(|finding| finding.key.kind == FindingKind::EventAfterDeath
                    && finding.key.person == 5)
        );
        assert!(
            findings
                .iter()
                .all(|finding| finding.key.kind != FindingKind::NoCitations
                    || ![7, 8].contains(&finding.key.person))
        );
    }

    #[test]
    fn chronology_checks_respect_date_ranges_and_distinguish_recorded_parentage() {
        let person = |id, born: &str, died: &str| Person {
            id,
            name: format!("Person {id}"),
            born: born.into(),
            died: died.into(),
            ..Person::default()
        };
        let mut family = Family {
            people: vec![
                person(1, "1800", "1926"),
                person(2, "1800", "1925"),
                person(3, "1910", "1916"),
                person(4, "1917", ""),
                person(5, "1918", ""),
                person(6, "1918", ""),
                person(7, "1920", ""),
                person(8, "ABT 1800", "1935"),
            ],
            ..Family::default()
        };
        for (index, kind) in [
            (3, ParentKind::Biological),
            (4, ParentKind::Biological),
            (5, ParentKind::Adoptive),
            (6, ParentKind::Biological),
        ] {
            family.people[index].parents.push(3);
            family.people[index].set_parent_kind(3, kind);
        }
        let event = |kind, date: &str| LifeEvent {
            kind,
            date: date.into(),
            ..LifeEvent::default()
        };
        family.people[0]
            .set_event(
                EventKey::Primary(EventKind::Burial),
                Some(event(EventKind::Burial, "1925")),
            )
            .unwrap();
        family.people[0].profile.events.extend([
            event(EventKind::Probate, "BET 1922 AND 1925"),
            event(EventKind::Probate, "BET 1925 AND 1927"),
            event(EventKind::Probate, "1950"),
        ]);
        let items = audit(&family);
        let affected = |kind| {
            items
                .iter()
                .filter(|item| item.key.kind == kind)
                .map(|item| item.key.person)
                .collect::<Vec<_>>()
        };
        assert_eq!(affected(FindingKind::UnusuallyLongLifespan), [1]);
        assert_eq!(affected(FindingKind::BiologicalParentVeryYoung), [4, 5]);
        assert_eq!(affected(FindingKind::BiologicalParentDiedEarlier), [5, 7]);
        assert_eq!(affected(FindingKind::EventBeforeDeath), [1, 1]);
        assert!(affected(FindingKind::EventAfterDeath).is_empty());
        let exact_events = items
            .iter()
            .filter(|item| item.key.kind == FindingKind::EventBeforeDeath)
            .map(|item| item.event.unwrap())
            .collect::<Vec<_>>();
        assert!(exact_events.contains(&EventKey::Primary(EventKind::Burial)));
        assert!(exact_events.contains(&EventKey::Additional(1)));
    }

    #[test]
    fn suggests_same_name_relatives_with_missing_dates_but_separates_distinct_lifespans() {
        let family = Family {
            people: [
                (1, "Robin Example", "", "", vec![]),
                (2, "Casey Example", "1900", "", vec![1]),
                (3, "Casey /Example/", "", "", vec![1]),
                (4, "Taylor Example", "1 FEB 1890", "1 MAR 1890", vec![1]),
                (5, "Taylor Example", "8 DEC 1890", "", vec![1]),
            ]
            .into_iter()
            .map(|(id, name, born, died, parents)| Person {
                id,
                name: name.into(),
                born: born.into(),
                died: died.into(),
                parents,
                ..Default::default()
            })
            .collect(),
            ..Default::default()
        };
        let report = audit(&family);
        let matches: Vec<_> = report
            .iter()
            .filter(|finding| finding.category() == ReviewCategory::Duplicates)
            .collect();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].key.person, 2);
        assert_eq!(matches[0].key.related, Some(3));
        assert!(matches[0].detail.contains("Robin Example"));
    }
    #[test]
    fn review_dismissals_survive_a_backup_and_expire_when_evidence_changes() {
        let mut family = Family {
            people: vec![
                Person {
                    id: 1,
                    name: "Alex /Example/".into(),
                    born: "1901".into(),
                    ..Default::default()
                },
                Person {
                    id: 2,
                    name: "alex example".into(),
                    born: "1901-02-01".into(),
                    ..Default::default()
                },
                Person {
                    id: 3,
                    name: "Alex Example".into(),
                    born: "1950".into(),
                    ..Default::default()
                },
                Person {
                    id: 4,
                    name: "Uncertain".into(),
                    born: "2001".into(),
                    died: "1900".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let findings = audit(&family);
        let duplicates: Vec<_> = findings
            .iter()
            .filter(|finding| finding.category() == ReviewCategory::Duplicates)
            .collect();
        assert_eq!(duplicates.len(), 1);
        assert_eq!(duplicates[0].key.related, Some(2));
        let issue = findings
            .iter()
            .find(|f| f.key.kind == FindingKind::BirthAfterDeath)
            .unwrap();
        family.review_dismissals.push(issue.key.clone());
        let directory = tempfile::tempdir().unwrap();
        let data = directory.path().join("Review.json");
        storage::save_json(&family, &data, false).unwrap();
        let mut saved = Family::load(&data).unwrap();
        assert!(saved.review_dismissals.contains(&issue.key));
        assert!(
            audit(&saved)
                .iter()
                .any(|f| saved.review_dismissals.contains(&f.key))
        );
        saved.people[3].died = "1890".into();
        assert!(
            !audit(&saved)
                .iter()
                .any(|f| saved.review_dismissals.contains(&f.key))
        );
    }
}
