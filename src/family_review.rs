use std::{
    collections::HashSet,
    fs::File,
    io::{self, BufReader},
    path::Path,
};

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

use crate::{
    life::{EventKey, EventKind, GalleryPhoto, LifeEvent},
    model::{Citation, CitationScope, CitationTarget, Family, PersonId, SourceRecord},
    photo::Portrait,
    storage,
};

#[derive(Serialize, Deserialize)]
#[serde(tag = "format", content = "contents")]
pub enum Transfer {
    #[serde(rename = "geyn-family-review-v1")]
    Copy(ReviewCopy),
    #[serde(rename = "geyn-family-suggestions-v1")]
    Suggestions(Vec<Suggestion>),
}

impl Transfer {
    pub fn read(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|error| error.to_string())?;
        serde_json::from_reader(BufReader::new(file)).map_err(|error| {
            format!("Choose a Geyn family review copy or suggestions file. {error}")
        })
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        storage::write_atomic(path, false, |file| {
            serde_json::to_writer(file, self)?;
            Ok(())
        })
        .map_err(|error| error.to_string())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ReviewCopy {
    pub title: String,
    pub people: Vec<ReviewPerson>,
    pub sources: Vec<ReviewSource>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ReviewPerson {
    pub name: String,
    pub notes: String,
    pub relatives: Vec<(String, String)>,
    pub portrait: Option<Portrait>,
    pub photos: Vec<GalleryPhoto>,
    pub facts: Vec<ReviewFact>,
    pub token: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ReviewSource {
    pub title: String,
    pub scans: Vec<GalleryPhoto>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ReviewFact {
    pub values: Fact,
    pub participants: Vec<String>,
    pub token: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub kind: EventKind,
    pub title: String,
    pub date: String,
    pub place: String,
    pub note: String,
}

impl From<&LifeEvent> for Fact {
    fn from(event: &LifeEvent) -> Self {
        Self {
            kind: event.kind,
            title: event.title.clone(),
            date: event.date.clone(),
            place: event.place.clone(),
            note: event.note.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Target {
    person: PersonId,
    name: String,
    record: Record,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Record {
    Person {
        notes: String,
    },
    Primary(Fact),
    Additional(Fact),
    Shared {
        fact: Fact,
        participants: Vec<PersonId>,
    },
}

impl Record {
    fn fact(&self) -> Option<&Fact> {
        match self {
            Self::Person { .. } => None,
            Self::Primary(fact) | Self::Additional(fact) | Self::Shared { fact, .. } => Some(fact),
        }
    }
}

impl ReviewCopy {
    pub fn prepare(
        title: String,
        original: &Family,
        branch: &Family,
        key: &[u8; 32],
    ) -> Result<Self, String> {
        let people = branch
            .people
            .iter()
            .map(|person| {
                let source = original.get(person.id).ok_or("The branch has changed.")?;
                let relatives = person
                    .parents
                    .iter()
                    .filter_map(|&id| branch.get(id))
                    .map(|parent| ("Parent".to_owned(), parent.name.clone()))
                    .chain(
                        branch
                            .partners_of(person.id)
                            .map(|partner| ("Partner".to_owned(), partner.name.clone())),
                    )
                    .collect();
                let target = |record| Target {
                    person: person.id,
                    name: person.name.clone(),
                    record,
                };
                let facts = original
                    .profile_timeline(source)
                    .into_iter()
                    .map(|(event_key, event)| {
                        let values = Fact::from(&event);
                        let mut participants = Vec::new();
                        let record = match event_key {
                            EventKey::Primary(_) => Record::Primary(values.clone()),
                            EventKey::Additional(_) => Record::Additional(values.clone()),
                            EventKey::Relationship(index) => {
                                let record = &original.relationship_events[index];
                                participants.extend(
                                    record
                                        .participants
                                        .iter()
                                        .filter(|&&id| id != person.id)
                                        .filter_map(|&id| branch.get(id))
                                        .map(|other| other.name.clone()),
                                );
                                Record::Shared {
                                    fact: values.clone(),
                                    participants: record.participants.clone(),
                                }
                            }
                        };
                        Ok(ReviewFact {
                            values,
                            participants,
                            token: seal(key, &target(record))?,
                        })
                    })
                    .collect::<Result<_, String>>()?;
                Ok(ReviewPerson {
                    name: person.name.clone(),
                    notes: person.notes.clone(),
                    relatives,
                    portrait: person.portrait.clone(),
                    photos: person.profile.photos.clone(),
                    facts,
                    token: seal(
                        key,
                        &target(Record::Person {
                            notes: person.notes.clone(),
                        }),
                    )?,
                })
            })
            .collect::<Result<_, String>>()?;
        let sources = branch
            .sources
            .iter()
            .filter(|source| !source.documents.is_empty())
            .map(|source| ReviewSource {
                title: source.title.clone(),
                scans: source.documents.clone(),
            })
            .collect();
        Ok(Self {
            title,
            people,
            sources,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Field {
    Name,
    ProfileNotes,
    Title,
    Date,
    Place,
    FactNote,
}

impl Field {
    pub const PERSON: [Self; 2] = [Self::Name, Self::ProfileNotes];
    pub const FACT: [Self; 4] = [Self::Title, Self::Date, Self::Place, Self::FactNote];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::ProfileNotes => "Profile notes",
            Self::Title => "Title",
            Self::Date => "Date",
            Self::Place => "Place",
            Self::FactNote => "Fact note",
        }
    }

    pub fn fact_value(self, fact: &Fact) -> Option<&str> {
        match self {
            Self::Title => Some(&fact.title),
            Self::Date => Some(&fact.date),
            Self::Place => Some(&fact.place),
            Self::FactNote => Some(&fact.note),
            _ => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Correction {
    pub field: Field,
    pub value: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: [u8; 16],
    pub token: String,
    pub correction: Option<Correction>,
    pub note: String,
    pub scan: Option<GalleryPhoto>,
}

impl Suggestion {
    pub fn new(
        token: String,
        correction: Option<Correction>,
        note: String,
        scan: Option<GalleryPhoto>,
    ) -> Result<Self, String> {
        let suggestion = Self {
            id: random_bytes()?,
            token,
            correction,
            note,
            scan,
        };
        suggestion.validate()?;
        Ok(suggestion)
    }

    fn validate(&self) -> Result<(), &'static str> {
        if self.correction.is_none() && self.note.trim().is_empty() && self.scan.is_none() {
            return Err("Enter a correction or attach evidence.");
        }
        if self
            .correction
            .as_ref()
            .is_some_and(|change| change.field == Field::Name && change.value.trim().is_empty())
        {
            return Err("Enter a name for this person.");
        }
        Ok(())
    }
}

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
    Ok(bytes)
}

fn seal(key: &[u8; 32], target: &Target) -> Result<String, String> {
    let nonce = random_bytes::<12>()?;
    let payload = serde_json::to_vec(target).map_err(|error| error.to_string())?;
    let bytes = Aes256Gcm::new(key.into())
        .encrypt(&Nonce::from(nonce), payload.as_ref())
        .map_err(|_| "Could not identify a shared review target.")?;
    let mut token = nonce.to_vec();
    token.extend(bytes);
    Ok(URL_SAFE_NO_PAD.encode(token))
}

fn open(key: &[u8; 32], token: &str) -> Result<Target, &'static str> {
    let invalid = "A suggestion was not issued for this tree.";
    let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| invalid)?;
    let (nonce, payload) = bytes.split_at_checked(12).ok_or(invalid)?;
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| invalid)?;
    let plaintext = Aes256Gcm::new(key.into())
        .decrypt(&Nonce::from(nonce), payload)
        .map_err(|_| invalid)?;
    serde_json::from_slice(&plaintext).map_err(|_| invalid)
}

#[derive(Serialize, Deserialize)]
pub struct Queue {
    pub key: [u8; 32],
    pub entries: Vec<Suggestion>,
    handled: HashSet<[u8; 16]>,
}

impl Queue {
    // Callers hold the queue's lock for changes to this file.
    pub fn load(path: &Path) -> Result<Self, String> {
        match storage::read_json(path) {
            Ok(queue) => Ok(queue),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let queue = Self {
                    key: random_bytes()?,
                    entries: Vec::new(),
                    handled: HashSet::new(),
                };
                storage::save_local_json(&queue, path, false).map_err(|error| error.to_string())?;
                Ok(queue)
            }
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        storage::save_local_json(self, path, true).map_err(|error| error.to_string())
    }

    pub fn import(&mut self, incoming: Vec<Suggestion>) -> Result<usize, &'static str> {
        for suggestion in &incoming {
            suggestion.validate()?;
            let target = open(&self.key, &suggestion.token)?;
            if let Some(change) = &suggestion.correction {
                target
                    .baseline(change.field)
                    .ok_or("The correction does not match the shared target.")?;
            }
        }
        let mut known = self.handled.clone();
        known.extend(self.entries.iter().map(|entry| entry.id));
        let before = self.entries.len();
        self.entries
            .extend(incoming.into_iter().filter(|entry| known.insert(entry.id)));
        Ok(self.entries.len() - before)
    }

    pub fn finish(&mut self, ids: &HashSet<[u8; 16]>) {
        self.entries.retain(|entry| {
            if ids.contains(&entry.id) {
                self.handled.insert(entry.id);
                false
            } else {
                true
            }
        });
    }

    pub fn compare(
        &self,
        family: &Family,
        suggestion: &Suggestion,
    ) -> Result<Comparison, &'static str> {
        let target = open(&self.key, &suggestion.token)?;
        let person = family.get(target.person);
        let resolved = target.resolve(family);
        let correction = suggestion.correction.as_ref();
        Ok(Comparison {
            person: person.map_or(target.name.clone(), |person| person.name.clone()),
            fact: target.record.fact().map(|fact| {
                let kind = fact.kind.label();
                let title = if fact.title == kind {
                    ""
                } else {
                    fact.title.as_str()
                };
                [kind, title, &fact.date, &fact.place]
                    .into_iter()
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ")
            }),
            baseline: correction
                .and_then(|change| target.baseline(change.field))
                .map(str::to_owned),
            current: correction.and_then(|change| {
                let key = resolved.as_ref().ok()?;
                match key {
                    None => {
                        let person = person?;
                        match change.field {
                            Field::Name => Some(person.name.clone()),
                            Field::ProfileNotes => Some(person.notes.clone()),
                            _ => None,
                        }
                    }
                    Some(key) => family.profile_event(person?, *key).and_then(|event| {
                        change
                            .field
                            .fact_value(&Fact::from(&event))
                            .map(str::to_owned)
                    }),
                }
            }),
            problem: resolved.err(),
        })
    }

    pub fn apply(&self, family: &Family, ids: &HashSet<[u8; 16]>) -> Result<Family, &'static str> {
        let mut targets = Vec::new();
        let mut fields = Vec::new();
        for entry in self.entries.iter().filter(|entry| ids.contains(&entry.id)) {
            let target = open(&self.key, &entry.token)?;
            let key = target.resolve(family)?;
            if let Some(change) = &entry.correction {
                // A shared fact can be selected from several participants' profiles.
                let owner = if matches!(key, Some(EventKey::Relationship(_))) {
                    0
                } else {
                    target.person
                };
                let field = (owner, key, change.field);
                if fields.contains(&field) {
                    return Err("Select only one correction for each field of a person or fact.");
                }
                fields.push(field);
            }
            targets.push((entry, target.person, key));
        }
        if targets.len() != ids.len() {
            return Err(
                "The review queue has changed. Reopen it and select the suggestions again.",
            );
        }

        let mut candidate = family.clone();
        for &(entry, person, key) in &targets {
            add_evidence(&mut candidate, entry, person, key)?;
        }
        // Updating primary facts can move stored event slots. Apply indexed edits first.
        targets.sort_by_key(|(_, _, key)| matches!(key, Some(EventKey::Primary(_))));
        for (entry, person, key) in targets {
            if let Some(change) = &entry.correction {
                apply_correction(&mut candidate, person, key, change)?;
            }
        }
        candidate.validate()?;
        Ok(candidate)
    }
}

pub struct Comparison {
    pub person: String,
    pub fact: Option<String>,
    pub baseline: Option<String>,
    pub current: Option<String>,
    pub problem: Option<&'static str>,
}

impl Target {
    fn baseline(&self, field: Field) -> Option<&str> {
        match &self.record {
            Record::Person { notes } => match field {
                Field::Name => Some(&self.name),
                Field::ProfileNotes => Some(notes),
                _ => None,
            },
            record => field.fact_value(record.fact()?),
        }
    }

    fn resolve(&self, family: &Family) -> Result<Option<EventKey>, &'static str> {
        let person = family
            .get(self.person)
            .ok_or("This person has been removed from the tree.")?;
        let key = match &self.record {
            Record::Person { .. } => return Ok(None),
            Record::Primary(fact) if person.has_primary_event(fact.kind) => {
                EventKey::Primary(fact.kind)
            }
            Record::Primary(_) => return Err("This fact has been removed from the tree."),
            Record::Additional(fact) => unique_match(
                person
                    .profile
                    .events
                    .iter()
                    .enumerate()
                    .filter(|(_, event)| !event.primary && Fact::from(*event) == *fact)
                    .map(|(index, _)| EventKey::Additional(index)),
            )?,
            Record::Shared { fact, participants } => unique_match(
                family
                    .relationship_events_for(person.id)
                    .filter(|(_, record)| {
                        record.participants == *participants && Fact::from(&record.event) == *fact
                    })
                    .map(|(index, _)| EventKey::Relationship(index)),
            )?,
        };
        Ok(Some(key))
    }
}

fn unique_match(mut matches: impl Iterator<Item = EventKey>) -> Result<EventKey, &'static str> {
    let key = matches
        .next()
        .ok_or("This fact has changed or been removed since sharing.")?;
    if matches.next().is_some() {
        return Err("Several facts match the shared value.");
    }
    Ok(key)
}

fn apply_correction(
    family: &mut Family,
    id: PersonId,
    key: Option<EventKey>,
    change: &Correction,
) -> Result<(), &'static str> {
    let person = family
        .people
        .iter_mut()
        .find(|person| person.id == id)
        .ok_or("This person has been removed from the tree.")?;
    match key {
        None => match change.field {
            Field::Name => person.name = change.value.trim().to_owned(),
            Field::ProfileNotes => person.notes.clone_from(&change.value),
            _ => return Err("The correction does not match this person."),
        },
        Some(EventKey::Additional(index)) => {
            change_event(&mut person.profile.events[index], change)?
        }
        Some(EventKey::Relationship(index)) => {
            change_event(&mut family.relationship_events[index].event, change)?
        }
        Some(key @ EventKey::Primary(_)) => {
            let mut event = person
                .event(key)
                .ok_or("This fact is no longer available.")?;
            if change.field.fact_value(&Fact::from(&event)) == Some(change.value.as_str()) {
                return Ok(());
            }
            change_event(&mut event, change)?;
            person.set_event(key, Some(event))?;
        }
    }
    Ok(())
}

fn change_event(event: &mut LifeEvent, change: &Correction) -> Result<(), &'static str> {
    if change.field == Field::Title
        && event.kind == EventKind::Custom
        && change.value.trim().is_empty()
    {
        return Err("Give the custom fact a title.");
    }
    if change.field == Field::Place && event.place != change.value {
        event.historical_place = None;
    }
    let value = match change.field {
        Field::Title => &mut event.title,
        Field::Date => &mut event.date,
        Field::Place => &mut event.place,
        Field::FactNote => &mut event.note,
        _ => return Err("The correction does not match this fact."),
    };
    value.clone_from(&change.value);
    Ok(())
}

fn add_evidence(
    family: &mut Family,
    entry: &Suggestion,
    id: PersonId,
    key: Option<EventKey>,
) -> Result<(), &'static str> {
    if entry.note.trim().is_empty() && entry.scan.is_none() {
        return Ok(());
    }
    let target = key.map_or_else(
        || CitationTarget::person(id),
        |key| CitationTarget::event(id, key),
    );
    let scope = target.fixed_scope().unwrap_or_else(|| {
        if entry
            .correction
            .as_ref()
            .is_some_and(|change| change.field == Field::Name)
        {
            CitationScope::Name
        } else {
            CitationScope::General
        }
    });
    let mut documents: Vec<_> = entry.scan.iter().cloned().collect();
    for document in &mut documents {
        document.scan_id = "scan-1".to_owned();
    }
    let source = SourceRecord {
        title: entry
            .scan
            .as_ref()
            .map(|scan| scan.title.trim())
            .filter(|title| !title.is_empty())
            .unwrap_or("Family review evidence")
            .to_owned(),
        text: entry.note.clone(),
        documents,
        ..Default::default()
    };
    let existing: HashSet<_> = family
        .target_citations_mut(target)?
        .iter()
        .filter(|citation| citation.scope == scope)
        .map(|citation| citation.source)
        .collect();
    if family.sources.iter().any(|stored| {
        existing.contains(&stored.id)
            && stored.title == source.title
            && stored.text == source.text
            && stored.documents == source.documents
    }) {
        return Ok(());
    }
    let scan_id = source
        .documents
        .first()
        .map(|scan| scan.scan_id.clone())
        .unwrap_or_default();
    let source = family.update_source(source)?;
    family.target_citations_mut(target)?.push(Citation {
        source,
        scan_id,
        scope,
        ..Default::default()
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{branch_export::BranchExport, life::RelationshipEvent, model::Person};

    fn fixture() -> Family {
        let photo = Family::sample().people[0].portrait.clone().unwrap();
        Family {
            people: vec![
                Person {
                    id: 1,
                    name: "Shared Person".into(),
                    born: "1900".into(),
                    citations: vec![Citation {
                        source: 1,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                Person {
                    id: 2,
                    name: "Outside Branch".into(),
                    ..Default::default()
                },
            ],
            relationship_events: vec![RelationshipEvent {
                participants: vec![1, 2],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    date: "1921".into(),
                    ..Default::default()
                },
            }],
            sources: vec![SourceRecord {
                id: 1,
                title: "Birth register".into(),
                documents: vec![GalleryPhoto {
                    scan_id: "register-scan".into(),
                    title: "Page 1".into(),
                    image: photo,
                    details: Default::default(),
                }],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn copy(family: &Family, key: &[u8; 32]) -> ReviewCopy {
        let branch = BranchExport::prepare(family, HashSet::from([1]), false).unwrap();
        ReviewCopy::prepare("Review".into(), family, &branch.family, key).unwrap()
    }

    #[test]
    fn files_round_trip_and_save_only_selected_changes_with_evidence() {
        let directory = tempfile::tempdir().unwrap();
        let queue_path = directory.path().join("queue.json");
        let mut queue = Queue::load(&queue_path).unwrap();
        let mut family = fixture();
        let shared = directory.path().join("review.geynreview");
        Transfer::Copy(copy(&family, &queue.key))
            .write(&shared)
            .unwrap();
        let json = std::fs::read_to_string(&shared).unwrap();
        assert!(!json.contains("Outside Branch"));
        let Transfer::Copy(copy) = Transfer::read(&shared).unwrap() else {
            panic!("Expected a review copy")
        };
        assert_eq!(copy.people.len(), 1);
        assert_eq!(copy.sources[0].scans[0].title, "Page 1");
        let person = &copy.people[0];
        let birth = person
            .facts
            .iter()
            .find(|fact| fact.values.kind == EventKind::Birth)
            .unwrap();
        let correction = Suggestion::new(
            birth.token.clone(),
            Some(Correction {
                field: Field::Date,
                value: "1901".into(),
            }),
            "The register gives the correct year.".into(),
            Some(copy.sources[0].scans[0].clone()),
        )
        .unwrap();
        let other = Suggestion::new(
            person.token.clone(),
            Some(Correction {
                field: Field::Name,
                value: "New name".into(),
            }),
            String::new(),
            None,
        )
        .unwrap();
        let ids = HashSet::from([correction.id]);
        let returned = directory.path().join("review.geynsuggestions");
        Transfer::Suggestions(vec![correction, other])
            .write(&returned)
            .unwrap();
        let Transfer::Suggestions(suggestions) = Transfer::read(&returned).unwrap() else {
            panic!("Expected suggestions")
        };
        assert_eq!(queue.import(suggestions.clone()).unwrap(), 2);
        queue.save(&queue_path).unwrap();
        let mut queue = Queue::load(&queue_path).unwrap();
        assert_eq!(queue.import(suggestions.clone()).unwrap(), 0);

        family.people[0].born = "1899".into();
        let compared = queue.compare(&family, &suggestions[0]).unwrap();
        assert_eq!(compared.baseline.as_deref(), Some("1900"));
        assert_eq!(compared.current.as_deref(), Some("1899"));
        let updated = queue.apply(&family, &ids).unwrap();
        assert_eq!(updated.people[0].born, "1901");
        assert_eq!(updated.people[0].name, "Shared Person");
        assert_eq!(family.people[0].born, "1899");
        let citation = updated.people[0].citations.last().unwrap();
        assert_eq!(citation.scope, CitationScope::Birth);
        let source = updated.source(citation.source).unwrap();
        assert_eq!(source.citation_scan(citation), Some(0));
        assert_eq!(source.text, "The register gives the correct year.");
        assert_eq!(queue.apply(&updated, &ids).unwrap(), updated);
        queue.finish(&ids);
        queue.save(&queue_path).unwrap();
        let mut queue = Queue::load(&queue_path).unwrap();
        assert_eq!(queue.import(suggestions).unwrap(), 0);
        assert_eq!(queue.entries.len(), 1);
    }

    #[test]
    fn shared_targets_follow_reordering_and_reject_wrong_tree_or_ambiguous_facts() {
        let directory = tempfile::tempdir().unwrap();
        let mut queue = Queue::load(&directory.path().join("queue.json")).unwrap();
        let mut other_tree = Queue::load(&directory.path().join("other.json")).unwrap();
        let mut family = fixture();
        let copy = copy(&family, &queue.key);
        let marriage = copy.people[0]
            .facts
            .iter()
            .find(|fact| fact.values.kind == EventKind::Marriage)
            .unwrap();
        let correction = Suggestion::new(
            marriage.token.clone(),
            Some(Correction {
                field: Field::Date,
                value: "1922".into(),
            }),
            String::new(),
            None,
        )
        .unwrap();
        let ids = HashSet::from([correction.id]);
        assert!(other_tree.import(vec![correction.clone()]).is_err());
        assert!(other_tree.entries.is_empty());
        queue.import(vec![correction]).unwrap();

        let mut distinct = family.relationship_events[0].clone();
        distinct.event.date = "1920".into();
        family.relationship_events.insert(0, distinct);
        let changed = queue.apply(&family, &ids).unwrap();
        assert_eq!(changed.relationship_events[0].event.date, "1920");
        assert_eq!(changed.relationship_events[1].event.date, "1922");
        assert_eq!(changed.relationship_events[1].participants, [1, 2]);

        family
            .relationship_events
            .push(family.relationship_events[1].clone());
        assert!(queue.apply(&family, &ids).is_err());
        family.relationship_events.pop();
        family.relationship_events[1].event.place = "Changed locally".into();
        assert!(queue.apply(&family, &ids).is_err());
    }
}
