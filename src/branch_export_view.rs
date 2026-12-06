use std::collections::HashSet;

use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    branch_export::BranchExport,
    files::{ExportKind, ExportPayload, FileWorkflow},
    lineage::Lineage,
    model::PersonId,
    person_search::search_key,
    ui::*,
};

const PAGE_SIZE: usize = 6;

#[derive(Clone, Copy)]
pub enum Origin {
    Profile(PersonId),
    Visible(Lineage),
    Group(PersonId),
}

impl Origin {
    fn root(self) -> PersonId {
        match self {
            Self::Profile(id) | Self::Group(id) => id,
            Self::Visible(lineage) => lineage.root,
        }
    }

    fn scope(self) -> Scope {
        match self {
            Self::Profile(_) => Scope::Ancestors,
            Self::Visible(_) => Scope::Visible,
            Self::Group(_) => Scope::Group,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Person,
    Ancestors,
    Descendants,
    Group,
    Visible,
}

impl Scope {
    fn label(self) -> &'static str {
        match self {
            Self::Person => "This person",
            Self::Ancestors => "Ancestors",
            Self::Descendants => "Descendants",
            Self::Group => "Family group",
            Self::Visible => "Visible branch",
        }
    }
}

pub struct BranchExportView {
    origin: Origin,
    scope: Scope,
    include_partners: bool,
    kind: ExportKind,
    revision: u64,
    preview: Result<BranchExport, &'static str>,
    query: Entity<InputState>,
    page: usize,
}

impl Geyn {
    pub fn open_branch_export(
        &mut self,
        origin: Origin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some()
            || self.current_load_error().is_some()
            || self.family().get(origin.root()).is_none()
        {
            return;
        }
        let query = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Find someone in this export…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::SearchInput))
                    .with_label(Some("Find a person in the export".into())),
            );
            field
        });
        cx.subscribe(&query, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                app.set_branch_export_page(0, cx);
            }
        })
        .detach();
        let scope = origin.scope();
        self.file_workflow = Some(FileWorkflow::BranchExport(Box::new(BranchExportView {
            origin,
            scope,
            include_partners: false,
            kind: ExportKind::Gedzip,
            revision: self.family_revision,
            preview: self.prepare_branch_export(origin, scope, false),
            query,
            page: 0,
        })));
        self.panel = None;
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    fn prepare_branch_export(
        &self,
        origin: Origin,
        scope: Scope,
        include_partners: bool,
    ) -> Result<BranchExport, &'static str> {
        let family = self.family();
        let root = origin.root();
        family
            .get(root)
            .ok_or("The focus person is no longer in the tree.")?;
        let from_rows = |rows: &[Vec<usize>]| {
            rows.iter()
                .flatten()
                .map(|&index| family.people[index].id)
                .collect()
        };
        let people = match scope {
            Scope::Person => HashSet::from([root]),
            Scope::Ancestors => family.ancestors(root),
            Scope::Descendants => family.descendants(root),
            Scope::Group => {
                let group = self
                    .family_groups
                    .with_person(root)
                    .ok_or("This family group is unavailable.")?;
                from_rows(&group.rows)
            }
            Scope::Visible => {
                let Origin::Visible(lineage) = origin else {
                    return Err("The branch is unavailable.");
                };
                let branch = lineage.layout(family).ok_or("The branch is unavailable.")?;
                from_rows(&branch.rows)
            }
        };
        BranchExport::prepare(family, people, include_partners && scope != Scope::Group)
    }

    pub fn refresh_branch_export(&mut self) {
        let Some(FileWorkflow::BranchExport(view)) = &self.file_workflow else {
            return;
        };
        if view.revision != self.family_revision {
            self.update_branch_export(view.scope, view.include_partners);
        }
    }

    fn update_branch_export(&mut self, scope: Scope, include_partners: bool) {
        let Some(FileWorkflow::BranchExport(view)) = &self.file_workflow else {
            return;
        };
        let preview = self.prepare_branch_export(view.origin, scope, include_partners);
        if let Some(FileWorkflow::BranchExport(view)) = &mut self.file_workflow {
            view.preview = preview;
            view.scope = scope;
            view.include_partners = include_partners;
            view.revision = self.family_revision;
            view.page = 0;
        }
    }

    fn set_branch_export_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::BranchExport(view)) = &mut self.file_workflow {
            view.page = page;
            cx.notify();
        }
    }

    pub(crate) fn branch_export_payload(&self) -> Option<(ExportPayload, String)> {
        let Some(FileWorkflow::BranchExport(view)) = &self.file_workflow else {
            return None;
        };
        if view.revision != self.family_revision {
            return None;
        }
        let preview = view.preview.as_ref().ok()?;
        let root = self.family().get(view.origin.root())?;
        let name = view.kind.suggested_file(&format!(
            "{} - {}",
            root.name,
            view.scope.label().to_lowercase()
        ));
        Some((ExportPayload::Full(view.kind, preview.family.clone()), name))
    }

    fn save_branch_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((payload, name)) = self.branch_export_payload() {
            self.save_export(payload, &name, window, cx);
        } else {
            self.refresh_branch_export();
            cx.notify();
        }
    }

    fn preview_branch_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_branch_export();
        let Some(FileWorkflow::BranchExport(view)) = &self.file_workflow else {
            return;
        };
        let (Ok(branch), Some(root)) = (&view.preview, self.family().get(view.origin.root()))
        else {
            return;
        };
        let title = format!("{} · {}", root.name, view.scope.label());
        self.preview_family_copy(branch.family.clone(), title, window, cx);
    }

    pub fn branch_export_content(&self, view: &BranchExportView, cx: &mut Context<Self>) -> Div {
        let partner_flag = view.include_partners;
        let scope = view.scope;
        let scopes = [
            Scope::Person,
            Scope::Ancestors,
            Scope::Descendants,
            Scope::Group,
            Scope::Visible,
        ];
        let formats = [
            (ExportKind::Gedzip, "GEDZIP"),
            (ExportKind::Gedcom, "GEDCOM"),
            (ExportKind::Backup, "Geyn backup"),
        ];
        let contents = match view.kind {
            ExportKind::Gedzip => "People, links, citations, photos, and source scans.",
            ExportKind::Gedcom => "People, links, facts, and citations as a text file.",
            ExportKind::Backup => "People, evidence, media, research tasks, and review decisions.",
        };
        let person = self.family().get(view.origin.root());
        let body = v_flex()
            .p_4()
            .gap_3()
            .when_some(person, |body, person| {
                body.child(title(person.name.clone(), 17.))
            })
            .child(
                div().flex().flex_wrap().gap_2().children(
                    scopes
                        .into_iter()
                        .enumerate()
                        .filter(|(_, s)| {
                            *s != Scope::Visible || matches!(view.origin, Origin::Visible(_))
                        })
                        .map(|(index, candidate)| {
                            button(
                                ("branch-export-scope", index),
                                candidate.label(),
                                None,
                                candidate == scope,
                            )
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    app.update_branch_export(candidate, partner_flag);
                                    cx.notify();
                                },
                            ))
                        }),
                ),
            )
            .when(scope != Scope::Group, |body| {
                body.child(
                    button(
                        "branch-export-partners",
                        "Include partners and co-parents",
                        partner_flag.then_some(Icon::Check),
                        partner_flag,
                    )
                    .self_start()
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.update_branch_export(scope, !partner_flag);
                        cx.notify();
                    })),
                )
            })
            .child(rule())
            .child(
                h_flex()
                    .gap_2()
                    .children(
                        formats
                            .into_iter()
                            .enumerate()
                            .map(|(index, (kind, name))| {
                                button(
                                    ("branch-export-format", index),
                                    name,
                                    None,
                                    kind == view.kind,
                                )
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if let Some(FileWorkflow::BranchExport(view)) =
                                            &mut app.file_workflow
                                        {
                                            view.kind = kind;
                                            cx.notify();
                                        }
                                    },
                                ))
                            }),
                    ),
            )
            .child(label(contents, 13., SECONDARY))
            .child(match &view.preview {
                Ok(preview) => self.branch_export_people(view, preview, cx),
                Err(error) => v_flex().child(label(*error, 13., ACCENT)),
            });
        v_flex()
            .min_h_0()
            .child(
                div()
                    .id("branch-export-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_end()
                    .p_4()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        button("close-branch-export", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    )
                    .when(view.preview.is_ok(), |actions| {
                        actions
                            .child(
                                button(
                                    "branch-family-review",
                                    "Preview family review copy…",
                                    None,
                                    false,
                                )
                                .on_click(cx.listener(
                                    |app, _, window, cx| app.preview_branch_review(window, cx),
                                )),
                            )
                            .child(
                                button("save-branch-export", "Export file", None, true).on_click(
                                    cx.listener(|app, _, window, cx| {
                                        app.save_branch_export(window, cx)
                                    }),
                                ),
                            )
                    }),
            )
    }

    fn branch_export_people(
        &self,
        view: &BranchExportView,
        preview: &BranchExport,
        cx: &mut Context<Self>,
    ) -> Div {
        let query = search_key(&view.query.read(cx).value());
        let people: Vec<_> = preview
            .family
            .people
            .iter()
            .filter(|person| {
                query.is_empty()
                    || search_key(&person.name).contains(&query)
                    || person
                        .searchable_names()
                        .any(|(name, _)| search_key(name).contains(&query))
            })
            .collect();
        let pages = people.len().div_ceil(PAGE_SIZE).max(1);
        let page = view.page.min(pages - 1);
        let images = if view.kind == ExportKind::Gedcom {
            0
        } else {
            preview.pictures
        };
        let counts = [
            count_label(preview.family.people.len(), "person", "people"),
            count_label(preview.family.sources.len(), "source", "sources"),
            count_label(images, "image", "images"),
        ]
        .join(" · ");
        v_flex()
            .gap_2()
            .child(title(counts, 14.))
            .when(preview.partial_relationship_events > 0, |row| {
                let description = if preview.partial_relationship_events == 1 {
                    "One shared event will be exported with a single participant.".to_owned()
                } else {
                    format!(
                        "{} shared events will be exported with a single participant.",
                        preview.partial_relationship_events
                    )
                };
                row.child(label(description, 12., SECONDARY))
            })
            .child(field(&view.query, Some(Icon::Search)))
            .when(people.is_empty(), |row| {
                row.child(label("No matching people.", 13., SECONDARY))
            })
            .children(
                people
                    .into_iter()
                    .skip(page * PAGE_SIZE)
                    .take(PAGE_SIZE)
                    .map(|person| {
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded(px(5.))
                            .bg(rgb(BASE))
                            .child(title(person.name.clone(), 13.))
                            .child(label(person.lifespan(), 12., SECONDARY))
                    }),
            )
            .when(pages > 1, |body| {
                body.child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .when(page > 0, |row| {
                            row.child(
                                icon_button(
                                    "branch-export-previous-page",
                                    Icon::Back,
                                    "Previous people",
                                )
                                .on_click(cx.listener(
                                    move |app, _, _, cx| app.set_branch_export_page(page - 1, cx),
                                )),
                            )
                        })
                        .child(label(format!("{} of {pages}", page + 1), 12., SECONDARY))
                        .when(page + 1 < pages, |row| {
                            row.child(
                                icon_button("branch-export-next-page", Icon::Arrow, "Next people")
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.set_branch_export_page(page + 1, cx)
                                    })),
                            )
                        }),
                )
            })
    }
}

fn count_label(count: usize, singular: &str, plural: &str) -> String {
    format!("{count} {}", if count == 1 { singular } else { plural })
}
