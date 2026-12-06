use std::collections::{HashMap, HashSet, VecDeque, hash_map::Entry};

use serde::{Deserialize, Serialize};

use crate::{
    model::{Family, Person, PersonId},
    relationships::{BiologicalSibling, ParentKind},
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkScope {
    Recorded,
    Biological,
}

impl LinkScope {
    fn includes(self, kind: ParentKind) -> bool {
        self == Self::Recorded || kind == ParentKind::Biological
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Parent(ParentKind),
    Child(ParentKind),
    Partner,
}

impl Link {
    pub fn label(self) -> &'static str {
        match self {
            Self::Parent(_) => "Parent",
            Self::Child(_) => "Child",
            Self::Partner => "Partner",
        }
    }

    pub fn parent_type(self) -> Option<ParentKind> {
        match self {
            Self::Parent(kind) | Self::Child(kind) if kind != ParentKind::Unspecified => Some(kind),
            _ => None,
        }
    }

    fn reversed(self) -> Self {
        match self {
            Self::Parent(kind) => Self::Child(kind),
            Self::Child(kind) => Self::Parent(kind),
            Self::Partner => Self::Partner,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub person: PersonId,
    pub link_to_next: Option<Link>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Partner,
    CoParents,
    FamilyLinks,
    Ancestor(usize),
    Descendant(usize),
    Sibling,
    HalfSibling,
    ParentsSibling(usize),
    SiblingsDescendant(usize),
    Cousin { degree: usize, removed: usize },
}

impl Relation {
    pub fn label(self) -> String {
        match self {
            Self::Partner => "Partners".into(),
            Self::CoParents => "Co-parents".into(),
            Self::FamilyLinks => "Connected through family links".into(),
            Self::Ancestor(depth) => line_label(depth, "Parent", "Grandparent"),
            Self::Descendant(depth) => line_label(depth, "Child", "Grandchild"),
            Self::Sibling => "Siblings".into(),
            Self::HalfSibling => "Half-siblings".into(),
            Self::ParentsSibling(depth) => match depth {
                2 => "Aunt or uncle".into(),
                3 => "Great-aunt or great-uncle".into(),
                depth => format!("Sibling of a direct ancestor {} generations up", depth - 1),
            },
            Self::SiblingsDescendant(depth) => match depth {
                2 => "Niece or nephew".into(),
                3 => "Grandniece or grandnephew".into(),
                depth => format!("Descendant of a sibling ({} generations down)", depth - 1),
            },
            Self::Cousin { degree, removed } => {
                let degree = match degree {
                    1 => "First".into(),
                    2 => "Second".into(),
                    3 => "Third".into(),
                    n => ordinal(n),
                };
                match removed {
                    0 => format!("{degree} cousins"),
                    1 => format!("{degree} cousins once removed"),
                    2 => format!("{degree} cousins twice removed"),
                    n => format!("{degree} cousins {n} times removed"),
                }
            }
        }
    }
}

fn line_label(depth: usize, first: &str, second: &str) -> String {
    match depth {
        1 => first.to_owned(),
        2 => second.to_owned(),
        3 => format!("Great-{}", second.to_lowercase()),
        4..=6 => format!(
            "Great-{}{}",
            "great-".repeat(depth - 3),
            second.to_lowercase()
        ),
        depth => format!("{} × great-{}", depth - 2, second.to_lowercase()),
    }
}

fn ordinal(n: usize) -> String {
    let suffix = if matches!(n % 100, 11..=13) {
        "th"
    } else {
        match n % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        }
    };
    format!("{n}{suffix}")
}

fn relation(a: usize, b: usize) -> Relation {
    match (a, b) {
        (a, 0) => Relation::Ancestor(a),
        (0, b) => Relation::Descendant(b),
        (1, 1) => Relation::Sibling,
        (a, 1) => Relation::ParentsSibling(a),
        (1, b) => Relation::SiblingsDescendant(b),
        (a, b) => Relation::Cousin {
            degree: a.min(b) - 1,
            removed: a.abs_diff(b),
        },
    }
}

#[derive(Clone, Copy)]
struct Visit {
    distance: usize,
    ways: u64,
    previous: Option<(PersonId, Link)>,
}

struct Traversal {
    visited: HashMap<PersonId, Visit>,
}

impl Traversal {
    fn path(&self, destination: PersonId) -> Option<Vec<Step>> {
        let mut current = destination;
        let mut steps = vec![Step {
            person: current,
            link_to_next: None,
        }];
        while let Some((previous, link)) = self.visited.get(&current)?.previous {
            steps.push(Step {
                person: previous,
                link_to_next: Some(link),
            });
            current = previous;
        }
        steps.reverse();
        Some(steps)
    }
}

#[derive(Clone, Copy)]
pub struct CommonAncestor {
    pub person: PersonId,
    pub first_distance: usize,
    pub second_distance: usize,
    pub first_paths: u64,
    pub second_paths: u64,
    half_sibling: bool,
}

impl CommonAncestor {
    pub fn relation(self) -> Relation {
        if self.half_sibling {
            Relation::HalfSibling
        } else {
            relation(self.first_distance, self.second_distance)
        }
    }
}

pub struct Connection {
    pub relation: Relation,
    pub path: Vec<Step>,
}

pub struct RelationshipResult {
    pub common: Vec<CommonAncestor>,
    pub family_link: Option<Connection>,
    first: Traversal,
    second: Traversal,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceChoice {
    Connection,
    Ancestor(PersonId),
}

pub struct ChosenPath {
    pub relation: Relation,
    pub steps: Vec<Step>,
}

impl RelationshipResult {
    pub fn path(&self, choice: TraceChoice) -> Option<ChosenPath> {
        match choice {
            TraceChoice::Connection => {
                let connection = self.family_link.as_ref()?;
                Some(ChosenPath {
                    relation: connection.relation,
                    steps: connection.path.clone(),
                })
            }
            TraceChoice::Ancestor(id) => {
                let ancestor = self.common.iter().find(|ancestor| ancestor.person == id)?;
                let (mut steps, mut second) = self.lines(id)?;
                let mut last = steps.pop()?;
                second.pop()?;
                for step in second.into_iter().rev() {
                    last.link_to_next = step.link_to_next.map(Link::reversed);
                    steps.push(last);
                    last = Step {
                        person: step.person,
                        link_to_next: None,
                    };
                }
                steps.push(last);
                Some(ChosenPath {
                    relation: ancestor.relation(),
                    steps,
                })
            }
        }
    }
    pub fn lines(&self, ancestor: PersonId) -> Option<(Vec<Step>, Vec<Step>)> {
        Some((self.first.path(ancestor)?, self.second.path(ancestor)?))
    }
}

pub fn find(
    family: &Family,
    first: PersonId,
    second: PersonId,
    scope: LinkScope,
) -> Option<RelationshipResult> {
    let people: HashMap<_, _> = family
        .people
        .iter()
        .map(|person| (person.id, person))
        .collect();
    if first == second || !people.contains_key(&first) || !people.contains_key(&second) {
        return None;
    }
    let parents = |id| parent_links(people[&id], scope);
    let first_tree = traverse(first, None, parents);
    let second_tree = traverse(second, None, parents);
    let common: HashSet<_> = first_tree
        .visited
        .keys()
        .copied()
        .filter(|id| second_tree.visited.contains_key(id))
        .collect();
    // Above a shared ancestor, every included parent is shared too. Filter those inherited matches.
    let inherited: HashSet<_> = common
        .iter()
        .flat_map(|&id| parent_links(people[&id], scope))
        .map(|(id, _)| id)
        .collect();
    let sibling = people[&first].sibling_relationship(people[&second]);
    let mut common: Vec<_> = common
        .difference(&inherited)
        .map(|&id| CommonAncestor {
            person: id,
            first_distance: first_tree.visited[&id].distance,
            second_distance: second_tree.visited[&id].distance,
            first_paths: first_tree.visited[&id].ways,
            second_paths: second_tree.visited[&id].ways,
            half_sibling: first_tree.visited[&id].distance == 1
                && second_tree.visited[&id].distance == 1
                && sibling
                    .as_ref()
                    .and_then(|relationship| relationship.biological)
                    == Some(BiologicalSibling::Half(id)),
        })
        .collect();
    common.sort_by_cached_key(|ancestor| {
        (
            ancestor.first_distance + ancestor.second_distance,
            ancestor.first_distance.max(ancestor.second_distance),
            people[&ancestor.person].name.to_lowercase(),
            ancestor.person,
        )
    });
    let family_link = if scope != LinkScope::Recorded {
        None
    } else if family
        .partnerships
        .iter()
        .any(|pair| pair.contains(&first) && pair.contains(&second))
    {
        Some(Connection {
            relation: Relation::Partner,
            path: vec![
                Step {
                    person: first,
                    link_to_next: Some(Link::Partner),
                },
                Step {
                    person: second,
                    link_to_next: None,
                },
            ],
        })
    } else if let Some(child) = family
        .children_of(first)
        .filter(|child| child.parents.contains(&second))
        .min_by_key(|child| child.id)
    {
        Some(Connection {
            relation: Relation::CoParents,
            path: vec![
                Step {
                    person: first,
                    link_to_next: Some(Link::Child(child.parent_kind(first))),
                },
                Step {
                    person: child.id,
                    link_to_next: Some(Link::Parent(child.parent_kind(second))),
                },
                Step {
                    person: second,
                    link_to_next: None,
                },
            ],
        })
    } else if common.is_empty() {
        let partners = partner_index(family);
        let children = family.children_index();
        let traversal = traverse(first, Some(second), |id| {
            parent_links(people[&id], scope)
                .chain(
                    children
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .map(move |child| (child.id, Link::Child(child.parent_kind(id)))),
                )
                .chain(
                    partners
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .copied()
                        .map(|other| (other, Link::Partner)),
                )
        });
        traversal.path(second).map(|path| Connection {
            relation: Relation::FamilyLinks,
            path,
        })
    } else {
        None
    };
    Some(RelationshipResult {
        common,
        family_link,
        first: first_tree,
        second: second_tree,
    })
}

fn parent_links(person: &Person, scope: LinkScope) -> impl Iterator<Item = (PersonId, Link)> + '_ {
    person.parents.iter().filter_map(move |&id| {
        let kind = person.parent_kind(id);
        scope.includes(kind).then_some((id, Link::Parent(kind)))
    })
}

fn partner_index(family: &Family) -> HashMap<PersonId, Vec<PersonId>> {
    let mut links = HashMap::<_, Vec<_>>::new();
    for &[a, b] in &family.partnerships {
        links.entry(a).or_default().push(b);
        links.entry(b).or_default().push(a);
    }
    for people in links.values_mut() {
        people.sort_unstable();
    }
    links
}

fn traverse<I: IntoIterator<Item = (PersonId, Link)>>(
    start: PersonId,
    destination: Option<PersonId>,
    next: impl Fn(PersonId) -> I,
) -> Traversal {
    let mut visited = HashMap::from([(
        start,
        Visit {
            distance: 0,
            ways: 1,
            previous: None,
        },
    )]);
    let mut queue = VecDeque::from([start]);
    while let Some(id) = queue.pop_front() {
        if destination == Some(id) {
            break;
        }
        let parent = visited[&id];
        let distance = parent.distance + 1;
        for (person, link) in next(id) {
            match visited.entry(person) {
                Entry::Vacant(slot) => {
                    slot.insert(Visit {
                        distance,
                        ways: parent.ways,
                        previous: Some((id, link)),
                    });
                    queue.push_back(person);
                }
                Entry::Occupied(mut slot) if slot.get().distance == distance => {
                    let visit = slot.get_mut();
                    visit.ways = visit.ways.saturating_add(parent.ways);
                }
                _ => {}
            }
        }
    }
    Traversal { visited }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_trace_joins_the_ancestor_lines_and_keeps_link_directions() {
        let family = Family::sample();
        let relatives = find(&family, 6, 8, LinkScope::Recorded).unwrap();
        let trace = relatives.path(TraceChoice::Ancestor(1)).unwrap();
        assert_eq!(
            trace.relation,
            Relation::Cousin {
                degree: 1,
                removed: 0
            }
        );
        assert_eq!(
            trace
                .steps
                .iter()
                .map(|step| step.person)
                .collect::<Vec<_>>(),
            [6, 3, 1, 5, 8]
        );
        assert!(matches!(trace.steps[0].link_to_next, Some(Link::Parent(_))));
        assert!(matches!(trace.steps[2].link_to_next, Some(Link::Child(_))));
        assert!(trace.steps[4].link_to_next.is_none());
        let couple = find(&family, 1, 2, LinkScope::Recorded).unwrap();
        let trace = couple.path(TraceChoice::Connection).unwrap();
        assert_eq!(trace.relation, Relation::Partner);
        assert_eq!(trace.steps[0].link_to_next, Some(Link::Partner));
    }

    fn family(people: &[(PersonId, &[PersonId])], partners: &[[PersonId; 2]]) -> Family {
        Family {
            people: people
                .iter()
                .map(|(id, parents)| Person {
                    id: *id,
                    name: format!("Person {id}"),
                    parents: parents.to_vec(),
                    ..Default::default()
                })
                .collect(),
            partnerships: partners.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn traces_backward_and_forward_direct_lines_and_collateral_degrees() {
        let tree = family(
            &[
                (1, &[]),
                (2, &[]),
                (3, &[1, 2]),
                (4, &[1, 2]),
                (5, &[3]),
                (6, &[4]),
                (7, &[6]),
            ],
            &[[1, 2]],
        );
        let check = |first, second, relation| {
            let result = find(&tree, first, second, LinkScope::Recorded).unwrap();
            assert_eq!(result.common[0].relation(), relation);
            result
        };
        let direct = check(5, 3, Relation::Ancestor(1));
        assert_eq!(
            direct.lines(3).unwrap().0,
            [
                Step {
                    person: 5,
                    link_to_next: Some(Link::Parent(ParentKind::Unspecified))
                },
                Step {
                    person: 3,
                    link_to_next: None
                },
            ]
        );
        check(3, 5, Relation::Descendant(1));
        check(3, 4, Relation::Sibling);
        check(5, 4, Relation::ParentsSibling(2));
        check(4, 5, Relation::SiblingsDescendant(2));
        let result = check(
            5,
            7,
            Relation::Cousin {
                degree: 1,
                removed: 1,
            },
        );
        assert_eq!(result.common.len(), 2);
        let (first, second) = result.lines(1).unwrap();
        assert_eq!(
            first.iter().map(|step| step.person).collect::<Vec<_>>(),
            [5, 3, 1]
        );
        assert_eq!(
            second.iter().map(|step| step.person).collect::<Vec<_>>(),
            [7, 6, 4, 1]
        );
        assert_eq!(
            result.common[0].relation().label(),
            "First cousins once removed"
        );
        assert_eq!(
            Relation::Cousin {
                degree: 11,
                removed: 2
            }
            .label(),
            "11th cousins twice removed"
        );
    }

    #[test]
    fn respects_parent_types_and_keeps_affinity_links_distinct() {
        let mut tree = family(
            &[(1, &[]), (2, &[]), (3, &[1, 2]), (4, &[]), (5, &[3])],
            &[[2, 4]],
        );
        tree.people[2].set_parent_kind(1, ParentKind::Biological);
        tree.people[2].set_parent_kind(2, ParentKind::Adoptive);
        let recorded = find(&tree, 3, 2, LinkScope::Recorded).unwrap();
        assert_eq!(
            recorded.lines(2).unwrap().0[0].link_to_next,
            Some(Link::Parent(ParentKind::Adoptive))
        );
        assert!(
            find(&tree, 3, 2, LinkScope::Biological)
                .unwrap()
                .common
                .is_empty()
        );
        assert_eq!(
            find(&tree, 3, 1, LinkScope::Biological).unwrap().common[0].person,
            1
        );
        assert!(
            find(&tree, 5, 1, LinkScope::Biological)
                .unwrap()
                .common
                .is_empty()
        );
        let partners = find(&tree, 2, 4, LinkScope::Recorded)
            .unwrap()
            .family_link
            .unwrap();
        assert_eq!(partners.relation, Relation::Partner);
        let coparents = find(&tree, 1, 2, LinkScope::Recorded)
            .unwrap()
            .family_link
            .unwrap();
        assert_eq!(coparents.relation, Relation::CoParents);
        let affinity = find(&tree, 3, 4, LinkScope::Recorded)
            .unwrap()
            .family_link
            .unwrap();
        assert_eq!(affinity.relation, Relation::FamilyLinks);
        assert_eq!(
            affinity.path[0].link_to_next,
            Some(Link::Parent(ParentKind::Adoptive))
        );
        assert_eq!(affinity.path[1].link_to_next, Some(Link::Partner));
        assert!(
            find(&tree, 3, 4, LinkScope::Biological)
                .unwrap()
                .family_link
                .is_none()
        );
        assert!(find(&tree, 99, 3, LinkScope::Recorded).is_none());
    }

    #[test]
    fn distinguishes_documented_half_siblings_and_a_second_recorded_connection() {
        let mut tree = family(
            &[
                (1, &[]),
                (2, &[]),
                (3, &[]),
                (4, &[1, 2]),
                (5, &[1, 3]),
                (6, &[4, 5]),
            ],
            &[],
        );
        let before = find(&tree, 4, 5, LinkScope::Recorded).unwrap();
        assert_eq!(before.common[0].relation(), Relation::Sibling);
        assert_eq!(before.family_link.unwrap().relation, Relation::CoParents);
        for (person, other_parent) in [(4, 2), (5, 3)] {
            let profile = tree
                .people
                .iter_mut()
                .find(|profile| profile.id == person)
                .unwrap();
            profile.set_parent_kind(1, ParentKind::Biological);
            profile.set_parent_kind(other_parent, ParentKind::Biological);
        }
        let biological = find(&tree, 4, 5, LinkScope::Biological).unwrap();
        assert_eq!(biological.common[0].relation(), Relation::HalfSibling);
        assert!(biological.family_link.is_none());
    }
    #[test]
    fn distinct_ancestors_and_collapsed_paths_do_not_duplicate_inherited_ancestors() {
        let tree = family(
            &[
                (1, &[9]),
                (2, &[1]),
                (3, &[1]),
                (4, &[2, 3]),
                (5, &[1, 10]),
                (6, &[5]),
                (7, &[1, 10]),
                (8, &[6, 7]),
                (9, &[]),
                (10, &[]),
            ],
            &[],
        );
        let result = find(&tree, 4, 8, LinkScope::Recorded).unwrap();
        assert_eq!(result.common.len(), 1);
        let ancestor = result.common[0];
        assert_eq!(ancestor.person, 1);
        assert_eq!(ancestor.first_paths, 2);
        assert_eq!(ancestor.second_paths, 1);
        assert_eq!(
            ancestor.relation(),
            Relation::Cousin {
                degree: 1,
                removed: 0
            }
        );
        assert!(result.lines(9).is_some());
        // The inherited ancestor is traceable, while the result list starts at the independent common lines.
        assert!(!result.common.iter().any(|ancestor| ancestor.person == 9));
    }
}
