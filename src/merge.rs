use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::{
    life::{DatePoint, EventKey, EventKind, GalleryPhoto, LifeEvent, RelationshipEvent},
    model::{Citation, CitationScope, Family, Person, PersonId},
    names::{AlternateName, NameKind},
    relationships::ParentKind,
    research_evidence::ResearchEvidence,
};

#[derive(Clone, Copy, Default)]
pub struct MergeChoices {
    pub use_other_name: bool,
    pub use_other_portrait: bool,
    pub use_other_birth: bool,
    pub use_other_death: bool,
    pub use_other_burial: bool,
    pub use_other_residence: bool,
    pub use_other_occupation: bool,
}

impl MergeChoices {
    pub fn uses_other(self, kind: EventKind) -> bool {
        match kind {
            EventKind::Birth => self.use_other_birth,
            EventKind::Death => self.use_other_death,
            EventKind::Burial => self.use_other_burial,
            EventKind::Residence => self.use_other_residence,
            EventKind::Occupation => self.use_other_occupation,
            _ => false,
        }
    }

    pub fn select(&mut self, kind: EventKind, other: bool) {
        match kind {
            EventKind::Birth => self.use_other_birth = other,
            EventKind::Death => self.use_other_death = other,
            EventKind::Burial => self.use_other_burial = other,
            EventKind::Residence => self.use_other_residence = other,
            EventKind::Occupation => self.use_other_occupation = other,
            _ => {}
        }
    }
}

#[derive(Default)]
pub struct MergeReport {
    pub alternate_facts: usize,
    pub parent_conflicts: usize,
}

pub struct MergePreview {
    pub family: Family,
    pub report: MergeReport,
}

pub struct ProfileMerge {
    pub keeper: PersonId,
    pub other: PersonId,
    pub choices: MergeChoices,
}

pub fn search_key(value: &str) -> String {
    value
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn related_candidates<'a>(family: &'a Family, person: &Person) -> Vec<&'a Person> {
    let name = search_key(&person.name);
    let names: BTreeSet<_> = std::iter::once(name.clone())
        .chain(person.searchable_names().map(|(name, _)| search_key(name)))
        .filter(|name| !name.is_empty())
        .collect();
    let birth = year(&person.born);
    let mut candidates: Vec<_> = family
        .people
        .iter()
        .filter(|other| other.id != person.id)
        .filter_map(|other| {
            let other_name = search_key(&other.name);
            let same_name = names.contains(&other_name)
                || other
                    .searchable_names()
                    .any(|(name, _)| names.contains(&search_key(name)));
            let shared_parent = other.parents.iter().any(|id| person.parents.contains(id));
            let other_birth = year(&other.born);
            let same_year = birth.is_some() && birth == other_birth;
            if !same_name
                && !(shared_parent
                    && same_year
                    && other_name.split_whitespace().next() == name.split_whitespace().next())
            {
                return None;
            }
            let score = usize::from(same_name) * 3
                + usize::from(same_year) * 2
                + usize::from(shared_parent) * 2;
            Some((other, score))
        })
        .collect();
    candidates.sort_by_cached_key(|(person, score)| {
        (
            std::cmp::Reverse(*score),
            person.name.to_lowercase(),
            person.id,
        )
    });
    candidates.into_iter().map(|(person, _)| person).collect()
}

fn year(value: &str) -> Option<u16> {
    let value = value.trim();
    let date = DatePoint::parse(value)
        .or_else(|| value.strip_prefix("ABT ").and_then(DatePoint::parse))?;
    Some(date.start().0)
}

impl Family {
    pub fn preview_merge(
        &self,
        keeper: PersonId,
        other: PersonId,
        choices: MergeChoices,
    ) -> Result<MergePreview, &'static str> {
        if keeper == other {
            return Err("Choose two different profiles.");
        }
        self.get(keeper)
            .ok_or("The profile to keep is no longer available.")?;
        self.get(other)
            .ok_or("The other profile is no longer available.")?;
        if self.ancestors(keeper).contains(&other) || self.ancestors(other).contains(&keeper) {
            return Err(
                "An ancestor and descendant cannot be merged. Review their family links first.",
            );
        }
        let pair = [keeper.min(other), keeper.max(other)];
        if self.partnerships.contains(&pair)
            || self.relationship_events.iter().any(|record| {
                record.event.kind.relationship_tag().is_some() && record.participants == pair
            })
        {
            return Err(
                "These profiles have a direct partner link. Review that link before merging.",
            );
        }

