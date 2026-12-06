use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt::Write,
    io::Write as _,
    path::Path,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::NaiveDate;

use crate::{
    life::DatePoint,
    model::{Citation, Family, Person, PersonId},
    relationships::ParentKind,
    share::historical_dates,
    storage,
};

const PATHS_PER_PAGE: usize = 8;
const MAX_CHART_PATHS: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    Pedigree,
    FamilySheet,
    DescendantRegister,
    Research,
}

impl ReportKind {
    pub const ALL: [Self; 3] = [Self::Pedigree, Self::FamilySheet, Self::DescendantRegister];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pedigree => "Pedigree chart",
            Self::FamilySheet => "Family group sheet",
            Self::DescendantRegister => "Descendant register",
            Self::Research => "Research report",
        }
    }

    pub fn generation_limits(self) -> Option<std::ops::RangeInclusive<usize>> {
        match self {
            Self::Pedigree => Some(2..=4),
            Self::FamilySheet | Self::Research => None,
            Self::DescendantRegister => Some(2..=8),
        }
    }

    pub fn filename(self) -> String {
        format!("{}.html", self.label())
    }
}

#[derive(Clone, Copy)]
pub struct ReportOptions {
    pub root: PersonId,
    pub kind: ReportKind,
    pub generations: usize,
    pub partner: Option<PersonId>,
    pub photos: bool,
    pub sources: bool,
    pub private: bool,
}

impl ReportOptions {
    pub fn new(root: PersonId) -> Self {
        Self {
            root,
            kind: ReportKind::Pedigree,
            generations: 4,
            partner: None,
            photos: false,
            sources: true,
            private: false,
        }
    }
}

pub struct PrintableReport {
    pub kind: ReportKind,
    html: String,
}

struct ReportPerson {
    name: String,
    born: String,
    died: String,
    birth_place: String,
    death_place: String,
    portrait: Option<String>,
}

struct Writer<'a> {
    family: &'a Family,
    people: HashMap<PersonId, &'a Person>,
    options: ReportOptions,
    today: NaiveDate,
    private_names: HashMap<PersonId, usize>,
    out: String,
}

impl PrintableReport {
    pub fn prepare(
        family: &Family,
        options: ReportOptions,
        today: NaiveDate,
    ) -> Result<Self, String> {
        family.validate()?;
        if family.get(options.root).is_none() {
            return Err("Choose a person for the report.".into());
        }
        if let Some(limits) = options.kind.generation_limits()
            && !limits.contains(&options.generations)
        {
            return Err(format!(
                "Choose between {} and {} generations.",
                limits.start(),
                limits.end()
            ));
        }
        if options.kind == ReportKind::FamilySheet
            && options.partner.is_some_and(|id| {
                !family_report_partners(family, options.root)
                    .iter()
                    .any(|person| person.id == id)
            })
        {
            return Err("Choose a partner or co-parent from this family.".into());
        }
        let people = family
            .people
            .iter()
            .map(|person| (person.id, person))
            .collect();
        let private_names = family
            .people
            .iter()
            .enumerate()
            .map(|(index, person)| (person.id, index + 1))
            .collect();
        let mut writer = Writer {
            family,
            people,
            options,
            today,
            private_names,
            out: String::new(),
        };
        writer.header();
        match options.kind {
            ReportKind::Pedigree => writer.pedigree(),
            ReportKind::FamilySheet => writer.family_sheet(),
            ReportKind::DescendantRegister => writer.descendant_register(),
            ReportKind::Research => {
                return Err("Open a resolved task to export a research report.".into());
            }
        }
        writer.out.push_str("</main></body></html>");
        Ok(Self {
            kind: options.kind,
            html: writer.out,
        })
    }

    #[cfg(test)]
    pub fn write(&self, path: &Path) -> Result<(), String> {
        self.write_when(path, || Ok(()))
    }

