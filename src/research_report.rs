use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt::Write,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};

use crate::{
    life::{EventKey, GalleryPhoto},
    model::{Citation, CitationFact, Family, PersonId},
    reports::{PrintableReport, escape},
    research::{ResearchSearch, ResearchStatus},
    research_evidence::EvidenceTarget,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EvidenceRole {
    Supporting,
    Conflicting,
    Other,
    Omit,
}

impl EvidenceRole {
    pub(crate) const ALL: [Self; 4] =
        [Self::Supporting, Self::Conflicting, Self::Other, Self::Omit];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Supporting => "Supporting",
            Self::Conflicting => "Conflicting",
            Self::Other => "Other evidence",
            Self::Omit => "Omit",
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Self::Supporting => "Supporting evidence",
            Self::Conflicting => "Conflicting evidence",
            _ => self.label(),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct ResearchReportDetails {
    pub names: bool,
    pub dates: bool,
    pub places: bool,
    pub notes: bool,
}

#[derive(Clone)]
pub(crate) struct ResearchReport {
    pub question: String,
    pub conclusion: String,
    pub searches: Vec<ResearchSearch>,
    pub evidence: Vec<ReportEvidence>,
    pub citations: Vec<ReportCitation>,
    pub scans: Vec<ReportScan>,
    pub details: ResearchReportDetails,
}

#[derive(Clone)]
pub(crate) struct ReportEvidence {
    people: Vec<(usize, String)>,
    fact: String,
    alternate_name: String,
    date: String,
    place: String,
    pub citations: Vec<usize>,
    pub role: EvidenceRole,
}

impl ReportEvidence {
    pub(crate) fn caption(&self, details: &ResearchReportDetails) -> String {
        let people = self
            .people
            .iter()
            .map(|(number, name)| {
                if details.names {
                    name.clone()
                } else {
                    format!("Person {number}")
                }
            })
            .collect::<Vec<_>>()
            .join(" & ");
        [
            people.as_str(),
            &self.fact,
            if details.names {
                &self.alternate_name
            } else {
                ""
            },
            if details.dates { &self.date } else { "" },
            if details.places { &self.place } else { "" },
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

#[derive(Clone)]
pub(crate) struct ReportCitation {
    pub reference: String,
    pub link: Option<(String, &'static str)>,
    pub transcription: String,
    pub note: String,
    pub scans: Vec<usize>,
}

#[derive(Clone)]
pub(crate) struct ReportScan {
    pub title: String,
    pub image: crate::photo::Portrait,
    pub include: bool,
}

impl ResearchReport {
    pub(crate) fn from_task(
        family: &Family,
        person: PersonId,
        task_id: u64,
    ) -> Result<Self, &'static str> {
        let task = family
            .get(person)
            .and_then(|person| person.research_task(task_id))
            .filter(|task| task.status == ResearchStatus::Resolved)
            .ok_or("Choose a saved, resolved research task.")?;
        let mut report = Self {
            question: task.question.clone(),
            conclusion: task
                .conclusion
                .as_ref()
                .map_or_else(String::new, |conclusion| conclusion.text.clone()),
            searches: task.searches.clone(),
            evidence: Vec::new(),
            citations: Vec::new(),
            scans: Vec::new(),
            details: ResearchReportDetails::default(),
        };
        let conclusion = task
            .conclusion
            .as_ref()
            .map_or(&[][..], |conclusion| &conclusion.evidence);
        let supporting: HashSet<_> = conclusion.iter().copied().collect();
        let mut seen = HashSet::new();
        let mut people = HashMap::new();
        let mut citations = HashMap::new();
        let mut scans = HashMap::new();
        for &link in conclusion
            .iter()
            .chain(&task.links)
            .filter(|&&link| seen.insert(link))
        {
            let role = if supporting.contains(&link) {
                EvidenceRole::Supporting
            } else {
                EvidenceRole::Other
            };
            let mut item = ReportEvidence {
                people: Vec::new(),
                fact: String::new(),
                alternate_name: String::new(),
                date: String::new(),
                place: String::new(),
                citations: Vec::new(),
                role,
            };
            let Some(target) = family.resolve_research_evidence(link) else {
                item.fact = "Linked evidence is unavailable".into();
                report.evidence.push(item);
                continue;
            };
            let (id, fact) = match target {
                EvidenceTarget::Person(id) => (id, None),
                EvidenceTarget::Event(id, key) => (id, Some(CitationFact::Event(key))),
                EvidenceTarget::Citation(target, _) => (target.person, Some(target.fact)),
            };
            let Some(person) = family.get(id) else {
                continue;
            };
            let participants = match fact {
                Some(CitationFact::Event(EventKey::Relationship(index))) => family
                    .relationship_event(id, index)
                    .map(|event| event.participants.as_slice()),
                _ => None,
            };
            for participant in participants.unwrap_or(std::slice::from_ref(&id)) {
                if let Some(person) = family.get(*participant) {
                    let next = people.len() + 1;
                    let number = *people.entry(*participant).or_insert(next);
                    item.people.push((number, person.name.clone()));
                }
            }
            let mut related: Vec<&Citation> = Vec::new();
            match fact {
                Some(CitationFact::Event(key)) => {
                    if let Some(event) = family.profile_event(person, key) {
                        item.fact = event.kind.label().to_owned();
                        item.date = event.date;
                        item.place = event.place;
                    }
                    if matches!(target, EvidenceTarget::Event(..)) {
                        related.extend(
                            family
                                .event_citations(id, key)
                                .map(|(_, citation)| citation),
                        );
                    }
                }
                Some(CitationFact::AlternateName(index)) => {
                    item.fact = "Alternate name".into();
                    if let Some(name) = person.profile.alternate_names.get(index) {
                        item.alternate_name = name.name.clone();
                    }
                }
                None => {
                    item.fact = "Profile".into();
                    item.date = person.lifespan();
                    item.place.clone_from(&person.place);
                }
                Some(CitationFact::Profile) => {}
            }
            if let EvidenceTarget::Citation(target, index) = target
                && let Some(citation) = family.citation_at(target, index)
            {
                if item.fact.is_empty() {
                    item.fact = citation.scope.label().to_owned();
                }
                related.push(citation);
            }
            for citation in related {
                let Some(source) = family.source(citation.source) else {
                    continue;
                };
                let index = *citations
                    .entry(citation as *const Citation)
                    .or_insert_with(|| {
                        let cited_scan = source.citation_scan(citation);
                        let pages = source
                            .documents
                            .iter()
                            .enumerate()
                            .filter(|(index, _)| {
                                citation.scan_id.is_empty() || cited_scan == Some(*index)
                            })
                            .map(|(index, scan)| {
                                *scans.entry((source.id, index)).or_insert_with(|| {
                                    let scan_index = report.scans.len();
                                    report.scans.push(ReportScan {
                                        title: scan_title(&source.title, index, scan),
                                        image: scan.display_image().clone(),
                                        include: false,
                                    });
                                    scan_index
                                })
                            })
                            .collect();
                        let index = report.citations.len();
                        report.citations.push(ReportCitation {
                            reference: [
                                &source.title,
                                &source.author,
                                &source.publication,
                                &citation.locator,
                            ]
                            .into_iter()
                            .filter(|part| !part.is_empty())
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join(" · "),
                            link: citation
                                .web_link(Some(source))
                                .map(|(url, label)| (url.to_owned(), label)),
                            transcription: citation.transcription.clone(),
                            note: citation.note.clone(),
                            scans: pages,
                        });
                        index
                    });
                item.citations.push(index);
            }
            report.evidence.push(item);
        }
        Ok(report)
    }

    pub(crate) fn included_citations(&self) -> BTreeSet<usize> {
        self.evidence
            .iter()
            .filter(|item| item.role != EvidenceRole::Omit)
            .flat_map(|item| item.citations.iter().copied())
            .collect()
    }

    pub(crate) fn available_scans(&self, citations: &BTreeSet<usize>) -> BTreeSet<usize> {
        citations
            .iter()
            .flat_map(|&index| self.citations[index].scans.iter().copied())
            .collect()
    }

    pub(crate) fn printable(&self) -> PrintableReport {
        let citations = self.included_citations();
        let scans = self.available_scans(&citations);
        let numbers: HashMap<_, _> = citations
            .iter()
            .enumerate()
            .map(|(index, &id)| (id, index + 1))
            .collect();
        let cite = |out: &mut String, ids: &BTreeSet<usize>| {
            for &id in ids {
                let number = numbers[&id];
                write!(out, r##" <a class="claim-citation" href="#citation-{number}" aria-label="Citation {number}">[{number}]</a>"##).unwrap();
            }
        };
        let mut out = String::new();
        write!(out, r#"<article class="report-page"><header><div><p class="kicker">Research report</p><h1>{}</h1></div></header>"#, escape(&self.question)).unwrap();
        out.push_str("<section><h2>Conclusion</h2><p class=\"research-prose\">");
        if self.conclusion.trim().is_empty() {
            out.push_str("No conclusion recorded.");
        } else {
            out.push_str(&escape(&self.conclusion));
            let supporting = self
                .evidence
                .iter()
                .filter(|item| item.role == EvidenceRole::Supporting)
                .flat_map(|item| item.citations.iter().copied())
                .collect();
            cite(&mut out, &supporting);
        }
        out.push_str("</p></section>");
        for role in [
            EvidenceRole::Supporting,
            EvidenceRole::Conflicting,
            EvidenceRole::Other,
        ] {
            let mut items = self
                .evidence
                .iter()
                .filter(|item| item.role == role)
                .peekable();
            if items.peek().is_none() {
                continue;
            }
            write!(
                out,
                "<section><h2>{}</h2><ul class=\"research-evidence\">",
                role.heading()
            )
            .unwrap();
            for item in items {
                write!(out, "<li>{}", escape(&item.caption(&self.details))).unwrap();
                cite(&mut out, &item.citations.iter().copied().collect());
                out.push_str("</li>");
            }
            out.push_str("</ul></section>");
        }
        if !self.searches.is_empty() {
            out.push_str("<section><h2>Search history</h2><ul class=\"research-evidence\">");
            for search in &self.searches {
                write!(
                    out,
                    "<li><strong>{}</strong> · {}",
                    escape(&search.collection),
                    search.outcome.label()
                )
                .unwrap();
                if !search.date_range.is_empty() {
                    write!(out, " · {}", escape(&search.date_range)).unwrap();
                }
                if self.details.notes && !search.notes.is_empty() {
                    write!(
                        out,
                        "<p class=\"research-prose\">{}</p>",
                        escape(&search.notes)
                    )
                    .unwrap();
                }
                out.push_str("</li>");
            }
            out.push_str("</ul></section>");
        }
        if !citations.is_empty() {
            out.push_str("<section><h2>Citations</h2><ol class=\"citations\">");
            for index in citations {
                let citation = &self.citations[index];
                write!(
                    out,
                    r#"<li class="citation" id="citation-{}">{}"#,
                    numbers[&index],
                    escape(&citation.reference)
                )
                .unwrap();
                if let Some((url, label)) = &citation.link {
                    write!(
                        out,
                        r#" · <a href="{}" rel="noreferrer">{label}</a>"#,
                        escape(url)
                    )
                    .unwrap();
                }
                for &scan in &citation.scans {
                    if self.scans[scan].include {
                        write!(out, r##" · <a href="#scan-{}">View scan</a>"##, scan + 1).unwrap();
                    }
                }
                if self.details.notes {
                    for (label, text) in [
                        ("Transcription", &citation.transcription),
                        ("Citation note", &citation.note),
                    ] {
                        if !text.is_empty() {
                            write!(
                                out,
                                "<p class=\"research-prose\"><strong>{label}</strong> · {}</p>",
                                escape(text)
                            )
                            .unwrap();
                        }
                    }
                }
                out.push_str("</li>");
            }
            out.push_str("</ol></section>");
        }
        if scans.iter().any(|&index| self.scans[index].include) {
            out.push_str("<section><h2>Scans</h2>");
            for index in scans {
                let scan = &self.scans[index];
                if scan.include {
                    write!(out, r#"<figure id="scan-{}" class="research-scan"><img src="data:image/jpeg;base64,{}" alt="{}"><figcaption>{}</figcaption></figure>"#,
                        index + 1, STANDARD.encode(scan.image.jpeg()), escape(&scan.title), escape(&scan.title)).unwrap();
                }
            }
            out.push_str("</section>");
        }
        out.push_str("<footer>Geyn</footer></article>");
        PrintableReport::research(out)
    }
}

fn scan_title(source: &str, index: usize, scan: &GalleryPhoto) -> String {
    let title = if scan.title.is_empty() {
        "Untitled scan"
    } else {
        &scan.title
    };
    format!("{source} · {} · {title}", index + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        life::EventKind,
        model::CitationTarget,
        research::{ResearchConclusion, ResearchTask, SearchOutcome},
    };

    #[test]
    fn exports_numbered_evidence_and_selected_pages_without_hidden_details() {
        let mut family = Family::sample();
        family.people[0].name = "Private name".into();
        family.people[0].place = "Private birthplace".into();
        family.people[0].citations.clear();
        family.sources[0].title = "Register <verified>".into();
        family.sources[0].publication.clear();
        let image = family.people[0].portrait.clone().unwrap();
        family.sources[0].documents = ["Neighboring page", "Cited page"]
            .into_iter()
            .enumerate()
            .map(|(index, title)| GalleryPhoto {
                scan_id: index.to_string(),
                title: title.into(),
                image: image.clone(),
                details: Default::default(),
            })
            .collect();
        let key = EventKey::Primary(EventKind::Birth);
        let target = CitationTarget::event(1, key);
        let mut family = family
            .with_citation(
                target,
                None,
                Citation {
                    source: 1,
                    scan_id: "1".into(),
                    locator: "Page 17, entry 24".into(),
                    record_url: "https://example.test/record?book=1&entry=24".into(),
                    transcription: "Private transcript".into(),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let primary = family
            .link_research_evidence(EvidenceTarget::Event(1, key))
            .unwrap();
        let direct = family
            .link_research_evidence(EvidenceTarget::Citation(target, 0))
            .unwrap();
        let alternate = family
            .link_research_evidence(EvidenceTarget::Person(2))
            .unwrap();
        family.people[0]
            .save_research_task(ResearchTask {
                question: "Which date is supported? <check>".into(),
                status: ResearchStatus::Resolved,
                conclusion: Some(ResearchConclusion {
                    text: "The register is stronger evidence.".into(),
                    evidence: vec![primary, direct],
                }),
                links: vec![primary, alternate],
                searches: vec![ResearchSearch {
                    collection: "Civil index".into(),
                    date_range: "1925–1935".into(),
                    outcome: SearchOutcome::NoResult,
                    notes: "Private search note".into(),
                }],
                ..Default::default()
            })
            .unwrap();
        let mut report = ResearchReport::from_task(&family, 1, 1).unwrap();
        assert_eq!(report.citations.len(), 1);
        assert_eq!(report.scans.len(), 1);
        assert!(report.scans[0].title.contains("Cited page"));
        report.evidence[2].role = EvidenceRole::Conflicting;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("research.html");
        report.printable().write(&path).unwrap();
        let html = std::fs::read_to_string(&path).unwrap();
        for expected in [
            "Which date is supported? &lt;check&gt;",
            "The register is stronger evidence.",
            "Conflicting evidence",
            "No result · 1925–1935",
            "Register &lt;verified&gt; · Page 17, entry 24",
            "book=1&amp;entry=24",
            "href=\"#citation-1\"",
            "id=\"citation-1\"",
        ] {
            assert!(html.contains(expected), "{expected}");
        }
        assert_eq!(html.matches("id=\"citation-1\"").count(), 1);
        for hidden in [
            "Private name",
            "Private birthplace",
            "Private transcript",
            "Private search note",
            "data:image/jpeg;base64,",
        ] {
            assert!(!html.contains(hidden), "{hidden}");
        }
        report.details.names = true;
        report.details.places = true;
        report.details.notes = true;
        report.scans[0].include = true;
        let path = folder.path().join("with-page.html");
        report.printable().write(&path).unwrap();
        let html = std::fs::read_to_string(&path).unwrap();
        for expected in [
            "Private name",
            "Private birthplace",
            "Private transcript",
            "Private search note",
            "Cited page",
            "href=\"#scan-1\"",
            "data:image/jpeg;base64,",
        ] {
            assert!(html.contains(expected), "{expected}");
        }
        assert!(!html.contains("Neighboring page"));
        report.evidence[0].role = EvidenceRole::Omit;
        report.evidence[1].role = EvidenceRole::Omit;
        assert!(report.included_citations().is_empty());
        assert!(
            report
                .available_scans(&report.included_citations())
                .is_empty()
        );
    }
}
