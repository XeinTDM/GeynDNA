use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
};

use gpui::{prelude::*, *};
use gpui_base::{h_flex, v_flex};

use crate::{
    kinship::{Link, Step},
    life::recorded_year,
    model::{Family, Person, PersonId, ancestor_ids, format_lifespan},
    relationships::ParentKind,
    tags::TagFilter,
    ui::*,
};

const CARD_W: f32 = 146.;
const CARD_H: f32 = 183.;
const COL: f32 = 185.;
const ROW: f32 = 237.;
const MARGIN: f32 = 32.;
const GRAPH_BG: u32 = 0x0D0D0D;
const PORTRAIT_ZOOM: f32 = 0.26;
const NAME_ZOOM: f32 = 0.36;
const VITALS_ZOOM: f32 = 0.55;

fn compact_date(date: &str) -> Cow<'_, str> {
    let date = date.trim();
    recorded_year(date).map_or(Cow::Borrowed(date), |year| Cow::Owned(format!("{year:04}")))
}

fn card_subtitle(person: &Person) -> Option<String> {
    if person.born.trim().is_empty() && person.died.trim().is_empty() {
        let place = person.place.trim();
        return (!place.is_empty()).then(|| place.to_owned());
    }
    Some(format_lifespan(
        &compact_date(&person.born),
        &compact_date(&person.died),
    ))
}

#[derive(Clone)]
struct CardPreview {
    name: String,
    details: Vec<String>,
}

impl CardPreview {
    fn new(person: &Person) -> Self {
        let mut details = Vec::new();
        let birth_name = person.details.birth_name.trim();
        if !birth_name.is_empty() && !birth_name.eq_ignore_ascii_case(person.name.trim()) {
            details.push(format!("Birth name · {birth_name}"));
        }
        for (kind, date, place) in [
            ("Born", person.born.trim(), person.place.trim()),
            (
                "Died",
                person.died.trim(),
                person.details.death_place.trim(),
            ),
        ] {
            if !date.is_empty() || !place.is_empty() {
                details.push(
                    [kind, date, place]
                        .into_iter()
                        .filter(|value| !value.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · "),
                );
            }
        }
        Self {
            name: person.name.clone(),
            details,
        }
    }
}

impl Render for CardPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .max_w(px(300.))
            .gap_1()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .child(title(self.name.clone(), 14.))
            .children(
                self.details
                    .iter()
                    .map(|detail| label(detail.clone(), 12., SECONDARY)),
            )
    }
}

#[derive(Default)]
pub struct Viewport {
    pub pan: Point<Pixels>,
    pub zoom: Option<f32>,
    pub show_overview: Option<bool>,
    pub overview_drag: Option<Point<Pixels>>,
    pub tag_filter: TagFilter,
    pub tag_cursor: Option<PersonId>,
    pub parent_focus: Option<PersonId>,
    full_tree: Option<(Point<Pixels>, Option<f32>)>,
}

impl Viewport {
    pub fn fit(&mut self) {
        self.pan = Point::default();
        self.zoom = None;
        self.overview_drag = None;
    }

    pub fn start_branch(&mut self) {
        self.full_tree.get_or_insert((self.pan, self.zoom));
        self.fit();
    }

    pub fn back_to_full_tree(&mut self) {
        (self.pan, self.zoom) = self.full_tree.take().unwrap_or_default();
        self.overview_drag = None;
    }

    pub fn full_tree_camera(&self) -> Option<(Point<Pixels>, Option<f32>)> {
        self.full_tree
    }

    pub fn restore_full_tree_camera(&mut self, pan: Point<Pixels>, zoom: Option<f32>) {
        self.full_tree = Some((pan, zoom));
    }
}
#[derive(Clone, Copy)]
struct Node {
    x: f32,
    y: f32,
    depth: usize,
}

#[derive(Clone, Copy)]
struct Segment {
    a: (f32, f32),
    b: (f32, f32),
    link: Connector,
}

#[derive(Clone, Copy)]
enum Connector {
    Overlay,
    Child(PersonId),
    Family(PersonId),
    Partner(PersonId, PersonId),
}

pub fn frame() -> Div {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .bg(rgb(GRAPH_BG))
        .overflow_hidden()
}

pub fn dimensions(rows: &[Vec<&Person>]) -> (f32, f32) {
    let count = rows.iter().map(Vec::len).max().unwrap_or(1).max(1) as f32;
    (
        2. * MARGIN + (count - 1.) * COL + CARD_W,
        rows.len() as f32 * ROW + 44.,
    )
}

pub struct Layout {
    pub width: f32,
    pub height: f32,
    positions: BTreeMap<PersonId, Node>,
    card_width: f32,
    card_height: f32,
}

impl Layout {
    pub fn new(rows: &[Vec<&Person>], zoom: f32) -> Self {
        let (width, height) = dimensions(rows);
        let width = width * zoom;
        let height = height * zoom;
        let card_width = CARD_W * zoom;
        let card_height = CARD_H * zoom;
        let col = COL * zoom;
        let cards_height = rows.len().saturating_sub(1) as f32 * ROW * zoom + card_height;
        let top = (height - cards_height) / 2.;
        let mut positions = BTreeMap::new();
        for (depth, people) in rows.iter().enumerate() {
            let start = (width - people.len().saturating_sub(1) as f32 * col) / 2.;
            let y = top + depth as f32 * ROW * zoom;
            for (index, person) in people.iter().enumerate() {
                positions.insert(
                    person.id,
                    Node {
                        x: start + index as f32 * col,
                        y,
                        depth,
                    },
                );
            }
        }
        Self {
            width,
            height,
            positions,
            card_width,
            card_height,
        }
    }

    pub fn card_center(&self, id: PersonId) -> Option<(f32, f32)> {
        self.positions
            .get(&id)
            .map(|node| (node.x, node.y + self.card_height / 2.))
    }

    pub fn card_bounds(&self, id: PersonId) -> Option<Bounds<Pixels>> {
        self.positions.get(&id).map(|node| self.bounds_for(node))
    }

    fn bounds_for(&self, node: &Node) -> Bounds<Pixels> {
        Bounds::new(
            point(px(node.x - self.card_width / 2.), px(node.y)),
            size(px(self.card_width), px(self.card_height)),
        )
    }

    pub fn cards(&self) -> impl Iterator<Item = (PersonId, Bounds<Pixels>)> + '_ {
        self.positions
            .iter()
            .map(|(&id, node)| (id, self.bounds_for(node)))
    }
}

