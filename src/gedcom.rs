use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::File,
    io::{Read, Write},
    path::Path,
};

use crate::{
    life::{
        EventKey, EventKind, GalleryPhoto, LifeEvent, PhotoDetails, ProfileData, RelationshipEvent,
        WebLink, impossible_calendar_date, is_web_url,
    },
    model::{
        Citation, CitationScope, Family, Gender, Person, PersonDetails, PersonId, SourceRecord,
    },
    names::{AlternateName, NameDetails, NameKind},
    photo::Portrait,
    relationships::ParentKind,
};

pub(crate) const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const COPARENTS_TAG: &str = "_GEYN_COPARENTS";
const SOURCE_URL_TAG: &str = "_GEYN_URL";
const CITATION_URL_TAG: &str = "_GEYN_RECORD_URL";
const SCAN_ID_TAG: &str = "_GEYN_SCAN_ID";
const PROFILE_TAG: &str = "_GEYN_TAG";
const WEB_LINK_TAG: &str = "_GEYN_LINK";
const GALLERY_TAG: &str = "_GEYN_GALLERY";
const PHOTO_DATE_TAG: &str = "_GEYN_PHOTO_DATE";
const PHOTO_PLACE_TAG: &str = "_GEYN_PHOTO_PLACE";
const CUSTOM_EVENT_TAG: &str = "_GEYN_CUSTOM";
const EVENT_NAME_TAG: &str = "_GEYN_EVENT_NAME";
const ALTERNATE_NAME_TAG: &str = "_GEYN_ALT_NAME";
const NAME_DETAIL_TAG: &str = "_GEYN_NAME_DETAIL";
const PREFERRED_NAME_TAG: &str = "_GEYN_PREFERRED_NAME";
const HOUSEHOLD_CENSUS_TAG: &str = "_GEYN_HOUSEHOLD_CENSUS";
const ORIGINAL_SCAN_TAG: &str = "_GEYN_ORIGINAL_SCAN";
const SCAN_ROTATION_TAG: &str = "_GEYN_SCAN_ROTATION";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum MediaUse {
    Portrait,
    Gallery,
    Scan,
}

#[derive(Debug)]
pub struct Import {
    pub family: Family,
    pub version: String,
    #[cfg(test)]
    pub warnings: BTreeMap<String, usize>,
    pub parent_review: ParentImportReview,
    pub review: ImportReview,
}

#[derive(Debug, Default)]
pub struct ImportReview {
    pub exporter: String,
    pub fields: BTreeMap<String, usize>,
    pub media: BTreeMap<(String, String), usize>,
    pub missing_people: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub struct ParentImportReview {
    pub disproven: BTreeSet<PersonId>,
    pub unresolved_adoption: BTreeSet<PersonId>,
}

#[cfg(test)]
pub fn read(path: &Path) -> Result<Import, String> {
    read_transfer(path, None)
}

pub(crate) fn read_transfer(
    path: &Path,
    job: Option<&crate::transfer::Transfer>,
) -> Result<Import, String> {
    transfer_phase(job, "Reading GEDCOM data…")?;
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("The GEDCOM file exceeds the 32 MB import limit.".into());
    }
    let text = decode(&bytes)?;
    let folder = path.parent().and_then(|path| path.canonicalize().ok());
    parse_transfer(&text, folder.as_deref(), job)
}

pub(crate) fn transfer_phase(
    job: Option<&crate::transfer::Transfer>,
    stage: &'static str,
) -> Result<(), String> {
    if let Some(job) = job {
        job.advance(stage).map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(crate) fn decode(bytes: &[u8]) -> Result<String, String> {
    match bytes {
        [bom @ (0xFF | 0xFE), second, payload @ ..]
            if (*bom, *second) == (0xFF, 0xFE) || (*bom, *second) == (0xFE, 0xFF) =>
        {
            if !payload.len().is_multiple_of(2) {
                return Err("The UTF-16 GEDCOM ends with an incomplete character.".into());
            }
            let units: Vec<_> = payload
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| {
                    if *bom == 0xFF {
                        u16::from_le_bytes(pair)
                    } else {
                        u16::from_be_bytes(pair)
                    }
                })
                .collect();
            String::from_utf16(&units).map_err(|_| "The GEDCOM contains invalid UTF-16.".into())
        }
        _ => std::str::from_utf8(bytes)
            .map(|text| text.trim_start_matches('\u{feff}').to_owned())
            .map_err(|_| {
                "This GEDCOM encoding is unsupported. Export it as UTF-8 and try again.".into()
            }),
    }
}

struct Node<'a> {
    tag: &'a str,
    xref: Option<&'a str>,
    value: &'a str,
    parent: Option<usize>,
    children: Vec<usize>,
    used: Cell<bool>,
}

enum ImportedSource {
    Record(u64),
    Legacy(String),
}

struct Document<'a> {
    nodes: Vec<Node<'a>>,
    roots: Vec<usize>,
    records: HashMap<&'a str, usize>,
}

