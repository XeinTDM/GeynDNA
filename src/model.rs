use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::{io, path::Path};

use crate::{
    life::{EventKey, EventKind, RelationshipEvent},
    photo::{Portrait, sample_portraits},
    relationships::ParentKind,
    review::ReviewKey,
    storage,
};

pub type PersonId = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gender {
    Female,
    Male,
    #[default]
    Unknown,
}

impl Gender {
    pub const ALL: [Self; 3] = [Self::Female, Self::Male, Self::Unknown];

    pub fn label(self) -> &'static str {
        match self {
            Self::Female => "Female",
            Self::Male => "Male",
            Self::Unknown => "Unknown",
        }
    }

    fn is_unknown(&self) -> bool {
        *self == Self::Unknown
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelativeKind {
    Parent,
    Child,
    Partner,
}

#[derive(Clone, Copy, Debug)]
pub struct Relative {
    pub person: PersonId,
    pub kind: RelativeKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: PersonId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Gender::is_unknown")]
    pub gender: Gender,
    pub born: String,
    pub died: String,
    pub place: String,
    pub notes: String,
    pub parents: Vec<PersonId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parent_types: BTreeMap<PersonId, ParentKind>,
    #[serde(default)]
    pub details: PersonDetails,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portrait: Option<Portrait>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citations: Vec<Citation>,
    #[serde(default, skip_serializing_if = "crate::life::ProfileData::is_empty")]
    pub profile: crate::life::ProfileData,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersonDetails {
    pub birth_name: String,
    pub occupation: String,
    pub residence: String,
    pub death_place: String,
    pub burial_place: String,
    pub sources: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceRecord {
    pub id: u64,
    pub title: String,
    pub author: String,
    pub publication: String,
    pub url: String,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<crate::life::GalleryPhoto>,
}

impl SourceRecord {
    pub fn citation_scan(&self, citation: &Citation) -> Option<usize> {
        if citation.scan_id.is_empty() {
            return (!self.documents.is_empty()).then_some(0);
        }
        self.documents
            .iter()
            .position(|scan| scan.scan_id == citation.scan_id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Citation {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) research_ids: Vec<u64>,
    pub source: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub scan_id: String,
    pub scope: CitationScope,
    pub locator: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub record_url: String,
    pub transcription: String,
    pub note: String,
    pub quality: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CitationScope {
    #[default]
    General,
    Name,
    Birth,
    Death,
    Burial,
    Residence,
    Occupation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CitationTarget {
    pub person: PersonId,
    pub fact: CitationFact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CitationFact {
    Profile,
    Event(EventKey),
    AlternateName(usize),
}

impl CitationTarget {
    pub fn person(person: PersonId) -> Self {
        Self {
            person,
            fact: CitationFact::Profile,
        }
    }

    pub fn event(person: PersonId, event: EventKey) -> Self {
        Self {
            person,
            fact: CitationFact::Event(event),
        }
    }

    pub fn alternate_name(person: PersonId, index: usize) -> Self {
        Self {
            person,
            fact: CitationFact::AlternateName(index),
        }
    }

    pub fn fixed_scope(self) -> Option<CitationScope> {
        match self.fact {
            CitationFact::Profile => None,
            CitationFact::AlternateName(_) => Some(CitationScope::Name),
            CitationFact::Event(EventKey::Primary(kind)) => CitationScope::for_primary(kind),
            CitationFact::Event(_) => Some(CitationScope::General),
        }
    }
}
impl CitationScope {
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::Name,
        Self::Birth,
        Self::Death,
        Self::Burial,
        Self::Residence,
        Self::Occupation,
    ];

    pub fn for_primary(kind: EventKind) -> Option<Self> {
        Some(match kind {
            EventKind::Birth => Self::Birth,
            EventKind::Death => Self::Death,
            EventKind::Burial => Self::Burial,
            EventKind::Residence => Self::Residence,
            EventKind::Occupation => Self::Occupation,
            _ => return None,
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Name => "Name",
            Self::Birth => "Birth",
            Self::Death => "Death",
            Self::Burial => "Burial",
            Self::Residence => "Residence",
            Self::Occupation => "Occupation",
        }
    }

    pub fn gedcom_tag(self) -> Option<&'static str> {
        match self {
            Self::General => None,
            Self::Name => Some("NAME"),
            Self::Birth => Some("BIRT"),
            Self::Death => Some("DEAT"),
            Self::Burial => Some("BURI"),
            Self::Residence => Some("RESI"),
            Self::Occupation => Some("OCCU"),
        }
    }
}

impl Person {
    pub fn all_citations(&self) -> impl Iterator<Item = &Citation> {
        self.citations
            .iter()
            .chain(
                self.profile
                    .events
                    .iter()
                    .flat_map(|event| &event.citations),
            )
            .chain(
                self.profile
                    .alternate_names
                    .iter()
                    .flat_map(|name| &name.citations),
            )
    }

    pub fn all_citations_mut(&mut self) -> impl Iterator<Item = &mut Citation> {
        self.citations
            .iter_mut()
            .chain(
                self.profile
                    .events
                    .iter_mut()
                    .flat_map(|event| &mut event.citations),
            )
            .chain(
                self.profile
                    .alternate_names
                    .iter_mut()
                    .flat_map(|name| &mut name.citations),
            )
    }
    pub fn initials(&self) -> String {
        name_initials(&self.name)
    }

    pub fn lifespan(&self) -> String {
        format_lifespan(&self.born, &self.died)
    }
}

pub(crate) fn name_initials(name: &str) -> String {
    name.split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

pub(crate) fn format_lifespan(born: &str, died: &str) -> String {
    match (born.is_empty(), died.is_empty()) {
        (false, false) => format!("{born} – {died}"),
        (false, true) => format!("Born {born}"),
        (true, false) => format!("Died {died}"),
        (true, true) => "Dates unknown".into(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Family {
    pub people: Vec<Person>,
    #[serde(default, skip_serializing_if = "person_id_is_unset")]
    pub(crate) person_id_floor: PersonId,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partnerships: Vec<[PersonId; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationship_events: Vec<RelationshipEvent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_dismissals: Vec<ReviewKey>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub historical_places: BTreeMap<u64, crate::places::HistoricalPlace>,
}

fn person_id_is_unset(value: &PersonId) -> bool {
    *value == 0
}

pub(crate) fn ancestor_ids<'a>(
    person: PersonId,
    mut parents: impl FnMut(PersonId) -> Option<&'a [PersonId]>,
) -> HashSet<PersonId> {
    let mut visited = HashSet::new();
    let mut pending = vec![person];
    while let Some(id) = pending.pop() {
        if visited.insert(id)
            && let Some(parents) = parents(id)
        {
            pending.extend(parents);
        }
    }
    visited
}

impl Family {
    pub fn get(&self, id: PersonId) -> Option<&Person> {
        self.people.iter().find(|person| person.id == id)
    }

    fn largest_live_person_id(&self) -> PersonId {
        self.people
            .iter()
            .map(|person| person.id)
            .max()
            .unwrap_or_default()
    }

    pub(crate) fn person_id_high_watermark(&self) -> PersonId {
        self.largest_live_person_id().max(self.person_id_floor)
    }

    pub(crate) fn reserve_removed_person_ids(&mut self, previous: &Self) {
        let floor = previous.person_id_high_watermark();
        if floor > self.largest_live_person_id() {
            self.person_id_floor = self.person_id_floor.max(floor);
        }
    }

    pub fn all_citations(&self) -> impl Iterator<Item = &Citation> {
        self.people.iter().flat_map(Person::all_citations).chain(
            self.relationship_events
                .iter()
                .flat_map(|record| &record.event.citations),
        )
    }
    pub fn source(&self, id: u64) -> Option<&SourceRecord> {
        self.sources.iter().find(|source| source.id == id)
    }

    pub fn with_citation(
        &self,
        target: CitationTarget,
        index: Option<usize>,
        mut citation: Citation,
        source: Option<SourceRecord>,
    ) -> Result<Self, &'static str> {
        citation.validate_record_url()?;
        let mut candidate = self.clone();
        if let Some(source) = source {
            citation.source = candidate.update_source(source)?;
        }
        let citations = candidate.target_citations_mut(target)?;
        if let Some(scope) = target.fixed_scope() {
            citation.scope = scope;
        } else if matches!(target.fact, CitationFact::Event(_)) {
            return Err("The timeline event is no longer available.");
        }
        if let Some(index) = index {
            let previous = citations
                .get_mut(index)
                .ok_or("The citation no longer exists.")?;
            citation.research_ids = std::mem::take(&mut previous.research_ids);
            *previous = citation;
        } else {
            citations.push(citation);
        }
        candidate.validate()?;
        Ok(candidate)
    }

    pub fn without_citation(
        &self,
        target: CitationTarget,
        index: usize,
    ) -> Result<Self, &'static str> {
        let mut candidate = self.clone();
        let citations = candidate.target_citations_mut(target)?;
        if index >= citations.len() {
            return Err("The citation no longer exists.");
        }
        citations.remove(index);
        Ok(candidate)
    }

    pub(crate) fn target_citations_mut(
        &mut self,
        target: CitationTarget,
    ) -> Result<&mut Vec<Citation>, &'static str> {
        if let CitationFact::Event(EventKey::Relationship(index)) = target.fact {
            return self
                .relationship_events
                .get_mut(index)
                .filter(|record| record.participants.contains(&target.person))
                .map(|record| &mut record.event.citations)
                .ok_or("The relationship event is no longer available.");
        }
        let person = self
            .people
            .iter_mut()
            .find(|person| person.id == target.person)
            .ok_or("The selected person no longer exists.")?;
        match target.fact {
            CitationFact::AlternateName(index) => person
                .profile
                .alternate_names
                .get_mut(index)
                .map(|name| &mut name.citations)
                .ok_or("This name is no longer available."),
            CitationFact::Event(EventKey::Additional(index)) => person
                .profile
                .events
                .get_mut(index)
                .filter(|event| !event.primary)
                .map(|event| &mut event.citations)
                .ok_or("The timeline event is no longer available."),
            _ => Ok(&mut person.citations),
        }
    }
    pub fn children_of(&self, id: PersonId) -> impl Iterator<Item = &Person> {
        self.people
            .iter()
            .filter(move |person| person.parents.contains(&id))
    }

    pub fn can_quick_add_parent(&self, child: PersonId, gender: Gender) -> bool {
        self.get(child).is_some_and(|child| {
            child.parents.len() < 2
                && !child
                    .parents
                    .iter()
                    .filter_map(|&id| self.get(id))
                    .any(|parent| parent.gender == gender)
        })
    }

    pub fn partners_of(&self, id: PersonId) -> impl Iterator<Item = &Person> {
        self.partnerships.iter().filter_map(move |&[left, right]| {
            if left == id {
                self.get(right)
            } else if right == id {
                self.get(left)
            } else {
                None
            }
        })
    }

    pub fn ancestors(&self, id: PersonId) -> HashSet<PersonId> {
        let people: HashMap<_, _> = self
            .people
            .iter()
            .map(|person| (person.id, person))
            .collect();
        Self::walk_ancestors(&people, id)
    }

    pub fn descendants(&self, id: PersonId) -> HashSet<PersonId> {
        let children = self.children_index();
        let mut visited = HashSet::new();
        let mut pending = vec![id];
        while let Some(person) = pending.pop() {
            if visited.insert(person) {
                pending.extend(
                    children
                        .get(&person)
                        .into_iter()
                        .flatten()
                        .map(|child| child.id),
                );
            }
        }
        visited
    }
    fn walk_ancestors(people: &HashMap<PersonId, &Person>, id: PersonId) -> HashSet<PersonId> {
        ancestor_ids(id, |id| {
            people.get(&id).map(|person| person.parents.as_slice())
        })
    }

    pub(crate) fn children_index(&self) -> HashMap<PersonId, Vec<&Person>> {
        let mut children = HashMap::<_, Vec<_>>::new();
        for person in &self.people {
            for &parent in &person.parents {
                children.entry(parent).or_default().push(person);
            }
        }
        children
    }

    pub(crate) fn ancestry_rows<'a>(
        &'a self,
        children: &HashMap<PersonId, Vec<&'a Person>>,
        included: Option<&HashSet<PersonId>>,
    ) -> Vec<Vec<&'a Person>> {
        let is_included = |id: &PersonId| included.is_none_or(|ids| ids.contains(id));
        let mut pending: HashMap<_, _> = self
            .people
            .iter()
            .filter(|person| is_included(&person.id))
            .map(|person| {
                (
                    person.id,
                    person.parents.iter().filter(|id| is_included(id)).count(),
                )
            })
            .collect();
        let mut row: Vec<_> = self
            .people
            .iter()
            .filter(|person| pending.get(&person.id) == Some(&0))
            .collect();
        let mut rows = Vec::new();
        while !row.is_empty() {
            let mut next = Vec::new();
            for parent in &row {
                for &child in children.get(&parent.id).into_iter().flatten() {
                    if let Some(unresolved) = pending.get_mut(&child.id) {
                        *unresolved -= 1;
                        if *unresolved == 0 {
                            next.push(child);
                        }
                    }
                }
            }
            rows.push(row);
            row = next;
        }
        rows
    }

    pub fn generations(&self) -> Vec<Vec<&Person>> {
        let people: HashMap<_, _> = self
            .people
            .iter()
            .map(|person| (person.id, person))
            .collect();
        let children = self.children_index();
        let rows = self.ancestry_rows(&children, None);
        let original: HashMap<_, _> = rows
            .iter()
            .enumerate()
            .flat_map(|(depth, row)| row.iter().map(move |person| (person.id, depth)))
            .collect();
        let mut partners = HashMap::<_, Vec<_>>::new();
        for &[a, b] in &self.partnerships {
            partners.entry(a).or_default().push(b);
            partners.entry(b).or_default().push(a);
        }
        let mut depths = HashMap::with_capacity(self.people.len());
        let mut generations: Vec<Vec<&Person>> = Vec::new();
        for person in rows.into_iter().flatten() {
            let depth = if person.parents.is_empty() {
                // Place an unlinked parent beside a co-parent when their own ancestry is unknown.
                children
                    .get(&person.id)
                    .into_iter()
                    .flatten()
                    .flat_map(|child| &child.parents)
                    .chain(partners.get(&person.id).into_iter().flatten())
                    .filter_map(|&id| {
                        let depth = *original.get(&id)?;
                        (depth > 0 && !Self::walk_ancestors(&people, id).contains(&person.id))
                            .then_some(depth)
                    })
                    .min()
                    .unwrap_or(0)
            } else {
                person
                    .parents
                    .iter()
                    .map(|id| depths[id] + 1)
                    .max()
                    .unwrap_or(0)
            };
            depths.insert(person.id, depth);
            if generations.len() <= depth {
                generations.resize_with(depth + 1, Vec::new);
            }
            generations[depth].push(person);
        }
        let mut columns = HashMap::with_capacity(self.people.len());
        for row in &mut generations {
            row.sort_by_key(|person| person.id);
            let mut placed = HashSet::new();
            let mut households = Vec::with_capacity(row.len());
            let in_row: HashSet<_> = row.iter().map(|person| person.id).collect();
            for &person in row.iter() {
                if !placed.insert(person.id) {
                    continue;
                }
                let mut household = vec![person];
                household.extend(
                    partners
                        .get(&person.id)
                        .into_iter()
                        .flatten()
                        .filter(|&id| in_row.contains(id) && placed.insert(*id))
                        .map(|id| people[id]),
                );
                households.push(household);
            }
            households.sort_by_cached_key(|household| {
                let mut parents: Vec<_> = household
                    .iter()
                    .flat_map(|person| person.parents.iter())
                    .filter_map(|id| columns.get(id).copied())
                    .collect();
                parents.sort_unstable();
                parents.dedup();
                let center = parents.iter().sum::<i64>() / parents.len().max(1) as i64;
                (parents.is_empty(), center, household[0].id)
            });
            *row = households.into_iter().flatten().collect();
            for (index, person) in row.iter().enumerate() {
                // Every row is centered on the canvas. Use a shared coordinate across widths.
                columns.insert(person.id, (2 * index as i64 - row.len() as i64) * 1024);
            }
        }
        generations
    }
    pub fn generation_indices(&self) -> Vec<Vec<usize>> {
        let indices: HashMap<_, _> = self
            .people
            .iter()
            .enumerate()
            .map(|(index, person)| (person.id, index))
            .collect();
        self.generations()
            .into_iter()
            .map(|row| row.into_iter().map(|person| indices[&person.id]).collect())
            .collect()
    }

    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        self.validate_historical_places()?;
        let ids: HashSet<_> = self.people.iter().map(|person| person.id).collect();
        if ids.len() != self.people.len() || ids.contains(&0) {
            return Err("Person IDs must be unique and nonzero.");
        }
        for person in &self.people {
            if person.name.trim().is_empty() {
                return Err("Enter a name to save this person.");
            }
            person.validate_research()?;
            if person.profile.alternate_names.iter().any(|name| {
                name.name.trim().is_empty()
                    || name
                        .citations
                        .iter()
                        .any(|citation| citation.scope != CitationScope::Name)
            }) {
                return Err("An alternate name or its evidence is invalid.");
            }
            let mut unique = HashSet::new();
            if person
                .parents
                .iter()
                .any(|id| !ids.contains(id) || *id == person.id || !unique.insert(*id))
            {
                return Err("Each parent link must point to a different person in this tree.");
            }
            if person.parent_types.keys().any(|id| !unique.contains(id)) {
                return Err("A parent type refers to a person outside the parent links.");
            }
        }
        if self
            .people
            .iter()
            .flat_map(|person| &person.profile.events)
            .any(|event| {
                event
                    .citations
                    .iter()
                    .any(|citation| event.primary || citation.scope != CitationScope::General)
            })
        {
            return Err("A citation has an invalid timeline event association.");
        }
        if self.relationship_events.iter().any(|record| {
            record.participants.is_empty()
                || (record.event.kind != EventKind::Census && record.participants.len() > 2)
                || record
                    .participants
                    .windows(2)
                    .any(|pair| pair[0] >= pair[1])
                || record
                    .participants
                    .iter()
                    .any(|person| !ids.contains(person))
                || (record.event.kind != EventKind::Census
                    && record.event.kind.relationship_tag().is_none())
                || record.event.primary
                || record
                    .event
                    .citations
                    .iter()
                    .any(|citation| citation.scope != CitationScope::General)
        }) {
            return Err("A relationship event has an invalid type, participant, or citation.");
        }
        let mut source_ids = HashSet::new();
        if self.sources.iter().any(|source| {
            source.id == 0 || !source_ids.insert(source.id) || source.title.trim().is_empty()
        }) {
            return Err("Each source needs a title and a unique ID.");
        }
        if self.all_citations().any(|citation| {
            !source_ids.contains(&citation.source)
                || citation.quality.is_some_and(|quality| quality > 3)
        }) {
            return Err("A citation references an invalid source or confidence level.");
        }
        let mut pairs = HashSet::new();
        for &[left, right] in &self.partnerships {
            if left >= right
                || !ids.contains(&left)
                || !ids.contains(&right)
                || !pairs.insert([left, right])
            {
                return Err("Each partnership must link two different people once.");
            }
        }
        if self
            .ancestry_rows(&self.children_index(), None)
            .iter()
            .map(Vec::len)
            .sum::<usize>()
            != self.people.len()
        {
            return Err("A person cannot be their own ancestor.");
        }
        Ok(())
    }

    pub fn with_person(
        &self,
        mut person: Person,
        relationship: Option<Relative>,
    ) -> Result<(Self, PersonId), &'static str> {
        if let Some(relationship) = relationship
            && (person.id != 0 || self.get(relationship.person).is_none())
        {
            return Err("Choose an existing person to link to a new relative.");
        }
        let mut family = self.clone();
        if person.id == 0 {
            person.id = self
                .person_id_high_watermark()
                .checked_add(1)
                .ok_or("The tree has run out of person IDs.")?;
        }
        let id = person.id;
        if let Some(Relative {
            person: anchor,
            kind,
        }) = relationship
        {
            match kind {
                RelativeKind::Parent => {
                    let child = family
                        .people
                        .iter_mut()
                        .find(|person| person.id == anchor)
                        .ok_or("The child is missing from this tree.")?;
                    child.parents.push(id);
                }
                RelativeKind::Child => {
                    if !person.parents.contains(&anchor) {
                        person.parents.insert(0, anchor);
                    }
                }
                RelativeKind::Partner => {
                    family.partnerships.push([anchor, id]);
                }
            }
        }
        match family.people.iter_mut().find(|person| person.id == id) {
            Some(original) => *original = person,
            None => family.people.push(person),
        }
        family.validate()?;
        Ok((family, id))
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let family: Self = storage::read_or_default(path)?;
        family
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Ok(family)
    }

    pub fn sample() -> Self {
        let records = [
            (
                "Arthur Whitaker",
                "1928",
                "2006",
                "York, England",
                "A cabinetmaker who kept a small orchard outside York.",
                vec![],
            ),
            (
                "Evelyn Whitaker",
                "1931",
                "2014",
                "York, England",
                "Her handwritten recipe book is still passed around the family.",
                vec![],
            ),
            (
                "Daniel Whitaker",
                "1958",
                "",
                "York, England",
                "Grew up in York before settling in Oxford.",
                vec![1, 2],
            ),
            (
                "Marianne Ellis",
                "1961",
                "",
                "Oxford, England",
                "An art teacher with a lifelong interest in printmaking.",
                vec![],
            ),
            (
                "Claire Whitaker",
                "1964",
                "",
                "York, England",
                "Moved to Bristol after finishing school.",
                vec![1, 2],
            ),
            (
                "Amelia Whitaker",
                "1987",
                "",
                "Oxford, England",
                "Amelia grew up in Oxford and moved to London to study architecture.",
                vec![3, 4],
            ),
            (
                "Noah Whitaker",
                "1990",
                "",
                "Oxford, England",
                "Collects the family's old photographs.",
                vec![3, 4],
            ),
            (
                "Sophie Reed",
                "1993",
                "",
                "Bristol, England",
                "Born and raised in Bristol.",
                vec![5],
            ),
        ];
        let details = [
            (
                "",
                "Cabinetmaker",
                "York, England",
                "York, England",
                "York, England",
            ),
            (
                "Evelyn Hart",
                "Library assistant",
                "York, England",
                "York, England",
                "York, England",
            ),
            ("", "Civil engineer", "Oxford, England", "", ""),
            ("", "Art teacher", "Oxford, England", "", ""),
            ("", "Landscape designer", "Bristol, England", "", ""),
            ("", "Architect", "London, England", "", ""),
            ("", "Photographer", "Oxford, England", "", ""),
            ("", "Museum conservator", "Bristol, England", "", ""),
        ];
        let portraits = sample_portraits();
        Self {
            person_id_floor: 0,
            partnerships: vec![[1, 2], [3, 4]],
            relationship_events: Vec::new(),
            review_dismissals: Vec::new(),
            historical_places: Default::default(),
            sources: vec![SourceRecord {
                id: 1,
                title: "Whitaker family archive".into(),
                publication: "Fictional sample collection".into(),
                ..SourceRecord::default()
            }],
            people: records
                .into_iter()
                .enumerate()
                .map(
                    |(index, (name, born, died, place, notes, parents))| Person {
                        id: index as PersonId + 1,
                        name: name.into(),
                        gender: if matches!(index, 0 | 2 | 6) {
                            Gender::Male
                        } else {
                            Gender::Female
                        },
                        born: born.into(),
                        died: died.into(),
                        place: place.into(),
                        notes: notes.into(),
                        parents,
                        parent_types: Default::default(),
                        details: PersonDetails {
                            birth_name: details[index].0.into(),
                            occupation: details[index].1.into(),
                            residence: details[index].2.into(),
                            death_place: details[index].3.into(),
                            burial_place: details[index].4.into(),
                            sources: "Whitaker family archive (fictional sample).".into(),
                        },
                        portrait: portraits[index].clone(),
                        profile: Default::default(),
                        citations: if index == 0 || index == 5 {
                            vec![Citation {
                                source: 1,
                                scope: CitationScope::Birth,
                                locator: format!("Family register, entry {}", index + 1),
                                ..Citation::default()
                            }]
                        } else {
                            Vec::new()
                        },
                    },
                )
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_out_deep_trees_and_rejects_a_cycle() {
        let mut family = Family {
            person_id_floor: 0,
            people: (1..=12_000)
                .map(|id| Person {
                    id,
                    name: format!("Person {id}"),
                    parents: if id > 1 { vec![id - 1] } else { Vec::new() },
                    ..Person::default()
                })
                .collect(),
            partnerships: Vec::new(),
            relationship_events: Vec::new(),
            review_dismissals: Vec::new(),
            historical_places: Default::default(),
            sources: Vec::new(),
        };
        let rows = family.generation_indices();
        assert_eq!(rows.len(), 12_000);
        assert_eq!(rows[11_999], [11_999]);
        assert_eq!(family.ancestors(12_000).len(), 12_000);
        family.people[0].parents = vec![12_000];
        assert!(family.validate().is_err());
    }

    #[test]
    fn places_children_after_both_parents() {
        let family = Family::sample();
        let rows: Vec<_> = family
            .generations()
            .into_iter()
            .map(|row| row.into_iter().map(|p| p.id).collect::<Vec<_>>())
            .collect();
        assert_eq!(rows, [vec![1, 2], vec![3, 4, 5], vec![6, 7, 8]]);
        assert_eq!(family.ancestors(6), HashSet::from([1, 2, 3, 4, 6]));
    }

    #[test]
    fn generation_layout_follows_parent_positions_when_ids_interleave_siblings() {
        let family = Family {
            people: [
                (1, vec![]),
                (2, vec![]),
                (3, vec![]),
                (4, vec![2]),
                (5, vec![1, 3]),
                (6, vec![2]),
                (7, vec![1, 3]),
                (8, vec![]),
            ]
            .into_iter()
            .map(|(id, parents)| Person {
                id,
                name: format!("Person {id}"),
                parents,
                ..Person::default()
            })
            .collect(),
            partnerships: vec![[1, 3], [5, 8]],
            ..Family::default()
        };
        let ordering = |family: &Family| {
            family
                .generations()
                .into_iter()
                .map(|row| row.into_iter().map(|person| person.id).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        assert_eq!(ordering(&family), [vec![1, 3, 2], vec![5, 8, 7, 4, 6]]);
        let mut reordered = family.clone();
        reordered.people.reverse();
        assert_eq!(ordering(&family), ordering(&reordered));
    }

    #[test]
    fn rejects_cycles_and_duplicate_parents() {
        let family = Family::sample();
        let mut person = family.get(1).unwrap().clone();
        person.parents = vec![6];
        assert!(family.with_person(person.clone(), None).is_err());
        person.parents = vec![2, 2];
        assert!(family.with_person(person, None).is_err());
    }

    #[test]
    fn quick_add_parent_offers_only_missing_roles_with_an_open_slot() {
        let family = Family::sample();
        assert!(family.can_quick_add_parent(2, Gender::Female));
        assert!(family.can_quick_add_parent(2, Gender::Male));
        assert!(!family.can_quick_add_parent(8, Gender::Female));
        assert!(family.can_quick_add_parent(8, Gender::Male));
        assert!(!family.can_quick_add_parent(3, Gender::Female));
        assert!(!family.can_quick_add_parent(3, Gender::Male));
    }

    #[test]
    fn adds_relatives_and_preserves_a_full_parent_set() {
        let start = Family::sample();
        let create = || Person {
            name: "New relative".into(),
            ..Person::default()
        };
        let add = |family: &Family, anchor, kind| {
            family.with_person(
                create(),
                Some(Relative {
                    person: anchor,
                    kind,
                }),
            )
        };
        let (family, parent) = add(&start, 8, RelativeKind::Parent).unwrap();
        assert_eq!(family.get(8).unwrap().parents, [5, parent]);
        let (family, third_parent) = add(&family, 8, RelativeKind::Parent).unwrap();
        assert_eq!(family.get(8).unwrap().parents, [5, parent, third_parent]);
        let (family, child) = add(&family, 6, RelativeKind::Child).unwrap();
        assert_eq!(family.get(child).unwrap().parents, [6]);
        let (family, partner) = add(&family, 6, RelativeKind::Partner).unwrap();
        assert_eq!(family.partners_of(6).next().unwrap().id, partner);
        assert_eq!(family.partners_of(partner).next().unwrap().id, 6);
        assert_eq!(family.children_of(6).count(), 1);
        assert!(
            family
                .generations()
                .iter()
                .any(|row| row.iter().any(|p| p.id == 6) && row.iter().any(|p| p.id == partner))
        );
        assert_eq!(start.people.len(), 8);
    }

    #[test]
    fn loads_trees_saved_before_portraits_and_extended_details() {
        let saved = r#"{"people":[{"id":1,"name":"Earlier Example","born":"1987","died":"","place":"","notes":"","parents":[]}]}"#;
        let family: Family = serde_json::from_str(saved).unwrap();
        let person = family.get(1).unwrap();
        assert_eq!(person.details, PersonDetails::default());
        assert!(person.portrait.is_none());
        assert!(family.partnerships.is_empty());
    }
    #[test]
    fn reuses_sources_and_keeps_citations_when_a_profile_is_edited() {
        let start = Family::sample();
        let citation = Citation {
            source: 1,
            scope: CitationScope::Occupation,
            locator: "Page 7".into(),
            ..Citation::default()
        };
        let with_cite = start
            .with_citation(CitationTarget::person(3), None, citation.clone(), None)
            .unwrap();
        let mut source = with_cite.source(1).unwrap().clone();
        source.title = "Renamed collection".into();
        let edited = with_cite
            .with_citation(
                CitationTarget::person(3),
                Some(0),
                citation.clone(),
                Some(source),
            )
            .unwrap();
        assert_eq!(
            edited
                .source(edited.get(1).unwrap().citations[0].source)
                .unwrap()
                .title,
            "Renamed collection"
        );
        assert_eq!(edited.get(3).unwrap().citations[0], citation);
        let mut person = edited.get(3).unwrap().clone();
        person.name = "Updated name".into();
        let (updated, _) = edited.with_person(person, None).unwrap();
        let removed = updated
            .without_citation(CitationTarget::person(3), 0)
            .unwrap();
        assert!(removed.get(3).unwrap().citations.is_empty());
        assert_eq!(removed.source(1).unwrap().title, "Renamed collection");
        assert_eq!(start.source(1).unwrap().title, "Whitaker family archive");
        assert!(
            start
                .with_citation(
                    CitationTarget::person(3),
                    None,
                    Citation {
                        source: 99,
                        ..Citation::default()
                    },
                    None
                )
                .is_err()
        );
    }

    #[test]
    fn event_edit_and_removal_keep_evidence_and_other_events_intact() {
        use crate::life::LifeEvent;

        let mut family = Family::sample();
        let event_key = EventKey::Additional(0);
        let other_key = EventKey::Additional(1);
        let person = &mut family.people[0];
        let id = person.id;
        for (key, date) in [(event_key, "1910"), (other_key, "1920")] {
            person
                .set_event(
                    key,
                    Some(LifeEvent {
                        kind: EventKind::Census,
                        date: date.into(),
                        ..Default::default()
                    }),
                )
                .unwrap();
        }
        let target = CitationTarget::event(id, event_key);
        let citation = Citation {
            source: 1,
            locator: "Page 7".into(),
            ..Default::default()
        };
        let family = family
            .with_citation(target, None, citation.clone(), None)
            .unwrap();
        let mut person = family.get(id).unwrap().clone();
        person
            .set_event(
                event_key,
                Some(LifeEvent {
                    kind: EventKind::Census,
                    date: "11 APR 1910".into(),
                    ..Default::default()
                }),
            )
            .unwrap();
        assert_eq!(
            person.event(event_key).unwrap().citations,
            vec![citation.clone()]
        );
        assert!(person.event(other_key).unwrap().citations.is_empty());

        let without_citation = family.without_citation(target, 0).unwrap();
        assert!(
            without_citation
                .get(id)
                .unwrap()
                .event(event_key)
                .unwrap()
                .citations
                .is_empty()
        );
        assert_eq!(without_citation.sources, family.sources);

        person.set_event(event_key, None).unwrap();
        assert_eq!(person.event(event_key).unwrap().date, "1920");
        assert_eq!(person.citations.last(), Some(&citation));

        let key = EventKey::Primary(EventKind::Birth);
        let family = family
            .with_citation(CitationTarget::event(id, key), None, citation, None)
            .unwrap();
        let mut person = family.get(id).unwrap().clone();
        assert_eq!(person.citations.last().unwrap().scope, CitationScope::Birth);
        person.set_event(key, None).unwrap();
        assert_eq!(
            person.citations.last().unwrap().scope,
            CitationScope::General
        );
    }
    #[test]
    fn sharing_a_personal_event_moves_its_evidence_to_the_partnership() {
        use crate::life::LifeEvent;

        let mut family = Family::sample();
        let original_key = EventKey::Additional(0);
        let original = LifeEvent {
            kind: EventKind::Marriage,
            date: "1952".into(),
            ..Default::default()
        };
        family.people[0]
            .set_event(original_key, Some(original.clone()))
            .unwrap();
        let cite = Citation {
            source: 1,
            locator: "Page 7".into(),
            ..Default::default()
        };
        let family = family
            .with_citation(
                CitationTarget::event(1, original_key),
                None,
                cite.clone(),
                None,
            )
            .unwrap();
        let shared = family
            .with_relationship_event(1, Some(original_key), Some(2), Some(original))
            .unwrap();
        let shared_key = EventKey::Relationship(0);
        assert!(shared.get(1).unwrap().event(original_key).is_none());
        assert_eq!(
            shared
                .partnerships
                .iter()
                .filter(|&&pair| pair == [1, 2])
                .count(),
            1
        );
        for id in [1, 2] {
            let event = shared
                .profile_event(shared.get(id).unwrap(), shared_key)
                .unwrap();
            assert_eq!(event.citations, vec![cite.clone()]);
        }
        let edited = shared
            .with_relationship_event(
                2,
                Some(shared_key),
                None,
                Some(LifeEvent {
                    kind: EventKind::Marriage,
                    date: "3 APR 1952".into(),
                    ..Default::default()
                }),
            )
            .unwrap();
        assert_eq!(
            edited
                .profile_event(edited.get(1).unwrap(), shared_key)
                .unwrap()
                .date,
            "3 APR 1952"
        );
        assert!(
            edited
                .with_relationship_event(3, Some(shared_key), None, None)
                .is_err()
        );
        assert!(
            edited
                .with_citation(
                    CitationTarget::event(3, shared_key),
                    None,
                    cite.clone(),
                    None
                )
                .is_err()
        );
        let removed = edited
            .with_relationship_event(2, Some(shared_key), None, None)
            .unwrap();
        assert!(removed.relationship_events.is_empty());
        assert_eq!(removed.get(1).unwrap().citations.last(), Some(&cite));
        assert_eq!(removed.get(2).unwrap().citations.last(), Some(&cite));
        assert_eq!(removed.partnerships, edited.partnerships);
    }
    #[test]
    fn round_trips_and_replaces_the_local_tree() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tree.json");
        assert!(Family::load(&path).unwrap().people.is_empty());
        let family = Family::sample();
        assert!(family.people.iter().all(|person| person.portrait.is_some()));
        storage::save_json(&family, &path, true).unwrap();
        let reloaded = Family::load(&path).unwrap();
        assert_eq!(reloaded.people, family.people);
        assert_eq!(reloaded.partnerships, family.partnerships);
        assert_eq!(reloaded.sources, family.sources);
        storage::save_json(&Family::default(), &path, true).unwrap();
        assert!(Family::load(&path).unwrap().people.is_empty());
    }
}
