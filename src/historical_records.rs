use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    life::{GalleryPhoto, event_span, is_web_url},
    model::{Citation, CitationScope, CitationTarget, Family, Person, SourceRecord},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Archive {
    #[default]
    FamilySearch,
    NationalArchives,
}

impl Archive {
    pub const ALL: [Self; 2] = [Self::FamilySearch, Self::NationalArchives];

    pub fn label(self) -> &'static str {
        match self {
            Self::FamilySearch => "FamilySearch",
            Self::NationalArchives => "The National Archives (UK)",
        }
    }
}

#[derive(Default)]
pub struct ArchiveQuery<'a> {
    pub given: &'a str,
    pub surname: &'a str,
    pub birth: &'a str,
    pub birthplace: &'a str,
    pub death: &'a str,
    pub death_place: &'a str,
    pub keywords: &'a str,
    pub record_years: &'a str,
}

impl ArchiveQuery<'_> {
    pub fn url(&self, archive: Archive) -> Result<Url, &'static str> {
        let mut url = match archive {
            Archive::FamilySearch => {
                if [self.given, self.surname, self.birthplace, self.death_place]
                    .iter()
                    .all(|value| value.trim().is_empty())
                {
                    return Err("Enter a name or place to search.");
                }
                Url::parse("https://www.familysearch.org/en/search/record/results").unwrap()
            }
            Archive::NationalArchives => {
                if self.keywords.trim().is_empty() {
                    return Err("Enter keywords to search for in Discovery.");
                }
                Url::parse("https://discovery.nationalarchives.gov.uk/advancedsearch/search")
                    .unwrap()
            }
        };
        let mut pairs = url.query_pairs_mut();
        let mut add = |key, value: &str| {
            let value = value.trim();
            if !value.is_empty() {
                pairs.append_pair(key, value);
            }
        };
        match archive {
            Archive::FamilySearch => {
                add("q.givenName", self.given);
                add("q.surname", self.surname);
                add("q.birthLikePlace", self.birthplace);
                add("q.deathLikePlace", self.death_place);
                let (birth_from, birth_to) = search_years(self.birth)?;
                let (death_from, death_to) = search_years(self.death)?;
                add("q.birthLikeDate.from", &birth_from);
                add("q.birthLikeDate.to", &birth_to);
                add("q.deathLikeDate.from", &death_from);
                add("q.deathLikeDate.to", &death_to);
            }
            Archive::NationalArchives => {
                add("_aq", self.keywords);
                let (from, to) = search_years(self.record_years)?;
                add("_dss", "range");
                add("_sd", &from);
                add("_ed", &to);
            }
        }
        drop(pairs);
        Ok(url)
    }
}

pub fn search_years(value: &str) -> Result<(String, String), &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Ok((String::new(), String::new()));
    }
    let (from, to) = value.split_once('-').unwrap_or((value, value));
    let year = |value: &str| {
        let value = value.trim();
        (value.len() <= 4 && value.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| value.parse::<u16>().ok())
            .flatten()
            .filter(|&year| year != 0)
    };
    match (year(from), year(to)) {
        (Some(from), Some(to)) if from <= to => Ok((from.to_string(), to.to_string())),
        _ => Err("Enter a year or an ordered range such as 1850-1860."),
    }
}

pub fn suggested_years(date: &str) -> String {
    let Some((from, to)) = event_span(date) else {
        return String::new();
    };
    if from.0 == to.0 {
        from.0.to_string()
    } else if from.0 > 1 && to.0 < 9999 && from < to {
        format!("{}-{}", from.0, to.0)
    } else {
        String::new()
    }
}

pub fn name_variants(person: &Person) -> Vec<(String, String)> {
    let mut variants = Vec::new();
    for (name, kind) in
        std::iter::once((person.name.as_str(), "Display name")).chain(person.searchable_names())
    {
        let name = name.trim();
        if !name.is_empty() && !variants.iter().any(|(value, _)| value == name) {
            variants.push((name.to_owned(), kind.to_owned()));
        }
    }
    variants
}