pub enum CardAction {
    Open(PersonId),
    Menu(PersonId, Point<Pixels>),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct GraphFocus {
    pub branch_root: Option<PersonId>,
    pub parent_focus: Option<PersonId>,
}

#[derive(Default)]
struct Selection {
    person: Option<PersonId>,
    ancestors: HashSet<PersonId>,
    families: HashSet<PersonId>,
}

#[derive(Default)]
struct Connectors {
    parents: Vec<Segment>,
    partners: Vec<Segment>,
    // The first child identifies each shared connector for siblings with the same visible parents.
    family_by_child: HashMap<PersonId, PersonId>,
}

pub struct Scene {
    pub layout: Layout,
    rows: Vec<SceneRow>,
    lines: SegmentIndex,
    partnerships: SegmentIndex,
    focus: GraphFocus,
    selection: Selection,
    parents_by_child: HashMap<PersonId, Vec<PersonId>>,
    family_by_child: HashMap<PersonId, PersonId>,
    trace: Option<TraceScene>,
    tags: Option<TagHighlights>,
    parents: Option<ParentSpotlight>,
}

pub struct TagHighlights {
    pub members: HashSet<PersonId>,
    pub order: Vec<PersonId>,
}

pub struct ParentSpotlight {
    pub person: PersonId,
    pub parents: Vec<(PersonId, ParentKind)>,
    visible_parents: BTreeMap<PersonId, ParentKind>,
    lines: SegmentIndex,
}

impl ParentSpotlight {
    fn new(family: &Family, layout: &Layout, person: PersonId) -> Option<Self> {
        let profile = family.get(person)?;
        let child = *layout.positions.get(&person)?;
        if profile.parents.is_empty() {
            return None;
        }
        let parents: Vec<_> = profile
            .parents
            .iter()
            .map(|&id| (id, profile.parent_kind(id)))
            .collect();
        let mut lines = Vec::new();
        let mut visible_parents = BTreeMap::new();
        for &(id, kind) in &parents {
            if let Some(&parent) = layout.positions.get(&id) {
                trace_parent(&mut lines, layout.width, parent, child);
                visible_parents.insert(id, kind);
            }
        }
        Some(Self {
            person,
            parents,
            visible_parents,
            lines: SegmentIndex::new(lines),
        })
    }
}

struct TraceScene {
    people: HashSet<PersonId>,
    endpoints: [PersonId; 2],
    parent_lines: SegmentIndex,
    partner_lines: SegmentIndex,
    bounds: Option<Bounds<Pixels>>,
    show_context: bool,
}

impl TraceScene {
    fn new(layout: &Layout, steps: &[Step], show_context: bool) -> Option<Self> {
        let endpoints = [steps.first()?.person, steps.last()?.person];
        let people: HashSet<_> = steps.iter().map(|step| step.person).collect();
        let mut parent_lines = Vec::new();
        let mut partner_lines = Vec::new();
        let mut seen = HashSet::new();
        for pair in steps.windows(2) {
            let (first, second) = (pair[0].person, pair[1].person);
            let Some(link) = pair[0].link_to_next else {
                continue;
            };
            let (Some(first_node), Some(second_node)) =
                (layout.positions.get(&first), layout.positions.get(&second))
            else {
                continue;
            };
            let partner = link == Link::Partner;
            if !seen.insert((first.min(second), first.max(second), partner)) {
                continue;
            }
            match link {
                Link::Parent(_) => {
                    trace_parent(&mut parent_lines, layout.width, *second_node, *first_node)
                }
                Link::Child(_) => {
                    trace_parent(&mut parent_lines, layout.width, *first_node, *second_node)
                }
                Link::Partner => {
                    trace_partner(&mut partner_lines, layout.width, *first_node, *second_node)
                }
            }
        }
        let card_bounds = people.iter().filter_map(|id| {
            let (x, y) = layout.card_center(*id)?;
            Some(Bounds::new(
                point(px(x - CARD_W / 2.), px(y - CARD_H / 2.)),
                size(px(CARD_W), px(CARD_H)),
            ))
        });
        let link_bounds = parent_lines.iter().chain(&partner_lines).map(|segment| {
            let (x, y) = segment.a;
            let (end_x, end_y) = segment.b;
            Bounds::new(
                point(px(x.min(end_x)), px(y.min(end_y))),
                size(px((x - end_x).abs()), px((y - end_y).abs())),
            )
        });
        let bounds = card_bounds
            .chain(link_bounds)
            .reduce(|first, second| first.union(&second));
        Some(Self {
            people,
            endpoints,
            parent_lines: SegmentIndex::new(parent_lines),
            partner_lines: SegmentIndex::new(partner_lines),
            bounds,
            show_context,
        })
    }
}

fn trace_parent(segments: &mut Vec<Segment>, width: f32, parent: Node, child: Node) {
    let start = (parent.x, parent.y + CARD_H);
    let end = (child.x, child.y);
    if child.depth == parent.depth + 1 {
        add_elbow(segments, start, end, end.1 - 27., Connector::Overlay);
    } else {
        trace_outer_lane(segments, start, end, width, end.1 - 15.);
    }
}

fn trace_partner(segments: &mut Vec<Segment>, width: f32, first: Node, second: Node) {
    if first.depth == second.depth && (first.x - second.x).abs() <= COL * 1.01 {
        let y = first.y + CARD_H / 2.;
        segments.push(Segment {
            a: (first.x.min(second.x) + CARD_W / 2., y),
            b: (first.x.max(second.x) - CARD_W / 2., y),
            link: Connector::Overlay,
        });
    } else {
        let start = (first.x, first.y + CARD_H);
        let end = (second.x, second.y + CARD_H);
        if first.depth == second.depth {
            add_elbow(segments, start, end, start.1 + 16., Connector::Overlay);
        } else {
            trace_outer_lane(segments, start, end, width, end.1 + 16.);
        }
    }
}

fn trace_outer_lane(
    segments: &mut Vec<Segment>,
    start: (f32, f32),
    end: (f32, f32),
    width: f32,
    end_rail: f32,
) {
    let lane = width - 12.;
    let points = [
        start,
        (start.0, start.1 + 16.),
        (lane, start.1 + 16.),
        (lane, end_rail),
        (end.0, end_rail),
        end,
    ];
    segments.extend(
        points
            .windows(2)
            .filter(|pair| pair[0] != pair[1])
            .map(|pair| Segment {
                a: pair[0],
                b: pair[1],
                link: Connector::Overlay,
            }),
    );
}

struct SceneRow {
    y: f32,
    first_center: f32,
    people: Vec<usize>,
}

impl SceneRow {
    fn nearest_column(&self, x: f32) -> usize {
        (((x - self.first_center) / COL).round() as usize).min(self.people.len().saturating_sub(1))
    }
}

pub enum CardDirection {
    Left,
    Right,
    Up,
    Down,
}

impl Scene {
    pub fn new(
        rows: &[Vec<usize>],
        family: &Family,
        focus: GraphFocus,
        trace: Option<(&[Step], bool)>,
        tag_filter: &TagFilter,
    ) -> Self {
        let people: Vec<Vec<_>> = rows
            .iter()
            .map(|row| row.iter().map(|&index| &family.people[index]).collect())
            .collect();
        let layout = Layout::new(&people, 1.);
        let trace =
            trace.and_then(|(path, show_context)| TraceScene::new(&layout, path, show_context));
        let parents = focus
            .parent_focus
            .filter(|_| trace.is_none())
            .and_then(|id| ParentSpotlight::new(family, &layout, id));
        let tags = (!tag_filter.is_empty() && trace.is_none() && parents.is_none()).then(|| {
            let order: Vec<_> = people
                .iter()
                .flatten()
                .filter(|person| tag_filter.matches(person))
                .map(|person| person.id)
                .collect();
            let members = order.iter().copied().collect();
            TagHighlights { members, order }
        });
        let connectors = if trace.as_ref().is_none_or(|trace| trace.show_context) {
            route_connectors(&people, family, &layout)
        } else {
            Connectors::default()
        };
        let parents_by_child = if focus.branch_root.is_none() {
            family
                .people
                .iter()
                .filter(|person| !person.parents.is_empty())
                .map(|person| (person.id, person.parents.clone()))
                .collect()
        } else {
            HashMap::new()
        };
        let top = (layout.height - (rows.len().saturating_sub(1) as f32 * ROW + CARD_H)) / 2.;
        let rows = rows
            .iter()
            .enumerate()
            .map(|(index, people)| SceneRow {
                y: top + index as f32 * ROW,
                first_center: (layout.width - people.len().saturating_sub(1) as f32 * COL) / 2.,
                people: people.clone(),
            })
            .collect();
        Self {
            layout,
            rows,
            lines: SegmentIndex::new(connectors.parents),
            partnerships: SegmentIndex::new(connectors.partners),
            focus,
            selection: Selection::default(),
            parents_by_child,
            family_by_child: connectors.family_by_child,
            trace,
            tags,
            parents,
        }
    }

