use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::model::{Family, Person, PersonId};

const TAG_LIMIT: usize = 24;
const TAG_LENGTH: usize = 36;

pub const PRESET_GROUPS: &[(&str, &[&str])] = &[
    (
        "Family and relationships",
        &[
            "Direct ancestor",
            "Adopted into family",
            "Adopted out of family",
            "Never married",
            "No children",
            "Multiple spouses",
            "Orphaned",
        ],
    ),
    (
        "Life history",
        &[
            "Military service",
            "Immigrant",
            "Died young",
            "Enslaved person",
            "Indentured servant",
            "Nobility",
        ],
    ),
    (
        "Pregnancy and birth",
        &["Abortion", "Miscarriage", "Stillbirth"],
    ),
    (
        "DNA and research",
        &[
            "DNA match",
            "Common DNA ancestor",
            "Researching",
            "Needs evidence",
            "Conflicting evidence",
            "Verified",
        ],
    ),
];

pub fn tag_key(value: &str) -> String {
    value.trim().nfc().flat_map(char::to_lowercase).collect()
}

pub fn preset_matches(label: &str, terms: &[&str]) -> bool {
    let aliases = match label {
        "Military service" => "soldier solider veteran armed forces army navy air force",
        "Never married" => "unmarried single",
        "No children" => "childless",
        "Adopted into family" | "Adopted out of family" => "adoption",
        "Abortion" => "termination of pregnancy",
        "Miscarriage" => "pregnancy loss",
        "Stillbirth" => "stillborn pregnancy loss",
        _ => "",
    };
    let name = tag_key(label);
    terms
        .iter()
        .all(|term| name.contains(term) || aliases.contains(term))
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagMatch {
    #[default]
    Any,
    All,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TagFilter {
    pub keys: BTreeSet<String>,
    pub rule: TagMatch,
}

impl TagFilter {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn matches(&self, person: &Person) -> bool {
        if self.keys.is_empty() {
            return true;
        }
        let tags = person.profile.tags.iter().map(|tag| tag_key(tag));
        match self.rule {
            TagMatch::Any => tags.into_iter().any(|tag| self.keys.contains(&tag)),
            TagMatch::All => {
                if self.keys.len() > person.profile.tags.len() {
                    return false;
                }
                let tags: HashSet<_> = tags.collect();
                self.keys.iter().all(|key| tags.contains(key))
            }
        }
    }
}
fn checked_label(value: &str) -> Result<&str, &'static str> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > TAG_LENGTH {
        return Err("Enter a tag between 1 and 36 characters.");
    }
    Ok(value)
}

impl Person {
    pub fn add_tag(&mut self, value: &str) -> Result<(), &'static str> {
        let label = checked_label(value)?;
        let key = tag_key(label);
        if self.profile.tags.iter().any(|tag| tag_key(tag) == key) {
            return Err("This tag already exists.");
        }
        self.push_new_tag(label)
    }

    fn push_new_tag(&mut self, label: &str) -> Result<(), &'static str> {
        if self.profile.tags.len() >= TAG_LIMIT {
            return Err("A profile can have up to 24 tags.");
        }
        self.profile.tags.push(label.to_owned());
        Ok(())
    }
}

pub struct TagEntry {
    pub key: String,
    pub label: String,
    pub people: Vec<PersonId>,
}

pub fn index(family: &Family) -> Vec<TagEntry> {
    let mut entries = BTreeMap::<String, TagEntry>::new();
    for person in &family.people {
        for tag in &person.profile.tags {
            let key = tag_key(tag);
            if key.is_empty() {
                continue;
            }
            let entry = entries.entry(key.clone()).or_insert_with(|| TagEntry {
                key,
                label: tag.trim().to_owned(),
                people: Vec::new(),
            });
            if entry.people.last() != Some(&person.id) {
                entry.people.push(person.id);
            }
        }
    }
    entries.into_values().collect()
}

impl Family {
    pub fn tag_people(&self, ids: &HashSet<PersonId>, value: &str) -> Result<Self, String> {
        if ids.is_empty() {
            return Err("Select at least one person.".into());
        }
        let key = tag_key(value);
        let label = self
            .people
            .iter()
            .flat_map(|person| &person.profile.tags)
            .find(|tag| !key.is_empty() && tag_key(tag) == key)
            .map_or_else(|| checked_label(value), |tag| Ok(tag.trim()))?;
        let mut next = self.clone();
        let mut found = 0;
        for person in next
            .people
            .iter_mut()
            .filter(|person| ids.contains(&person.id))
        {
            found += 1;
            if person.profile.tags.iter().any(|tag| tag_key(tag) == key) {
                continue;
            }
            person
                .push_new_tag(label)
                .map_err(|error| format!("{} · {error}", person.name))?;
        }
        if found != ids.len() {
            return Err(
                "Someone selected is no longer in the tree. Review the selection and try again."
                    .into(),
            );
        }
        Ok(next)
    }