        self.preview_profile_merges(&[ProfileMerge {
            keeper,
            other,
            choices,
        }])
    }

    pub fn preview_profile_merges(
        &self,
        matches: &[ProfileMerge],
    ) -> Result<MergePreview, &'static str> {
        let people: HashMap<_, _> = self
            .people
            .iter()
            .map(|person| (person.id, person))
            .collect();
        let mut matched = HashSet::new();
        let mut aliases = HashMap::new();
        let mut replacements = HashMap::new();
        let mut report = MergeReport::default();
        for &ProfileMerge {
            keeper,
            other,
            choices,
        } in matches
        {
            if !matched.insert(keeper) || !matched.insert(other) {
                return Err("Each profile can be used in only one match.");
            }
            let primary = people
                .get(&keeper)
                .ok_or("The profile to keep is no longer available.")?;
            let secondary = people
                .get(&other)
                .ok_or("The other profile is no longer available.")?;
            let mut merged = merge_profile(primary, secondary, choices, &mut report)?;
            for &parent in &secondary.parents {
                combine_parent_link(
                    &mut merged,
                    parent,
                    secondary.parent_kind(parent),
                    people.get(&parent).copied(),
                    &mut report,
                );
            }
            aliases.insert(other, keeper);
            replacements.insert(keeper, merged);
        }
        let remap = |id| aliases.get(&id).copied().unwrap_or(id);
        let mut family = Family {
            person_id_floor: self.person_id_floor,
            people: self
                .people
                .iter()
                .filter(|person| !aliases.contains_key(&person.id))
                .map(|person| {
                    replacements
                        .remove(&person.id)
                        .unwrap_or_else(|| person.clone())
                })
                .collect(),
            sources: self.sources.clone(),
            historical_places: self.historical_places.clone(),
            review_dismissals: self.review_dismissals.clone(),
            partnerships: Vec::new(),
            relationship_events: Vec::new(),
        };
        family.review_dismissals.retain(|key| {
            !aliases.contains_key(&key.person)
                && key.related.is_none_or(|id| !aliases.contains_key(&id))
        });
        for person in &mut family.people {
            for task in &mut person.profile.research {
                task.update_evidence(|link| match link {
                    ResearchEvidence::Person(id) => Some(ResearchEvidence::Person(remap(id))),
                    _ => Some(link),
                });
            }
            let mut position = 0;
            while position < person.parents.len() {
                let old = person.parents[position];
                let parent = remap(old);
                if parent == old {
                    position += 1;
                    continue;
                }
                let kind = person.parent_kind(old);
                person.parent_types.remove(&old);
                if person.parents.contains(&parent) {
                    person.parents.remove(position);
                    combine_parent_link(
                        person,
                        parent,
                        kind,
                        people.get(&parent).copied(),
                        &mut report,
                    );
                } else {
                    person.parents[position] = parent;
                    person.set_parent_kind(parent, kind);
                    position += 1;
                }
            }
        }
        family.partnerships = self
            .partnerships
            .iter()
            .map(|pair| {
                let mut ids = pair.map(remap);
                ids.sort_unstable();
                ids
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut groups = BTreeMap::<Vec<PersonId>, Vec<LifeEvent>>::new();
        for record in &self.relationship_events {
            let mut participants: Vec<_> = record.participants.iter().copied().map(remap).collect();
            participants.sort_unstable();
            if record.event.kind == EventKind::Census {
                participants.dedup();
            }
            add_event(
                groups.entry(participants).or_default(),
                record.event.clone(),
            );
        }
        family.relationship_events = groups
            .into_iter()
            .flat_map(|(participants, events)| {
                events.into_iter().map(move |event| RelationshipEvent {
                    participants: participants.clone(),
                    event,
                })
            })
            .collect();
        family.reserve_removed_person_ids(self);
        family.validate()?;
        Ok(MergePreview { family, report })
    }
}

