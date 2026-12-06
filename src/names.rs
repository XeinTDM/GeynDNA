use serde::{Deserialize, Serialize};

use crate::{
    life::EventKind,
    model::{Citation, CitationScope, Person},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameKind {
    #[default]
    Other,
    Alias,
    Birth,
    Maiden,
    Married,
    Immigrant,
    Professional,
    Nickname,
    Variant,
}

impl NameKind {
    pub const ALL: [Self; 9] = [
        Self::Other,
        Self::Birth,
        Self::Maiden,
        Self::Married,
        Self::Nickname,
        Self::Alias,
        Self::Immigrant,
        Self::Professional,
        Self::Variant,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Other => "Alternate name",
            Self::Alias => "Alias",
            Self::Birth => "Birth name",
            Self::Maiden => "Maiden name",
            Self::Married => "Married name",
            Self::Immigrant => "Immigration name",
            Self::Professional => "Professional name",
            Self::Nickname => "Nickname",
            Self::Variant => "Spelling variant",
        }
    }

    pub fn gedcom_type(self) -> &'static str {
        match self {
            Self::Alias => "AKA",
            Self::Birth => "BIRTH",
            Self::Maiden => "MAIDEN",
            Self::Married => "MARRIED",
            Self::Immigrant => "IMMIGRANT",
            Self::Professional => "PROFESSIONAL",
            Self::Nickname | Self::Variant | Self::Other => "OTHER",
        }
    }

    pub fn from_gedcom(code: &str, phrase: String) -> (Self, String) {
        let kind = match code.to_ascii_uppercase().as_str() {
            "AKA" => Self::Alias,
            "BIRTH" => Self::Birth,
            "MAIDEN" => Self::Maiden,
            "MARRIED" => Self::Married,
            "IMMIGRANT" => Self::Immigrant,
            "PROFESSIONAL" => Self::Professional,
            "NICKNAME" => Self::Nickname,
            "OTHER" if phrase.eq_ignore_ascii_case("Nickname") => {
                return (Self::Nickname, String::new());
            }
            "OTHER" if phrase.eq_ignore_ascii_case("Spelling variant") => {
                return (Self::Variant, String::new());
            }
            "" | "OTHER" => Self::Other,
            _ if phrase.is_empty() => return (Self::Other, code.to_owned()),
            _ => return (Self::Other, format!("{code} · {phrase}")),
        };
        (kind, phrase)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlternateName {
    pub name: String,
    pub kind: NameKind,
    pub detail: String,
    pub note: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub citations: Vec<Citation>,
}

impl AlternateName {
    pub fn label(&self) -> &str {
        if self.detail.is_empty() {
            self.kind.label()
        } else {
            &self.detail
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NameDetails {
    pub kind: NameKind,
    pub detail: String,
    pub note: String,
}

impl NameDetails {
    pub fn is_empty(&self) -> bool {
        self.kind == NameKind::Other && self.detail.is_empty() && self.note.is_empty()
    }

    pub fn as_alternate(&self, name: String, citations: Vec<Citation>) -> AlternateName {
        AlternateName {
            name,
            kind: self.kind,
            detail: self.detail.clone(),
            note: self.note.clone(),
            citations,
        }
    }
}

impl Person {
    pub fn searchable_names(&self) -> impl Iterator<Item = (&str, &str)> {
        std::iter::once((self.details.birth_name.as_str(), "Birth name"))
            .chain(
                self.profile
                    .alternate_names
                    .iter()
                    .map(|name| (name.name.as_str(), name.label())),
            )
            .chain(
                self.profile
                    .events
                    .iter()
                    .filter(|event| {
                        event.kind == EventKind::Custom
                            && matches!(
                                event.title.as_str(),
                                "Alternate name" | "Alternate birth name"
                            )
                    })
                    .map(|event| (event.note.as_str(), event.title.as_str())),
            )
            .filter(|(name, _)| !name.trim().is_empty())
    }

    pub fn save_alternate_name(
        &mut self,
        index: Option<usize>,
        mut name: AlternateName,
    ) -> Result<(), &'static str> {
        if name.name.trim().is_empty() {
            return Err("Enter a name.");
        }
        let names = &mut self.profile.alternate_names;
        if let Some(index) = index {
            let previous = names
                .get_mut(index)
                .ok_or("This name is no longer available.")?;
            name.citations = std::mem::take(&mut previous.citations);
            *previous = name;
        } else {
            names.push(name);
        }
        Ok(())
    }

    pub fn remove_alternate_name(&mut self, index: usize) -> Result<(), &'static str> {
        if index >= self.profile.alternate_names.len() {
            return Err("This name is no longer available.");
        }
        let removed = self.profile.alternate_names.remove(index);
        let context = format!("{} · {}", removed.label(), removed.name);
        self.citations
            .extend(removed.citations.into_iter().map(|mut citation| {
                citation.scope = CitationScope::General;
                citation.note = if citation.note.is_empty() {
                    context.clone()
                } else {
                    format!("{context}\n\n{}", citation.note)
                };
                citation
            }));
        Ok(())
    }

    pub fn prefer_alternate_name(&mut self, index: usize) -> Result<(), &'static str> {
        let selected = self
            .profile
            .alternate_names
            .get_mut(index)
            .ok_or("This name is no longer available.")?;
        if selected.name.trim().is_empty() {
            return Err("Enter a name.");
        }
        if selected.name.trim() == self.name.trim() {
            return Err("This is already the display name.");
        }

        let mut previous_evidence = Vec::new();
        self.citations.retain(|citation| {
            if citation.scope == CitationScope::Name {
                previous_evidence.push(citation.clone());
                false
            } else {
                true
            }
        });
        let next = std::mem::take(selected);
        let old_name = std::mem::replace(&mut self.name, next.name);
        let old_details = std::mem::replace(
            &mut self.profile.preferred_name,
            NameDetails {
                kind: next.kind,
                detail: next.detail,
                note: next.note,
            },
        );
        *selected = old_details.as_alternate(old_name, previous_evidence);
        self.citations.extend(next.citations);
        Ok(())
    }
}