    pub(crate) fn write_when(
        &self,
        path: &Path,
        before_commit: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<(), String> {
        storage::write_atomic_when(
            path,
            false,
            |file| file.write_all(self.html.as_bytes()),
            before_commit,
        )
        .map_err(|error| error.to_string())
    }

    pub(crate) fn research(body: String) -> Self {
        let mut html = document_header(ReportKind::Research.label(), "A4", "sheet research");
        html.push_str(&body);
        html.push_str("</main></body></html>");
        Self {
            kind: ReportKind::Research,
            html,
        }
    }
}

pub fn family_report_partners(family: &Family, root: PersonId) -> Vec<&Person> {
    let ids: HashSet<_> = family
        .partners_of(root)
        .map(|person| person.id)
        .chain(
            family
                .children_of(root)
                .flat_map(|child| child.parents.iter().copied())
                .filter(|&id| id != root),
        )
        .collect();
    let mut people: Vec<_> = family
        .people
        .iter()
        .filter(|person| ids.contains(&person.id))
        .collect();
    people.sort_by_cached_key(|person| (person.name.to_lowercase(), person.id));
    people
}

impl<'a> Writer<'a> {
    fn header(&mut self) {
        let title = self.options.kind.label();
        let (page, class) = match self.options.kind {
            ReportKind::Pedigree => ("A4 landscape", "pedigree"),
            ReportKind::FamilySheet | ReportKind::Research => ("A4", "sheet"),
            ReportKind::DescendantRegister => ("A4", "sheet register"),
        };
        self.out.push_str(&document_header(title, page, class));
    }

    fn header_section(&mut self, heading: &str, name: &str, context: &str) {
        write!(self.out, r#"<header><div><p class="kicker">{}</p><h1>{}</h1></div><p class="subtle">{}</p></header>"#,
            escape(heading), escape(name), escape(context)).unwrap();
    }

    fn footer(&mut self) {
        let label = if self.options.private {
            "Geyn · Private copy"
        } else {
            "Geyn"
        };
        write!(self.out, "<footer>{label}</footer>").unwrap();
    }

    fn display(&self, id: PersonId) -> ReportPerson {
        let person = self.people[&id];
        if self.options.private {
            let (name, born, died) = match historical_dates(person, self.today) {
                Some((born, died)) => (person.name.clone(), born, died),
                None => (
                    format!("Private person {}", self.private_names[&id]),
                    String::new(),
                    String::new(),
                ),
            };
            return ReportPerson {
                name,
                born,
                died,
                birth_place: String::new(),
                death_place: String::new(),
                portrait: None,
            };
        }
        ReportPerson {
            name: person.name.clone(),
            born: person.born.clone(),
            died: person.died.clone(),
            birth_place: person.place.clone(),
            death_place: person.details.death_place.clone(),
            portrait: self
                .options
                .photos
                .then(|| {
                    person
                        .portrait
                        .as_ref()
                        .map(|photo| STANDARD.encode(photo.jpeg()))
                })
                .flatten(),
        }
    }

    fn accessible_name(&self, id: PersonId) -> String {
        // Names are used on their own frequently, so avoid encoding photos for table labels.
        let person = self.people[&id];
        if self.options.private && historical_dates(person, self.today).is_none() {
            format!("Private person {}", self.private_names[&id])
        } else {
            person.name.clone()
        }
    }

