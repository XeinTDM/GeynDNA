use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::model::{Family, PersonId};

pub const DEFAULT_DEPTH: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Ancestors,
    Descendants,
}

impl Direction {
    pub const ALL: [Self; 2] = [Self::Ancestors, Self::Descendants];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ancestors => "Ancestors",
            Self::Descendants => "Descendants",
        }
    }

    pub fn action(self) -> &'static str {
        match self {
            Self::Ancestors => "View ancestors",
            Self::Descendants => "View descendants",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lineage {
    pub root: PersonId,
    pub direction: Direction,
    pub depth: usize,
}

pub struct BranchLayout {
    pub lineage: Lineage,
    pub rows: Vec<Vec<usize>>,
    pub visible_depth: usize,
    pub has_more: bool,
}

impl Lineage {
    pub fn layout(self, family: &Family) -> Option<BranchLayout> {
        let indices: HashMap<_, _> = family
            .people
            .iter()
            .enumerate()
            .map(|(index, person)| (person.id, index))
            .collect();
        if !indices.contains_key(&self.root) {
            return None;
        }
        let children = family.children_index();
        let related = |id: PersonId| {
            let (parents, descendants): (&[PersonId], &[&crate::model::Person]) =
                match self.direction {
                    Direction::Ancestors => (&family.people[indices[&id]].parents, &[]),
                    Direction::Descendants => (
                        &[],
                        children.get(&id).map(Vec::as_slice).unwrap_or_default(),
                    ),
                };
            parents
                .iter()
                .copied()
                .chain(descendants.iter().map(|person| person.id))
        };
        let mut order = HashMap::from([(self.root, 0)]);
        let mut queue = VecDeque::from([(self.root, 0)]);
        let mut frontier = Vec::new();
        let mut farthest = 0;
        while let Some((id, depth)) = queue.pop_front() {
            farthest = depth;
            if depth == self.depth {
                frontier.push(id);
                continue;
            }
            for relative in related(id) {
                let next = order.len();
                if let std::collections::hash_map::Entry::Vacant(slot) = order.entry(relative) {
                    slot.insert(next);
                    queue.push_back((relative, depth + 1));
                }
            }
        }
        let has_more = frontier
            .into_iter()
            .any(|id| related(id).any(|relative| !order.contains_key(&relative)));
        let included: HashSet<_> = order.keys().copied().collect();
        let rows = family
            .ancestry_rows(&children, Some(&included))
            .into_iter()
            .map(|mut row| {
                row.sort_by_key(|person| order[&person.id]);
                row.into_iter().map(|person| indices[&person.id]).collect()
            })
            .collect();
        Some(BranchLayout {
            lineage: self,
            visible_depth: farthest,
            rows,
            has_more,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Person;

    #[test]
    fn branch_preserves_direct_lines_and_adds_generations_on_demand() {
        let family = Family {
            people: [
                (10, vec![]),
                (7, vec![]),
                (20, vec![10, 7]),
                (30, vec![20]),
                (31, vec![]),
                (40, vec![30, 31]),
                (42, vec![30, 31]),
                (55, vec![42]),
            ]
            .into_iter()
            .map(|(id, parents)| Person {
                id,
                parents,
                name: format!("Person {id}"),
                ..Person::default()
            })
            .collect(),
            partnerships: vec![[30, 31]],
            ..Family::default()
        };
        let ids = |layout: &BranchLayout| {
            layout
                .rows
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|&index| family.people[index].id)
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };
        let ancestry = Lineage {
            root: 40,
            direction: Direction::Ancestors,
            depth: 2,
        };
        let two = ancestry.layout(&family).unwrap();
        assert_eq!(ids(&two), [vec![31, 20], vec![30], vec![40]]);
        assert!(two.has_more);
        let three = Lineage {
            depth: 3,
            ..ancestry
        }
        .layout(&family)
        .unwrap();
        assert_eq!(ids(&three), [vec![31, 10, 7], vec![20], vec![30], vec![40]]);
        assert!(!three.has_more);

        let descendants = Lineage {
            root: 30,
            direction: Direction::Descendants,
            depth: 1,
        };
        let one = descendants.layout(&family).unwrap();
        assert_eq!(ids(&one), [vec![30], vec![40, 42]]);
        assert!(one.has_more);
        let two = Lineage {
            depth: 2,
            ..descendants
        }
        .layout(&family)
        .unwrap();
        assert_eq!(ids(&two), [vec![30], vec![40, 42], vec![55]]);
        assert!(!two.has_more);
    }

    #[test]
    fn shared_ancestors_appear_once_even_when_their_paths_have_different_lengths() {
        let family = Family {
            people: [(1, vec![]), (2, vec![1]), (3, vec![1, 2]), (4, vec![3])]
                .into_iter()
                .map(|(id, parents)| Person {
                    id,
                    parents,
                    name: format!("Person {id}"),
                    ..Person::default()
                })
                .collect(),
            ..Family::default()
        };
        let layout = Lineage {
            root: 4,
            direction: Direction::Ancestors,
            depth: 2,
        }
        .layout(&family)
        .unwrap();
        assert_eq!(layout.rows, [vec![0], vec![1], vec![2], vec![3]]);
        assert!(!layout.has_more);
    }
}