impl<'a> Document<'a> {
    fn parse(text: &'a str) -> Result<Self, String> {
        let mut document = Self {
            nodes: Vec::new(),
            roots: Vec::new(),
            records: HashMap::new(),
        };
        let mut stack = Vec::<usize>::new();
        for (index, line) in text.split_terminator(['\r', '\n']).enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let invalid = || format!("Invalid GEDCOM structure on line {}.", index + 1);
            let line = line.trim_start();
            let (level, rest) = word(line).ok_or_else(invalid)?;
            let level: usize = level.parse().map_err(|_| invalid())?;
            if level > 64 || level > stack.len() {
                return Err(invalid());
            }
            stack.truncate(level);
            let (first, rest) = word(rest).ok_or_else(invalid)?;
            let (xref, tag, value) = if pointer(first) {
                let (tag, value) = word(rest).ok_or_else(invalid)?;
                (Some(first), tag, value)
            } else {
                (None, first, rest)
            };
            let id = document.nodes.len();
            if let Some(&parent) = stack.last() {
                document.nodes[parent].children.push(id);
            } else {
                document.roots.push(id);
            }
            if let Some(xref) = xref
                && document.records.insert(xref, id).is_some()
            {
                return Err(format!("The GEDCOM contains duplicate record ID {xref}."));
            }
            document.nodes.push(Node {
                tag,
                xref,
                value,
                parent: stack.last().copied(),
                children: Vec::new(),
                used: Cell::new(false),
            });
            stack.push(id);
        }
        Ok(document)
    }

    fn children(&self, parent: usize, tag: &'a str) -> impl Iterator<Item = usize> + '_ {
        self.nodes[parent]
            .children
            .iter()
            .copied()
            .filter(move |&id| self.nodes[id].tag.eq_ignore_ascii_case(tag))
    }

    fn first(&self, parent: usize, tag: &'a str) -> Option<usize> {
        self.children(parent, tag).next()
    }

    fn field_path(&self, mut id: usize) -> String {
        let mut tags = vec![self.nodes[id].tag];
        while let Some(parent) = self.nodes[id].parent {
            id = parent;
            tags.push(self.nodes[id].tag);
        }
        tags.reverse();
        tags.join(" / ")
    }

    fn value(&self, id: usize) -> &'a str {
        self.nodes[id].used.set(true);
        self.nodes[id].value
    }

    fn field(&self, parent: usize, tag: &'a str) -> String {
        self.first(parent, tag)
            .map(|id| self.text(id))
            .unwrap_or_default()
    }

    fn text(&self, root: usize) -> String {
        let mut value = unescape(self.value(root));
        for &id in &self.nodes[root].children {
            match self.nodes[id].tag {
                "CONT" => {
                    value.push('\n');
                    value.push_str(&unescape(self.value(id)));
                }
                "CONC" => value.push_str(&unescape(self.value(id))),
                _ => {}
            }
        }
        value
    }

    fn mark_metadata(&self, root: usize) {
        self.nodes[root].used.set(true);
        for &id in &self.nodes[root].children {
            self.mark_metadata(id);
        }
    }

    fn event(&self, parent: usize, tag: &'a str) -> (String, String) {
        let Some(event) = self.first(parent, tag) else {
            return (String::new(), String::new());
        };
        self.event_value(event)
    }

    fn event_value(&self, event: usize) -> (String, String) {
        self.value(event);
        let date = self
            .first(event, "DATE")
            .map(|date| {
                let value = self.text(date);
                self.first(date, "PHRASE")
                    .map_or(value, |phrase| self.text(phrase))
            })
            .unwrap_or_default();
        (date, self.field(event, "PLAC"))
    }

    fn notes(&self, root: usize) -> String {
        self.nodes[root]
            .children
            .iter()
            .copied()
            .filter(|&id| matches!(self.nodes[id].tag, "NOTE" | "SNOTE"))
            .map(|id| {
                let value = self.nodes[id].value;
                match self.records.get(value).copied() {
                    Some(target) if matches!(self.nodes[target].tag, "NOTE" | "SNOTE") => {
                        self.value(id);
                        self.text(target)
                    }
                    _ if pointer(value) => String::new(),
                    _ => self.text(id),
                }
            })
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn source_catalog(
        &self,
        load: &mut impl FnMut(&str, MediaUse) -> Option<Portrait>,
    ) -> (Vec<SourceRecord>, HashMap<&'a str, ImportedSource>) {
        let mut sources = Vec::new();
        let mut index = HashMap::new();
        for &root in &self.roots {
            let item = &self.nodes[root];
            if item.tag != "SOUR" {
                continue;
            }
            let xref = item.xref;
            self.value(root);
            let title = self.field(root, "TITL");
            let text = self.field(root, "TEXT");
            if title == "Geyn source notes"
                && let Some(xref) =
                    xref.filter(|xref| xref.starts_with("@L") || xref.starts_with("@S"))
            {
                index.insert(xref, ImportedSource::Legacy(text));
                continue;
            }
            let id = sources.len() as u64 + 1;
            if let Some(xref) = xref {
                index.insert(xref, ImportedSource::Record(id));
            }
            sources.push(SourceRecord {
                id,
                title: if title.trim().is_empty() {
                    xref.map_or_else(
                        || format!("Untitled source {id}"),
                        |xref| format!("Source {xref}"),
                    )
                } else {
                    title
                },
                author: self.field(root, "AUTH"),
                publication: self.field(root, "PUBL"),
                url: self.field(root, SOURCE_URL_TAG),
                text,
                documents: self.media(root, true, load).1,
            });
        }
        (sources, index)
    }

    fn citations(
        &self,
        person: usize,
        catalog: &HashMap<&str, ImportedSource>,
    ) -> (Vec<Citation>, String) {
        let mut citations = Vec::new();
        let mut legacy = Vec::new();
        for scope in CitationScope::ALL {
            let parent = match scope.gedcom_tag() {
                Some(tag) => match self.first(person, tag) {
                    Some(event) => event,
                    None => continue,
                },
                None => person,
            };
            let (under_scope, notes) = self.citations_at(parent, catalog, scope);
            citations.extend(under_scope);
            legacy.extend(notes);
        }
        (citations, legacy.join("\n\n"))
    }

    fn citations_at(
        &self,
        parent: usize,
        catalog: &HashMap<&str, ImportedSource>,
        scope: CitationScope,
    ) -> (Vec<Citation>, Vec<String>) {
        let mut citations = Vec::new();
        let mut legacy = Vec::new();
        for id in self.children(parent, "SOUR") {
            let payload = self.nodes[id].value;
            match catalog.get(payload) {
                Some(ImportedSource::Legacy(text)) => {
                    self.value(id);
                    if !text.is_empty() {
                        legacy.push(text.clone());
                    }
                }
                Some(ImportedSource::Record(source)) => {
                    self.value(id);
                    let transcription = self
                        .children(id, "DATA")
                        .flat_map(|data| {
                            self.value(data);
                            self.children(data, "TEXT").map(|text| self.text(text))
                        })
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    let quality = self.first(id, "QUAY").and_then(|code| {
                        let value = self.nodes[code].value.parse::<u8>().ok()?;
                        if value > 3 {
                            return None;
                        }
                        self.value(code);
                        Some(value)
                    });
                    let mut notes = vec![self.notes(id)];
                    notes.extend(
                        self.children(id, "_APID")
                            .map(|record| self.text(record))
                            .filter(|record| !record.trim().is_empty())
                            .map(|record| format!("Ancestry record ID {record}")),
                    );
                    citations.push(Citation {
                        source: *source,
                        scan_id: self.field(id, SCAN_ID_TAG),
                        scope,
                        locator: self.field(id, "PAGE"),
                        record_url: self.field(id, CITATION_URL_TAG),
                        transcription,
                        note: notes
                            .into_iter()
                            .filter(|note| !note.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n\n"),
                        quality,
                        ..Citation::default()
                    });
                }
                None if !pointer(payload) => {
                    let description = self.text(id);
                    if !description.is_empty() {
                        legacy.push(description);
                    }
                }
                None => {}
            }
        }
        (citations, legacy)
    }

    fn name_value(&self, node: usize) -> String {
        let value = clean_name(&self.text(node));
        let fields = ["NPFX", "GIVN", "SPFX", "SURN", "NSFX"].map(|part| self.field(node, part));
        if value.is_empty() {
            fields
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            value
        }
    }

    fn names(
        &self,
        person: usize,
        catalog: &HashMap<&str, ImportedSource>,
    ) -> (String, String, NameDetails, Vec<AlternateName>) {
        let mut preferred = String::new();
        let mut birth_name = String::new();
        let mut preferred_details = NameDetails::default();
        let mut alternatives = Vec::new();
        for (index, node) in self.children(person, "NAME").enumerate() {
            let name = self.name_value(node);
            let (kind, mut detail) = self.first(node, "TYPE").map_or_else(
                || (NameKind::Other, String::new()),
                |kind| NameKind::from_gedcom(self.value(kind), self.field(kind, "PHRASE")),
            );
            if let Some(extra) = self.first(node, NAME_DETAIL_TAG) {
                detail = self.text(extra);
            }
            let structured = self.first(node, ALTERNATE_NAME_TAG).is_some_and(|tag| {
                self.value(tag);
                true
            });
            let display_name = index == 0
                && self.first(node, PREFERRED_NAME_TAG).is_some_and(|tag| {
                    self.value(tag);
                    true
                });
            let note = self.notes(node);
            let (citations, legacy) = if index == 0 {
                preferred.clone_from(&name);
                (Vec::new(), Vec::new())
            } else {
                self.citations_at(node, catalog, CitationScope::Name)
            };
            let note = std::iter::once(note)
                .chain(legacy)
                .filter(|note| !note.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            if !name.is_empty() {
                if display_name {
                    preferred_details = NameDetails { kind, detail, note };
                } else if kind == NameKind::Birth
                    && !structured
                    && birth_name.is_empty()
                    && detail.is_empty()
                    && note.is_empty()
                    && citations.is_empty()
                {
                    birth_name = name;
                } else if index != 0
                    || kind != NameKind::Other
                    || !detail.is_empty()
                    || !note.is_empty()
                {
                    alternatives.push(AlternateName {
                        name,
                        kind,
                        detail,
                        note,
                        citations,
                    });
                }
            }
            for nick in self.children(node, "NICK") {
                let name = self.text(nick).trim().to_owned();
                if !name.is_empty() {
                    alternatives.push(AlternateName {
                        name,
                        kind: NameKind::Nickname,
                        ..AlternateName::default()
                    });
                }
            }
            // MyHeritage and RootsMagic store a married surname under NAME.
            for married in self.children(node, "_MARNM") {
                let surname = clean_name(self.text(married).as_str());
                if surname.is_empty() {
                    continue;
                }
                let raw = self.nodes[node].value;
                let given = raw.split_once('/').map_or_else(
                    || self.field(node, "GIVN"),
                    |(given, _)| given.trim().to_owned(),
                );
                let name = if given.is_empty() {
                    surname
                } else {
                    format!("{given} {surname}")
                };
                if !alternatives
                    .iter()
                    .any(|entry| entry.kind == NameKind::Married && entry.name == name)
                {
                    alternatives.push(AlternateName {
                        name,
                        kind: NameKind::Married,
                        ..AlternateName::default()
                    });
                }
            }
            for translation in self.children(node, "TRAN") {
                let name = self.name_value(translation);
                if !name.is_empty() {
                    let language = self.field(translation, "LANG");
                    alternatives.push(AlternateName {
                        name,
                        kind: NameKind::Variant,
                        detail: if language.is_empty() {
                            "Transliteration or translation".into()
                        } else {
                            format!("Transliteration or translation · {language}")
                        },
                        ..AlternateName::default()
                    });
                }
            }
        }
        (preferred, birth_name, preferred_details, alternatives)
    }
    fn person_profile(
        &self,
        root: usize,
        catalog: &HashMap<&str, ImportedSource>,
        mut shared_census: impl FnMut(u64, LifeEvent),
    ) -> ProfileData {
        let tags = self
            .children(root, PROFILE_TAG)
            .map(|id| self.text(id))
            .collect();
        let links = self
            .children(root, WEB_LINK_TAG)
            .filter_map(|id| {
                let url = self.text(id);
                if !is_web_url(&url) {
                    return None;
                }
                let title = self.field(id, "TITL");
                Some(WebLink {
                    title: if title.is_empty() { url.clone() } else { title },
                    url,
                })
            })
            .collect();

        let mut primary_seen = Vec::new();
        let mut events = Vec::new();
        for &id in &self.nodes[root].children {
            let record = &self.nodes[id];
            let generic = matches!(record.tag, "EVEN" | "FACT");
            let (kind, title) = if generic {
                let name = self.field(id, "TYPE");
                let custom = self.first(id, CUSTOM_EVENT_TAG).is_some_and(|tag| {
                    self.value(tag);
                    true
                });
                let kind = if custom {
                    EventKind::Custom
                } else {
                    EventKind::ALL
                        .into_iter()
                        .find(|kind| kind.label().eq_ignore_ascii_case(&name))
                        .unwrap_or_default()
                };
                (
                    kind,
                    if kind == EventKind::Custom {
                        name
                    } else {
                        self.field(id, EVENT_NAME_TAG)
                    },
                )
            } else {
                let Some(kind) = event_kind_for_tag(record.tag) else {
                    continue;
                };
                let title = if matches!(kind, EventKind::Occupation | EventKind::Education) {
                    self.text(id)
                } else {
                    self.field(id, "TYPE")
                };
                (kind, title)
            };
            let (date, mut place) = self.event_value(id);
            if kind == EventKind::Residence && place.is_empty() {
                let payload = self.text(id);
                if !payload.eq_ignore_ascii_case("Y") {
                    place = payload;
                }
            }
            let mut note = self.notes(id);
            if generic {
                let detail = self.text(id);
                if !detail.is_empty() {
                    if note.is_empty() {
                        note = detail;
                    } else {
                        note = format!(
                            "{detail}

{note}"
                        );
                    }
                }
            }
            let primary =
                !generic && EventKind::PRIMARY.contains(&kind) && !primary_seen.contains(&kind);
            let mut citations = Vec::new();
            if !primary {
                let (records, notes) = self.citations_at(id, catalog, CitationScope::General);
                citations = records;
                if !notes.is_empty() {
                    if !note.is_empty() {
                        note.push_str("\n\n");
                    }
                    note.push_str(&notes.join("\n\n"));
                }
            }
            let mut event = LifeEvent {
                citations,
                kind,
                primary,
                title,
                date,
                place,
                note,
                ..LifeEvent::default()
            };
            if primary {
                primary_seen.push(kind);
                match kind {
                    EventKind::Birth | EventKind::Death => {
                        event.date.clear();
                        event.place.clear();
                    }
                    EventKind::Burial | EventKind::Residence => event.place.clear(),
                    EventKind::Occupation => event.title.clear(),
                    _ => {}
                }
            } else if event.is_empty()
                && record.value != "Y"
                && !(kind == EventKind::Adoption && self.first(id, "FAMC").is_some())
            {
                continue;
            }
            if kind == EventKind::Census
                && let Some(tag) = self.first(id, HOUSEHOLD_CENSUS_TAG)
                && let Ok(group) = self.nodes[tag].value.parse()
            {
                self.value(tag);
                shared_census(group, event);
            } else if !primary || !event.is_empty() {
                events.push(event);
            }
        }
        ProfileData {
            deceased: self
                .first(root, "DEAT")
                .is_some_and(|id| self.nodes[id].value.eq_ignore_ascii_case("Y")),
            tags,
            links,
            events,
            ..ProfileData::default()
        }
    }

    fn relationship_events<'doc>(
        &'doc self,
        root: usize,
        catalog: &'doc HashMap<&str, ImportedSource>,
    ) -> impl Iterator<Item = LifeEvent> + 'doc {
        self.nodes[root]
            .children
            .iter()
            .copied()
            .filter_map(move |id| {
                let tag = self.nodes[id].tag;
                let kind = EventKind::ALL
                    .into_iter()
                    .find(|kind| kind.relationship_tag() == Some(tag))?;
                let (date, place) = self.event_value(id);
                let title = self.field(id, "TYPE");
                let mut note = self.notes(id);
                let (citations, legacy) = self.citations_at(id, catalog, CitationScope::General);
                if !legacy.is_empty() {
                    if !note.is_empty() {
                        note.push_str("\n\n");
                    }
                    note.push_str(&legacy.join("\n\n"));
                }
                Some(LifeEvent {
                    kind,
                    title,
                    date,
                    place,
                    note,
                    citations,
                    primary: false,
                    ..LifeEvent::default()
                })
            })
    }

    fn adoption_parents(
        &self,
        family: usize,
        parents: &[PersonId],
        role: Option<&str>,
        ids: &HashMap<&str, PersonId>,
    ) -> Option<Vec<PersonId>> {
        match role {
            None if (1..=2).contains(&parents.len()) => Some(parents.to_vec()),
            Some("BOTH") if parents.len() == 2 => Some(parents.to_vec()),
            Some(role @ ("HUSB" | "WIFE")) => {
                let mut matches = self
                    .children(family, role)
                    .filter_map(|node| ids.get(self.nodes[node].value).copied());
                match (matches.next(), matches.next()) {
                    (Some(parent), None) => Some(vec![parent]),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn media(
        &self,
        root: usize,
        gallery_only: bool,
        load: &mut impl FnMut(&str, MediaUse) -> Option<Portrait>,
    ) -> (Option<Portrait>, Vec<GalleryPhoto>) {
        let mut portrait = None;
        let mut gallery = Vec::new();
        for object in self.children(root, "OBJE") {
            let value = self.nodes[object].value;
            let source = self.records.get(value).copied().unwrap_or(object);
            if self.nodes[source].tag != "OBJE" || (pointer(value) && source == object) {
                continue;
            }
            let gallery_tag = self.first(object, GALLERY_TAG);
            for file in self.children(source, "FILE") {
                let to_gallery = gallery_only || gallery_tag.is_some() || portrait.is_some();
                let original = to_gallery
                    .then(|| self.first(source, ORIGINAL_SCAN_TAG))
                    .flatten();
                let usage = if original.is_some() {
                    MediaUse::Scan
                } else if to_gallery {
                    MediaUse::Gallery
                } else {
                    MediaUse::Portrait
                };
                self.value(object);
                self.value(source);
                let reference = self.text(file);
                if let Some(photo) = load(&reference, usage) {
                    if let Some(tag) = gallery_tag {
                        self.value(tag);
                    }
                    if let Some(format) = self
                        .first(file, "FORM")
                        .or_else(|| self.first(source, "FORM"))
                    {
                        self.value(format);
                    }
                    if to_gallery {
                        let rotation = if let Some(tag) = original {
                            self.value(tag);
                            match self.field(source, SCAN_ROTATION_TAG).as_str() {
                                "90" => crate::photo::PhotoRotation::Right,
                                "180" => crate::photo::PhotoRotation::Half,
                                "270" => crate::photo::PhotoRotation::Left,
                                _ => crate::photo::PhotoRotation::Original,
                            }
                        } else {
                            crate::photo::PhotoRotation::Original
                        };
                        let title = [object, file, source]
                            .into_iter()
                            .find_map(|node| self.first(node, "TITL").map(|title| self.text(title)))
                            .filter(|title| !title.is_empty())
                            .unwrap_or_else(|| "Photo".into());
                        gallery.push(GalleryPhoto {
                            scan_id: self.field(source, SCAN_ID_TAG),
                            title,
                            details: PhotoDetails {
                                date: self.field(source, PHOTO_DATE_TAG),
                                place: self.field(source, PHOTO_PLACE_TAG),
                                caption: self.notes(source),
                                rotation,
                            },
                            image: photo,
                        });
                    } else {
                        portrait = Some(photo);
                    }
                }
            }
        }
        (portrait, gallery)
    }
}

fn event_kind_for_tag(tag: &str) -> Option<EventKind> {
    EventKind::ALL
        .into_iter()
        .find(|&kind| event_tag(kind) == Some(tag))
}

fn event_tag(kind: EventKind) -> Option<&'static str> {
    Some(match kind {
        EventKind::Birth => "BIRT",
        EventKind::Death => "DEAT",
        EventKind::Burial => "BURI",
        EventKind::Residence => "RESI",
        EventKind::Occupation => "OCCU",
        EventKind::Baptism => "BAPM",
        EventKind::Census => "CENS",
        EventKind::Education => "EDUC",
        EventKind::Immigration => "IMMI",
        EventKind::Emigration => "EMIG",
        EventKind::Retirement => "RETI",
        EventKind::Probate => "PROB",
        EventKind::Adoption => "ADOP",
        EventKind::Christening => "CHR",
        EventKind::AdultChristening => "CHRA",
        EventKind::Confirmation => "CONF",
        EventKind::FirstCommunion => "FCOM",
        EventKind::Ordination => "ORDN",
        EventKind::Graduation => "GRAD",
        EventKind::Naturalization => "NATU",
        EventKind::Cremation => "CREM",
        EventKind::Will => "WILL",
        EventKind::Blessing => "BLES",
        EventKind::BarMitzvah => "BARM",
        EventKind::BatMitzvah => "BASM",
        _ => return None,
    })
}
fn word(value: &str) -> Option<(&str, &str)> {
    if value.is_empty() {
        return None;
    }
    Some(value.split_once([' ', '\t']).unwrap_or((value, "")))
}

fn pointer(value: &str) -> bool {
    value.len() > 2
        && value.starts_with('@')
        && value.ends_with('@')
        && !value[1..value.len() - 1].contains('@')
}

fn unescape(value: &str) -> String {
    if value.starts_with("@@") {
        value[1..].to_owned()
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
fn parse(text: &str, media_folder: Option<&Path>) -> Result<Import, String> {
    parse_transfer(text, media_folder, None)
}

fn parse_transfer(
    text: &str,
    media_folder: Option<&Path>,
    job: Option<&crate::transfer::Transfer>,
) -> Result<Import, String> {
    parse_with_media_transfer(text, job, |reference, usage| {
        let folder = media_folder.ok_or("The GEDCOM folder is unavailable.")?;
        if reference.is_empty() {
            return Err("The file name is empty.".into());
        }
        let decoded = percent_encoding::percent_decode_str(reference)
            .decode_utf8()
            .map_err(|_| "The file name has invalid URL encoding.")?;
        if decoded.contains("://") {
            return Err("Download the remote file separately and use a relative FILE path.".into());
        }
        let normalized = decoded.replace('\\', "/");
        let path = Path::new(&normalized);
        const OUTSIDE: &str =
            "Place the file within the GEDCOM folder and use a relative FILE path.";
        if path.is_absolute() || normalized.contains(':') || normalized.starts_with('/') {
            return Err(OUTSIDE.into());
        }
        let path = folder.join(path).canonicalize().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "File missing at the referenced path.".to_owned()
            } else {
                format!("File unavailable. {error}")
            }
        })?;
        if !path.starts_with(folder) {
            return Err(OUTSIDE.into());
        }
        match usage {
            MediaUse::Gallery => Portrait::from_gallery_file(&path),
            MediaUse::Portrait => Portrait::from_file(&path),
            MediaUse::Scan => Portrait::from_scan_file(&path),
        }
    })
}

#[cfg(test)]
pub(crate) fn parse_with_media(
    text: &str,
    load_media: impl FnMut(&str, MediaUse) -> Result<Portrait, String>,
) -> Result<Import, String> {
    parse_with_media_transfer(text, None, load_media)
}

pub(crate) fn parse_with_media_transfer(
    text: &str,
    job: Option<&crate::transfer::Transfer>,
    mut load_media: impl FnMut(&str, MediaUse) -> Result<Portrait, String>,
) -> Result<Import, String> {
    let phase = |stage| transfer_phase(job, stage);
    let check = || job.map_or(Ok(()), |job| job.check().map_err(|error| error.to_string()));
    phase("Parsing GEDCOM records…")?;
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let doc = Document::parse(&normalized)?;
    let head = doc
        .roots
        .first()
        .copied()
        .filter(|&id| doc.nodes[id].tag == "HEAD")
        .ok_or("The file is missing the GEDCOM header.")?;
    if !doc
        .roots
        .last()
        .is_some_and(|&id| doc.nodes[id].tag == "TRLR")
    {
        return Err("The GEDCOM is missing its end marker. The file may be incomplete.".into());
    }
    let version = doc
        .first(head, "GEDC")
        .map(|id| doc.field(id, "VERS"))
        .unwrap_or_default();
    if !matches!(version.as_str(), "5.5" | "5.5.1") && !version.starts_with("7.") {
        return Err(format!(
            "Unsupported GEDCOM version {version:?}. Use 5.5, 5.5.1, or 7.x."
        ));
    }
    let exporter = doc.first(head, "SOUR").map_or_else(String::new, |source| {
        let name = doc.field(source, "NAME");
        if name.is_empty() {
            doc.text(source)
        } else {
            name
        }
    });
    doc.mark_metadata(head);
    let mut review = ImportReview {
        exporter,
        ..ImportReview::default()
    };
    let mut load = |reference: &str, usage| match check().and_then(|_| load_media(reference, usage))
    {
        Ok(photo) => Some(photo),
        Err(reason) => {
            *review
                .media
                .entry((reference.to_owned(), reason))
                .or_default() += 1;
            None
        }
    };
    #[cfg(test)]
    crate::large_tree_benchmark::stage("Import: parse GEDCOM document");
    phase("Reading sources and scans…")?;
    let (sources, source_index) = doc.source_catalog(&mut load);
    #[cfg(test)]
    crate::large_tree_benchmark::stage("Import: load sources and scans");
    phase("Importing people, citations, and photos…")?;
    let mut people = Vec::new();
    let mut ids = HashMap::new();
    let mut censuses = BTreeMap::<u64, Vec<(PersonId, LifeEvent)>>::new();
    for (index, &record) in doc.roots.iter().enumerate() {
        if index % 256 == 0
            && let Some(job) = job
        {
            job.progress("Finding people in GEDCOM records…", index, doc.roots.len())
                .map_err(|error| error.to_string())?;
        }
        if doc.nodes[record].tag != "INDI" {
            continue;
        }
        let xref = doc.nodes[record].xref;
        let id = people.len() as PersonId + 1;
        if let Some(xref) = xref {
            ids.insert(xref, id);
        }
        doc.value(record);
        let (name, birth_name, preferred_name, alternate_names) = doc.names(record, &source_index);
        let gender = doc
            .first(record, "SEX")
            .and_then(|node| {
                let gender = match doc.nodes[node].value.trim().to_ascii_uppercase().as_str() {
                    "F" | "FEMALE" => Gender::Female,
                    "M" | "MALE" => Gender::Male,
                    "U" | "UNKNOWN" => Gender::Unknown,
                    _ => return None,
                };
                doc.value(node);
                Some(gender)
            })
            .unwrap_or_default();
        let (born, place) = doc.event(record, "BIRT");
        let (died, death_place) = doc.event(record, "DEAT");
        let place_attribute = |tag| {
            doc.first(record, tag).map_or_else(String::new, |event| {
                let payload = doc.text(event);
                let place = doc.field(event, "PLAC");
                if place.is_empty() && !payload.eq_ignore_ascii_case("Y") {
                    payload
                } else {
                    place
                }
            })
        };
        let burial_place = place_attribute("BURI");
        let residence = place_attribute("RESI");
        let (citations, source_notes) = doc.citations(record, &source_index);
        let (portrait, photos) = doc.media(record, false, &mut load);
        let mut profile = doc.person_profile(record, &source_index, |group, event| {
            censuses.entry(group).or_default().push((id, event));
        });
        profile.photos = photos;
        profile.alternate_names = alternate_names;
        profile.preferred_name = preferred_name;
        people.push(Person {
            id,
            name: if name.is_empty() {
                xref.map_or_else(
                    || format!("Unknown person {id}"),
                    |xref| format!("Unknown ({})", xref.trim_matches('@')),
                )
            } else {
                name
            },
            gender,
            born,
            died,
            place,
            notes: doc.notes(record),
            parents: Vec::new(),
            parent_types: Default::default(),
            details: PersonDetails {
                birth_name,
                occupation: doc.field(record, "OCCU"),
                residence,
                death_place,
                burial_place,
                sources: source_notes,
            },
            portrait,
            profile,
            citations,
        });
    }
    if people.is_empty() {
        return Err("The GEDCOM has no person records.".into());
    }
    let mut partnerships = BTreeSet::new();
    let mut relationship_events = Vec::new();
    #[cfg(test)]
    crate::large_tree_benchmark::stage("Import: map people and citations");
    phase("Linking family relationships…")?;
    for mut rows in censuses.into_values() {
        rows.sort_by_key(|(id, _)| *id);
        if rows
            .windows(2)
            .all(|pair| pair[0].0 != pair[1].0 && pair[0].1 == pair[1].1)
        {
            let participants = rows.iter().map(|(id, _)| *id).collect();
            if let Some((_, event)) = rows.into_iter().next() {
                relationship_events.push(RelationshipEvent {
                    participants,
                    event,
                });
            }
        } else {
            for (id, event) in rows {
                people[id as usize - 1].profile.events.push(event);
            }
        }
    }
    let mut family_parents = HashMap::new();
    let mut disproven = HashSet::new();
    for &record in &doc.roots {
        let Some(&child) = doc.nodes[record].xref.and_then(|xref| ids.get(xref)) else {
            continue;
        };
        for member in doc.children(record, "FAMC") {
            if let Some(status) = doc.first(member, "STAT")
                && doc.nodes[status].value == "DISPROVEN"
                && let Some(&family) = doc.records.get(doc.nodes[member].value)
            {
                disproven.insert((family, child));
            }
        }
    }
    for &record in &doc.roots {
        match doc.nodes[record].tag {
            "TRLR" => doc.mark_metadata(record),
            "FAM" => {
                let family = doc.nodes[record].xref.unwrap_or("(unnamed family record)");
                doc.value(record);
                let mut resolve = |node| {
                    let xref = doc.value(node).trim();
                    let person = ids.get(xref).copied();
                    if person.is_none() {
                        let field = doc.nodes[node].tag;
                        let target = if xref.is_empty() {
                            "empty reference"
                        } else {
                            xref
                        };
                        review
                            .missing_people
                            .insert(format!("Family {family} · {field} · {target}"));
                    }
                    person
                };
                let mut parent_ids = Vec::new();
                for tag in ["HUSB", "WIFE"] {
                    for node in doc
                        .children(record, tag)
                        .filter(|&node| doc.nodes[node].value != "@VOID@")
                    {
                        if let Some(id) = resolve(node)
                            && !parent_ids.contains(&id)
                        {
                            parent_ids.push(id);
                        }
                    }
                }
                parent_ids.sort_unstable();
                if let Some(marker) = doc.first(record, COPARENTS_TAG) {
                    doc.value(marker);
                } else if let [a, b] = parent_ids[..] {
                    partnerships.insert([a, b]);
                }
                if (1..=2).contains(&parent_ids.len()) {
                    relationship_events.extend(doc.relationship_events(record, &source_index).map(
                        |event| RelationshipEvent {
                            participants: parent_ids.clone(),
                            event,
                        },
                    ));
                }
                for child in doc
                    .children(record, "CHIL")
                    .filter(|&node| doc.nodes[node].value != "@VOID@")
                {
                    let Some(id) = resolve(child) else {
                        continue;
                    };
                    if disproven.contains(&(record, id)) {
                        continue;
                    }
                    let person = &mut people[id as usize - 1];
                    for &parent in &parent_ids {
                        if !person.parents.contains(&parent) {
                            person.parents.push(parent);
                        }
                    }
                }
                family_parents.insert(record, parent_ids);
            }
            _ => {}
        }
    }
    // Apply explicit pedigrees before deriving parent types from adoption events.
    for &record in &doc.roots {
        if doc.nodes[record].tag != "INDI" {
            continue;
        }
        let Some(xref) = doc.nodes[record].xref else {
            continue;
        };
        for (tag, expected) in [("FAMS", &["HUSB", "WIFE"][..]), ("FAMC", &["CHIL"][..])] {
            for member in doc.children(record, tag) {
                if let Some(&family) = doc.records.get(doc.nodes[member].value)
                    && expected.iter().any(|tag| {
                        doc.children(family, tag)
                            .any(|id| doc.nodes[id].value == xref)
                    })
                {
                    doc.value(member);
                    if tag == "FAMC"
                        && let Some(child) = ids.get(xref).map(|id| &mut people[*id as usize - 1])
                        && !disproven.contains(&(family, child.id))
                        && let Some(parents) = family_parents
                            .get(&family)
                            .filter(|parents| !parents.is_empty())
                    {
                        if let Some(pedigree) = doc.first(member, "PEDI") {
                            let phrase = doc.first(pedigree, "PHRASE");
                            let text = phrase.map_or("", |node| doc.nodes[node].value);
                            if let Some(kind) = legacy_parent_kind(doc.nodes[pedigree].value, text)
                                && parents.iter().all(|&id| {
                                    matches!(child.parent_kind(id), ParentKind::Unspecified)
                                        || child.parent_kind(id) == kind
                                })
                            {
                                doc.value(pedigree);
                                if let Some(phrase) = phrase {
                                    doc.value(phrase);
                                }
                                for &parent in parents {
                                    child.set_parent_kind(parent, kind);
                                }
                            }
                        }
                        for (extension, role) in [("_FREL", "HUSB"), ("_MREL", "WIFE")] {
                            if let Some(tag) = doc.first(member, extension)
                                && let Some(kind) = legacy_parent_kind(doc.nodes[tag].value, "")
                                && let Some(selected) =
                                    doc.adoption_parents(family, parents, Some(role), &ids)
                                && let [parent] = selected[..]
                                && (child.parent_kind(parent) == ParentKind::Unspecified
                                    || child.parent_kind(parent) == kind)
                            {
                                child.set_parent_kind(parent, kind);
                                doc.value(tag);
                            }
                        }
                    }
                }
            }
        }
    }
    for &record in &doc.roots {
        let Some(child_id) = doc.nodes[record].xref.and_then(|id| ids.get(id)).copied() else {
            continue;
        };
        let child = &mut people[child_id as usize - 1];
        for event in doc.children(record, "ADOP") {
            let Some(member) = doc.first(event, "FAMC") else {
                continue;
            };
            let Some(&family) = doc.records.get(doc.nodes[member].value) else {
                continue;
            };
            if disproven.contains(&(family, child_id)) {
                continue;
            }
            let Some(parents) = family_parents.get(&family) else {
                continue;
            };
            let selection = doc.first(member, "ADOP");
            let role = selection.map(|node| doc.nodes[node].value);
            let Some(selected) = doc.adoption_parents(family, parents, role, &ids) else {
                continue;
            };
            if selected.iter().any(|&parent| {
                parent == child_id
                    || !matches!(
                        child.parent_kind(parent),
                        ParentKind::Unspecified | ParentKind::Adoptive
                    )
            }) {
                continue;
            }
            for parent in selected {
                if !child.parents.contains(&parent) {
                    child.parents.push(parent);
                }
                child.set_parent_kind(parent, ParentKind::Adoptive);
            }
            doc.value(member);
            if let Some(selection) = selection {
                doc.value(selection);
            }
        }
    }
    let family = Family {
        person_id_floor: 0,
        people,
        partnerships: partnerships.into_iter().collect(),
        relationship_events,
        sources,
        review_dismissals: Vec::new(),
        historical_places: Default::default(),
    };
    #[cfg(test)]
    crate::large_tree_benchmark::stage("Import: link relationships");
    phase("Checking the tree and preparing the review…")?;
    family.validate().map_err(str::to_owned)?;
    #[cfg(test)]
    let mut warnings = BTreeMap::new();
    let referenced_media: HashSet<_> = doc
        .nodes
        .iter()
        .filter(|node| node.tag == "OBJE" && pointer(node.value))
        .filter_map(|node| doc.records.get(node.value).copied())
        .collect();
    for (id, node) in doc
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| !node.used.get())
    {
        #[cfg(test)]
        {
            *warnings.entry(node.tag.to_owned()).or_default() += 1;
        }
        // Keep the first unsupported field in each branch. Its children are
        // described by that field and still counted in the raw warning totals.
        if node
            .parent
            .is_none_or(|parent| doc.nodes[parent].used.get())
        {
            *review.fields.entry(doc.field_path(id)).or_default() += 1;
        }
        if node.tag == "OBJE" && !referenced_media.contains(&id) {
            let source = doc.records.get(node.value).copied().unwrap_or(id);
            let reason = match node.parent {
                Some(parent) => format!(
                    "Media attachment needs review under {}.",
                    doc.field_path(parent)
                ),
                None => "The media record has no attachment in the tree.".into(),
            };
            let mut found = false;
            for file in doc.children(source, "FILE") {
                found = true;
                let reference = doc.nodes[file].value.to_owned();
                *review.media.entry((reference, reason.clone())).or_default() += 1;
            }
            if !found {
                let reference = node.xref.unwrap_or(node.value).to_owned();
                *review
                    .media
                    .entry((reference, format!("{reason} No file reference found.")))
                    .or_default() += 1;
            }
        }
    }
    let parent_review = ParentImportReview {
        disproven: disproven.into_iter().map(|(_, child)| child).collect(),
        unresolved_adoption: doc
            .roots
            .iter()
            .filter_map(|&record| {
                let id = doc.nodes[record].xref.and_then(|xref| ids.get(xref))?;
                doc.children(record, "ADOP")
                    .any(|event| {
                        doc.children(event, "FAMC")
                            .any(|member| !doc.nodes[member].used.get())
                    })
                    .then_some(*id)
            })
            .collect(),
    };
    check()?;
    #[cfg(test)]
    crate::large_tree_benchmark::stage("Import: validate and build review");
    Ok(Import {
        family,
        version,
        #[cfg(test)]
        warnings,
        parent_review,
        review,
    })
}

fn legacy_parent_kind(code: &str, phrase: &str) -> Option<ParentKind> {
    let code = code.trim().to_ascii_uppercase();
    match code.as_str() {
        "STEP" | "STEPCHILD" => Some(ParentKind::Step),
        _ => ParentKind::from_gedcom(&code, phrase),
    }
}

fn clean_name(value: &str) -> String {
    value
        .replace('/', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
pub fn write(family: &Family, path: &Path) -> Result<(), String> {
    write_when(family, path, || Ok(()))
}

pub(crate) fn write_when(
    family: &Family,
    path: &Path,
    before_commit: impl FnOnce() -> std::io::Result<()>,
) -> Result<(), String> {
    crate::storage::write_atomic_when(
        path,
        false,
        |file| write_to(family, file, false),
        before_commit,
    )
    .map_err(|error| error.to_string())
}
pub(crate) fn media_name(id: PersonId) -> String {
    format!("media/person-{id}.jpg")
}

pub(crate) fn gallery_media_name(id: PersonId, index: usize) -> String {
    format!("media/person-{id}-gallery-{index}.jpg")
}

pub(crate) fn source_media_name(id: u64, index: usize) -> String {
    format!("media/source-{id}-document-{index}.jpg")
}

pub(crate) fn source_document_name(id: u64, index: usize, photo: &GalleryPhoto) -> String {
    photo.image.original_extension().map_or_else(
        || source_media_name(id, index),
        |ext| format!("media/source-{id}-document-{index}.{ext}"),
    )
}
pub(crate) fn write_to(
    family: &Family,
    mut out: impl Write,
    include_media: bool,
) -> std::io::Result<()> {
    out.write_all(b"\xEF\xBB\xBF")?;
    writeln!(
        out,
        "0 HEAD\n1 GEDC\n2 VERS 7.0\n1 SOUR GEYN\n2 NAME Geyn\n1 SCHMA\n2 TAG {COPARENTS_TAG} urn:geyn:gedcom:coparents\n2 TAG {SOURCE_URL_TAG} urn:geyn:gedcom:source-url\n2 TAG {CITATION_URL_TAG} urn:geyn:gedcom:citation-record-url\n2 TAG {PROFILE_TAG} urn:geyn:gedcom:profile-tag\n2 TAG {WEB_LINK_TAG} urn:geyn:gedcom:web-link\n2 TAG {GALLERY_TAG} urn:geyn:gedcom:gallery\n2 TAG {CUSTOM_EVENT_TAG} urn:geyn:gedcom:custom-event\n2 TAG {EVENT_NAME_TAG} urn:geyn:gedcom:event-name"
    )?;
    writeln!(
        out,
        "2 TAG {ALTERNATE_NAME_TAG} urn:geyn:gedcom:alternate-name\n2 TAG {NAME_DETAIL_TAG} urn:geyn:gedcom:name-detail\n2 TAG {PREFERRED_NAME_TAG} urn:geyn:gedcom:preferred-name"
    )?;
    writeln!(
        out,
        "2 TAG {HOUSEHOLD_CENSUS_TAG} urn:geyn:gedcom:household-census"
    )?;
    writeln!(out, "2 TAG {SCAN_ID_TAG} urn:geyn:gedcom:scan-id")?;
    if include_media {
        writeln!(
            out,
            "2 TAG {PHOTO_DATE_TAG} urn:geyn:gedcom:photo-date\n2 TAG {PHOTO_PLACE_TAG} urn:geyn:gedcom:photo-place\n2 TAG {ORIGINAL_SCAN_TAG} urn:geyn:gedcom:original-scan\n2 TAG {SCAN_ROTATION_TAG} urn:geyn:gedcom:scan-rotation"
        )?;
    }
    let mut groups = BTreeMap::<Vec<PersonId>, Vec<(PersonId, ParentKind)>>::new();
    let partner_pairs: BTreeSet<_> = family.partnerships.iter().copied().collect();
    for pair in &partner_pairs {
        groups.entry(pair.to_vec()).or_default();
    }
    for person in family
        .people
        .iter()
        .filter(|person| !person.parents.is_empty())
    {
        let mut typed = BTreeMap::<ParentKind, Vec<PersonId>>::new();
        for &parent in &person.parents {
            typed
                .entry(person.parent_kind(parent))
                .or_default()
                .push(parent);
        }
        // PEDI describes a child's relationship to a family, so keep different types in different groups.
        for (kind, mut parents) in typed {
            parents.sort_unstable();
            for pair in parents.chunks(2) {
                groups
                    .entry(pair.to_vec())
                    .or_default()
                    .push((person.id, kind));
            }
        }
    }
    let mut events_by_group = BTreeMap::<&[PersonId], Vec<&LifeEvent>>::new();
    let mut census_by_person = BTreeMap::<PersonId, Vec<(usize, &LifeEvent)>>::new();
    for (index, record) in family.relationship_events.iter().enumerate() {
        if record.event.kind == EventKind::Census {
            for &person in &record.participants {
                census_by_person
                    .entry(person)
                    .or_default()
                    .push((index + 1, &record.event));
            }
            continue;
        }
        groups.entry(record.participants.clone()).or_default();
        events_by_group
            .entry(&record.participants)
            .or_default()
            .push(&record.event);
    }
    let mut partner_membership = BTreeMap::<PersonId, Vec<usize>>::new();
    let mut child_membership = BTreeMap::<PersonId, Vec<(usize, ParentKind)>>::new();
    for (index, (parents, children)) in groups.iter().enumerate() {
        for parent in parents {
            partner_membership
                .entry(*parent)
                .or_default()
                .push(index + 1);
        }
        for &(child, kind) in children {
            child_membership
                .entry(child)
                .or_default()
                .push((index + 1, kind));
        }
    }
    for person in &family.people {
        writeln!(out, "0 @I{}@ INDI", person.id)?;
        emit_text(&mut out, 1, "NAME", &person.name)?;
        let display = &person.profile.preferred_name;
        if !display.is_empty() {
            writeln!(out, "2 {PREFERRED_NAME_TAG}")?;
            emit_name_details(&mut out, display.kind, &display.detail, &display.note)?;
        }
        emit_citations(&mut out, 2, &person.citations, CitationScope::Name)?;
        if !person.details.birth_name.is_empty() {
            emit_text(&mut out, 1, "NAME", &person.details.birth_name)?;
            writeln!(out, "2 TYPE BIRTH")?;
        }
        for name in &person.profile.alternate_names {
            emit_text(&mut out, 1, "NAME", &name.name)?;
            if name.kind == NameKind::Birth {
                writeln!(out, "2 {ALTERNATE_NAME_TAG}")?;
            }
            emit_name_details(&mut out, name.kind, &name.detail, &name.note)?;
            emit_citations(&mut out, 2, &name.citations, CitationScope::Name)?;
        }
        match person.gender {
            Gender::Female => writeln!(out, "1 SEX F")?,
            Gender::Male => writeln!(out, "1 SEX M")?,
            Gender::Unknown => {}
        }
        for (kind, scope) in [
            (EventKind::Birth, CitationScope::Birth),
            (EventKind::Death, CitationScope::Death),
            (EventKind::Burial, CitationScope::Burial),
            (EventKind::Residence, CitationScope::Residence),
            (EventKind::Occupation, CitationScope::Occupation),
        ] {
            let event = person
                .event(EventKey::Primary(kind))
                .expect("primary timeline event");
            if !person.has_primary_event(kind) {
                continue;
            }
            let tag = scope.gedcom_tag().expect("scope has a GEDCOM tag");
            emit_life_event(&mut out, tag, &event)?;
            emit_citations(&mut out, 2, &person.citations, scope)?;
        }
        for event in person.profile.events.iter().filter(|event| !event.primary) {
            let tag = match event.kind {
                EventKind::Birth | EventKind::Death | EventKind::Burial => "EVEN",
                kind => event_tag(kind).unwrap_or("EVEN"),
            };
            // A standalone residence or occupation must remain additional even if the primary was removed.
            let tag = if EventKind::PRIMARY.contains(&event.kind)
                && person
                    .event(EventKey::Primary(event.kind))
                    .is_none_or(|event| event.is_empty())
            {
                "EVEN"
            } else {
                tag
            };
            emit_life_event(&mut out, tag, event)?;
            emit_citations(&mut out, 2, &event.citations, CitationScope::General)?;
        }
        for &(group, event) in census_by_person.get(&person.id).into_iter().flatten() {
            emit_life_event(&mut out, "CENS", event)?;
            writeln!(out, "2 {HOUSEHOLD_CENSUS_TAG} {group}")?;
            emit_citations(&mut out, 2, &event.citations, CitationScope::General)?;
        }
        for tag in &person.profile.tags {
            emit_text(&mut out, 1, PROFILE_TAG, tag)?;
        }
        for link in &person.profile.links {
            emit_text(&mut out, 1, WEB_LINK_TAG, &link.url)?;
            emit_text(&mut out, 2, "TITL", &link.title)?;
        }
        emit_text(&mut out, 1, "NOTE", &person.notes)?;
        emit_citations(&mut out, 1, &person.citations, CitationScope::General)?;
        if !person.details.sources.is_empty() {
            writeln!(out, "1 SOUR @L{}@", person.id)?;
        }
        if include_media && person.portrait.is_some() {
            writeln!(out, "1 OBJE @M{}@", person.id)?;
        }
        if include_media {
            for index in 0..person.profile.photos.len() {
                writeln!(out, "1 OBJE @G{}_{}@\n2 {GALLERY_TAG}", person.id, index)?;
            }
        }
        for index in partner_membership.get(&person.id).into_iter().flatten() {
            writeln!(out, "1 FAMS @F{index}@")?;
        }
        for &(index, kind) in child_membership.get(&person.id).into_iter().flatten() {
            writeln!(out, "1 FAMC @F{index}@")?;
            if let Some((code, phrase)) = kind.as_gedcom() {
                writeln!(out, "2 PEDI {code}")?;
                if let Some(phrase) = phrase {
                    emit_text(&mut out, 3, "PHRASE", phrase)?;
                }
            }
        }
    }
    for (index, (parents, children)) in groups.into_iter().enumerate() {
        writeln!(out, "0 @F{}@ FAM", index + 1)?;
        let gender = |id| {
            family
                .get(id)
                .map(|person| person.gender)
                .unwrap_or_default()
        };
        match parents[..] {
            [parent] if gender(parent) == Gender::Female => writeln!(out, "1 WIFE @I{parent}@")?,
            [parent] => writeln!(out, "1 HUSB @I{parent}@")?,
            [a, b] => {
                let (husband, wife) = match (gender(a), gender(b)) {
                    (Gender::Female, Gender::Male | Gender::Unknown)
                    | (Gender::Unknown, Gender::Male) => (b, a),
                    _ => (a, b),
                };
                writeln!(out, "1 HUSB @I{husband}@\n1 WIFE @I{wife}@")?;
                if !partner_pairs.contains(&[a, b]) {
                    writeln!(out, "1 {COPARENTS_TAG}")?;
                }
            }
            _ => {}
        }
        for event in events_by_group
            .get(parents.as_slice())
            .into_iter()
            .flatten()
        {
            let tag = event
                .kind
                .relationship_tag()
                .expect("valid relationship event kind");
            emit_life_event(&mut out, tag, event)?;
            emit_citations(&mut out, 2, &event.citations, CitationScope::General)?;
        }
        for (child, _) in children {
            writeln!(out, "1 CHIL @I{child}@")?;
        }
    }
    for source in &family.sources {
        writeln!(out, "0 @S{}@ SOUR", source.id)?;
        emit_text(&mut out, 1, "TITL", &source.title)?;
        emit_text(&mut out, 1, "AUTH", &source.author)?;
        emit_text(&mut out, 1, "PUBL", &source.publication)?;
        emit_text(&mut out, 1, "TEXT", &source.text)?;
        emit_text(&mut out, 1, SOURCE_URL_TAG, &source.url)?;
        if include_media {
            for index in 0..source.documents.len() {
                writeln!(out, "1 OBJE @D{}_{index}@", source.id)?;
            }
        }
    }
    for person in family
        .people
        .iter()
        .filter(|person| !person.details.sources.is_empty())
    {
        writeln!(out, "0 @L{}@ SOUR\n1 TITL Geyn source notes", person.id)?;
        emit_text(&mut out, 1, "TEXT", &person.details.sources)?;
    }
    if include_media {
        for person in family
            .people
            .iter()
            .filter(|person| person.portrait.is_some())
        {
            writeln!(out, "0 @M{}@ OBJE", person.id)?;
            writeln!(out, "1 FILE {}", media_name(person.id))?;
            writeln!(out, "2 FORM image/jpeg")?;
        }
    }
    if include_media {
        for person in &family.people {
            for (index, photo) in person.profile.photos.iter().enumerate() {
                emit_photo(
                    &mut out,
                    format_args!("G{}_{index}", person.id),
                    &gallery_media_name(person.id, index),
                    photo,
                )?;
            }
        }
        for source in &family.sources {
            for (index, photo) in source.documents.iter().enumerate() {
                emit_photo(
                    &mut out,
                    format_args!("D{}_{index}", source.id),
                    &source_document_name(source.id, index, photo),
                    photo,
                )?;
            }
        }
    }
    writeln!(out, "0 TRLR")
}

fn emit_photo(
    out: &mut impl Write,
    id: std::fmt::Arguments<'_>,
    file: &str,
    photo: &GalleryPhoto,
) -> std::io::Result<()> {
    let format = match photo.image.original_extension() {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    };
    writeln!(out, "0 @{id}@ OBJE\n1 FILE {file}\n2 FORM {format}")?;
    emit_text(out, 2, "TITL", &photo.title)?;
    emit_text(out, 1, SCAN_ID_TAG, &photo.scan_id)?;
    emit_text(out, 1, PHOTO_DATE_TAG, &photo.details.date)?;
    emit_text(out, 1, PHOTO_PLACE_TAG, &photo.details.place)?;
    if photo.image.original().is_some() {
        writeln!(out, "1 {ORIGINAL_SCAN_TAG}")?;
        if !photo.details.rotation.is_original() {
            writeln!(
                out,
                "1 {SCAN_ROTATION_TAG} {}",
                photo.details.rotation as u8 * 90
            )?;
        }
    }
    emit_text(out, 1, "NOTE", &photo.details.caption)
}

fn emit_life_event(out: &mut impl Write, tag: &str, event: &LifeEvent) -> std::io::Result<()> {
    if matches!(tag, "OCCU" | "EDUC") && !event.title.is_empty() {
        emit_text(out, 1, tag, &event.title)?;
    } else if tag != "EVEN" && event.is_empty() && !matches!(tag, "OCCU" | "RESI" | "EDUC") {
        writeln!(out, "1 {tag} Y")?;
    } else {
        writeln!(out, "1 {tag}")?;
    }
    if !matches!(tag, "EVEN" | "OCCU" | "EDUC") {
        emit_text(out, 2, "TYPE", &event.title)?;
    }
    if tag == "EVEN" {
        emit_text(
            out,
            2,
            "TYPE",
            if event.kind == EventKind::Custom {
                event.name()
            } else {
                event.kind.label()
            },
        )?;
        if event.kind == EventKind::Custom {
            writeln!(out, "2 {CUSTOM_EVENT_TAG}")?;
        } else if !event.title.is_empty() {
            emit_text(out, 2, EVENT_NAME_TAG, &event.title)?;
        }
    }
    let date = &event.date;
    if !date.is_empty() {
        if let Some(normalized) = standard_date(date) {
            emit_text(out, 2, "DATE", &normalized)?;
            if &normalized != date {
                emit_text(out, 3, "PHRASE", date)?;
            }
        } else {
            writeln!(out, "2 DATE")?;
            emit_text(out, 3, "PHRASE", date)?;
        }
    }
    emit_text(out, 2, "PLAC", &event.place)?;
    emit_text(out, 2, "NOTE", &event.note)
}
fn emit_name_details(
    out: &mut impl Write,
    kind: NameKind,
    detail: &str,
    note: &str,
) -> std::io::Result<()> {
    if kind != NameKind::Other || !detail.is_empty() {
        writeln!(out, "2 TYPE {}", kind.gedcom_type())?;
        let phrase_is_kind = matches!(kind, NameKind::Nickname | NameKind::Variant);
        let reserved = kind == NameKind::Other
            && ["Nickname", "Spelling variant"]
                .iter()
                .any(|label| detail.eq_ignore_ascii_case(label));
        if phrase_is_kind || reserved {
            emit_text(out, 3, "PHRASE", kind.label())?;
            emit_text(out, 2, NAME_DETAIL_TAG, detail)?;
        } else {
            emit_text(out, 3, "PHRASE", detail)?;
        }
    }
    emit_text(out, 2, "NOTE", note)
}

fn emit_citations(
    out: &mut impl Write,
    level: usize,
    citations: &[Citation],
    scope: CitationScope,
) -> std::io::Result<()> {
    for citation in citations.iter().filter(|citation| citation.scope == scope) {
        writeln!(out, "{level} SOUR @S{}@", citation.source)?;
        emit_text(out, level + 1, "PAGE", &citation.locator)?;
        emit_text(out, level + 1, CITATION_URL_TAG, &citation.record_url)?;
        emit_text(out, level + 1, SCAN_ID_TAG, &citation.scan_id)?;
        if !citation.transcription.is_empty() {
            writeln!(out, "{} DATA", level + 1)?;
            emit_text(out, level + 2, "TEXT", &citation.transcription)?;
        }
        emit_text(out, level + 1, "NOTE", &citation.note)?;
        if let Some(quality) = citation.quality {
            writeln!(out, "{} QUAY {quality}", level + 1)?;
        }
    }
    Ok(())
}

fn standard_date(value: &str) -> Option<String> {
    if impossible_calendar_date(value) {
        return None;
    }
    let parts: Vec<_> = value.split_whitespace().take(9).collect();
    match parts.as_slice() {
        [prefix @ ("ABT" | "BEF" | "AFT" | "CAL" | "EST"), rest @ ..] => {
            plain_date(rest).map(|date| format!("{prefix} {date}"))
        }
        ["BET", rest @ ..] => combine_dates("BET", "AND", rest),
        ["FROM", rest @ ..] => combine_dates("FROM", "TO", rest),
        _ => plain_date(&parts),
    }
}

fn plain_date(parts: &[&str]) -> Option<String> {
    let valid_year =
        |value: &str| value.len() <= 4 && value.parse::<u16>().is_ok_and(|year| year > 0);
    let month = |value: &str| {
        let upper = value.to_ascii_uppercase();
        let months = [
            "JANUARY",
            "FEBRUARY",
            "MARCH",
            "APRIL",
            "MAY",
            "JUNE",
            "JULY",
            "AUGUST",
            "SEPTEMBER",
            "OCTOBER",
            "NOVEMBER",
            "DECEMBER",
        ];
        months
            .into_iter()
            .find(|month| *month == upper || month[..3] == upper)
            .map(|month| &month[..3])
    };
    match parts {
        [year] if valid_year(year) => Some((*year).to_owned()),
        [name, year] if valid_year(year) => Some(format!("{} {year}", month(name)?)),
        [day, name, year]
            if valid_year(year) && day.parse::<u8>().is_ok_and(|day| (1..=31).contains(&day)) =>
        {
            Some(format!("{day} {} {year}", month(name)?))
        }
        _ => None,
    }
}

fn combine_dates(prefix: &str, conjunction: &str, parts: &[&str]) -> Option<String> {
    let separator = parts.iter().position(|&part| part == conjunction)?;
    let first = plain_date(&parts[..separator])?;
    let second = plain_date(&parts[separator + 1..])?;
    Some(format!("{prefix} {first} {conjunction} {second}"))
}

fn emit_text(out: &mut impl Write, level: usize, tag: &str, text: &str) -> std::io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    for (index, line) in text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .enumerate()
    {
        let sanitized: String = line
            .chars()
            .filter(|&ch| {
                (!ch.is_control() || ch == '\t') && !matches!(ch, '\u{fffe}' | '\u{ffff}')
            })
            .collect();
        let (level, tag) = if index == 0 {
            (level, tag)
        } else {
            (level + 1, "CONT")
        };
        let escape = if sanitized.starts_with('@') { "@" } else { "" };
        if sanitized.is_empty() {
            writeln!(out, "{level} {tag}")?;
        } else {
            writeln!(out, "{level} {tag} {escape}{sanitized}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternate_names_and_their_citations_round_trip_as_name_records() {
        let imported = parse(
            concat!(
                "0 HEAD\n1 GEDC\n2 VERS 7.0\n",
                "0 @I1@ INDI\n1 NAME Elise /Ward/\n2 NICK Lise\n",
                "1 NAME Elise /Hart/\n2 TYPE BIRTH\n",
                "1 NAME Élise /Lind/\n2 TYPE MAIDEN\n2 NOTE Spelling in the civil register.\n",
                "2 SOUR @S1@\n3 PAGE Page 18\n",
                "0 @S1@ SOUR\n1 TITL Civil register\n0 TRLR\n",
            ),
            None,
        )
        .unwrap();
        let mut family = imported.family;
        let person = &mut family.people[0];
        assert_eq!(person.name, "Elise Ward");
        assert_eq!(person.details.birth_name, "Elise Hart");
        assert_eq!(person.profile.alternate_names[0].kind, NameKind::Nickname);
        assert_eq!(person.profile.alternate_names[1].kind, NameKind::Maiden);
        assert_eq!(
            person.profile.alternate_names[1].citations[0].locator,
            "Page 18"
        );
        assert!(person.citations.is_empty());
        person
            .save_alternate_name(
                None,
                AlternateName {
                    name: "Elisa Hart".into(),
                    kind: NameKind::Birth,
                    ..AlternateName::default()
                },
            )
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("names.ged");
        write(&family, &path).unwrap();
        let round_trip = read(&path).unwrap();
        assert!(round_trip.warnings.is_empty(), "{:?}", round_trip.warnings);
        assert_eq!(round_trip.family, family);
        let used = &family.source_usage()[&1][0];
        assert_eq!(
            used.target.fact,
            crate::model::CitationFact::AlternateName(1)
        );
        let mut promoted = family.clone();
        let profile = &mut promoted.people[0];
        profile.citations.push(Citation {
            source: 1,
            scope: CitationScope::Name,
            locator: "Previous listing".into(),
            ..Default::default()
        });
        profile.prefer_alternate_name(1).unwrap();
        assert_eq!(profile.name, "Élise Lind");
        assert_eq!(profile.profile.preferred_name.kind, NameKind::Maiden);
        assert_eq!(
            profile.profile.preferred_name.note,
            "Spelling in the civil register."
        );
        assert_eq!(profile.citations[0].locator, "Page 18");
        assert_eq!(profile.profile.alternate_names[1].name, "Elise Ward");
        assert_eq!(
            profile.profile.alternate_names[1].citations[0].locator,
            "Previous listing"
        );
        let path = directory.path().join("promoted-name.ged");
        write(&promoted, &path).unwrap();
        let round_trip = read(&path).unwrap();
        assert!(round_trip.warnings.is_empty(), "{:?}", round_trip.warnings);
        assert_eq!(round_trip.family, promoted);

        family.people[0].remove_alternate_name(1).unwrap();
        let evidence = &family.people[0].citations[0];
        assert_eq!(evidence.scope, CitationScope::General);
        assert!(evidence.note.contains("Élise Lind"));
        assert_eq!(evidence.locator, "Page 18");
    }

    const LEGACY: &str = "\
0 HEAD
1 GEDC
2 VERS 5.5.1
1 CHAR UTF-8
0 @I2@ INDI
1 NAME Éva /Sjöberg/
1 BIRT
2 DATE ABT 1851
2 PLAC Göteborg, Sweden
1 NOTE First line
2 CONT Second
2 CONC  portion
1 SOUR @S9@
2 PAGE page 17
0 @I7@ INDI
1 NAME Sam /Sjöberg/
0 @S9@ SOUR
1 TITL Parish register
0 @F1@ FAM
1 HUSB @I2@
1 CHIL @I7@
1 MARR
2 DATE 1874
0 TRLR";

    #[test]
    fn imports_unicode_legacy_families_multiline_notes_and_citations() {
        let preview = parse(LEGACY, None).unwrap();
        assert_eq!(preview.family.people[0].name, "Éva Sjöberg");
        assert_eq!(preview.family.people[0].notes, "First line\nSecond portion");
        assert_eq!(preview.family.people[0].citations[0].locator, "page 17");
        assert_eq!(preview.family.people[1].parents, [1]);
        assert!(!preview.warnings.contains_key("MARR"));
        assert_eq!(preview.family.relationship_events[0].participants, [1]);
        assert_eq!(preview.family.relationship_events[0].event.date, "1874");
    }

    #[test]
    fn utf16_and_invalid_relationships_are_handled() {
        let mut encoded = vec![0xFF, 0xFE];
        encoded.extend(LEGACY.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(decode(&encoded).unwrap(), LEGACY);
        let unknown = parse(&LEGACY.replace("CHIL @I7@", "CHIL @VOID@"), None).unwrap();
        assert!(unknown.family.people[1].parents.is_empty());
        assert_eq!(unknown.warnings["CHIL"], 1);
        let dangling = parse(&LEGACY.replace("CHIL @I7@", "CHIL @INVALID@"), None).unwrap();
        assert!(dangling.family.people[1].parents.is_empty());
        assert_eq!(dangling.review.missing_people.len(), 1);
        assert!(
            dangling
                .review
                .missing_people
                .first()
                .unwrap()
                .ends_with("CHIL · @INVALID@")
        );
        assert!(parse(&LEGACY.replace("CHIL @I7@", "CHIL @I2@"), None).is_err());
        assert!(parse(&LEGACY.replace("@I7@ INDI", "@I2@ INDI"), None).is_err());
    }

    #[test]
    fn adoption_selectors_type_only_the_named_parents_and_keep_the_timeline_record() {
        let fixture = concat!(
            "0 HEAD\n1 GEDC\n2 VERS 7.0\n",
            "0 @I1@ INDI\n1 NAME Parent /One/\n",
            "0 @I2@ INDI\n1 NAME Parent /Two/\n",
            "0 @I3@ INDI\n1 NAME Stepchild /Example/\n",
            "1 FAMC @FB@\n2 PEDI OTHER\n3 PHRASE Biological\n",
            "1 ADOP\n2 DATE 12 OCT 1961\n2 FAMC @FA@\n3 ADOP HUSB\n2 SOUR @S1@\n3 PAGE Order 17\n",
            "0 @I4@ INDI\n1 NAME Child /Example/\n",
            "1 ADOP\n2 FAMC @FA@\n3 ADOP WIFE\n",
            "0 @I5@ INDI\n1 NAME Another /Example/\n",
            "1 ADOP\n2 FAMC @FA@\n3 ADOP BOTH\n",
            "0 @I6@ INDI\n1 NAME Only /Example/\n",
            "1 ADOP\n2 FAMC @FB@\n",
            "0 @FA@ FAM\n1 HUSB @I2@\n1 WIFE @I1@\n1 CHIL @I3@\n",
            "0 @FB@ FAM\n1 WIFE @I1@\n1 CHIL @I3@\n",
            "0 @S1@ SOUR\n1 TITL Adoption register\n0 TRLR\n",
        );
        let imported = parse(fixture, None).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let tree = &imported.family;
        let original = tree.get(3).unwrap();
        assert_eq!(original.parent_kind(1), ParentKind::Biological);
        assert_eq!(original.parent_kind(2), ParentKind::Adoptive);
        assert_eq!(original.profile.events[0].date, "12 OCT 1961");
        assert_eq!(original.profile.events[0].citations[0].locator, "Order 17");
        assert_eq!(tree.get(4).unwrap().parents, [1]);
        assert_eq!(tree.get(4).unwrap().parent_kind(1), ParentKind::Adoptive);
        assert!(tree.get(4).unwrap().profile.events[0].is_empty());
        assert_eq!(tree.get(5).unwrap().parents, [1, 2]);
        assert_eq!(tree.get(5).unwrap().parent_kind(2), ParentKind::Adoptive);
        assert_eq!(tree.get(6).unwrap().parents, [1]);
        assert_eq!(tree.get(6).unwrap().parent_kind(1), ParentKind::Adoptive);

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("adoption.gdz");
        crate::gedzip::write(tree, &file).unwrap();
        let exported = crate::gedzip::read(&file).unwrap();
        assert!(exported.warnings.is_empty(), "{:?}", exported.warnings);
        for id in 3..=6 {
            let original = tree.get(id).unwrap();
            let exported = exported.family.get(id).unwrap();
            assert_eq!(exported.parent_types, original.parent_types);
            assert_eq!(exported.profile.events, original.profile.events);
        }
    }

    #[test]
    fn contested_and_unresolved_adoption_selectors_remain_in_import_review() {
        let fixture = concat!(
            "0 HEAD\n1 GEDC\n2 VERS 5.5.1\n0 @I1@ INDI\n1 NAME Parent /Example/\n",
            "0 @I2@ INDI\n1 NAME Child /Example/\n",
            "1 FAMC @F1@\n2 STAT DISPROVEN\n",
            "1 ADOP Y\n2 FAMC @F1@\n3 ADOP HUSB\n",
            "0 @I3@ INDI\n1 NAME Other /Example/\n",
            "1 ADOP Y\n2 FAMC @F1@\n3 ADOP WIFE\n",
            "0 @I4@ INDI\n1 NAME Third /Example/\n",
            "1 FAMC @F1@\n2 PEDI BIRTH\n",
            "1 ADOP Y\n2 FAMC @F1@\n3 ADOP HUSB\n",
            "0 @F1@ FAM\n1 HUSB @I1@\n1 CHIL @I2@\n1 CHIL @I4@\n0 TRLR\n",
        );
        let imported = parse(fixture, None).unwrap();
        assert_eq!(imported.warnings.get("STAT"), Some(&1));
        assert_eq!(imported.warnings.get("ADOP"), Some(&3));
        assert_eq!(imported.warnings.get("FAMC"), Some(&3));
        assert_eq!(imported.parent_review.disproven, BTreeSet::from([2]));
        assert_eq!(
            imported.parent_review.unresolved_adoption,
            BTreeSet::from([2, 3, 4])
        );
        assert!(imported.family.get(2).unwrap().parents.is_empty());
        assert!(imported.family.get(3).unwrap().parents.is_empty());
        assert_eq!(
            imported.family.get(4).unwrap().parent_kind(1),
            ParentKind::BirthFamily
        );
    }

    #[test]
    fn imported_and_exported_pedigrees_keep_parent_types_separate() {
        let fixture = concat!(
            "0 HEAD\n1 GEDC\n2 VERS 7.0\n",
            "0 @I1@ INDI\n1 NAME Parent /One/\n",
            "0 @I2@ INDI\n1 NAME Parent /Two/\n",
            "0 @I3@ INDI\n1 NAME Parent /Three/\n",
            "0 @I4@ INDI\n1 NAME Parent /Four/\n",
            "0 @I5@ INDI\n1 NAME Child /Example/\n",
            "1 FAMC @F1@\n2 PEDI BIRTH\n",
            "1 FAMC @F2@\n2 PEDI ADOPTED\n",
            "1 FAMC @F3@\n2 PEDI OTHER\n3 PHRASE Biological\n",
            "0 @F1@ FAM\n1 HUSB @I1@\n1 WIFE @I2@\n1 CHIL @I5@\n",
            "0 @F2@ FAM\n1 HUSB @I3@\n1 CHIL @I5@\n",
            "0 @F3@ FAM\n1 HUSB @I4@\n1 CHIL @I5@\n0 TRLR\n",
        );
        let imported = parse(fixture, None).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let child = imported.family.get(5).unwrap();
        assert_eq!(child.parents, [1, 2, 3, 4]);
        assert_eq!(child.parent_kind(1), ParentKind::BirthFamily);
        assert_eq!(child.parent_kind(2), ParentKind::BirthFamily);
        assert_eq!(child.parent_kind(3), ParentKind::Adoptive);
        assert_eq!(child.parent_kind(4), ParentKind::Biological);

        let directory = tempfile::tempdir().unwrap();
        let package = directory.path().join("Typed families.gdz");
        crate::gedzip::write(&imported.family, &package).unwrap();
        let archived = crate::gedzip::read(&package).unwrap();
        assert!(archived.warnings.is_empty(), "{:?}", archived.warnings);
        assert_eq!(archived.family, imported.family);
    }
    #[test]
    fn export_round_trips_supported_data_and_distinguishes_coparents() {
        let mut family = Family::sample();
        family.partnerships.retain(|pair| *pair == [1, 2]);
        family.people[0].born = "16 March 1928".into();
        family.people[0].citations[0].quality = Some(3);
        family.people[0].citations[0].record_url =
            "https://example.org/records/1928-1#page=5".into();
        family.people[0].citations[0].transcription = "Birth entry\nSecond line".into();
        family.people[0].citations[0].note = "Check the marginal entry".into();
        family.sources[0].author = "Archive staff".into();
        family.sources[0].url = "https://example.org/catalog".into();
        family.sources[0].text = "Collection description\nSecond line".into();
        family.people[0].died = "During a spring storm".into();
        family.people[1].died = "31 APR 2014".into();
        family.people[2].profile.deceased = true;
        family.people[0].notes = "@Private journal\n\nSecond page".into();
        let mut data = Vec::new();
        write_to(&family, &mut data, false).unwrap();
        let exported = decode(&data).unwrap();
        assert!(exported.contains("2 DATE 16 MAR 1928"));
        assert!(exported.contains("2 DATE\n3 PHRASE During a spring storm"));
        assert!(exported.contains("2 DATE\n3 PHRASE 31 APR 2014"));
        assert!(exported.contains("1 DEAT Y"));
        let imported = parse(&exported, None).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        assert_eq!(imported.family.partnerships, [[1, 2]]);
        assert_eq!(imported.family.sources, family.sources);
        for (mut expected, actual) in family.people.into_iter().zip(imported.family.people) {
            expected.portrait = None;
            assert_eq!(actual, expected);
        }
    }
    #[test]
    fn individual_events_round_trip_with_native_tags_and_citations() {
        let types = [
            ("ADOP", EventKind::Adoption),
            ("CHR", EventKind::Christening),
            ("CHRA", EventKind::AdultChristening),
            ("CONF", EventKind::Confirmation),
            ("FCOM", EventKind::FirstCommunion),
            ("ORDN", EventKind::Ordination),
            ("GRAD", EventKind::Graduation),
            ("NATU", EventKind::Naturalization),
            ("CREM", EventKind::Cremation),
            ("WILL", EventKind::Will),
            ("BLES", EventKind::Blessing),
            ("BARM", EventKind::BarMitzvah),
            ("BASM", EventKind::BatMitzvah),
        ];
        let mut input = "0 HEAD\n1 GEDC\n2 VERS 7.0\n0 @I1@ INDI\n1 NAME Riley /Example/\n1 BIRT\n2 DATE 1850\n2 TYPE Registered birth\n".to_owned();
        for (index, (tag, _)) in types.iter().enumerate() {
            input.push_str(&format!("1 {tag}\n2 TYPE Record {index}\n2 DATE 3 JAN 1876\n2 PLAC Example town\n2 NOTE Original register\n2 SOUR @S1@\n3 PAGE Page {index}\n"));
        }
        input.push_str("1 NATU Y\n0 @S1@ SOUR\n1 TITL Archival collection\n0 TRLR\n");
        let imported = parse(&input, None).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let person = &imported.family.people[0];
        assert_eq!(
            person
                .event(EventKey::Primary(EventKind::Birth))
                .unwrap()
                .title,
            "Registered birth"
        );
        let events: Vec<_> = person
            .profile
            .events
            .iter()
            .filter(|event| !event.primary)
            .collect();
        assert_eq!(events.len(), types.len() + 1);
        for (index, (event, (_, kind))) in events.iter().zip(types).enumerate() {
            assert_eq!(event.kind, kind);
            assert_eq!(event.title, format!("Record {index}"));
            assert_eq!(event.date, "3 JAN 1876");
            assert_eq!(event.place, "Example town");
            assert_eq!(event.note, "Original register");
            assert_eq!(event.citations[0].locator, format!("Page {index}"));
        }
        assert!(events.last().unwrap().is_empty());

        let mut exported = Vec::new();
        write_to(&imported.family, &mut exported, false).unwrap();
        let text = decode(&exported).unwrap();
        for (tag, _) in types {
            assert!(text.contains(&format!("\n1 {tag}\n")));
        }
        assert!(text.contains("\n1 NATU Y\n"));
        assert_eq!(parse(&text, None).unwrap().family, imported.family);

        let storage = tempfile::tempdir().unwrap();
        let zip = storage.path().join("Events.gdz");
        crate::gedzip::write(&imported.family, &zip).unwrap();
        let restored = crate::gedzip::read(&zip).unwrap();
        assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
        assert_eq!(restored.family, imported.family);
    }
}
#[cfg(test)]
#[path = "gedcom_migration_tests.rs"]
mod migration_tests;