pub fn split_name(name: &str) -> (&str, &str) {
    name.rsplit_once(char::is_whitespace).unwrap_or(("", name))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordLead {
    pub archive: Archive,
    pub url: String,
    pub locator: String,
}

impl RecordLead {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !is_web_url(&self.url) {
            return Err("Enter the full HTTP or HTTPS address of the record.");
        }
        if self.locator.trim().is_empty() {
            return Err("Enter a page or record reference.");
        }
        Ok(())
    }
}

impl Person {
    pub fn record_leads(&self, task: Option<u64>) -> Option<&[RecordLead]> {
        match task {
            Some(id) => self
                .research_task(id)
                .map(|task| task.record_leads.as_slice()),
            None => Some(&self.profile.record_leads),
        }
    }

    pub fn save_record_lead(
        &mut self,
        task: Option<u64>,
        lead: RecordLead,
    ) -> Result<(), &'static str> {
        lead.validate()?;
        if let Some(id) = task {
            let task = self
                .profile
                .research
                .iter_mut()
                .find(|task| task.id == id)
                .ok_or("This research task is no longer available.")?;
            insert_lead(&mut task.record_leads, lead)?;
            task.updated_at = chrono::Utc::now().timestamp();
            return Ok(());
        }
        insert_lead(&mut self.profile.record_leads, lead)
    }
}

fn insert_lead(leads: &mut Vec<RecordLead>, lead: RecordLead) -> Result<(), &'static str> {
    if leads.contains(&lead) {
        return Err("That lead is already saved here.");
    }
    leads.push(lead);
    Ok(())
}

impl Family {
    pub fn with_reviewed_record(
        &self,
        lead: &RecordLead,
        title: String,
        transcription: String,
        scan: Option<GalleryPhoto>,
        approved: &[(CitationTarget, CitationScope)],
    ) -> Result<Self, String> {
        lead.validate()?;
        if approved.is_empty() {
            return Err("Select at least one fact supported by the record.".into());
        }
        let source = SourceRecord {
            title,
            publication: lead.archive.label().into(),
            url: lead.url.clone(),
            ..Default::default()
        };
        let mut candidate = self.clone();
        let source_index = match candidate
            .sources
            .iter()
            .position(|existing| existing.same_record_as(&source))
        {
            Some(index) => index,
            None => {
                let index = candidate.sources.len();
                candidate.update_source(source)?;
                index
            }
        };
        let source = &mut candidate.sources[source_index];
        let source_id = source.id;
        let mut scan_id = String::new();
        if let Some(scan) = scan {
            let index = source
                .documents
                .iter()
                .position(|existing| existing.image == scan.image)
                .unwrap_or_else(|| {
                    source.documents.push(scan);
                    source.documents.len() - 1
                });
            let document = &mut source.documents[index];
            if document.scan_id.is_empty() {
                let mut id = [0; 16];
                getrandom::fill(&mut id).map_err(|error| error.to_string())?;
                document.scan_id = format!("{:032x}", u128::from_be_bytes(id));
            }
            scan_id.clone_from(&document.scan_id);
        }
        for &(target, scope) in approved {
            let citation = Citation {
                source: source_id,
                scope: target.fixed_scope().unwrap_or(scope),
                locator: lead.locator.clone(),
                record_url: lead.url.clone(),
                scan_id: scan_id.clone(),
                transcription: transcription.clone(),
                ..Default::default()
            };
            let citations = candidate.target_citations_mut(target)?;
            if !citations.iter().any(|existing| {
                existing.source == citation.source
                    && existing.scope == citation.scope
                    && existing.locator == citation.locator
                    && existing.record_url == citation.record_url
                    && existing.scan_id == citation.scan_id
                    && existing.transcription == citation.transcription
            }) {
                citations.push(citation);
            }
        }
        candidate.validate()?;
        Ok(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        life::{EventKey, EventKind},
        research::ResearchTask,
    };

    fn lead() -> RecordLead {
        RecordLead {
            archive: Archive::FamilySearch,
            url: "https://example.org/records/123".into(),
            locator: "Volume 4, page 18".into(),
        }
    }

    #[test]
    fn archive_queries_preserve_reviewed_names_dates_and_places() {
        let query = ArchiveQuery {
            given: " Éva & Maria ",
            surname: "Lind+Åberg",
            birth: "1820-1825",
            birthplace: "Uppsala, Sverige",
            keywords: "Éva Lind & charter",
            record_years: "1845",
            ..Default::default()
        };
        let family_search = query.url(Archive::FamilySearch).unwrap();
        let fields: std::collections::BTreeMap<_, _> = family_search.query_pairs().collect();
        assert_eq!(fields["q.givenName"], "Éva & Maria");
        assert_eq!(fields["q.surname"], "Lind+Åberg");
        assert_eq!(fields["q.birthLikeDate.from"], "1820");
        assert_eq!(fields["q.birthLikeDate.to"], "1825");
        assert_eq!(fields["q.birthLikePlace"], "Uppsala, Sverige");
        assert!(!fields.contains_key("q.deathLikePlace"));
        let discovery = query.url(Archive::NationalArchives).unwrap();
        let fields: std::collections::BTreeMap<_, _> = discovery.query_pairs().collect();
        assert_eq!(fields["_aq"], "Éva Lind & charter");
        assert_eq!(fields["_sd"], "1845");
        assert_eq!(fields["_ed"], "1845");
        assert!(search_years("1900-1800").is_err());
        assert_eq!(suggested_years("BET 1820 AND 1825"), "1820-1825");
    }

    #[test]
    fn profile_and_task_leads_survive_serialization_and_merge() {
        let mut person = Person {
            name: "Éva Lind".into(),
            ..Default::default()
        };
        person.details.birth_name = "Éva Åberg".into();
        assert_eq!(name_variants(&person)[1].0, "Éva Åberg");
        person
            .save_research_task(ResearchTask {
                question: "Find the baptism".into(),
                ..Default::default()
            })
            .unwrap();
        person.save_record_lead(None, lead()).unwrap();
        person.save_record_lead(Some(1), lead()).unwrap();
        assert!(person.save_record_lead(Some(1), lead()).is_err());
        assert!(person.save_record_lead(Some(2), lead()).is_err());
        person.validate_research().unwrap();
        let saved = serde_json::to_string(&person).unwrap();
        let restored: Person = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored, person);
        assert_eq!(restored.record_leads(None).unwrap(), [lead()]);
        assert_eq!(restored.record_leads(Some(1)).unwrap(), [lead()]);
        let mut other = Person::default();
        other.merge_research_from(&restored).unwrap();
        assert_eq!(other.record_leads(Some(1)).unwrap(), [lead()]);
        assert!(other.record_leads(None).unwrap().is_empty());
    }