    fn pedigree(&mut self) {
        let root = self.options.root;
        let name = self.accessible_name(root);
        let (members, ranked) = self.known_ancestors();
        let references: Vec<_> = if self.options.sources && !self.options.private {
            members
                .iter()
                .flat_map(|&id| self.person_references(id))
                .collect()
        } else {
            Vec::new()
        };
        let inline_sources = references.len() <= 2
            && references.iter().all(|(context, citation)| {
                self.family.source(citation.source).is_some_and(|source| {
                    context.len()
                        + citation.locator.len()
                        + source.title.len()
                        + source.author.len()
                        + source.publication.len()
                        < 140
                })
            });
        if let Some(paths) = self.chart_paths() {
            let total = paths.len().div_ceil(PATHS_PER_PAGE);
            for (index, page) in paths.chunks(PATHS_PER_PAGE).enumerate() {
                let compact = inline_sources && !references.is_empty() && index + 1 == total;
                if compact {
                    self.out
                        .push_str(r#"<article class="report-page chart-with-inline-sources">"#);
                } else {
                    self.out.push_str(r#"<article class="report-page">"#);
                }
                let label = if total > 1 {
                    format!("Chart {} of {total}", index + 1)
                } else {
                    format!("Up to {} generations", self.options.generations)
                };
                self.header_section("Pedigree chart", &name, &label);
                self.chart_page(page);
                if compact {
                    self.render_citations(&references);
                }
                self.footer();
                self.out.push_str("</article>");
            }
        } else {
            self.out.push_str(r#"<article class="report-page">"#);
            let label = format!("Up to {} generations", self.options.generations);
            self.header_section("Ancestor register", &name, &label);
            self.record_table("Ancestors and parent links", &members, Some(&ranked));
            if inline_sources {
                self.render_citations(&references);
            }
            self.footer();
            self.out.push_str("</article>");
        }
        if !inline_sources && !references.is_empty() {
            self.out.push_str(r#"<article class="report-page">"#);
            self.header_section("Pedigree chart", &name, "Sources");
            self.render_citations(&references);
            self.footer();
            self.out.push_str("</article>");
        }
    }
    fn known_ancestors(&self) -> (Vec<PersonId>, HashMap<PersonId, usize>) {
        let mut queue = VecDeque::from([(self.options.root, 0)]);
        let mut generation = HashMap::new();
        let mut members = Vec::new();
        while let Some((id, depth)) = queue.pop_front() {
            if let std::collections::hash_map::Entry::Vacant(slot) = generation.entry(id) {
                slot.insert(depth);
                members.push(id);
                if depth + 1 < self.options.generations {
                    queue.extend(
                        self.people[&id]
                            .parents
                            .iter()
                            .map(|&parent| (parent, depth + 1)),
                    );
                }
            }
        }
        (members, generation)
    }

    fn chart_paths(&self) -> Option<Vec<Vec<PersonId>>> {
        let mut pending = vec![vec![self.options.root]];
        let mut paths = Vec::new();
        while let Some(path) = pending.pop() {
            let person = self.people[path.last()?];
            if path.len() == self.options.generations || person.parents.is_empty() {
                paths.push(path);
            } else {
                if paths.len() + pending.len() + person.parents.len() > MAX_CHART_PATHS {
                    return None;
                }
                for &parent in person.parents.iter().rev() {
                    let mut next = path.clone();
                    next.push(parent);
                    pending.push(next);
                }
            }
        }
        Some(paths)
    }

    fn chart_page(&mut self, paths: &[Vec<PersonId>]) {
        let cols = paths.iter().map(Vec::len).max().unwrap_or(1);
        let rows = paths.len();
        write!(self.out, r#"<div class="chart-frame"><div class="chart" style="--columns:{cols};--rows:{rows};--chart-height:{}mm">"#, 17 * rows).unwrap();
        let mut cells: Vec<Vec<Option<f32>>> = vec![vec![None; cols]; rows];
        let parts = 100. / cols as f32;
        for column in 0..cols {
            let mut first = 0;
            while first < rows {
                let Some(&id) = paths[first].get(column) else {
                    first += 1;
                    continue;
                };
                let last = (first + 1..rows)
                    .find(|&index| paths[index].get(..=column) != paths[first].get(..=column))
                    .unwrap_or(rows);
                let center = 100. * (first + last) as f32 / (2. * rows as f32);
                if column > 0
                    && let Some(anchor) = cells[first][column - 1]
                {
                    let left = (column as f32 - 0.07) * parts;
                    let middle = column as f32 * parts;
                    let right = (column as f32 + 0.07) * parts;
                    self.edge(true, left, anchor, middle - left);
                    if (anchor - center).abs() > 0.001 {
                        self.edge(false, middle, anchor.min(center), (anchor - center).abs());
                    }
                    self.edge(true, middle, center, right - middle);
                }
                for row in &mut cells[first..last] {
                    row[column] = Some(center);
                }
                let person = self.display(id);
                let parent_label = if column == 0 {
                    None
                } else {
                    let relation = self.people[&paths[first][column - 1]].parent_kind(id);
                    (relation != ParentKind::Unspecified && !self.options.private)
                        .then_some(relation.label())
                };
                let span = last - first;
                let style = if column == 0 { " root" } else { "" };
                write!(
                    self.out,
                    r#"<div class="card{style}" style="grid-row:{}/span {span};grid-column:{}">"#,
                    first + 1,
                    column + 1
                )
                .unwrap();
                portrait(&mut self.out, person.portrait.as_deref());
                write!(self.out, "<div><h3>{}</h3>", escape(&person.name)).unwrap();
                let life = lifespan(&person);
                if !life.is_empty() {
                    write!(self.out, "<small>{}</small>", escape(&life)).unwrap();
                }
                if let Some(label) = parent_label {
                    write!(self.out, "<small>{label}</small>").unwrap();
                }
                self.out.push_str("</div></div>");
                first = last;
            }
        }
        self.out.push_str("</div></div>");
    }

    fn edge(&mut self, horizontal: bool, x: f32, y: f32, length: f32) {
        let (class, dimension) = if horizontal {
            ("horizontal", "width")
        } else {
            ("vertical", "height")
        };
        write!(self.out, r#"<span aria-hidden="true" class="edge {class}" style="left:{x:.5}%;top:{y:.5}%;{dimension}:{length:.5}%"></span>"#).unwrap();
    }

    fn descendant_register(&mut self) {
        let root = self.options.root;
        let children = self.family.children_index();
        let mut rows = vec![vec![root]];
        let mut entries = HashMap::from([(root, 1)]);
        for generation in 1..self.options.generations {
            let mut row = Vec::new();
            for parent in &rows[generation - 1] {
                let Some(children) = children.get(parent) else {
                    continue;
                };
                let mut children = children.clone();
                children.sort_by_cached_key(|child| {
                    let date = if self.options.private {
                        historical_dates(child, self.today)
                            .and_then(|(born, _)| DatePoint::parse(&born))
                    } else {
                        DatePoint::parse(child.born.trim())
                    }
                    .map(DatePoint::start);
                    (date.is_none(), date, child.id)
                });
                for child in children {
                    let number = entries.len() + 1;
                    if let std::collections::hash_map::Entry::Vacant(slot) = entries.entry(child.id)
                    {
                        slot.insert(number);
                        row.push(child.id);
                    }
                }
            }
            if row.is_empty() {
                break;
            }
            rows.push(row);
        }

        let has_more = rows.last().unwrap().iter().any(|id| {
            children.get(id).is_some_and(|children| {
                children
                    .iter()
                    .any(|child| !entries.contains_key(&child.id))
            })
        });
        self.out.push_str(r#"<article class="report-page">"#);
        self.header_section(
            "Descendant register",
            &self.accessible_name(root),
            &descendant_count(rows.len(), entries.len()),
        );
        if entries.len() == 1 {
            self.out.push_str("<p>No descendants recorded.</p>");
        }
        if has_more {
            self.out
                .push_str("<p>Some lines continue beyond this report’s generation limit.</p>");
        }
        if rows.len() > 1 {
            self.out
                .push_str(r#"<nav class="register-index" aria-label="Generations">"#);
            for index in 1..=rows.len() {
                write!(
                    self.out,
                    r##"<a href="#generation-{index}">Generation {index}</a>"##
                )
                .unwrap();
            }
            self.out.push_str("</nav>");
        }
        for (index, row) in rows.iter().enumerate() {
            let generation = index + 1;
            write!(self.out, r#"<section id="generation-{generation}" class="register-generation"><h2>Generation {generation}</h2><div class="register-entries">"#).unwrap();
            for &id in row {
                let number = entries[&id];
                let person = self.people[&id];
                let display = self.display(id);
                write!(self.out, r#"<div class="register-entry" id="entry-{number}"><div class="member-title"><span class="register-number">{number}</span>"#).unwrap();
                portrait(&mut self.out, display.portrait.as_deref());
                write!(self.out, "<h3>{}</h3></div><dl>", escape(&display.name)).unwrap();
                self.vital_rows(&display);
                self.register_links(
                    "Parents",
                    person
                        .parents
                        .iter()
                        .map(|&parent| (parent, person.parent_kind(parent))),
                    &entries,
                );
                self.register_links(
                    "Children",
                    children
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .map(|child| (child.id, child.parent_kind(id))),
                    &entries,
                );
                self.out.push_str("</dl></div>");
            }
            self.out.push_str("</div></section>");
        }
        if self.options.sources && !self.options.private {
            let references: Vec<_> = rows
                .into_iter()
                .flatten()
                .flat_map(|id| {
                    let number = entries[&id];
                    self.person_references(id)
                        .into_iter()
                        .map(move |(context, citation)| (format!("{number}. {context}"), citation))
                })
                .collect();
            self.render_citations(&references);
        }
        self.footer();
        self.out.push_str("</article>");
    }

    fn register_links(
        &mut self,
        label: &str,
        relatives: impl Iterator<Item = (PersonId, ParentKind)>,
        entries: &HashMap<PersonId, usize>,
    ) {
        let mut links: Vec<_> = relatives
            .filter_map(|(id, kind)| Some((*entries.get(&id)?, id, kind)))
            .collect();
        if links.is_empty() {
            return;
        }
        links.sort_unstable_by_key(|&(number, _, _)| number);
        write!(self.out, "<dt>{label}</dt><dd>").unwrap();
        for (index, (number, id, kind)) in links.into_iter().enumerate() {
            if index != 0 {
                self.out.push_str("; ");
            }
            write!(
                self.out,
                r##"<a href="#entry-{number}">{number}. {}</a>"##,
                escape(&self.accessible_name(id))
            )
            .unwrap();
            if !self.options.private && kind != ParentKind::Unspecified {
                write!(self.out, " <span class=\"muted\">({})</span>", kind.label()).unwrap();
            }
        }
        self.out.push_str("</dd>");
    }

    fn family_sheet(&mut self) {
        let root = self.options.root;
        let partner = self.options.partner;
        let name = self.accessible_name(root);
        let partners: Vec<_> = match partner {
            Some(partner) => vec![partner],
            None => family_report_partners(self.family, root)
                .into_iter()
                .map(|person| person.id)
                .collect(),
        };
        let mut children: Vec<_> = self
            .family
            .children_of(root)
            .filter(|child| partner.is_none_or(|id| child.parents.contains(&id)))
            .map(|child| child.id)
            .collect();
        children.sort_by_cached_key(|id| {
            let date = DatePoint::parse(self.people[id].born.trim()).map(DatePoint::start);
            (date.is_none(), date, *id)
        });
        self.out.push_str(r#"<article class="report-page">"#);
        self.header_section("Family group sheet", &name, "");
        self.out.push_str(r#"<div class="family-members">"#);
        self.member(root, "Focus person", true);
        for &id in &partners {
            let role = if self
                .family
                .partnerships
                .iter()
                .any(|pair| pair.contains(&root) && pair.contains(&id))
            {
                "Partner"
            } else {
                "Co-parent"
            };
            self.member(id, role, false);
        }
        self.out.push_str("</div>");
        if !children.is_empty() {
            self.record_table("Children", &children, None);
        }
        let mut references = Vec::new();
        if !self.options.private {
            let events: Vec<_> = self
                .family
                .relationship_events_for(root)
                .filter(|(_, group)| partner.is_none_or(|seen| group.participants.contains(&seen)))
                .collect();
            if !events.is_empty() {
                self.out.push_str(r#"<section><h2>Shared events</h2><table class="records"><thead><tr><th>Event</th><th>With</th><th>Date</th><th>Place</th></tr></thead><tbody>"#);
                for (_, group) in events {
                    let event = &group.event;
                    let other = group
                        .participants
                        .iter()
                        .filter(|&&id| id != root)
                        .map(|&id| self.accessible_name(id))
                        .collect::<Vec<_>>()
                        .join(", ");
                    write!(
                        self.out,
                        "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        escape(event.kind.label()),
                        escape(&other),
                        escape(&event.date),
                        escape(&event.place)
                    )
                    .unwrap();
                    if self.options.sources {
                        references.extend(event.citations.iter().map(|citation| {
                            (format!("{} · {}", event.kind.label(), other), citation)
                        }));
                    }
                }
                self.out.push_str("</tbody></table></section>");
            }
            if self.options.sources {
                references.extend(
                    std::iter::once(root)
                        .chain(partners)
                        .chain(children)
                        .flat_map(|id| self.person_references(id)),
                );
                self.render_citations(&references);
            }
        }
        self.footer();
        self.out.push_str("</article>");
    }

    fn member(&mut self, id: PersonId, role: &str, root: bool) {
        let person = self.display(id);
        let class = if root { " root" } else { "" };
        write!(
            self.out,
            r#"<div class="member{class}"><div class="member-title">"#
        )
        .unwrap();
        portrait(&mut self.out, person.portrait.as_deref());
        write!(
            self.out,
            r#"<div><p class="role">{role}</p><h3>{}</h3></div></div>"#,
            escape(&person.name)
        )
        .unwrap();
        self.out.push_str("<dl>");
        self.vital_rows(&person);
        self.out.push_str("</dl></div>");
    }

    fn vital_rows(&mut self, person: &ReportPerson) {
        for (label, date, place) in [
            ("Born", &person.born, &person.birth_place),
            ("Died", &person.died, &person.death_place),
        ] {
            if !date.is_empty() || !place.is_empty() {
                write!(
                    self.out,
                    "<dt>{label}</dt><dd>{}</dd>",
                    escape(&dated_place(date, place))
                )
                .unwrap();
            }
        }
    }

    fn record_table(
        &mut self,
        heading: &str,
        members: &[PersonId],
        ranked: Option<&HashMap<PersonId, usize>>,
    ) {
        write!(self.out, r#"<section><h2>{heading}</h2><table class="records"><thead><tr><th>Person</th><th>Born</th><th>Died</th>"#).unwrap();
        if ranked.is_some() {
            self.out.push_str("<th>Parents in this report</th>");
        }
        self.out.push_str("</tr></thead><tbody>");
        for &id in members {
            let role = if ranked.is_none() && !self.options.private {
                let relation = self.people[&id].parent_kind(self.options.root);
                (relation != ParentKind::Unspecified).then_some(relation.label())
            } else {
                None
            };
            let person = self.display(id);
            write!(
                self.out,
                "<tr><td>{}{}</td><td>{}</td><td>{}</td>",
                escape(&person.name),
                role.map(|role| format!("<br><small>{role}</small>"))
                    .unwrap_or_default(),
                escape(&dated_place(&person.born, &person.birth_place)),
                escape(&dated_place(&person.died, &person.death_place))
            )
            .unwrap();
            if let Some(ranked) = ranked {
                let names = self.people[&id]
                    .parents
                    .iter()
                    .filter(|parent| ranked.contains_key(parent))
                    .map(|&parent| self.accessible_name(parent))
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(self.out, "<td>{}</td>", escape(&names)).unwrap();
            }
            self.out.push_str("</tr>");
        }
        self.out.push_str("</tbody></table></section>");
    }

    fn person_references(&self, id: PersonId) -> Vec<(String, &'a Citation)> {
        let person = self.people[&id];
        let references = person.citations.iter().map(|citation| {
            (
                format!("{} · {}", person.name, citation.scope.label()),
                citation,
            )
        });
        references
            .chain(person.profile.events.iter().flat_map(|event| {
                event.citations.iter().map(|citation| {
                    let date = if event.date.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", event.date)
                    };
                    (
                        format!("{} · {}{date}", person.name, event.name()),
                        citation,
                    )
                })
            }))
            .collect()
    }

    fn render_citations(&mut self, references: &[(String, &Citation)]) {
        if references.is_empty() {
            return;
        }
        let mut seen = HashSet::new();
        self.out
            .push_str(r#"<section><h2>Sources</h2><ol class="citations">"#);
        for (context, citation) in references {
            let Some(source) = self.family.source(citation.source) else {
                continue;
            };
            let link = citation.web_link(Some(source)).map(|(url, _)| url);
            if !seen.insert((context.as_str(), source.id, citation.locator.as_str(), link)) {
                continue;
            }
            let title = escape(&source.title);
            self.out.push_str(r#"<li class="citation">"#);
            if let Some(url) = link {
                write!(
                    self.out,
                    r#"<strong><a href="{}" rel="noreferrer">{title}</a></strong>"#,
                    escape(url)
                )
                .unwrap();
            } else {
                write!(self.out, "<strong>{title}</strong>").unwrap();
            }
            for field in [&source.author, &source.publication, &citation.locator] {
                if !field.is_empty() {
                    write!(self.out, " · {}", escape(field)).unwrap();
                }
            }
            write!(self.out, "<small>{}</small></li>", escape(context)).unwrap();
        }
        self.out.push_str("</ol></section>");
    }
}

fn portrait(out: &mut String, portrait: Option<&str>) {
    if let Some(image) = portrait {
        write!(
            out,
            r#"<img class="portrait" alt="" src="data:image/jpeg;base64,{image}">"#
        )
        .unwrap();
    }
}

fn descendant_count(generations: usize, people: usize) -> String {
    let generation_label = if generations == 1 {
        "generation"
    } else {
        "generations"
    };
    let people_label = if people == 1 { "person" } else { "people" };
    format!("{generations} {generation_label} · {people} {people_label}")
}

fn lifespan(person: &ReportPerson) -> String {
    match (person.born.is_empty(), person.died.is_empty()) {
        (false, false) => format!("{} – {}", person.born, person.died),
        (false, true) => format!("Born {}", person.born),
        (true, false) => format!("Died {}", person.died),
        (true, true) => String::new(),
    }
}

fn dated_place(date: &str, place: &str) -> String {
    match (date.is_empty(), place.is_empty()) {
        (false, false) => format!("{date} · {place}"),
        (false, true) => date.to_owned(),
        (true, false) => place.to_owned(),
        (true, true) => String::new(),
    }
}

fn document_header(title: &str, page: &str, class: &str) -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; script-src-attr 'unsafe-inline'"><title>{title} · Geyn</title><style>@page{{size:{page};margin:12mm}}{}</style></head><body class="{class}"><main><div class="toolbar"><button type="button" onclick="window.print()">Print</button></div>"#,
        include_str!("report.css")
    )
}

pub(crate) fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        life::{EventKind, LifeEvent, RelationshipEvent},
        model::{CitationScope, SourceRecord},
    };

    fn test_date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 5).unwrap()
    }

    #[test]
    fn report_encodes_user_text_and_separates_households_and_private_data() {
        let photo =
            crate::photo::Portrait::from_image(image::DynamicImage::new_rgb8(130, 130)).unwrap();
        let family = Family {
            people: vec![
                Person {
                    id: 1,
                    name: "Riley <script> & Example".into(),
                    born: "1980".into(),
                    place: "PRIVATE-PLACE".into(),
                    portrait: Some(photo),
                    ..Default::default()
                },
                Person {
                    id: 2,
                    name: "First Partner".into(),
                    ..Default::default()
                },
                Person {
                    id: 3,
                    name: "Other Partner".into(),
                    ..Default::default()
                },
                Person {
                    id: 4,
                    name: "Selected Child".into(),
                    parents: vec![1, 2],
                    parent_types: [(1, ParentKind::Adoptive)].into_iter().collect(),
                    ..Default::default()
                },
                Person {
                    id: 5,
                    name: "Other Child".into(),
                    parents: vec![1, 3],
                    ..Default::default()
                },
            ],
            partnerships: vec![[1, 2], [1, 3]],
            relationship_events: vec![RelationshipEvent {
                participants: vec![1, 2],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    date: "2010".into(),
                    place: "PRIVATE-CEREMONY".into(),
                    citations: vec![Citation {
                        source: 1,
                        locator: "Page 9".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            }],
            sources: vec![SourceRecord {
                id: 1,
                title: "Record & evidence".into(),
                url: "javascript:alert(1)".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let report = ReportOptions {
            root: 1,
            kind: ReportKind::FamilySheet,
            partner: Some(2),
            photos: true,
            ..ReportOptions::new(1)
        };
        let html = PrintableReport::prepare(&family, report, test_date())
            .unwrap()
            .html;
        assert!(html.contains("Riley &lt;script&gt; &amp; Example"));
        assert!(!html.contains("<script>"));
        assert!(!html.contains("javascript:"));
        assert!(html.contains("Selected Child"));
        assert!(html.contains("Adoptive"));
        assert!(!html.contains("Other Child"));
        assert!(!html.contains("Other Partner"));
        assert!(html.contains("Record &amp; evidence"));
        assert!(html.contains("Page 9"));
        assert!(html.contains("src=\"data:image/jpeg;base64,"));

        let private = ReportOptions {
            private: true,
            ..report
        };
        let html = PrintableReport::prepare(&family, private, test_date())
            .unwrap()
            .html;
        assert!(html.contains("Private person"));
        for excluded in [
            "Riley",
            "PRIVATE-PLACE",
            "PRIVATE-CEREMONY",
            "Record &amp; evidence",
            "Page 9",
            "src=\"data:image",
            "1980",
        ] {
            assert!(
                !html.contains(excluded),
                "private report includes {excluded}"
            );
        }
    }

    #[test]
    fn ancestor_charts_paginate_and_cover_wide_trees_with_a_register() {
        let family = |count: PersonId| Family {
            people: (1..=count + 1)
                .map(|id| Person {
                    id,
                    name: format!("Person {id}"),
                    parents: if id == 1 {
                        (2..=count + 1).collect()
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let small = PrintableReport::prepare(&family(9), ReportOptions::new(1), test_date())
            .unwrap()
            .html;
        assert!(small.contains("Chart 1 of 2"));
        assert!(small.contains("Chart 2 of 2"));
        assert!(small.contains("Person 10</h3>"));
        let wide = PrintableReport::prepare(&family(129), ReportOptions::new(1), test_date())
            .unwrap()
            .html;
        assert!(wide.contains("Ancestor register"));
        assert!(wide.contains("Person 130</td>"));
    }

    #[test]
    fn descendant_register_links_shared_descendants_and_respects_depth_and_privacy() {
        let mut family = Family {
            people: [
                (1, "Ancestor", "1810", vec![]),
                (2, "Younger <child>", "1854", vec![1]),
                (3, "Older child", "1850", vec![1]),
                (4, "Shared descendant", "1889", vec![2, 3]),
                (5, "Living descendant", "1988", vec![4]),
                (6, "Unrelated person", "1872", vec![]),
            ]
            .into_iter()
            .map(|(id, name, born, parents)| Person {
                id,
                name: name.into(),
                born: born.into(),
                parents,
                ..Person::default()
            })
            .collect(),
            sources: vec![SourceRecord {
                id: 1,
                title: "Private register source".into(),
                url: "https://example.test/record".into(),
                ..SourceRecord::default()
            }],
            ..Family::default()
        };
        family.people[3].set_parent_kind(2, ParentKind::Adoptive);
        family.people[3].citations.push(Citation {
            source: 1,
            scope: CitationScope::Birth,
            locator: "Page 11".into(),
            record_url: "https://example.test/record/11?entry=2&image=4".into(),
            ..Citation::default()
        });
        family.people[3].place = "Private place".into();
        family.people[3].portrait = Some(
            crate::photo::Portrait::from_image(image::DynamicImage::new_rgb8(130, 130)).unwrap(),
        );
        let register = ReportOptions {
            kind: ReportKind::DescendantRegister,
            generations: 3,
            photos: true,
            ..ReportOptions::new(1)
        };
        let html = PrintableReport::prepare(&family, register, test_date())
            .unwrap()
            .html;
        assert!(html.contains("3 generations · 4 people"));
        assert!(html.contains("continue beyond this report"));
        assert_eq!(html.matches("id=\"entry-4\"").count(), 1);
        assert_eq!(html.matches("href=\"#entry-4\"").count(), 2);
        assert!(html.contains("href=\"#entry-2\">2. Older child</a>"));
        assert!(html.contains("href=\"#entry-3\">3. Younger &lt;child&gt;</a>"));
        assert!(html.contains("(Adoptive)"));
        assert!(html.contains("Private register source"));
        assert!(html.contains(r#"href="https://example.test/record/11?entry=2&amp;image=4""#));
        assert!(html.contains("4. Shared descendant · Birth"));
        assert!(html.contains("src=\"data:image"));
        assert!(!html.contains("Living descendant"));
        assert!(!html.contains("Unrelated person"));

        let private = ReportOptions {
            generations: 8,
            private: true,
            ..register
        };
        let html = PrintableReport::prepare(&family, private, test_date())
            .unwrap()
            .html;
        assert!(html.contains("4 generations · 5 people"));
        assert!(html.contains("href=\"#entry-5\">5. Private person 5</a>"));
        for excluded in [
            "continue beyond",
            "Living descendant",
            "1988",
            "Private place",
            "Private register source",
            "example.test/record",
            "src=\"data:image",
            "(Adoptive)",
        ] {
            assert!(
                !html.contains(excluded),
                "private register includes {excluded}"
            );
        }

        let single = ReportOptions {
            root: 6,
            ..register
        };
        let html = PrintableReport::prepare(&family, single, test_date())
            .unwrap()
            .html;
        assert!(html.contains("1 generation · 1 person"));
        assert!(html.contains("No descendants recorded"));
    }

    #[test]
    fn prepares_print_fixtures_when_requested() {
        let Some(directory) = std::env::var_os("GEYN_VERIFY_REPORTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        let sample = Family::sample();
        let mut pedigree = Family {
            people: [
                ("Sophie Whitaker", "1977", ""),
                ("Daniel Whitaker", "1954", ""),
                ("Marianne Beaumont", "1958", ""),
                ("Arthur Whitaker", "1928", "2006"),
                ("Evelyn Hart", "1931", "2016"),
                ("Henry Beaumont", "1927", "1998"),
                ("Clara Bennett", "1932", "2011"),
                ("Hugh Whitaker", "1902", "1974"),
                ("Alice Reed", "1905", "1977"),
                ("James Hart", "1900", "1969"),
                ("Martha Ellis", "1904", "1982"),
                ("John Beaumont", "1899", "1972"),
                ("Clara Porter", "1904", "1988"),
                ("Thomas Bennett", "1907", "1978"),
                ("Rose Hughes", "1908", "1995"),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (name, born, died))| {
                let id = index as PersonId + 1;
                Person {
                    id,
                    name: name.into(),
                    born: born.into(),
                    died: died.into(),
                    parents: if id < 8 {
                        vec![id * 2, id * 2 + 1]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                }
            })
            .collect(),
            sources: vec![SourceRecord {
                id: 1,
                title: "Whitaker family archive".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        pedigree.people[3].citations.push(Citation {
            source: 1,
            scope: CitationScope::Birth,
            locator: "Family register, entry 1".into(),
            ..Default::default()
        });
        let options = ReportOptions {
            photos: true,
            kind: ReportKind::FamilySheet,
            ..ReportOptions::new(1)
        };
        PrintableReport::prepare(&sample, options, test_date())
            .unwrap()
            .write(&directory.join("Family group sheet.html"))
            .unwrap();
        PrintableReport::prepare(&pedigree, ReportOptions::new(1), test_date())
            .unwrap()
            .write(&directory.join("Pedigree chart.html"))
            .unwrap();
        let options = ReportOptions {
            kind: ReportKind::DescendantRegister,
            ..options
        };
        PrintableReport::prepare(&sample, options, test_date())
            .unwrap()
            .write(&directory.join("Descendant register.html"))
            .unwrap();
        let mut wide = Family::default();
        for id in 1..=57 {
            wide.people.push(Person {
                id,
                name: format!("Family member {id:02}"),
                born: format!("{}", 1800 + id),
                parents: (id != 1).then_some(id / 2).into_iter().collect(),
                ..Person::default()
            });
        }
        let options = ReportOptions {
            generations: 8,
            ..options
        };
        PrintableReport::prepare(&wide, options, test_date())
            .unwrap()
            .write(&directory.join("Descendant register long.html"))
            .unwrap();
    }
}
