use crate::model::{Family, PersonId};

pub struct RemovalImpact {
    pub name: String,
    pub parents: Vec<String>,
    pub children: Vec<String>,
    pub partners: Vec<String>,
    pub events: usize,
    pub shared_events_kept: usize,
    pub photos: usize,
    pub research_tasks: usize,
}

impl Family {
    pub fn removal_impact(&self, id: PersonId) -> Result<RemovalImpact, &'static str> {
        let person = self
            .get(id)
            .ok_or("This person is no longer in the tree.")?;
        let (shared, personal) =
            self.relationship_events_for(id)
                .fold((0, 0), |(shared, personal), (_, event)| {
                    if event.participants.len() > 1 {
                        (shared + 1, personal)
                    } else {
                        (shared, personal + 1)
                    }
                });
        Ok(RemovalImpact {
            name: person.name.clone(),
            parents: person
                .parents
                .iter()
                .filter_map(|&id| self.get(id))
                .map(|relative| relative.name.clone())
                .collect(),
            children: self
                .children_of(id)
                .map(|relative| relative.name.clone())
                .collect(),
            partners: self
                .partners_of(id)
                .map(|relative| relative.name.clone())
                .collect(),
            events: person.timeline().len() + personal,
            shared_events_kept: shared,
            photos: person.profile.photos.len() + usize::from(person.portrait.is_some()),
            research_tasks: person.profile.research.len(),
        })
    }

    pub fn without_person(&self, id: PersonId) -> Result<Self, &'static str> {
        self.get(id)
            .ok_or("This person is no longer in the tree.")?;
        let mut family = self.clone();
        family.people.retain(|person| person.id != id);
        for person in &mut family.people {
            person.parents.retain(|&parent| parent != id);
            person.parent_types.remove(&id);
        }
        family.partnerships.retain(|pair| !pair.contains(&id));
        family.relationship_events.retain_mut(|record| {
            record.participants.retain(|&participant| participant != id);
            !record.participants.is_empty()
        });
        family
            .review_dismissals
            .retain(|key| key.person != id && key.related != Some(id));
        family.reserve_removed_person_ids(self);
        family.validate()?;
        Ok(family)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        life::{EventKind, LifeEvent, RelationshipEvent},
        model::{Citation, Person},
        relationships::ParentKind,
        review::{FindingKind, ReviewKey},
    };

    #[test]
    fn removing_one_person_keeps_shared_records_and_surviving_links() {
        let mut family = Family::sample();
        family.people[2].set_parent_kind(1, ParentKind::Biological);
        family.people[5].set_parent_kind(3, ParentKind::Adoptive);
        family.people[5].set_parent_kind(4, ParentKind::Biological);
        family.review_dismissals.push(ReviewKey {
            person: 3,
            related: Some(4),
            kind: FindingKind::PossibleDuplicate,
            evidence: "example".into(),
        });
        let shared_event = LifeEvent {
            kind: EventKind::Marriage,
            date: "1986".into(),
            citations: vec![Citation {
                source: 1,
                locator: "Page 7".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        family.relationship_events.extend([
            RelationshipEvent {
                participants: vec![3, 4],
                event: shared_event.clone(),
            },
            RelationshipEvent {
                participants: vec![3],
                event: LifeEvent {
                    kind: EventKind::MarriageLicense,
                    date: "1985".into(),
                    ..Default::default()
                },
            },
        ]);
        let impact = family.removal_impact(3).unwrap();
        assert_eq!(impact.parents.len(), 2);
        assert_eq!(impact.children.len(), 2);
        assert_eq!(impact.partners.len(), 1);
        assert_eq!(impact.shared_events_kept, 1);

        let revised = family.without_person(3).unwrap();
        assert_eq!(revised.people.len(), family.people.len() - 1);
        assert!(revised.get(3).is_none());
        assert_eq!(revised.get(6).unwrap().parents, [4]);
        assert_eq!(
            revised.get(6).unwrap().parent_kind(4),
            ParentKind::Biological
        );
        assert!(!revised.get(6).unwrap().parent_types.contains_key(&3));
        assert!(!revised.partnerships.contains(&[3, 4]));
        assert_eq!(revised.relationship_events.len(), 1);
        assert_eq!(revised.relationship_events[0].participants, [4]);
        assert_eq!(revised.relationship_events[0].event, shared_event);
        assert_eq!(revised.sources, family.sources);
        assert!(revised.review_dismissals.is_empty());
        assert!(revised.without_person(3).is_err());
    }

    #[test]
    fn removing_a_person_does_not_recycle_their_id_after_reopening() {
        let family = Family::sample().without_person(8).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tree.json");
        crate::storage::save_json(&family, &path, false).unwrap();
        let reopened = Family::load(&path).unwrap();
        let (_, new_id) = reopened
            .with_person(
                Person {
                    name: "New person".into(),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(new_id, 9);
    }
}