fn merge_profile(
    primary: &Person,
    secondary: &Person,
    choices: MergeChoices,
    report: &mut MergeReport,
) -> Result<Person, &'static str> {
    let mut merged = primary.clone();
    if merged.gender == crate::model::Gender::Unknown {
        merged.gender = secondary.gender;
    }
    merged.citations.clear();
    merged.profile.events.retain(|event| !event.primary);
    for event in secondary
        .profile
        .events
        .iter()
        .filter(|event| !event.primary)
    {
        add_event(&mut merged.profile.events, event.clone());
    }

    for kind in EventKind::PRIMARY {
        let use_other = choices.uses_other(kind);
        let (preferred, incoming) = if use_other {
            (secondary, primary)
        } else {
            (primary, secondary)
        };
        merge_primary_event(&mut merged, preferred, incoming, kind, report)?;
    }
    merged.profile.deceased = primary.profile.deceased || secondary.profile.deceased;

    let (preferred_name, alternate_name) = if choices.use_other_name {
        (secondary, primary)
    } else {
        (primary, secondary)
    };
    merged.name.clone_from(&preferred_name.name);
    let preferred_details = &preferred_name.profile.preferred_name;
    let alternate_details = &alternate_name.profile.preferred_name;
    merged.profile.preferred_name.clone_from(preferred_details);
    if preferred_name.name.trim() != alternate_name.name.trim()
        || (!preferred_details.is_empty()
            && !alternate_details.is_empty()
            && preferred_details != alternate_details)
    {
        merge_name(
            &mut merged.profile.alternate_names,
            alternate_details.as_alternate(
                alternate_name.name.clone(),
                scoped(alternate_name, CitationScope::Name).collect(),
            ),
        );
        report.alternate_facts += 1;
    } else {
        if preferred_details.is_empty() {
            merged.profile.preferred_name.clone_from(alternate_details);
        }
        append_citations(
            &mut merged.citations,
            scoped(alternate_name, CitationScope::Name),
        );
    }
    append_citations(
        &mut merged.citations,
        scoped(preferred_name, CitationScope::Name),
    );
    append_citations(
        &mut merged.citations,
        scoped(primary, CitationScope::General),
    );
    append_citations(
        &mut merged.citations,
        scoped(secondary, CitationScope::General),
    );
    if different(&primary.details.birth_name, &secondary.details.birth_name) {
        merge_name(
            &mut merged.profile.alternate_names,
            AlternateName {
                name: secondary.details.birth_name.clone(),
                kind: NameKind::Birth,
                ..AlternateName::default()
            },
        );
        report.alternate_facts += 1;
    } else {
        fill(
            &mut merged.details.birth_name,
            &secondary.details.birth_name,
        );
    }
    for name in &secondary.profile.alternate_names {
        merge_name(&mut merged.profile.alternate_names, name.clone());
    }
    combine_notes(&mut merged.notes, &secondary.notes);
    combine_notes(&mut merged.details.sources, &secondary.details.sources);
    let mut tag_keys: HashSet<_> = merged
        .profile
        .tags
        .iter()
        .map(|tag| crate::tags::tag_key(tag))
        .collect();
    merged.profile.tags.extend(
        secondary
            .profile
            .tags
            .iter()
            .filter(|tag| tag_keys.insert(crate::tags::tag_key(tag)))
            .cloned(),
    );
    append_unique(
        &mut merged.profile.links,
        secondary.profile.links.iter().cloned(),
    );
    append_unique(
        &mut merged.profile.photos,
        secondary.profile.photos.iter().cloned(),
    );
    merged.merge_research_from(secondary)?;
    append_unique(
        &mut merged.profile.record_leads,
        secondary.profile.record_leads.iter().cloned(),
    );
    let (preferred_portrait, alternate_portrait) = if choices.use_other_portrait {
        (&secondary.portrait, &primary.portrait)
    } else {
        (&primary.portrait, &secondary.portrait)
    };
    merged.portrait = preferred_portrait
        .as_ref()
        .or(alternate_portrait.as_ref())
        .cloned();
    match (preferred_portrait.as_ref(), alternate_portrait.as_ref()) {
        (Some(existing), Some(photo))
            if existing != photo
                && !merged
                    .profile
                    .photos
                    .iter()
                    .any(|item| &item.image == photo) =>
        {
            merged.profile.photos.push(GalleryPhoto {
                scan_id: String::new(),
                title: "Alternate portrait".into(),
                image: photo.clone(),
                details: Default::default(),
            });
        }
        _ => {}
    }
    Ok(merged)
}