    pub fn select(&mut self, person: Option<PersonId>) {
        if self.selection.person == person {
            return;
        }
        let ancestors = if let Some(person) = person.filter(|_| self.focus.branch_root.is_none()) {
            ancestor_ids(person, |id| {
                self.parents_by_child.get(&id).map(Vec::as_slice)
            })
        } else {
            HashSet::new()
        };
        let families = ancestors
            .iter()
            .filter_map(|id| self.family_by_child.get(id).copied())
            .collect();
        self.selection = Selection {
            person,
            ancestors,
            families,
        };
    }

    fn connector_active(&self, link: Connector) -> bool {
        match link {
            Connector::Overlay => true,
            Connector::Child(id) => {
                self.focus.branch_root.is_some() || self.selection.ancestors.contains(&id)
            }
            Connector::Family(id) => {
                self.focus.branch_root.is_some() || self.selection.families.contains(&id)
            }
            Connector::Partner(left, right) => self
                .selection
                .person
                .or(self.focus.branch_root)
                .is_some_and(|id| id == left || id == right),
        }
    }

    pub fn overview_person(&self) -> Option<Bounds<Pixels>> {
        let person = self
            .focus
            .parent_focus
            .or(self.selection.person)
            .or(self.focus.branch_root)?;
        self.layout.card_bounds(person)
    }

    pub fn trace_bounds(&self) -> Option<Bounds<Pixels>> {
        self.trace.as_ref()?.bounds
    }

    pub fn tag_highlights(&self) -> Option<&TagHighlights> {
        self.tags.as_ref()
    }

    pub fn parent_spotlight(&self) -> Option<&ParentSpotlight> {
        self.parents.as_ref()
    }

    pub fn adjacent_card(&self, person: PersonId, direction: CardDirection) -> Option<usize> {
        let node = self.layout.positions.get(&person)?;
        let row = &self.rows[node.depth];
        let column = row.nearest_column(node.x);
        match direction {
            CardDirection::Left => column.checked_sub(1).map(|column| row.people[column]),
            CardDirection::Right => row.people.get(column + 1).copied(),
            CardDirection::Up => self.rows[..node.depth]
                .iter()
                .rev()
                .find(|row| !row.people.is_empty())
                .map(|row| row.people[row.nearest_column(node.x)]),
            CardDirection::Down => self.rows[node.depth + 1..]
                .iter()
                .find(|row| !row.people.is_empty())
                .map(|row| row.people[row.nearest_column(node.x)]),
        }
    }

    pub fn closest_card(&self, view: Bounds<Pixels>, zoom: f32) -> Option<usize> {
        let center = (
            view.size.width / 2. - view.origin.x,
            view.size.height / 2. - view.origin.y,
        );
        let (x, y) = (f32::from(center.0) / zoom, f32::from(center.1) / zoom);
        let distance = |(_, card_x, card_y): &(usize, f32, f32)| {
            (x - card_x).powi(2) + (y - card_y - CARD_H / 2.).powi(2)
        };
        self.visible_cards(view, zoom)
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .or_else(|| {
                self.rows
                    .iter()
                    .filter(|row| !row.people.is_empty())
                    .map(|row| {
                        let col = row.nearest_column(x);
                        (row.people[col], row.first_center + col as f32 * COL, row.y)
                    })
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            })
            .map(|(index, _, _)| index)
    }

    #[cfg(test)]
    pub(crate) fn benchmark_navigation(&self, view: Bounds<Pixels>, zoom: f32) -> usize {
        let clip = Clip::from_view(view, zoom, 3.);
        self.visible_cards(view, zoom).count()
            + self.lines.visible(clip).len()
            + self.partnerships.visible(clip).len()
    }

    pub fn visible_cards(
        &self,
        view: Bounds<Pixels>,
        zoom: f32,
    ) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        let clip = Clip::from_view(view, zoom, 0.);
        let first = self.rows.partition_point(|row| row.y + CARD_H <= clip.top);
        let end = self
            .rows
            .partition_point(|row| row.y < clip.bottom)
            .max(first);
        self.rows[first..end].iter().flat_map(move |row| {
            let start = ((clip.left - row.first_center - CARD_W / 2.) / COL).floor() + 1.;
            let stop = ((clip.right - row.first_center + CARD_W / 2.) / COL).ceil();
            let start = (start as usize).min(row.people.len());
            let stop = (stop as usize).min(row.people.len()).max(start);
            row.people[start..stop]
                .iter()
                .enumerate()
                .map(move |(offset, &index)| {
                    (
                        index,
                        row.first_center + (start + offset) as f32 * COL,
                        row.y,
                    )
                })
        })
    }
}

#[derive(Default)]
struct RowRails {
    occupied: BTreeMap<usize, [BTreeMap<i32, i32>; 7]>,
}

impl RowRails {
    fn below(&mut self, node: Node, left: f32, right: f32) -> f32 {
        let rails = self.occupied.entry(node.depth).or_default();
        let (mut left, mut right) = (left.round() as i32, right.round() as i32);
        let slot = rails
            .iter()
            .position(|spans| {
                spans
                    .range(..=right)
                    .next_back()
                    .is_none_or(|(_, &end)| end < left)
            })
            .unwrap_or(rails.len() - 1);
        let spans = &mut rails[slot];
        while let Some((&start, &end)) = spans.range(..=right).next_back() {
            if end < left {
                break;
            }
            spans.remove(&start);
            left = left.min(start);
            right = right.max(end);
        }
        spans.insert(left, right);
        node.y + CARD_H + 8. + slot as f32 * 3.5
    }
}

struct ChildBranches {
    start: (f32, f32),
    left: f32,
    right: f32,
    children: Vec<(PersonId, Node)>,
}

impl ChildBranches {
    fn new(start: (f32, f32)) -> Self {
        Self {
            start,
            left: start.0,
            right: start.0,
            children: Vec::new(),
        }
    }

    fn push(&mut self, child: PersonId, node: Node) {
        self.left = self.left.min(node.x);
        self.right = self.right.max(node.x);
        self.children.push((child, node));
    }

    fn contains_x(&self, x: f32) -> bool {
        (self.left..=self.right).contains(&x)
    }

    fn should_run_above(&self, other: &Self) -> bool {
        // A higher track ends its parent stem sooner. Its own horizontal line
        // also passes above the drop lines from the lower track to its children.
        other.contains_x(self.start.0)
            || other
                .children
                .iter()
                .any(|(_, child)| self.contains_x(child.x))
    }

    fn draw(&self, rail: f32, segments: &mut Vec<Segment>) {
        for &(child, node) in &self.children {
            add_elbow(
                segments,
                self.start,
                (node.x, node.y),
                rail,
                Connector::Child(child),
            );
        }
    }
}