    #[test]
    fn a_review_links_the_scan_and_transcription_only_to_approved_facts() {
        let tree = Family::sample();
        let person = tree
            .people
            .iter()
            .find(|person| person.portrait.is_some() && !person.born.is_empty())
            .unwrap();
        let id = person.id;
        let scan = GalleryPhoto {
            scan_id: String::new(),
            title: "Page 18".into(),
            image: person.portrait.clone().unwrap(),
            details: Default::default(),
        };
        let approved = [
            (
                CitationTarget::event(id, EventKey::Primary(EventKind::Birth)),
                CitationScope::General,
            ),
            (CitationTarget::person(id), CitationScope::Name),
        ];
        let save = |tree: &Family, approved: &[_]| {
            tree.with_reviewed_record(
                &lead(),
                "Baptism register".into(),
                "Born 3 May.".into(),
                Some(scan.clone()),
                approved,
            )
        };
        assert!(save(&tree, &[]).is_err());
        let reviewed = save(&tree, &approved).unwrap();
        let source = reviewed.sources.last().unwrap();
        let citations: Vec<_> = reviewed
            .get(id)
            .unwrap()
            .all_citations()
            .filter(|citation| citation.source == source.id)
            .collect();
        assert_eq!(citations.len(), 2);
        assert_eq!(citations[0].scope, CitationScope::Birth);
        assert_eq!(citations[1].scope, CitationScope::Name);
        for citation in citations {
            assert_eq!(citation.locator, lead().locator);
            assert_eq!(citation.record_url, lead().url);
            assert_eq!(citation.transcription, "Born 3 May.");
            assert!(!citation.scan_id.is_empty());
            assert_eq!(citation.scan_id, source.documents[0].scan_id);
        }
        assert_eq!(
            save(&reviewed, &approved).unwrap().get(id),
            reviewed.get(id)
        );
        assert_eq!(
            save(&reviewed, &approved).unwrap().sources,
            reviewed.sources
        );
    }
}