pub fn conflicting_primary(primary: &Person, secondary: &Person, kind: EventKind) -> bool {
    let key = EventKey::Primary(kind);
    match (primary.event(key), secondary.event(key)) {
        (Some(a), Some(b)) => events_conflict(&a, &b),
        _ => false,
    }
}

fn merge_primary_event(
    merged: &mut Person,
    preferred: &Person,
    incoming: &Person,
    kind: EventKind,
    report: &mut MergeReport,
) -> Result<(), &'static str> {
    let key = EventKey::Primary(kind);
    let mut first = preferred
        .event(key)
        .ok_or("This fact type is unavailable.")?;
    let mut second = incoming
        .event(key)
        .ok_or("This fact type is unavailable.")?;
    let scope = CitationScope::for_primary(kind).ok_or("This fact type is unavailable.")?;
    if events_conflict(&first, &second) {
        second.primary = false;
        second.citations = scoped(incoming, scope).map(as_general).collect();
        add_event(&mut merged.profile.events, second);
        report.alternate_facts += 1;
    } else {
        fill(&mut first.date, &second.date);
        fill(&mut first.place, &second.place);
        first.historical_place = first.historical_place.or(second.historical_place);
        fill(&mut first.title, &second.title);
        combine_notes(&mut first.note, &second.note);
        append_unique(&mut first.research_ids, second.research_ids);
        append_citations(&mut merged.citations, scoped(incoming, scope));
    }
    append_citations(&mut merged.citations, scoped(preferred, scope));
    merged.set_event(key, Some(first))
}

fn combine_parent_link(
    child: &mut Person,
    parent: PersonId,
    incoming: ParentKind,
    parent_profile: Option<&Person>,
    report: &mut MergeReport,
) {
    if !child.parents.contains(&parent) {
        child.parents.push(parent);
    }
    let kind = child.parent_kind(parent);
    if kind == ParentKind::Unspecified {
        child.set_parent_kind(parent, incoming);
    } else if incoming != ParentKind::Unspecified && kind != incoming {
        let name = parent_profile
            .map(|person| person.name.as_str())
            .unwrap_or("This parent");
        add_event(
            &mut child.profile.events,
            LifeEvent {
                title: "Conflicting parent type".into(),
                note: format!(
                    "{name}: {} on the retained link. The other profile recorded {}.",
                    kind.label(),
                    incoming.label()
                ),
                ..LifeEvent::default()
            },
        );
        report.parent_conflicts += 1;
    }
}

fn scoped(person: &Person, scope: CitationScope) -> impl Iterator<Item = Citation> + '_ {
    person
        .citations
        .iter()
        .filter(move |citation| citation.scope == scope)
        .cloned()
}

fn as_general(mut citation: Citation) -> Citation {
    citation.scope = CitationScope::General;
    citation
}

fn add_event(events: &mut Vec<LifeEvent>, event: LifeEvent) {
    if let Some(existing) = events.iter_mut().find(|existing| {
        existing.kind == event.kind
            && existing.primary == event.primary
            && existing.title == event.title
            && existing.date == event.date
            && existing.place == event.place
            && existing.historical_place == event.historical_place
            && existing.note == event.note
    }) {
        append_unique(&mut existing.research_ids, event.research_ids);
        append_citations(&mut existing.citations, event.citations);
    } else {
        events.push(event);
    }
}