fn route_child_branches(mut branches: Vec<ChildBranches>, segments: &mut Vec<Segment>) {
    // Keep outgoing child tracks below the rails used to join parents and partners.
    let first_rail = branches[0].children[0].1.y - 22.;
    if branches.len() == 1 {
        branches[0].draw(first_rail, segments);
        return;
    }
    branches.sort_by(|a, b| a.left.total_cmp(&b.left));
    let count = branches.len();
    let mut overlaps = vec![Vec::new(); count];
    let mut below = vec![Vec::new(); count];
    let mut incoming = vec![0; count];
    for (i, first) in branches.iter().enumerate() {
        for (j, second) in branches.iter().enumerate().skip(i + 1) {
            if second.left > first.right {
                break;
            }
            overlaps[i].push(j);
            overlaps[j].push(i);
            let (upper, lower) = match (
                first.should_run_above(second),
                second.should_run_above(first),
            ) {
                (true, false) => (i, j),
                (false, true) => (j, i),
                _ => continue,
            };
            below[upper].push(lower);
            incoming[lower] += 1;
        }
    }

    let mut ready: VecDeque<_> = (0..count).filter(|&i| incoming[i] == 0).collect();
    let mut remaining = 0..count;
    let mut minimum = vec![0; count];
    let mut assigned = vec![None; count];
    let mut last_lane = 0;
    for _ in 0..count {
        // Interleaved families can require incompatible ordering. Break the
        // cycle in canvas order while keeping overlapping tracks separate.
        let i = ready
            .pop_front()
            .or_else(|| remaining.find(|&i| assigned[i].is_none()))
            .expect("each branch is assigned once");
        let occupied: HashSet<_> = overlaps[i].iter().filter_map(|&j| assigned[j]).collect();
        let mut lane = minimum[i];
        while occupied.contains(&lane) {
            lane += 1;
        }
        assigned[i] = Some(lane);
        last_lane = last_lane.max(lane);
        for &lower in &below[i] {
            if assigned[lower].is_none() {
                minimum[lower] = minimum[lower].max(lane + 1);
                incoming[lower] -= 1;
                if incoming[lower] == 0 {
                    ready.push_back(lower);
                }
            }
        }
    }

    let spacing = 3.5_f32.min(16. / last_lane.max(1) as f32);
    for (branch, lane) in branches.iter().zip(assigned) {
        branch.draw(first_rail + spacing * lane.unwrap() as f32, segments);
    }
}

fn route_connectors(rows: &[Vec<&Person>], family: &Family, layout: &Layout) -> Connectors {
    let width = layout.width;
    let positions = &layout.positions;
    let card_w = CARD_W;
    let card_h = CARD_H;
    let mut groups: BTreeMap<Vec<PersonId>, Vec<PersonId>> = BTreeMap::new();
    for person in rows
        .iter()
        .flatten()
        .filter(|person| !person.parents.is_empty())
    {
        let mut parents: Vec<_> = person
            .parents
            .iter()
            .copied()
            .filter(|id| positions.contains_key(id))
            .collect();
        parents.sort_unstable();
        if !parents.is_empty() {
            groups.entry(parents).or_default().push(person.id);
        }
    }

    let mut row_rails = RowRails::default();
    let mut partner_lines = Vec::new();
    for &[a, b] in &family.partnerships {
        if groups.contains_key(&[a, b][..]) {
            continue;
        }
        let (Some(&left), Some(&right)) = (positions.get(&a), positions.get(&b)) else {
            continue;
        };
        let link = Connector::Partner(a, b);
        if left.depth == right.depth && (left.x - right.x).abs() <= COL * 1.01 {
            let y = left.y + card_h / 2.;
            partner_lines.push(Segment {
                a: (left.x.min(right.x) + card_w / 2., y),
                b: (left.x.max(right.x) - card_w / 2., y),
                link,
            });
        } else if left.depth == right.depth {
            let rail = row_rails.below(left, left.x.min(right.x), left.x.max(right.x));
            add_elbow(
                &mut partner_lines,
                (left.x, left.y + card_h),
                (right.x, right.y + card_h),
                rail,
                link,
            );
        } else {
            // Use the row gaps to keep partner links visible above intervening cards.
            let lane = width - 10.;
            let left_exit = (left.x, left.y + card_h + 10.);
            let right_exit = (right.x, right.y + card_h + 10.);
            let pairs = [
                ((left.x, left.y + card_h), left_exit),
                (left_exit, (lane, left_exit.1)),
                ((lane, left_exit.1), (lane, right_exit.1)),
                ((lane, right_exit.1), right_exit),
                (right_exit, (right.x, right.y + card_h)),
            ];
            partner_lines.extend(pairs.into_iter().map(|(a, b)| Segment { a, b, link }));
        }
    }

    let mut segments = Vec::new();
    let mut family_by_child = HashMap::new();
    let mut child_branches: BTreeMap<usize, Vec<ChildBranches>> = BTreeMap::new();
    for (parents, children) in groups {
        let parent_nodes: Vec<_> = parents.iter().map(|id| positions[id]).collect();
        let same_row = parent_nodes
            .iter()
            .all(|node| node.depth == parent_nodes[0].depth);
        let x = parent_nodes.iter().map(|node| node.x).sum::<f32>() / parent_nodes.len() as f32;
        let y = parent_nodes
            .iter()
            .map(|node| node.y + card_h)
            .fold(0., f32::max);
        let family = children[0];
        if parent_nodes.len() >= 2 {
            family_by_child.extend(children.iter().map(|&child| (child, family)));
        }
        let link = Connector::Family(family);
        let mut start = (x, y);
        if parent_nodes.len() == 2
            && same_row
            && (parent_nodes[0].x - parent_nodes[1].x).abs() <= COL * 1.01
        {
            let left = parent_nodes[0].x.min(parent_nodes[1].x);
            let right = parent_nodes[0].x.max(parent_nodes[1].x);
            let joint_y = y - card_h / 2.;
            segments.push(Segment {
                a: (left + card_w / 2., joint_y),
                b: (right - card_w / 2., joint_y),
                link,
            });
            segments.push(Segment {
                a: (x, joint_y),
                b: (x, y),
                link,
            });
        } else if parent_nodes.len() >= 2 && same_row {
            let left = parent_nodes
                .iter()
                .map(|node| node.x)
                .fold(f32::INFINITY, f32::min);
            let right = parent_nodes
                .iter()
                .map(|node| node.x)
                .fold(f32::NEG_INFINITY, f32::max);
            let rail = row_rails.below(parent_nodes[0], left, right);
            for node in &parent_nodes {
                segments.push(Segment {
                    a: (node.x, y),
                    b: (node.x, rail),
                    link,
                });
            }
            segments.push(Segment {
                a: (left, rail),
                b: (right, rail),
                link,
            });
            start.1 = rail;
        } else if parent_nodes.len() >= 2 {
            // Route staggered parents through the outer margin, clear of intervening cards.
            let lane = width - 12.;
            let bus = y + 15.;
            for node in &parent_nodes {
                let exit = node.y + card_h + 9.;
                add_elbow(
                    &mut segments,
                    (node.x, node.y + card_h),
                    (lane, bus),
                    exit,
                    link,
                );
            }
            for child in children {
                let node = positions[&child];
                add_elbow(
                    &mut segments,
                    (lane, bus),
                    (node.x, node.y),
                    node.y - 20.,
                    Connector::Child(child),
                );
            }
            continue;
        }
        let parent_depth = parent_nodes[0].depth;
        let mut adjacent = ChildBranches::new(start);
        for child in children {
            let node = positions[&child];
            if node.depth == parent_depth + 1 {
                adjacent.push(child, node);
                continue;
            }
            let rail = if start.1 > y {
                node.y - 16.
            } else {
                node.y - 35.
            };
            let link = Connector::Child(child);
            let end = (node.x, node.y);
            if node.depth > parent_depth + 1 {
                let lane = width - 12.;
                add_elbow(
                    &mut segments,
                    start,
                    (lane, rail),
                    start.1.max(y + 13.),
                    link,
                );
                add_elbow(&mut segments, (lane, rail), end, rail, link);
            } else {
                add_elbow(&mut segments, start, end, rail, link);
            }
        }
        if !adjacent.children.is_empty() {
            child_branches
                .entry(parent_depth + 1)
                .or_default()
                .push(adjacent);
        }
    }
    for branches in child_branches.into_values() {
        route_child_branches(branches, &mut segments);
    }
    Connectors {
        parents: segments,
        partners: partner_lines,
        family_by_child,
    }
}