    pub fn rename_tag(&self, from: &str, value: &str) -> Result<Self, &'static str> {
        let label = checked_label(value)?;
        let to = tag_key(label);
        let mut next = self.clone();
        let mut found = false;
        for person in &mut next.people {
            if !person.profile.tags.iter().any(|tag| tag_key(tag) == from) {
                continue;
            }
            found = true;
            let mut retained = false;
            person.profile.tags.retain_mut(|tag| {
                let key = tag_key(tag);
                if key != from && key != to {
                    return true;
                }
                if retained {
                    return false;
                }
                label.clone_into(tag);
                retained = true;
                true
            });
        }
        found
            .then_some(next)
            .ok_or("This tag is no longer in the tree.")
    }

    pub fn remove_tag(&self, key: &str) -> Result<Self, &'static str> {
        let mut next = self.clone();
        let mut found = false;
        for person in &mut next.people {
            let count = person.profile.tags.len();
            person.profile.tags.retain(|tag| tag_key(tag) != key);
            found |= count != person.profile.tags.len();
        }
        found
            .then_some(next)
            .ok_or("This tag is no longer in the tree.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_filter_matches_exact_tag_keys_with_any_or_all() {
        let mut person = Person::default();
        person.profile.tags = vec![
            " Census checked ".into(),
            "CENSUS CHECKED".into(),
            "DNA match".into(),
        ];
        let mut filter = TagFilter {
            keys: BTreeSet::from(["census checked".into(), "birth verified".into()]),
            rule: TagMatch::Any,
        };
        assert!(filter.matches(&person));
        filter.rule = TagMatch::All;
        assert!(!filter.matches(&person));
        filter.keys.insert("dna match".into());
        person.profile.tags.push("Birth verified".into());
        assert!(filter.matches(&person));
        filter.keys = BTreeSet::from(["census".into()]);
        assert!(!filter.matches(&person));
    }

    #[test]
    fn rename_combines_spellings_and_preserves_every_other_tag() {
        let mut family = Family::sample();
        family.people[0].profile.tags = vec!["DNA Match".into(), "Census".into(), "Matches".into()];
        family.people[1].profile.tags = vec![" dna match ".into(), "DNA match".into()];
        family.people[2].profile.tags = vec!["Matches".into()];
        let before = index(&family);
        assert_eq!(
            before
                .iter()
                .find(|tag| tag.key == "dna match")
                .unwrap()
                .people,
            [1, 2]
        );
        let revised = family.rename_tag("dna match", "Matches").unwrap();
        let after = index(&revised);
        assert_eq!(
            after
                .iter()
                .find(|tag| tag.key == "matches")
                .unwrap()
                .people,
            [1, 2, 3]
        );
        assert_eq!(revised.get(1).unwrap().profile.tags, ["Matches", "Census"]);
        assert_eq!(revised.get(2).unwrap().profile.tags, ["Matches"]);
        let cleaned = revised.remove_tag("matches").unwrap();
        assert_eq!(cleaned.get(1).unwrap().profile.tags, ["Census"]);
        assert!(cleaned.get(2).unwrap().profile.tags.is_empty());
        assert_eq!(cleaned.sources, family.sources);
    }

    #[test]
    fn batch_assign_respects_existing_tags_and_rejects_an_invalid_selection() {
        let mut family = Family::sample();
        family.people[0].profile.tags = vec!["État civil".into()];
        let selected = HashSet::from([1, 2]);
        let updated = family.tag_people(&selected, "E\u{301}TAT CIVIL").unwrap();
        assert_eq!(updated.get(1).unwrap().profile.tags, ["État civil"]);
        assert_eq!(updated.get(2).unwrap().profile.tags, ["État civil"]);
        assert_eq!(index(&updated)[0].people, [1, 2]);
        assert!(family.tag_people(&HashSet::from([1, 99]), "Birth").is_err());
        family.people[1].profile.tags = (1..=24).map(|id| format!("Tag {id}")).collect();
        let error = family.tag_people(&selected, "Birth").unwrap_err();
        assert!(error.contains("Evelyn"));
        assert_eq!(family.get(1).unwrap().profile.tags, ["État civil"]);
    }
}