fn merge_name(existing: &mut Vec<AlternateName>, incoming: AlternateName) {
    if let Some(name) = existing.iter_mut().find(|name| {
        name.name == incoming.name
            && name.kind == incoming.kind
            && name.detail == incoming.detail
            && name.note == incoming.note
    }) {
        append_citations(&mut name.citations, incoming.citations);
    } else {
        existing.push(incoming);
    }
}

fn append_citations(existing: &mut Vec<Citation>, incoming: impl IntoIterator<Item = Citation>) {
    for citation in incoming {
        if let Some(record) = existing
            .iter_mut()
            .find(|record| record.same_reference(&citation))
        {
            append_unique(&mut record.research_ids, citation.research_ids);
        } else {
            existing.push(citation);
        }
    }
}

fn append_unique<T: PartialEq>(existing: &mut Vec<T>, incoming: impl IntoIterator<Item = T>) {
    for value in incoming {
        if !existing.contains(&value) {
            existing.push(value);
        }
    }
}

fn combine_notes(first: &mut String, second: &str) {
    if different(first, second) {
        first.push_str("\n\n");
        first.push_str(second);
    } else {
        fill(first, second);
    }
}

fn fill(first: &mut String, second: &str) {
    if first.trim().is_empty() {
        *first = second.to_owned();
    }
}

fn different(first: &str, second: &str) -> bool {
    !first.trim().is_empty() && !second.trim().is_empty() && first.trim() != second.trim()
}