pub fn diagram(
    scene: &Scene,
    family: &Family,
    zoom: f32,
    view: Bounds<Pixels>,
    tag_cursor: Option<PersonId>,
    on_card: impl Fn(CardAction, &mut Window, &mut App) + Clone + 'static,
    pinch: impl Fn(&PinchEvent, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let card_w = CARD_W * zoom;
    let card_h = CARD_H * zoom;
    let selected = scene.selection.person.or(scene.focus.branch_root);
    let clip = Clip::from_view(view, zoom, 3.);
    let visible_lines = |index: &SegmentIndex| {
        let mut lines = [Vec::new(), Vec::new()];
        index.visit_visible(clip, |segment| {
            lines[usize::from(scene.connector_active(segment.link))].push(segment);
        });
        lines
    };
    let lines = visible_lines(&scene.lines);
    let partnerships = visible_lines(&scene.partnerships);
    let trace_lines = scene
        .trace
        .as_ref()
        .map(|trace| {
            [
                (trace.parent_lines.visible(clip), false),
                (trace.partner_lines.visible(clip), true),
            ]
        })
        .or_else(|| {
            scene
                .parents
                .as_ref()
                .map(|parents| [(parents.lines.visible(clip), false), (Vec::new(), true)])
        });
    let tracing = trace_lines.is_some();
    let origin = view.origin;
    let mut content = div()
        .absolute()
        .left(origin.x)
        .top(origin.y)
        .w(px(scene.layout.width * zoom))
        .h(px(scene.layout.height * zoom))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    for (segments, dashed) in [(&partnerships, true), (&lines, false)] {
                        for (active, segments) in [false, true].into_iter().zip(segments) {
                            let (width, color) = match (dashed, active) {
                                _ if tracing => (1., 0x393939),
                                (true, false) => (1.3, 0x89857E),
                                (true, true) => (1.5, ACCENT),
                                (false, false) => (1.35, 0x77736C),
                                (false, true) => (1.65, ACCENT),
                            };
                            let mut path = PathBuilder::stroke(px(width));
                            for &segment in segments {
                                append_visible_segment(
                                    &mut path,
                                    segment,
                                    clip,
                                    zoom,
                                    bounds.origin,
                                    dashed,
                                );
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(color));
                            }
                        }
                    }
                    if let Some(lines) = &trace_lines {
                        for (segments, dashed) in lines {
                            let mut path = PathBuilder::stroke(px(2.6));
                            for &segment in segments {
                                append_visible_segment(
                                    &mut path,
                                    segment,
                                    clip,
                                    zoom,
                                    bounds.origin,
                                    *dashed,
                                );
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(ACCENT));
                            }
                        }
                    }
                },
            )
            .absolute()
            .size_full(),
        );

    for (index, x, y) in scene.visible_cards(view, zoom) {
        let person = &family.people[index];
        let x = x * zoom;
        let y = y * zoom;
        let id = person.id;
        let parent_kind = scene
            .parents
            .as_ref()
            .and_then(|focus| focus.visible_parents.get(&id).copied());
        let is_selected = selected == Some(id)
            || scene.focus.branch_root == Some(id)
            || scene
                .parents
                .as_ref()
                .is_some_and(|focus| focus.person == id || parent_kind.is_some())
            || scene
                .trace
                .as_ref()
                .is_some_and(|trace| trace.endpoints.contains(&id));
        let on_path = scene
            .trace
            .as_ref()
            .is_some_and(|trace| trace.people.contains(&id))
            || scene
                .parents
                .as_ref()
                .is_some_and(|focus| focus.person == id || parent_kind.is_some());
        let tagged = scene
            .tags
            .as_ref()
            .is_some_and(|tags| tags.members.contains(&id));
        let tag_cursor_here = tagged && tag_cursor == Some(id);
        let open = on_card.clone();
        let right_click = on_card.clone();
        let preview = (zoom >= PORTRAIT_ZOOM).then(|| CardPreview::new(person));
        let mut accessible = format!("Open profile for {}", person.name);
        if let Some(kind) = parent_kind {
            accessible.push_str(&format!(" · {} parent link", kind.label()));
        }
        if let Some(preview) = &preview {
            for detail in &preview.details {
                accessible.push_str(". ");
                accessible.push_str(detail);
            }
        }
        let menu = || {
            let show_menu = on_card.clone();
            h_flex()
                .id(("person-menu", id))
                .role(Role::Button)
                .tab_stop(true)
                .aria_label(format!("Actions for {}", person.name))
                .tooltip(control_tooltip(format!("Actions for {}", person.name)))
                .block_mouse_except_scroll()
                .absolute()
                .top(px(12. * zoom))
                .right(px(12. * zoom))
                .size(px(24. * zoom))
                .justify_center()
                .rounded(px(2. * zoom))
                .bg(rgba(0x121212E8))
                .border_1()
                .border_color(rgba(0xFFFFFF30))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(SURFACE)))
                .focus(|style| style.bg(rgb(TINT)))
                .child(icon(Icon::More, 15. * zoom, TEXT))
                .on_pinch(pinch.clone())
                .on_click(move |event, window, cx| {
                    show_menu(CardAction::Menu(id, event.position()), window, cx);
                    cx.stop_propagation();
                })
        };
        let card = v_flex()
            .id(("person-card", id))
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(accessible)
            .aria_keyshortcuts("Enter")
            .size_full()
            .items_center()
            .p(px(7. * zoom))
            .gap(px(5. * zoom))
            .rounded(px(3. * zoom))
            .overflow_hidden()
            .cursor_pointer()
            .focus(|style| style.bg(rgb(TINT)))
            .when((PORTRAIT_ZOOM..NAME_ZOOM).contains(&zoom), |card| {
                card.justify_center()
            })
            .when_some(preview, |card, preview| {
                let portrait = framed_avatar(person, 124. * zoom, 4. * zoom, is_selected);
                #[cfg(all(test, target_os = "windows"))]
                let portrait = portrait
                    .relative()
                    .child(crate::windows_ui_tests::target(format!(
                        "card-portrait-{id}"
                    )));
                card.child(portrait)
                    .tooltip(move |_, cx| cx.new(|_| preview.clone()).into())
            })
            .when(zoom >= NAME_ZOOM, |card| {
                let name = if zoom >= VITALS_ZOOM {
                    serif_title(person.name.clone(), (13.5 * zoom).max(8.))
                } else {
                    title(person.name.clone(), (12. * zoom).max(8.))
                }
                .w_full()
                .text_center()
                .line_height(crate::settings::line_height((15. * zoom).max(10.)))
                .truncate();
                #[cfg(all(test, target_os = "windows"))]
                let name = name
                    .relative()
                    .child(crate::windows_ui_tests::target(format!("card-name-{id}")));
                card.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .child(name)
                        .when_some(
                            (zoom >= VITALS_ZOOM)
                                .then(|| card_subtitle(person))
                                .flatten(),
                            |column, subtitle| {
                                let label = label(
                                    subtitle,
                                    (10. * zoom).max(7.),
                                    if is_selected { 0xE2B095 } else { MUTED },
                                )
                                .w_full()
                                .text_center()
                                .line_height(crate::settings::line_height((13. * zoom).max(9.)))
                                .truncate();
                                #[cfg(all(test, target_os = "windows"))]
                                let label = label.relative().child(
                                    crate::windows_ui_tests::target(format!("card-vitals-{id}")),
                                );
                                column.child(label)
                            },
                        ),
                )
            })
            .on_click(move |_, window, cx| open(CardAction::Open(id), window, cx));
        #[cfg(all(test, target_os = "windows"))]
        let card = card.child(crate::windows_ui_tests::target(format!("person-card-{id}")));
        content = content.child(
            div()
                .id(("person-tile", id))
                .block_mouse_except_scroll()
                .absolute()
                .left(px(x - card_w / 2.))
                .top(px(y))
                .w(px(card_w))
                .h(px(card_h))
                .rounded(px(3. * zoom))
                .border_1()
                .border_color(rgb(if is_selected || tag_cursor_here {
                    ACCENT
                } else if on_path || tagged {
                    RUST
                } else {
                    LINE
                }))
                .bg(rgb(if is_selected || tagged { TINT } else { PANEL }))
                .when(
                    !is_selected && ((tracing && !on_path) || (scene.tags.is_some() && !tagged)),
                    |card| card.opacity(0.35),
                )
                .hover(|style| style.border_color(rgb(ACCENT)))
                .on_pinch(pinch.clone())
                .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    right_click(CardAction::Menu(id, event.position), window, cx);
                })
                .child(card)
                .when_some(parent_kind.filter(|_| zoom >= 0.55), |tile, kind| {
                    tile.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(-23.))
                            .flex()
                            .justify_center()
                            .child(
                                label(kind.label(), 11., TEXT)
                                    .px_2()
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(rgb(PANEL))
                                    .border_1()
                                    .border_color(rgb(RUST)),
                            ),
                    )
                })
                .when(zoom >= 0.48, |card| card.child(menu())),
        );
    }
    content
}

