use std::collections::{BTreeMap, BTreeSet};

use crate::{
    model::{Family, PersonId},
    relationships::ParentKind,
};

pub const CARD_WIDTH: f32 = 210.;
pub const CARD_HEIGHT: f32 = 74.;
const COLUMN: f32 = 265.;
const ROW: f32 = 94.;
const MARGIN: f32 = 25.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Person { id: PersonId, repeated: bool },
    Missing { child: PersonId },
}

pub struct Node {
    pub entry: Entry,
    pub kind: ParentKind,
    pub x: f32,
    pub y: f32,
    pub parents: Vec<usize>,
    depth: usize,
}

pub struct Pedigree {
    pub nodes: Vec<Node>,
    pub width: f32,
    pub height: f32,
    pub can_expand: bool,
}

impl Pedigree {
    pub fn new(family: &Family, root: PersonId, depth: usize) -> Option<Self> {
        let people: BTreeMap<_, _> = family
            .people
            .iter()
            .map(|person| (person.id, person))
            .collect();
        people.get(&root)?;
        let mut nodes = vec![Node::new(
            Entry::Person {
                id: root,
                repeated: false,
            },
            ParentKind::Unspecified,
            0,
        )];
        let mut seen = BTreeSet::from([root]);
        let mut can_expand = false;
        let mut index = 0;
        // Breadth-first expansion gives the closest occurrence the full subtree.
        while index < nodes.len() {
            let node = &nodes[index];
            if let Entry::Person {
                id,
                repeated: false,
            } = node.entry
            {
                let person = people[&id];
                let level = node.depth;
                if level < depth {
                    let start = nodes.len();
                    for &parent in &person.parents {
                        if people.contains_key(&parent) {
                            nodes.push(Node::new(
                                Entry::Person {
                                    id: parent,
                                    repeated: !seen.insert(parent),
                                },
                                person.parent_kind(parent),
                                level + 1,
                            ));
                        }
                    }
                    if nodes.len() - start < 2 {
                        nodes.push(Node::new(
                            Entry::Missing { child: id },
                            ParentKind::Unspecified,
                            level + 1,
                        ));
                    }
                    let end = nodes.len();
                    nodes[index].parents.extend(start..end);
                } else {
                    can_expand = true;
                }
            }
            index += 1;
        }
        let mut terminal = 0;
        place_rows(&mut nodes, 0, &mut terminal);
        let width = nodes.iter().map(|node| node.x).fold(MARGIN, f32::max) + CARD_WIDTH + MARGIN;
        let height = (terminal - 1) as f32 * ROW + CARD_HEIGHT + 2. * MARGIN;
        Some(Self {
            nodes,
            width,
            height,
            can_expand,
        })
    }
}

impl Node {
    fn new(entry: Entry, kind: ParentKind, depth: usize) -> Self {
        Self {
            entry,
            kind,
            depth,
            x: depth as f32 * COLUMN + MARGIN,
            y: 0.,
            parents: Vec::new(),
        }
    }
}

fn place_rows(nodes: &mut [Node], index: usize, terminal: &mut usize) -> f32 {
    let count = nodes[index].parents.len();
    let y = if count == 0 {
        let row = *terminal as f32 * ROW + MARGIN;
        *terminal += 1;
        row
    } else {
        let first = place_rows(nodes, nodes[index].parents[0], terminal);
        let mut last = first;
        for offset in 1..count {
            last = place_rows(nodes, nodes[index].parents[offset], terminal);
        }
        (first + last) / 2.
    };
    nodes[index].y = y;
    y
}

#[cfg(test)]
mod tests {
    use super::{CARD_HEIGHT, Entry, Pedigree};
    use crate::{
        model::{Family, Person},
        relationships::ParentKind,
    };

    #[test]
    fn pedigree_preserves_typed_parents_and_expands_the_closest_shared_ancestor() {
        let mut family = Family {
            people: [
                (1, vec![2, 3, 7]),
                (2, vec![5]),
                (3, vec![4]),
                (4, vec![6]),
                (5, vec![4]),
                (6, vec![]),
                (7, vec![]),
            ]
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
        family.people[0].set_parent_kind(7, ParentKind::Adoptive);
        let chart = Pedigree::new(&family, 1, 4).unwrap();
        let root_parents: Vec<_> = chart.nodes[0]
            .parents
            .iter()
            .map(|&index| {
                let node = &chart.nodes[index];
                (node.entry, node.kind)
            })
            .collect();
        assert_eq!(root_parents.len(), 3);
        assert!(root_parents.contains(&(
            Entry::Person {
                id: 7,
                repeated: false
            },
            ParentKind::Adoptive,
        )));
        let first = chart
            .nodes
            .iter()
            .find(|node| {
                node.entry
                    == Entry::Person {
                        id: 4,
                        repeated: false,
                    }
            })
            .unwrap();
        let repeated = chart
            .nodes
            .iter()
            .find(|node| {
                node.entry
                    == Entry::Person {
                        id: 4,
                        repeated: true,
                    }
            })
            .unwrap();
        assert!(first.x < repeated.x);
        assert!(repeated.parents.is_empty());
        assert!(first.parents.iter().any(|&parent| chart.nodes[parent].entry
            == Entry::Person {
                id: 6,
                repeated: false
            }));
        assert!(
            chart
                .nodes
                .iter()
                .any(|node| node.entry == Entry::Missing { child: 7 })
        );
        for (index, node) in chart.nodes.iter().enumerate() {
            assert!(
                chart.nodes[index + 1..]
                    .iter()
                    .all(|other| other.x != node.x || (other.y - node.y).abs() >= CARD_HEIGHT)
            );
        }
    }
}
