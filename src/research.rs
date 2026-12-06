use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{life::is_web_url, model::Person, research_evidence::ResearchEvidence};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResearchStatus {
    #[default]
    Open,
    InProgress,
    Resolved,
    NoResult,
}

impl ResearchStatus {
    pub const ALL: [Self; 4] = [Self::Open, Self::InProgress, Self::Resolved, Self::NoResult];

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "To do",
            Self::InProgress => "In progress",
            Self::Resolved => "Resolved",
            Self::NoResult => "No result",
        }
    }

    pub fn is_open(self) -> bool {
        matches!(self, Self::Open | Self::InProgress)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResearchTask {
    pub id: u64,
    pub question: String,
    pub status: ResearchStatus,
    pub notes: String,
    pub url: String,
    pub updated_at: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub record_leads: Vec<crate::historical_records::RecordLead>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<ResearchEvidence>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub searches: Vec<ResearchSearch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conclusion: Option<ResearchConclusion>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchOutcome {
    #[default]
    Found,
    NoResult,
}

impl SearchOutcome {
    pub const ALL: [Self; 2] = [Self::Found, Self::NoResult];

    pub fn label(self) -> &'static str {
        match self {
            Self::Found => "Found a result",
            Self::NoResult => "No result",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResearchSearch {
    pub collection: String,
    pub date_range: String,
    pub outcome: SearchOutcome,
    pub notes: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchConclusion {
    pub text: String,
    pub evidence: Vec<ResearchEvidence>,
}

impl ResearchTask {
    fn validate(&self) -> Result<(), &'static str> {
        for lead in &self.record_leads {
            lead.validate()?;
        }
        if self.question.trim().is_empty() {
            return Err("Enter a research question or task.");
        }
        if !self.url.is_empty() && !is_web_url(&self.url) {
            return Err("Enter a complete HTTP or HTTPS address.");
        }
        if self
            .searches
            .iter()
            .any(|search| search.collection.trim().is_empty())
        {
            return Err("Enter a collection for each search.");
        }
        if self
            .conclusion
            .as_ref()
            .is_some_and(|conclusion| conclusion.text.trim().is_empty())
        {
            return Err("Enter a conclusion for the selected evidence.");
        }
        Ok(())
    }

    fn same_work(&self, other: &Self) -> bool {
        self.question == other.question
            && self.status == other.status
            && self.notes == other.notes
            && self.url == other.url
            && self.record_leads == other.record_leads
            && self.links == other.links
            && self.searches == other.searches
            && self.conclusion == other.conclusion
    }

    pub fn update_evidence(
        &mut self,
        update: impl Fn(ResearchEvidence) -> Option<ResearchEvidence>,
    ) {
        fn update_links(
            links: &mut Vec<ResearchEvidence>,
            update: impl Fn(ResearchEvidence) -> Option<ResearchEvidence>,
        ) {
            let mut seen = std::collections::HashSet::new();
            *links = links
                .iter()
                .copied()
                .filter_map(update)
                .filter(|link| seen.insert(*link))
                .collect();
        }
        update_links(&mut self.links, &update);
        if let Some(conclusion) = &mut self.conclusion {
            update_links(&mut conclusion.evidence, update);
        }
    }
}

impl Person {
    pub fn validate_research(&self) -> Result<(), &'static str> {
        for lead in &self.profile.record_leads {
            lead.validate()?;
        }
        let mut ids = BTreeSet::new();
        for task in &self.profile.research {
            task.validate()?;
            if task.id == 0 || !ids.insert(task.id) {
                return Err("Research task IDs must be unique within a profile.");
            }
        }
        Ok(())
    }

    pub fn research_task(&self, id: u64) -> Option<&ResearchTask> {
        self.profile.research.iter().find(|task| task.id == id)
    }

    pub fn save_research_task(&mut self, mut task: ResearchTask) -> Result<(), &'static str> {
        task.validate()?;
        if task.id == 0 {
            task.id = self
                .profile
                .research
                .iter()
                .map(|task| task.id)
                .max()
                .unwrap_or_default()
                .checked_add(1)
                .ok_or("This profile has run out of research task IDs.")?;
            self.profile.research.push(task);
        } else {
            let previous = self
                .profile
                .research
                .iter_mut()
                .find(|previous| previous.id == task.id)
                .ok_or("This research task is no longer available.")?;
            *previous = task;
        }
        Ok(())
    }

    pub fn remove_research_task(&mut self, id: u64) -> Result<(), &'static str> {
        let index = self
            .profile
            .research
            .iter()
            .position(|task| task.id == id)
            .ok_or("This research task is no longer available.")?;
        self.profile.research.remove(index);
        Ok(())
    }

    pub fn merge_research_from(&mut self, other: &Self) -> Result<(), &'static str> {
        for incoming in &other.profile.research {
            if let Some(existing) = self
                .profile
                .research
                .iter_mut()
                .find(|task| task.same_work(incoming))
            {
                existing.updated_at = existing.updated_at.max(incoming.updated_at);
            } else {
                let mut task = incoming.clone();
                task.id = 0;
                self.save_research_task(task)?;
            }
        }
        Ok(())
    }
}