fn events_conflict(first: &LifeEvent, second: &LifeEvent) -> bool {
    (different(&first.date, &second.date)
        && match (
            DatePoint::parse(first.date.trim()),
            DatePoint::parse(second.date.trim()),
        ) {
            (Some(a), Some(b)) => a != b,
            _ => true,
        })
        || different(&first.place, &second.place)
        || matches!((first.historical_place, second.historical_place), (Some(a), Some(b)) if a != b)
        || different(&first.title, &second.title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        life::{RelationshipEvent, WebLink},
        model::SourceRecord,
        photo::Portrait,
    };

    #[test]
    fn merge_can_keep_another_name_portrait_residence_and_occupation() {
        let sample = Family::sample();
        let mut family = Family {
            people: sample.people[..2].to_vec(),
            sources: sample.sources,
            ..Default::default()
        };
        for (person, place, occupation) in [(1, "Leeds", "Tailor"), (2, "York", "Teacher")] {
            let person = family
                .people
                .iter_mut()
                .find(|item| item.id == person)
                .unwrap();
            person.details.residence = place.into();
            person.details.occupation = occupation.into();
            for scope in [
                CitationScope::Name,
                CitationScope::Residence,
                CitationScope::Occupation,
            ] {
                person.citations.push(Citation {
                    source: 1,
                    scope,
                    locator: format!("{} · {place}", scope.label()),
                    ..Default::default()
                });
            }
        }
        let preview = family
            .preview_merge(
                1,
                2,
                MergeChoices {
                    use_other_name: true,
                    use_other_portrait: true,
                    use_other_occupation: true,
                    use_other_residence: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let kept = preview.family.get(1).unwrap();
        assert_eq!(kept.name, family.people[1].name);
        assert_eq!(kept.portrait, family.people[1].portrait);
        assert!(
            kept.profile
                .photos
                .iter()
                .any(|photo| Some(&photo.image) == family.people[0].portrait.as_ref())
        );
        assert_eq!(kept.details.residence, "York");
        assert_eq!(kept.details.occupation, "Teacher");
        let name = kept
            .profile
            .alternate_names
            .iter()
            .find(|name| name.name == family.people[0].name)
            .unwrap();
        assert_eq!(name.citations[0].locator, "Name · Leeds");
        for (scope, kind, value) in [
            (CitationScope::Residence, EventKind::Residence, "Leeds"),
            (CitationScope::Occupation, EventKind::Occupation, "Tailor"),
        ] {
            assert!(
                kept.citations
                    .iter()
                    .any(|cite| cite.scope == scope && cite.locator.ends_with("York"))
            );
            let alternate = kept
                .profile
                .events
                .iter()
                .find(|event| {
                    !event.primary
                        && event.kind == kind
                        && (event.title == value || event.place == value)
                })
                .unwrap();
            assert!(
                alternate
                    .citations
                    .iter()
                    .any(|cite| cite.locator.ends_with("Leeds"))
            );
        }
    }

    #[test]
    fn merging_preserves_conflicting_evidence_and_repoints_family_links() {
        let photo = |value: u8| {
            let pixels = image::RgbImage::from_pixel(120, 120, image::Rgb([value, 20, 100]));
            Portrait::from_image(image::DynamicImage::ImageRgb8(pixels)).unwrap()
        };
        let birth_cite = |source, locator: &str| Citation {
            source,
            scope: CitationScope::Birth,
            locator: locator.into(),
            ..Default::default()
        };
        let rec = |locator: &str| RelationshipEvent {
            participants: vec![if locator == "1" { 2 } else { 3 }, 4],
            event: LifeEvent {
                kind: EventKind::Marriage,
                date: "1925".into(),
                citations: vec![Citation {
                    source: 1,
                    locator: locator.into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        };
        let family = Family {
            person_id_floor: 0,
            historical_places: Default::default(),
            people: vec![
                Person {
                    id: 1,
                    name: "Parent Example".into(),
                    ..Default::default()
                },
                Person {
                    id: 2,
                    name: "Casey Example".into(),
                    born: "1901".into(),
                    place: "York".into(),
                    parents: vec![1],
                    parent_types: BTreeMap::from([(1, ParentKind::Biological)]),
                    portrait: Some(photo(50)),
                    citations: vec![birth_cite(1, "Birth A")],
                    profile: crate::life::ProfileData {
                        tags: vec!["Research lead".into()],
                        research: vec![crate::research::ResearchTask {
                            id: 1,
                            question: "Check the parish register".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Person {
                    id: 3,
                    name: "Casey D Example".into(),
                    born: "1902".into(),
                    place: "Leeds".into(),
                    notes: "Worked in printing.".into(),
                    parents: vec![1],
                    parent_types: BTreeMap::from([(1, ParentKind::Adoptive)]),
                    portrait: Some(photo(150)),
                    citations: vec![birth_cite(2, "Birth B")],
                    profile: crate::life::ProfileData {
                        tags: vec!["research lead".into()],
                        research: vec![crate::research::ResearchTask {
                            id: 1,
                            question: "Check the census".into(),
                            status: crate::research::ResearchStatus::NoResult,
                            notes: "Checked the 1911 schedule.".into(),
                            ..Default::default()
                        }],
                        links: vec![WebLink {
                            title: "Record".into(),
                            url: "https://example.org/register".into(),
                        }],
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Person {
                    id: 4,
                    name: "Partner Example".into(),
                    ..Default::default()
                },
                Person {
                    id: 5,
                    name: "Child Example".into(),
                    parents: vec![2, 3],
                    parent_types: BTreeMap::from([(3, ParentKind::Biological)]),
                    ..Default::default()
                },
            ],
            partnerships: vec![[2, 4], [3, 4]],
            review_dismissals: Vec::new(),
            sources: vec![
                SourceRecord {
                    id: 1,
                    title: "Register A".into(),
                    ..Default::default()
                },
                SourceRecord {
                    id: 2,
                    title: "Register B".into(),
                    ..Default::default()
                },
            ],
            relationship_events: vec![rec("1"), rec("2")],
        };
        let result = family
            .preview_merge(
                2,
                3,
                MergeChoices {
                    use_other_birth: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let merged = result.family.get(2).unwrap();
        assert_eq!(merged.name, "Casey Example");
        assert_eq!((&merged.born[..], &merged.place[..]), ("1902", "Leeds"));
        assert_eq!(merged.citations, [birth_cite(2, "Birth B")]);
        let alternative = merged
            .profile
            .events
            .iter()
            .find(|event| !event.primary && event.kind == EventKind::Birth)
            .unwrap();
        assert_eq!(
            (&alternative.date[..], &alternative.place[..]),
            ("1901", "York")
        );
        assert_eq!(alternative.citations[0].scope, CitationScope::General);
        assert_eq!(alternative.citations[0].locator, "Birth A");
        assert!(
            merged
                .profile
                .alternate_names
                .iter()
                .any(|name| name.name == "Casey D Example")
        );
        assert!(merged.profile.events.iter().any(
            |event| event.title == "Conflicting parent type" && event.note.contains("Adoptive")
        ));
        assert_eq!(result.report.alternate_facts, 2);
        assert_eq!(result.report.parent_conflicts, 1);
        assert_eq!(merged.profile.photos.len(), 1);
        assert_eq!(merged.profile.tags, ["Research lead"]);
        assert_eq!(merged.profile.links[0].title, "Record");
        assert_eq!(merged.profile.research.len(), 2);
        assert_eq!(
            merged.research_task(1).unwrap().question,
            "Check the parish register"
        );
        assert_eq!(
            merged.research_task(2).unwrap().notes,
            "Checked the 1911 schedule."
        );
        assert_eq!(
            merged.research_task(2).unwrap().status,
            crate::research::ResearchStatus::NoResult
        );
        assert_eq!(merged.notes, "Worked in printing.");
        assert_eq!(result.family.partnerships, [[2, 4]]);
        assert_eq!(result.family.get(5).unwrap().parents, [2]);
        assert_eq!(
            result.family.get(5).unwrap().parent_kind(2),
            ParentKind::Biological
        );
        assert!(result.family.get(3).is_none());
        assert_eq!(result.family.relationship_events.len(), 1);
        assert_eq!(result.family.relationship_events[0].participants, [2, 4]);
        assert_eq!(
            result.family.relationship_events[0].event.citations.len(),
            2
        );
        assert_eq!(result.family.sources, family.sources);
        assert!(family.get(3).is_some());

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("Merged.gdz");
        crate::gedzip::write(&result.family, &file).unwrap();
        let imported = crate::gedzip::read(&file).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let revived = imported
            .family
            .people
            .iter()
            .find(|person| person.name == merged.name)
            .unwrap();
        assert_eq!(revived.born, "1902");
        assert!(revived.profile.events.iter().any(|event| {
            event.kind == EventKind::Birth
                && event.date == "1901"
                && event
                    .citations
                    .iter()
                    .any(|citation| citation.locator == "Birth A")
        }));
        assert_eq!(revived.profile.photos.len(), 1);
    }

    #[test]
    fn candidates_require_name_or_family_evidence_and_unsafe_merges_are_rejected() {
        let family = Family {
            people: [
                (1, "Alex Example", vec![]),
                (2, "Alex /Example/", vec![]),
                (3, "Alex Example", vec![1]),
                (4, "Unrelated Person", vec![]),
            ]
            .into_iter()
            .map(|(id, name, parents)| Person {
                id,
                name: name.into(),
                parents,
                ..Default::default()
            })
            .collect(),
            partnerships: vec![[1, 2]],
            ..Default::default()
        };
        let candidates = related_candidates(&family, family.get(1).unwrap());
        assert_eq!(
            candidates
                .iter()
                .map(|person| person.id)
                .collect::<BTreeSet<_>>(),
            [2, 3].into()
        );
        assert!(family.preview_merge(1, 1, MergeChoices::default()).is_err());
        assert!(family.preview_merge(1, 2, MergeChoices::default()).is_err());
        assert!(family.preview_merge(3, 1, MergeChoices::default()).is_err());
        assert!(
            family
                .preview_merge(1, 99, MergeChoices::default())
                .is_err()
        );
        assert!(!conflicting_primary(
            &Person {
                born: "3 APR 1910".into(),
                ..Default::default()
            },
            &Person {
                born: "1910-04-03".into(),
                ..Default::default()
            },
            EventKind::Birth,
        ));
    }
}
