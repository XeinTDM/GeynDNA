use std::collections::HashMap;

use crate::{
    model::{Family, PersonId},
    person_search::search_key,
};

pub struct Groups {
    groups: Vec<Group>,
    by_person: HashMap<PersonId, usize>,
}

pub struct Group {
    pub representative: usize,
    pub member_count: usize,
    pub rows: Vec<Vec<usize>>,
}

impl Groups {
    pub fn new(family: &Family, rows: &[Vec<usize>]) -> Self {
        let indices: HashMap<_, _> = family
            .people
            .iter()
            .enumerate()
            .map(|(index, person)| (person.id, index))
            .collect();
        let mut neighbors = vec![Vec::new(); family.people.len()];
        let mut connect = |first: usize, second: usize| {
            neighbors[first].push(second);
            neighbors[second].push(first);
        };
        for (index, person) in family.people.iter().enumerate() {
            for parent in &person.parents {
                connect(index, indices[parent]);
            }
        }
        for [first, second] in &family.partnerships {
            connect(indices[first], indices[second]);
        }

        let mut groups = Vec::new();
        let mut membership = vec![None; family.people.len()];
        let mut pending = Vec::new();
        for index in 0..family.people.len() {
            if membership[index].is_some() {
                continue;
            }
            let group = groups.len();
            let mut member_count = 0;
            pending.push(index);
            membership[index] = Some(group);
            while let Some(member) = pending.pop() {
                member_count += 1;
                for &neighbor in &neighbors[member] {
                    if membership[neighbor].is_none() {
                        membership[neighbor] = Some(group);
                        pending.push(neighbor);
                    }
                }
            }
            groups.push(Group {
                representative: index,
                member_count,
                rows: Vec::new(),
            });
        }
        let mut latest_depth = vec![None; groups.len()];
        for (depth, row) in rows.iter().enumerate() {
            for &index in row {
                let group = membership[index].expect("each person belongs to a family group");
                let layout = &mut groups[group];
                if latest_depth[group] != Some(depth) {
                    if latest_depth[group].is_none() {
                        layout.representative = index;
                    }
                    layout.rows.push(Vec::new());
                    latest_depth[group] = Some(depth);
                }
                layout.rows.last_mut().unwrap().push(index);
            }
        }
        groups.sort_by_cached_key(|group| {
            let person = &family.people[group.representative];
            (
                std::cmp::Reverse(group.member_count),
                search_key(&person.name),
                person.id,
            )
        });
        let by_person = groups
            .iter()
            .enumerate()
            .flat_map(|(group, layout)| {
                layout
                    .rows
                    .iter()
                    .flatten()
                    .map(move |&index| (family.people[index].id, group))
            })
            .collect();
        Self { groups, by_person }
    }

    pub fn len(&self) -> usize {
        self.groups.len()
    }

    pub fn with_person(&self, id: PersonId) -> Option<&Group> {
        self.by_person.get(&id).map(|&index| &self.groups[index])
    }

    pub fn matching<'a>(&'a self, family: &Family, query: &str) -> Vec<(&'a Group, usize)> {
        let query = search_key(query);
        self.groups
            .iter()
            .filter_map(|group| {
                let matches = |index: usize| {
                    let person = &family.people[index];
                    std::iter::once(person.name.as_str())
                        .chain(std::iter::once(person.details.birth_name.as_str()))
                        .chain(
                            person
                                .profile
                                .alternate_names
                                .iter()
                                .map(|name| name.name.as_str()),
                        )
                        .any(|name| search_key(name).contains(&query))
                };
                if query.is_empty() || matches(group.representative) {
                    Some((group, group.representative))
                } else {
                    group
                        .rows
                        .iter()
                        .flatten()
                        .copied()
                        .find(|&index| matches(index))
                        .map(|hit| (group, hit))
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Person, names::AlternateName};

    #[test]
    fn groups_follow_parent_and_partner_links_and_search_any_member() {
        let mut family = Family {
            people: [
                (10, "Aiden", vec![]),
                (20, "Beth", vec![10]),
                (21, "Cleo", vec![]),
                (42, "Dante", vec![21]),
                (31, "Ellis", vec![]),
            ]
            .into_iter()
            .map(|(id, name, parents)| Person {
                id,
                name: name.into(),
                parents,
                ..Person::default()
            })
            .collect(),
            partnerships: vec![[20, 21]],
            ..Family::default()
        };
        family.people[3]
            .profile
            .alternate_names
            .push(AlternateName {
                name: "Danté Garcia".into(),
                ..Default::default()
            });
        let groups = Groups::new(&family, &family.generation_indices());
        assert_eq!(groups.len(), 2);
        assert_eq!(groups.with_person(20).unwrap().member_count, 4);
        assert_eq!(groups.with_person(31).unwrap().member_count, 1);
        let results = groups.matching(&family, "dante garcia");
        assert_eq!(results.len(), 1);
        assert_eq!(family.people[results[0].0.representative].id, 10);
        assert_eq!(family.people[results[0].1].id, 42);
        family.partnerships.clear();
        let split = Groups::new(&family, &family.generation_indices());
        assert_eq!(split.len(), 3);
        assert_eq!(split.with_person(42).unwrap().member_count, 2);
        assert!(split.with_person(500).is_none());
    }
}