#[derive(Clone, Copy)]
struct Clip {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Clip {
    fn from_view(view: Bounds<Pixels>, zoom: f32, bleed: f32) -> Self {
        let x = -f32::from(view.origin.x);
        let y = -f32::from(view.origin.y);
        Self {
            left: (x - bleed) / zoom,
            top: (y - bleed) / zoom,
            right: (x + f32::from(view.size.width) + bleed) / zoom,
            bottom: (y + f32::from(view.size.height) + bleed) / zoom,
        }
    }

    fn around(segment: Segment) -> Self {
        Self {
            left: segment.a.0.min(segment.b.0),
            top: segment.a.1.min(segment.b.1),
            right: segment.a.0.max(segment.b.0),
            bottom: segment.a.1.max(segment.b.1),
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn intersects(self, other: Self) -> bool {
        self.left <= other.right
            && other.left <= self.right
            && self.top <= other.bottom
            && other.top <= self.bottom
    }
}

struct SegmentIndex {
    segments: Vec<Segment>,
    root: Option<SegmentNode>,
}

struct SegmentNode {
    bounds: Clip,
    bucket: SegmentBucket,
}

enum SegmentBucket {
    Leaf(std::ops::Range<usize>),
    Split(Box<[SegmentNode; 2]>),
}

impl SegmentIndex {
    fn new(mut segments: Vec<Segment>) -> Self {
        let root = (!segments.is_empty()).then(|| SegmentNode::new(&mut segments, 0));
        Self { segments, root }
    }

    fn visible(&self, clip: Clip) -> Vec<Segment> {
        let mut visible = Vec::new();
        self.visit_visible(clip, |segment| visible.push(segment));
        visible
    }

    fn visit_visible(&self, clip: Clip, mut visit: impl FnMut(Segment)) {
        if let Some(root) = &self.root {
            root.visit(&self.segments, clip, &mut visit);
        }
    }
}

impl SegmentNode {
    fn new(segments: &mut [Segment], start: usize) -> Self {
        let bounds = segments
            .iter()
            .copied()
            .map(Clip::around)
            .reduce(Clip::union)
            .expect("segment buckets are nonempty");
        let bucket = if segments.len() <= 24 {
            SegmentBucket::Leaf(start..start + segments.len())
        } else {
            let horizontal = bounds.right - bounds.left >= bounds.bottom - bounds.top;
            let midpoint = |segment: &Segment| {
                if horizontal {
                    segment.a.0 + segment.b.0
                } else {
                    segment.a.1 + segment.b.1
                }
            };
            let middle = segments.len() / 2;
            segments.select_nth_unstable_by(middle, |a, b| midpoint(a).total_cmp(&midpoint(b)));
            let (left, right) = segments.split_at_mut(middle);
            SegmentBucket::Split(Box::new([
                Self::new(left, start),
                Self::new(right, start + middle),
            ]))
        };
        Self { bounds, bucket }
    }

    fn visit(&self, segments: &[Segment], clip: Clip, visit: &mut impl FnMut(Segment)) {
        if !self.bounds.intersects(clip) {
            return;
        }
        match &self.bucket {
            SegmentBucket::Leaf(range) => segments[range.clone()]
                .iter()
                .copied()
                .filter(|&segment| Clip::around(segment).intersects(clip))
                .for_each(visit),
            SegmentBucket::Split(children) => {
                for child in children.iter() {
                    child.visit(segments, clip, visit);
                }
            }
        }
    }
}

fn visible_span(segment: Segment, clip: Clip) -> Option<(f32, f32)> {
    let mut enter = 0_f32;
    let mut leave = 1_f32;
    for (from, to, lower, upper) in [
        (segment.a.0, segment.b.0, clip.left, clip.right),
        (segment.a.1, segment.b.1, clip.top, clip.bottom),
    ] {
        let delta = to - from;
        if delta == 0. {
            if from < lower || from > upper {
                return None;
            }
        } else {
            let first = (lower - from) / delta;
            let last = (upper - from) / delta;
            enter = enter.max(first.min(last));
            leave = leave.min(first.max(last));
        }
    }
    (enter < leave).then_some((enter, leave))
}

fn append_visible_segment(
    path: &mut PathBuilder,
    segment: Segment,
    clip: Clip,
    zoom: f32,
    origin: Point<Pixels>,
    dashed: bool,
) {
    let Some((enter, leave)) = visible_span(segment, clip) else {
        return;
    };
    let (a, b) = (segment.a, segment.b);
    let delta = (b.0 - a.0, b.1 - a.1);
    let at = |progress: f32| {
        origin
            + point(
                px((a.0 + delta.0 * progress) * zoom),
                px((a.1 + delta.1 * progress) * zoom),
            )
    };
    if dashed {
        let length = delta.0.hypot(delta.1) * zoom;
        if length <= f32::EPSILON {
            return;
        }
        let start = enter * length;
        let end = leave * length;
        let mut distance = (start / 7.).floor() * 7.;
        while distance < end {
            let from = start.max(distance);
            let to = end.min(distance + 4.);
            if from < to {
                path.move_to(at(from / length));
                path.line_to(at(to / length));
            }
            distance += 7.;
        }
    } else {
        path.move_to(at(enter));
        path.line_to(at(leave));
    }
}

fn add_elbow(
    segments: &mut Vec<Segment>,
    start: (f32, f32),
    end: (f32, f32),
    rail: f32,
    link: Connector,
) {
    let points = [start, (start.0, rail), (end.0, rail), end];
    segments.extend(
        points
            .windows(2)
            .filter(|pair| pair[0] != pair[1])
            .map(|pair| Segment {
                a: pair[0],
                b: pair[1],
                link,
            }),
    );
}

#[cfg(test)]
mod tests {
    use super::{
        Clip, Connector, GraphFocus, Scene, Segment, SegmentIndex, Viewport, diagram, visible_span,
    };

    #[test]
    fn card_preview_keeps_exact_vitals_when_the_card_uses_compact_years() {
        use super::{CardPreview, card_subtitle};
        let mut person = Person {
            name: "Ellis Ford".into(),
            born: "2 MAY 1890".into(),
            died: "BEF 1965".into(),
            place: "York, England".into(),
            details: crate::model::PersonDetails {
                birth_name: "Ellis White".into(),
                death_place: "Bath, England".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(card_subtitle(&person).as_deref(), Some("1890 – BEF 1965"));
        assert_eq!(
            CardPreview::new(&person).details,
            [
                "Birth name · Ellis White",
                "Born · 2 MAY 1890 · York, England",
                "Died · BEF 1965 · Bath, England",
            ]
        );
        person.born.clear();
        person.died.clear();
        assert_eq!(card_subtitle(&person).as_deref(), Some("York, England"));
        person.place.clear();
        assert!(card_subtitle(&person).is_none());
    }

    #[test]
    fn canvas_selection_updates_connector_highlights_without_rerouting() {
        let mut family = Family::sample();
        family.partnerships.push([1, 4]);
        let rows = family.generation_indices();
        let mut scene = Scene::new(
            &rows,
            &family,
            GraphFocus::default(),
            None,
            &crate::tags::TagFilter::default(),
        );
        let routes = scene.lines.segments.as_ptr();
        let partnership = scene.partnerships.segments[0].link;
        assert!(matches!(partnership, Connector::Partner(1, 4)));
        let family_of_daniel = scene.family_by_child[&3];
        assert!(scene.lines.segments.iter().any(
            |segment| matches!(segment.link, Connector::Family(id) if id == family_of_daniel)
        ));

        scene.select(Some(6));
        assert!(scene.connector_active(Connector::Family(family_of_daniel)));
        assert!(scene.connector_active(Connector::Child(3)));
        assert!(!scene.connector_active(Connector::Child(5)));
        assert!(!scene.connector_active(partnership));
        assert_eq!(scene.overview_person(), scene.layout.card_bounds(6));

        scene.select(Some(8));
        assert!(scene.connector_active(Connector::Family(family_of_daniel)));
        assert!(!scene.connector_active(Connector::Child(3)));
        assert!(scene.connector_active(Connector::Child(5)));
        scene.select(Some(1));
        assert!(scene.connector_active(partnership));
        scene.select(None);
        assert!(!scene.connector_active(partnership));
        assert!(scene.overview_person().is_none());
        assert_eq!(scene.lines.segments.as_ptr(), routes);
    }

    #[test]
    fn card_navigation_follows_rendered_rows_and_does_not_wrap() {
        use super::CardDirection::*;
        let family = crate::model::Family::sample();
        let scene = Scene::new(
            &[vec![0, 1], vec![], vec![2, 3, 4]],
            &family,
            GraphFocus::default(),
            None,
            &crate::tags::TagFilter::default(),
        );
        assert_eq!(scene.adjacent_card(1, Left), None);
        assert_eq!(scene.adjacent_card(1, Right), Some(1));
        assert_eq!(scene.adjacent_card(2, Right), None);
        assert_eq!(scene.adjacent_card(2, Down), Some(4));
        assert_eq!(scene.adjacent_card(5, Up), Some(1));
        assert_eq!(scene.adjacent_card(6, Up), None);
        let view = gpui::Bounds::new(
            gpui::point(gpui::px(1_000.), gpui::px(1_000.)),
            gpui::size(gpui::px(600.), gpui::px(500.)),
        );
        assert_eq!(scene.closest_card(view, 1.), Some(0));
    }

    #[test]
    fn parent_spotlight_labels_each_link_and_keeps_off_branch_parents_in_the_list() {
        use super::ParentKind;
        let mut family = crate::model::Family::sample();
        family.people[2].set_parent_kind(1, ParentKind::Biological);
        family.people[2].set_parent_kind(2, ParentKind::Adoptive);
        let focus = GraphFocus {
            parent_focus: Some(3),
            ..GraphFocus::default()
        };
        let scene = Scene::new(
            &family.generation_indices(),
            &family,
            focus,
            None,
            &crate::tags::TagFilter::default(),
        );
        let spotlight = scene.parent_spotlight().unwrap();
        assert_eq!(spotlight.person, 3);
        assert_eq!(
            spotlight.parents,
            [(1, ParentKind::Biological), (2, ParentKind::Adoptive)]
        );
        assert_eq!(spotlight.visible_parents.len(), 2);
        assert!(!spotlight.lines.segments.is_empty());

        let branch = Scene::new(
            &[vec![1], vec![2]],
            &family,
            focus,
            None,
            &crate::tags::TagFilter::default(),
        );
        let spotlight = branch.parent_spotlight().unwrap();
        assert_eq!(spotlight.parents.len(), 2);
        assert_eq!(spotlight.visible_parents.len(), 1);
        assert_eq!(spotlight.visible_parents[&2], ParentKind::Adoptive);
        assert!(branch.layout.card_center(1).is_none());
    }

    #[test]
    fn separate_descendant_branches_do_not_touch_between_generations() {
        use super::{CARD_H, Layout, route_connectors};

        for (left_count, right_count) in [(3, 1), (4, 1), (1, 4)] {
            let mut family = Family {
                people: [(1, vec![]), (2, vec![]), (3, vec![1]), (4, vec![2])]
                    .into_iter()
                    .map(|(id, parents)| Person {
                        id,
                        parents,
                        name: format!("Person {id}"),
                        ..Person::default()
                    })
                    .collect(),
                partnerships: vec![[1, 2]],
                ..Family::default()
            };
            for index in 0..left_count.max(right_count) {
                for (parent, count) in [(3, left_count), (4, right_count)] {
                    if index < count {
                        let id = family.people.len() as PersonId + 1;
                        family.people.push(Person {
                            id,
                            parents: vec![parent],
                            name: format!("Person {id}"),
                            ..Person::default()
                        });
                    }
                }
            }
            let rows = family.generations();
            let layout = Layout::new(&rows, 1.);
            let connectors = route_connectors(&rows, &family, &layout);
            let family = &family;
            let branches = |parent| {
                connectors.parents.iter().filter(move |segment| {
                    matches!(segment.link, Connector::Child(id)
                        if id >= 5 && family.get(id).unwrap().parents == [parent])
                })
            };
            for (parent, count) in [(3, left_count), (4, right_count)] {
                let node = layout.positions[&parent];
                assert_eq!(
                    branches(parent)
                        .filter(|segment| segment.a == (node.x, node.y + CARD_H))
                        .count(),
                    count,
                );
            }
            let overlaps =
                |a: f32, b: f32, c: f32, d: f32| a.min(b) <= c.max(d) && c.min(d) <= a.max(b);
            assert!(
                branches(3).all(|left| branches(4).all(|right| {
                    !overlaps(left.a.0, left.b.0, right.a.0, right.b.0)
                        || !overlaps(left.a.1, left.b.1, right.a.1, right.b.1)
                })),
                "branches with {left_count} and {right_count} grandchildren touch"
            );
        }
    }

    #[test]
    fn nonadjacent_co_parents_and_partners_route_around_portraits() {
        use super::{CARD_H, Connectors, Layout, route_connectors};
        use crate::model::{Family, Person};

        let family = Family {
            people: (1..=7)
                .map(|id| Person {
                    id,
                    name: format!("Person {id}"),
                    parents: match id {
                        6 => vec![1, 4],
                        7 => vec![2, 5],
                        _ => Vec::new(),
                    },
                    ..Person::default()
                })
                .collect(),
            partnerships: vec![[1, 5]],
            ..Family::default()
        };
        let rows = vec![
            family.people[..5].iter().collect(),
            family.people[5..].iter().collect(),
        ];
        let layout = Layout::new(&rows, 1.);
        let Connectors {
            parents, partners, ..
        } = route_connectors(&rows, &family, &layout);
        let bottom = layout.positions[&1].y + CARD_H;
        let rails: Vec<_> = parents
            .iter()
            .chain(&partners)
            .filter(|segment| {
                segment.a.1 == segment.b.1 && segment.a.1 > bottom && segment.a.1 < bottom + 32.
            })
            .map(|segment| segment.a.1)
            .collect();
        assert_eq!(rails, [bottom + 11.5, bottom + 15., bottom + 8.]);
        for (_, bounds) in layout.cards() {
            let bounds = bounds.inset(gpui::px(1.));
            let inside = Clip {
                left: bounds.origin.x.into(),
                right: bounds.right().into(),
                top: bounds.origin.y.into(),
                bottom: bounds.bottom().into(),
            };
            assert!(
                parents
                    .iter()
                    .chain(&partners)
                    .all(|&segment| visible_span(segment, inside).is_none())
            );
        }
    }

    #[test]
    fn tag_highlights_use_visible_scope_and_preserve_every_card() {
        let mut family = crate::model::Family::sample();
        family.people[0].profile.tags.push("Research lead".into());
        family.people[2].profile.tags.push("Research lead".into());
        family.people[7].profile.tags.push("Research lead".into());
        let rows = vec![vec![0, 1], vec![2, 4], vec![6]];
        let filter = crate::tags::TagFilter {
            keys: std::collections::BTreeSet::from(["research lead".into()]),
            ..Default::default()
        };
        let scene = Scene::new(&rows, &family, GraphFocus::default(), None, &filter);
        assert_eq!(scene.tag_highlights().unwrap().order, [1, 3]);
        assert_eq!(scene.layout.cards().count(), 5);
        assert!(scene.layout.card_center(2).is_some());
        assert!(scene.layout.card_center(8).is_none());
    }
    use crate::{
        lineage::{Direction, Lineage},
        model::{Family, Person, PersonId},
    };
    use gpui::{Bounds, Point, point, px, size};

    #[test]
    fn changing_branches_only_replaces_the_branch_camera() {
        let mut viewport = Viewport {
            pan: point(px(122.), px(-37.)),
            zoom: Some(1.35),
            ..Viewport::default()
        };
        viewport.start_branch();
        assert_eq!(viewport.pan, Point::default());
        assert_eq!(viewport.zoom, None);

        viewport.pan = point(px(5.), px(4.));
        viewport.zoom = Some(0.65);
        viewport.start_branch();
        assert_eq!(viewport.pan, Point::default());
        assert_eq!(viewport.zoom, None);
        viewport.back_to_full_tree();
        assert_eq!(viewport.pan, point(px(122.), px(-37.)));
        assert_eq!(viewport.zoom, Some(1.35));
    }

    #[test]
    fn constructs_a_branch_canvas_with_hidden_coparents_and_partners() {
        let family = Family::sample();
        let lineage = Lineage {
            root: 3,
            direction: Direction::Descendants,
            depth: 2,
        };
        let branch = lineage.layout(&family).unwrap();
        let rows: Vec<Vec<&Person>> = branch
            .rows
            .iter()
            .map(|row| row.iter().map(|&index| &family.people[index]).collect())
            .collect();
        let included: Vec<_> = rows.iter().flatten().map(|person| person.id).collect();
        assert!(
            family
                .partnerships
                .iter()
                .any(|pair| pair.contains(&3) && pair.iter().any(|id| !included.contains(id)))
        );
        assert!(
            rows.iter()
                .flatten()
                .any(|person| person.parents.iter().any(|id| !included.contains(id)))
        );
        let scene = Scene::new(
            &branch.rows,
            &family,
            GraphFocus {
                branch_root: Some(3),
                ..GraphFocus::default()
            },
            None,
            &crate::tags::TagFilter::default(),
        );
        let _canvas = diagram(
            &scene,
            &family,
            0.8,
            Bounds::new(Point::default(), size(px(1200.), px(740.))),
            None,
            |_, _, _| {},
            |_, _, _| {},
        );
    }

    #[test]
    fn visible_cards_match_full_scan_at_different_pan_positions_and_zooms() {
        let family = Family {
            people: (1..=12_000)
                .map(|id| Person {
                    id,
                    ..Person::default()
                })
                .collect(),
            ..Family::default()
        };
        let rows: Vec<Vec<usize>> = (0..20)
            .map(|row| (row * 600..(row + 1) * 600).collect())
            .collect();
        let scene = Scene::new(
            &rows,
            &family,
            GraphFocus::default(),
            None,
            &crate::tags::TagFilter::default(),
        );
        let window = size(px(1100.), px(750.));
        for (pan_x, pan_y, zoom) in [
            (0., 0., 1.),
            (-15_000., -1200., 1.),
            (-31_000., -400., 0.5),
            (-40., 10., 0.01),
            (1200., 800., 2.),
        ] {
            let view = Bounds::new(point(px(pan_x), px(pan_y)), window);
            let bounds = Bounds::new(Point::default(), window);
            let expected: Vec<_> = scene
                .layout
                .cards()
                .filter_map(|(id, card)| {
                    let projected = Bounds::new(
                        view.origin + card.origin * zoom,
                        size(card.size.width * zoom, card.size.height * zoom),
                    );
                    projected.intersects(&bounds).then_some(id)
                })
                .collect();
            let actual: Vec<_> = scene
                .visible_cards(view, zoom)
                .map(|(index, _, _)| family.people[index].id)
                .collect();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn indexed_connectors_keep_crossing_routes_and_clip_long_dashes() {
        let clip = Clip {
            left: 500.,
            top: 0.,
            right: 520.,
            bottom: 20.,
        };
        let long = Segment {
            a: (0., 10.),
            b: (100_000., 10.),
            link: Connector::Overlay,
        };
        let reversed = Segment {
            a: (100_000., 10.),
            b: (0., 10.),
            link: Connector::Overlay,
        };
        let mut segments: Vec<_> = (0..1000)
            .map(|column| {
                let x = column as f32 * 4.;
                Segment {
                    a: (x, -100.),
                    b: (x, 200.),
                    link: Connector::Overlay,
                }
            })
            .collect();
        segments.push(long);
        segments.push(reversed);
        let expected = segments
            .iter()
            .filter(|&&line| Clip::around(line).intersects(clip))
            .count();
        let visible = SegmentIndex::new(segments).visible(clip);
        assert_eq!(visible.len(), expected);
        assert_eq!(visible_span(long, clip), Some((0.005, 0.0052)));
        let (start, end) = visible_span(reversed, clip).unwrap();
        assert!(((end - start) * 100_000. - 20.).abs() < 0.01);
    }
}
