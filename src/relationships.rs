use serde::{Deserialize, Serialize};

use crate::model::{Family, Gender, Person, PersonId, RelativeKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParentKind {
    #[default]
    Unspecified,
    BirthFamily,
    Biological,
    Adoptive,
    Foster,
    Guardian,
    Step,
    Sealing,
}

impl ParentKind {
    pub const ALL: [Self; 8] = [
        Self::Unspecified,
        Self::BirthFamily,
        Self::Biological,
        Self::Adoptive,
        Self::Foster,
        Self::Guardian,
        Self::Step,
        Self::Sealing,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Unspecified => "Unspecified",
            Self::BirthFamily => "Family at birth",
            Self::Biological => "Biological",
            Self::Adoptive => "Adoptive",
            Self::Foster => "Foster family",
            Self::Guardian => "Guardian",
            Self::Step => "Stepfamily",
            Self::Sealing => "Sealing",
        }
    }

    pub fn as_gedcom(self) -> Option<(&'static str, Option<&'static str>)> {
        Some(match self {
            Self::Unspecified => return None,
            Self::BirthFamily => ("BIRTH", None),
            Self::Adoptive => ("ADOPTED", None),
            Self::Foster => ("FOSTER", None),
            Self::Sealing => ("SEALING", None),
            Self::Biological | Self::Guardian | Self::Step => ("OTHER", Some(self.label())),
        })
    }

    pub fn from_gedcom(code: &str, phrase: &str) -> Option<Self> {
        match code {
            "BIRTH" => Some(Self::BirthFamily),
            "ADOPTED" => Some(Self::Adoptive),
            "FOSTER" => Some(Self::Foster),
            "SEALING" => Some(Self::Sealing),
            "OTHER" => [Self::Biological, Self::Guardian, Self::Step]
                .into_iter()
                .find(|kind| kind.label().eq_ignore_ascii_case(phrase)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BiologicalSibling {
    Full,
    Half(PersonId),
}

pub struct SiblingRelationship {
    pub shared_parent: PersonId,
    pub shared_count: usize,
    pub biological: Option<BiologicalSibling>,
}

impl SiblingRelationship {
    pub fn label(&self) -> &'static str {
        match self.biological {
            Some(BiologicalSibling::Full) => "Full sibling",
            Some(BiologicalSibling::Half(_)) => "Half-sibling",
            None => "Sibling",
        }
    }
}

impl Person {
    pub fn sibling_relationship(&self, other: &Self) -> Option<SiblingRelationship> {
        if self.id == other.id {
            return None;
        }
        let mut common = self
            .parents
            .iter()
            .copied()
            .filter(|id| other.parents.contains(id));
        let shared_parent = common.next()?;
        let shared_count = 1 + common.count();
        let biological = self
            .biological_parent_pair()
            .zip(other.biological_parent_pair())
            .and_then(|(first, second)| {
                let mut shared = first.into_iter().filter(|parent| second.contains(parent));
                match (shared.next(), shared.next()) {
                    (Some(_), Some(_)) => Some(BiologicalSibling::Full),
                    (Some(parent), None) => Some(BiologicalSibling::Half(parent)),
                    _ => None,
                }
            });
        Some(SiblingRelationship {
            shared_parent,
            shared_count,
            biological,
        })
    }

    fn biological_parent_pair(&self) -> Option<[PersonId; 2]> {
        let mut parents = self
            .parents
            .iter()
            .copied()
            .filter(|&id| self.parent_kind(id) == ParentKind::Biological);
        let pair = [parents.next()?, parents.next()?];
        parents.next().is_none().then_some(pair)
    }

    pub fn parent_kind(&self, parent: PersonId) -> ParentKind {
        self.parent_types.get(&parent).copied().unwrap_or_default()
    }

    pub fn set_parent_kind(&mut self, parent: PersonId, kind: ParentKind) {
        if kind == ParentKind::Unspecified {
            self.parent_types.remove(&parent);
        } else {
            self.parent_types.insert(parent, kind);
        }
    }
}

impl RelativeKind {
    pub const ALL: [Self; 3] = [Self::Parent, Self::Child, Self::Partner];

    pub fn label(self) -> &'static str {
        match self {
            Self::Parent => "Parent",
            Self::Child => "Child",
            Self::Partner => "Partner",
        }
    }

    pub fn person_label(self, gender: Gender) -> &'static str {
        match (self, gender) {
            (Self::Parent, Gender::Female) => "Mother",
            (Self::Parent, Gender::Male) => "Father",
            (Self::Child, Gender::Female) => "Daughter",
            (Self::Child, Gender::Male) => "Son",
            _ => self.label(),
        }
    }

    pub fn parent_and_child(
        self,
        anchor: PersonId,
        other: PersonId,
    ) -> Option<(PersonId, PersonId)> {
        match self {
            Self::Parent => Some((other, anchor)),
            Self::Child => Some((anchor, other)),
            Self::Partner => None,
        }
    }
}

#[derive(Clone, Copy)]
pub enum LinkChange {
    Attach(ParentKind),
    Update(ParentKind),
    Detach,
}

impl Family {
    pub fn with_link(
        &self,
        anchor: PersonId,
        other: PersonId,
        relative: RelativeKind,
        change: LinkChange,
    ) -> Result<Self, &'static str> {
        if anchor == other || self.get(anchor).is_none() || self.get(other).is_none() {
            return Err("Choose two different people from this tree.");
        }
        let mut family = self.clone();
        if let Some((parent, child)) = relative.parent_and_child(anchor, other) {
            let child = family
                .people
                .iter_mut()
                .find(|person| person.id == child)
                .ok_or("This child is no longer available.")?;
            let position = child.parents.iter().position(|&id| id == parent);
            match (change, position) {
                (LinkChange::Attach(kind), None) => {
                    child.parents.push(parent);
                    child.set_parent_kind(parent, kind);
                }
                (LinkChange::Update(kind), Some(_)) => child.set_parent_kind(parent, kind),
                (LinkChange::Detach, Some(index)) => {
                    child.parents.remove(index);
                    child.parent_types.remove(&parent);
                }
                (LinkChange::Attach(_), Some(_)) => {
                    return Err("These people are already linked as parent and child.");
                }
                _ => return Err("This parent link is no longer available."),
            }
        } else {
            let mut pair = [anchor, other];
            pair.sort_unstable();
            let position = family
                .partnerships
                .iter()
                .position(|&partners| partners == pair);
            match (change, position) {
                (LinkChange::Attach(_), None) => family.partnerships.push(pair),
                (LinkChange::Attach(_), Some(_)) => {
                    return Err("These people are already linked as partners.");
                }
                (LinkChange::Detach, Some(index)) => {
                    family.partnerships.remove(index);
                    // Keep the relationship evidence on both profiles when the link is removed.
                    let mut retained = Vec::new();
                    family.relationship_events.retain(|record| {
                        if record.event.kind.relationship_tag().is_some()
                            && record.participants == pair
                        {
                            retained.push(record.event.clone());
                            false
                        } else {
                            true
                        }
                    });
                    for person in family
                        .people
                        .iter_mut()
                        .filter(|person| pair.contains(&person.id))
                    {
                        person.profile.events.extend(retained.iter().cloned());
                    }
                }
                _ => return Err("This partner link is no longer available."),
            }
        }
        family.validate()?;
        Ok(family)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_kind_requires_two_explicit_biological_parents_on_both_profiles() {
        let person = |id, parents: Vec<PersonId>| Person {
            id,
            parents,
            name: format!("Person {id}"),
            ..Default::default()
        };
        let mut first = person(10, vec![1, 2]);
        let mut second = person(11, vec![1, 3]);
        let sibling = first.sibling_relationship(&second).unwrap();
        assert_eq!(sibling.shared_count, 1);
        assert_eq!(sibling.shared_parent, 1);
        assert_eq!(sibling.biological, None);

        for id in [1, 2] {
            first.set_parent_kind(id, ParentKind::Biological);
        }
        second.set_parent_kind(1, ParentKind::Biological);
        second.set_parent_kind(3, ParentKind::Adoptive);
        assert_eq!(
            first.sibling_relationship(&second).unwrap().label(),
            "Sibling"
        );
        second.set_parent_kind(3, ParentKind::Biological);
        assert_eq!(
            first.sibling_relationship(&second).unwrap().biological,
            Some(BiologicalSibling::Half(1))
        );
        second.parents = vec![2, 1];
        second.set_parent_kind(3, ParentKind::Unspecified);
        second.set_parent_kind(2, ParentKind::Biological);
        let sibling = first.sibling_relationship(&second).unwrap();
        assert_eq!(sibling.shared_count, 2);
        assert_eq!(sibling.biological, Some(BiologicalSibling::Full));
        assert!(first.sibling_relationship(&first).is_none());
        assert!(first.sibling_relationship(&person(12, vec![4])).is_none());
    }
    use crate::{
        life::{EventKind, LifeEvent},
        model::CitationTarget,
    };

    #[test]
    fn existing_links_reject_cycles_and_keep_other_parent_types() {
        let start = Family::sample();
        let changed = start
            .with_link(
                3,
                5,
                RelativeKind::Parent,
                LinkChange::Attach(ParentKind::Adoptive),
            )
            .unwrap();
        assert_eq!(changed.get(3).unwrap().parents, [1, 2, 5]);
        assert_eq!(changed.get(3).unwrap().parent_kind(5), ParentKind::Adoptive);
        assert!(
            changed
                .with_link(
                    3,
                    5,
                    RelativeKind::Parent,
                    LinkChange::Attach(ParentKind::Adoptive)
                )
                .is_err()
        );
        assert!(
            changed
                .with_link(
                    1,
                    3,
                    RelativeKind::Parent,
                    LinkChange::Attach(ParentKind::Biological)
                )
                .is_err()
        );
        assert!(
            changed
                .with_link(
                    1,
                    1,
                    RelativeKind::Partner,
                    LinkChange::Attach(ParentKind::Unspecified)
                )
                .is_err()
        );

        let changed = changed
            .with_link(
                5,
                3,
                RelativeKind::Child,
                LinkChange::Update(ParentKind::Guardian),
            )
            .unwrap();
        assert_eq!(changed.get(3).unwrap().parent_kind(5), ParentKind::Guardian);
        let changed = changed
            .with_link(
                3,
                1,
                RelativeKind::Parent,
                LinkChange::Update(ParentKind::Biological),
            )
            .unwrap();
        let removed = changed
            .with_link(5, 3, RelativeKind::Child, LinkChange::Detach)
            .unwrap();
        let child = removed.get(3).unwrap();
        assert_eq!(child.parents, [1, 2]);
        assert_eq!(child.parent_kind(1), ParentKind::Biological);
        assert!(!child.parent_types.contains_key(&5));
        assert_eq!(removed.people.len(), start.people.len());
    }

    #[test]
    fn removing_partner_links_preserves_shared_history_as_personal_events() {
        let start = Family::sample();
        let added = start
            .with_relationship_event(
                1,
                None,
                Some(2),
                Some(LifeEvent {
                    kind: EventKind::Marriage,
                    date: "1952".into(),
                    ..Default::default()
                }),
            )
            .unwrap();
        let citation = crate::model::Citation {
            source: 1,
            locator: "Register 4".into(),
            ..Default::default()
        };
        let cited = added
            .with_citation(
                CitationTarget::event(1, crate::life::EventKey::Relationship(0)),
                None,
                citation.clone(),
                None,
            )
            .unwrap();
        let unlinked = cited
            .with_link(2, 1, RelativeKind::Partner, LinkChange::Detach)
            .unwrap();
        assert!(unlinked.relationship_events.is_empty());
        assert!(unlinked.partners_of(1).next().is_none());
        assert_eq!(unlinked.get(3).unwrap().parents, [1, 2]);
        for id in [1, 2] {
            let person = unlinked.get(id).unwrap();
            let event = person.profile.events.last().unwrap();
            assert_eq!(event.kind, EventKind::Marriage);
            assert_eq!(event.citations, vec![citation.clone()]);
        }
        let mut bytes = Vec::new();
        crate::gedcom::write_to(&unlinked, &mut bytes, false).unwrap();
        let text = crate::gedcom::decode(&bytes).unwrap();
        let imported =
            crate::gedcom::parse_with_media(&text, |_, _| Err("No media in this fixture.".into()))
                .unwrap();
        assert!(imported.family.partners_of(1).next().is_none());
        assert_eq!(
            imported
                .family
                .get(2)
                .unwrap()
                .profile
                .events
                .last()
                .unwrap()
                .citations,
            vec![citation]
        );
    }
}
