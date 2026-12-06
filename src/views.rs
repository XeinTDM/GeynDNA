use gpui::{prelude::*, *};
use gpui_base::{Checkbox, CheckboxState, FocusTrapElement, h_flex, v_flex};

use crate::{
    Editor, Geyn, Panel, Workspace,
    files::ExportKind,
    graph::{self, CardDirection},
    lineage::{BranchLayout, DEFAULT_DEPTH, Direction, Lineage},
    model::{Gender, Person, PersonId, Relative, RelativeKind, name_initials},
    navigator::{OverviewPreview, tree_is_clipped},
    saved_views::{CameraAnchor, SavedCamera},
    tags::TagFilter,
    ui::*,
};

pub(crate) const HEADER: f32 = 58.;
const PROFILE_WIDTH: f32 = 294.;
const MIN_ZOOM: f32 = 0.06;
const MAX_ZOOM: f32 = 3.;

fn graph_area(window: &Window) -> (f32, f32) {
    let viewport = window.viewport_size();
    (
        f32::from(viewport.width).max(1.),
        (f32::from(viewport.height) - HEADER).max(1.),
    )
}

fn graph_center(area: (f32, f32)) -> Point<Pixels> {
    point(px(area.0 / 2.), px(area.1 / 2.))
}

fn graph_origin(area: (f32, f32), layout: &graph::Layout, pan: Point<Pixels>) -> Point<Pixels> {
    graph_center(area) - point(px(layout.width / 2.), px(layout.height / 2.)) + pan
}

fn fit_zoom((width, height): (f32, f32), area: (f32, f32)) -> f32 {
    (area.0 / width).min(area.1 / height).min(1.12)
}

pub struct CanvasCache {
    key: (u64, Option<Lineage>, Option<PersonId>, graph::GraphFocus),
    tag_filter: TagFilter,
    scene: graph::Scene,
    overview: OverviewPreview,
}

impl Geyn {
    pub fn refresh_tree_canvas(&mut self) {
        if self
            .canvas_cache
            .as_ref()
            .is_none_or(|cache| cache.key.0 != self.family_revision)
            && self.viewport.parent_focus.is_some_and(|id| {
                self.family()
                    .get(id)
                    .is_none_or(|person| person.parents.is_empty())
            })
        {
            self.viewport.parent_focus = None;
        }
        let lineage = self.branch.as_ref().map(|branch| branch.lineage);
        let trace = self.relationship_trace.as_ref();
        let selected = match self.panel {
            Some(Panel::Summary(id) | Panel::CardMenu(id, _)) => Some(id),
            _ => self.located_person,
        };
        let focus = graph::GraphFocus {
            branch_root: if trace.is_some() {
                None
            } else {
                lineage.map(|lineage| lineage.root)
            },
            parent_focus: self.viewport.parent_focus,
        };
        let key = (self.family_revision, lineage, self.group_anchor, focus);
        if let Some(cache) = self
            .canvas_cache
            .as_mut()
            .filter(|cache| cache.key == key && cache.tag_filter == self.viewport.tag_filter)
        {
            cache.scene.select(selected);
            return;
        }
        let rows = self.graph_row_indices();
        self.canvas_cache = (!rows.is_empty()).then(|| {
            let mut scene = graph::Scene::new(
                rows,
                self.family(),
                focus,
                trace.map(|trace| (trace.path.steps.as_slice(), trace.show_context)),
                &self.viewport.tag_filter,
            );
            scene.select(selected);
            let overview = OverviewPreview::new(
                &scene.layout,
                scene.tag_highlights().map(|tags| &tags.members),
            );
            CanvasCache {
                key,
                tag_filter: self.viewport.tag_filter.clone(),
                scene,
                overview,
            }
        });
    }
    pub fn toolbar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let in_review = self.review_active();
        let in_pedigree = self.pedigree_active();
        let in_profile = !in_review && self.current_profile().is_some();
        let can_edit = self.current_load_error().is_none();
        h_flex()
            .id("main-toolbar")
            .role(Role::Toolbar)
            .aria_label("Family tree commands")
            .h(px(HEADER))
            .flex_shrink_0()
            .justify_between()
            .px_4()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                h_flex()
                    .gap_3()
                    .child(icon(Icon::Tree, 21., ACCENT))
                    .child(serif_title("Geyn", 23.))
                    .child(div().w(px(1.)).h(px(22.)).bg(rgb(LINE)))
                    .child({
                        let picker = h_flex()
                            .id("tree-picker")
                            .role(Role::Button)
                            .tab_stop(true)
                            .aria_label(format!(
                                "Switch tree. Current tree is {}",
                                self.family_name()
                            ))
                            .tooltip(control_tooltip("Switch family tree"))
                            .h(px(36.))
                            .gap_2()
                            .px_2()
                            .rounded(px(3.))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(SURFACE)))
                            .focus(|style| style.bg(rgb(SURFACE)))
                            .child(
                                title(self.family_name().to_owned(), 13.)
                                    .max_w(px(246.))
                                    .truncate(),
                            )
                            .child(icon(Icon::ChevronDown, 13., MUTED))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.panel = Some(Panel::Trees);
                                app.panel_focus.focus(window, cx);
                                cx.notify();
                            }));
                        #[cfg(all(test, target_os = "windows"))]
                        let picker =
                            picker.child(crate::windows_ui_tests::target("tree-picker".into()));
                        picker
                    })
                    .when(in_review, |bar| {
                        bar.child(
                            button(
                                "back-from-review",
                                if self.current_profile().is_some() {
                                    "Back to profile"
                                } else {
                                    "Back to tree"
                                },
                                Some(Icon::Back),
                                false,
                            )
                            .on_click(cx.listener(
                                |app, _, window, cx| {
                                    app.leave_tree_review(window, cx);
                                },
                            )),
                        )
                    })
                    .when(in_pedigree, |bar| {
                        bar.child(
                            button("exit-pedigree", "Back", Some(Icon::Back), false).on_click(
                                cx.listener(|app, _, window, cx| app.leave_pedigree(window, cx)),
                            ),
                        )
                    })
                    .when(in_profile, |bar| {
                        bar.child(div().w(px(1.)).h(px(22.)).bg(rgb(LINE)))
                            .child(
                                button(
                                    "profile-back",
                                    if self.returns_to_review() {
                                        "Back to review"
                                    } else if self.profile_returns_to_pedigree() {
                                        "Back to pedigree"
                                    } else if self.profile_history.len() > 1 {
                                        "Back"
                                    } else {
                                        "Back to tree"
                                    },
                                    Some(Icon::Back),
                                    false,
                                )
                                .aria_keyshortcuts("Alt+Left")
                                .on_click(cx.listener(|app, _, window, cx| app.back(window, cx))),
                            )
                            .when(self.profile_history.len() > 1, |navigation| {
                                navigation.child(
                                    button("return-to-tree", "Tree", Some(Icon::Tree), false)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.return_to_tree(window, cx)
                                        })),
                                )
                            })
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .when(self.can_go_forward(), |tools| {
                        tools.child(
                            icon_button("navigate-forward", Icon::Arrow, "Forward")
                                .aria_keyshortcuts("Alt+Right")
                                .on_click(
                                    cx.listener(|app, _, window, cx| app.forward(window, cx)),
                                ),
                        )
                    })
                    .when(self.history_notice.is_some(), |tools| {
                        tools.child(
                            button(
                                "recovery-notice",
                                "Recovery notice",
                                Some(Icon::Back),
                                false,
                            )
                            .border_color(rgb(RUST))
                            .on_click(cx.listener(
                                |app, _, window, cx| app.open_recovery_history(window, cx),
                            )),
                        )
                    })
                    .when(
                        !in_review && !in_profile && !in_pedigree && self.family_groups.len() > 1,
                        |tools| {
                            tools.child(
                                button(
                                    "open-family-groups",
                                    "Family groups",
                                    Some(Icon::Tree),
                                    false,
                                )
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.open_group_picker(window, cx);
                                    },
                                )),
                            )
                        },
                    )
                    .when(!in_review && !self.family().people.is_empty(), |tools| {
                        tools.child(
                            button("find-person", "Find person", Some(Icon::Search), false)
                                .aria_keyshortcuts(if cfg!(target_os = "macos") {
                                    "Meta+F"
                                } else {
                                    "Control+F"
                                })
                                .on_click(
                                    cx.listener(|app, _, window, cx| app.open_search(window, cx)),
                                ),
                        )
                    })
                    .when(
                        !in_review
                            && !in_profile
                            && !in_pedigree
                            && can_edit
                            && !self.family().people.is_empty(),
                        |tools| {
                            tools.child(
                                button("add-person", "Add person", Some(Icon::Plus), true)
                                    .aria_keyshortcuts(if cfg!(target_os = "macos") {
                                        "Meta+N"
                                    } else {
                                        "Control+N"
                                    })
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.open_editor(None, window, cx)
                                    })),
                            )
                        },
                    ),
            )
    }

    pub fn panel_view(&self, panel: Panel, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let backdrop = || {
            div()
                .id("popup-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_click(cx.listener(|app, _, window, cx| app.dismiss_panel(window, cx)))
        };
        match panel {
            Panel::Trees => div()
                .absolute()
                .inset_0()
                .child(backdrop())
                .child(self.tree_menu(window, cx))
                .into_any_element(),
            Panel::Search => div()
                .absolute()
                .inset_0()
                .child(backdrop())
                .child(self.person_search_panel(cx))
                .into_any_element(),
            Panel::Groups => div()
                .absolute()
                .inset_0()
                .child(backdrop())
                .child(self.group_picker_view(cx))
                .into_any_element(),
            Panel::CardMenu(id, anchor) => div()
                .absolute()
                .inset_0()
                .child(backdrop())
                .child(self.card_menu(id, anchor, window, cx))
                .into_any_element(),
            Panel::AddRelative(id, anchor) => div()
                .absolute()
                .inset_0()
                .child(backdrop())
                .child(self.add_relative_menu(id, anchor, window, cx))
                .into_any_element(),
            Panel::Summary(id) => self
                .family()
                .get(id)
                .map(|person| self.profile(person, window, cx).into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
        }
    }

    fn tree_menu(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut trees = vec![
            (Workspace::Personal, "My family".to_owned(), 0u64),
            (Workspace::Sample, "Whitaker sample".to_owned(), 1u64),
        ];
        if let Some(library) = &self.library {
            trees.extend(library.entries().iter().map(|tree| {
                (
                    Workspace::Named(tree.id),
                    tree.name.clone(),
                    tree.id.saturating_add(2),
                )
            }));
        }
        let can_export = !self.family().people.is_empty() && self.current_load_error().is_none();
        v_flex()
            .id("trees-popup")
            .occlude()
            .absolute()
            .left(px(104.))
            .top(px(HEADER - 5.))
            .max_h(window.viewport_size().height - px(HEADER + 3.))
            .overflow_y_scroll()
            .w(px(272.))
            .gap_1()
            .p_1()
            .rounded(px(9.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .id("tree-menu-list")
                    .max_h(px(216.))
                    .overflow_y_scroll()
                    .child(v_flex().gap_1().children(trees.into_iter().map(
                        |(workspace, name, id)| {
                            tree_menu_row(("tree-menu-entry", id), name, Icon::Tree)
                                .when(self.workspace == workspace, |row| {
                                    row.child(icon(Icon::Check, 14., ACCENT))
                                })
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.switch_workspace(workspace, window, cx);
                                }))
                        },
                    ))),
            )
            .child(rule())
            .child(
                tree_menu_row("open-settings", "Settings…", Icon::Edit)
                    .on_click(cx.listener(|app, _, window, cx| app.open_settings(window, cx))),
            )
            .when(self.can_step_edit_history(), |menu| {
                let edits = [
                    (
                        "undo-tree-edit",
                        crate::edit_history::Direction::Undo,
                        Icon::Back,
                    ),
                    (
                        "redo-tree-edit",
                        crate::edit_history::Direction::Redo,
                        Icon::Arrow,
                    ),
                ];
                let available: Vec<_> = edits
                    .into_iter()
                    .filter_map(|(id, direction, icon)| {
                        let edit = self.edit_history.next_edit(direction)?;
                        Some(
                            button(id, direction.label(), Some(icon), false)
                                .aria_label(format!("{} {}", direction.label(), edit.label()))
                                .flex_1()
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.step_edit_history(direction, window, cx)
                                })),
                        )
                    })
                    .collect();
                menu.when(!available.is_empty(), |menu| {
                    menu.child(h_flex().p_1().gap_1().children(available))
                        .child(rule())
                })
            })
            .child(
                tree_menu_row("tree-new", "New tree…", Icon::Plus)
                    .on_click(cx.listener(|app, _, window, cx| app.new_tree(window, cx))),
            )
            .child(
                tree_menu_row("tree-import", "Import tree file…", Icon::Arrow)
                    .on_click(cx.listener(|app, _, window, cx| app.choose_import(window, cx))),
            )
            .child(
                tree_menu_row("open-family-copy", "Open family review copy…", Icon::Arrow)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.open_family_transfer(false, window, cx)
                    })),
            )
            .when(self.recovery_tree_path().is_some(), |menu| {
                menu.child(
                    tree_menu_row("open-family-queue", "Family suggestions…", Icon::Check)
                        .on_click(
                            cx.listener(|app, _, window, cx| app.open_family_queue(window, cx)),
                        ),
                )
            })
            .when(self.recovery_tree_path().is_some(), |menu| {
                menu.child(
                    tree_menu_row("open-recovery-history", "Recovery history…", Icon::Back)
                        .on_click(
                            cx.listener(|app, _, window, cx| app.open_recovery_history(window, cx)),
                        ),
                )
            })
            .when(can_export, |menu| {
                menu.child(rule())
                    .child(
                        tree_menu_row("tree-share-private", "Share a private copy…", Icon::Arrow)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.review_private_share(window, cx)
                            })),
                    )
                    .child(
                        tree_menu_row("tree-export-gedcom", "Export GEDCOM…", Icon::Arrow)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.export_tree(ExportKind::Gedcom, window, cx)
                            })),
                    )
                    .child(
                        tree_menu_row(
                            "tree-export-gedzip",
                            "Export GEDZIP with photos…",
                            Icon::Arrow,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.export_tree(ExportKind::Gedzip, window, cx)
                        })),
                    )
                    .child(
                        tree_menu_row(
                            "tree-export-encrypted",
                            "Export encrypted backup…",
                            Icon::Arrow,
                        )
                        .on_click(
                            cx.listener(|app, _, window, cx| app.open_backup_export(window, cx)),
                        ),
                    )
                    .child(
                        tree_menu_row(
                            "tree-export-backup",
                            "Export plaintext backup…",
                            Icon::Arrow,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.export_tree(ExportKind::Backup, window, cx)
                        })),
                    )
            })
            .when(can_export, |menu| {
                menu.child(
                    tree_menu_row("open-tree-review", "Review tree…", Icon::Check).on_click(
                        cx.listener(|app, _, window, cx| app.open_tree_review(window, cx)),
                    ),
                )
                .child(
                    tree_menu_row("open-research-log", "Research log…", Icon::Edit).on_click(
                        cx.listener(|app, _, window, cx| app.open_research_queue(None, window, cx)),
                    ),
                )
                .child(
                    tree_menu_row("open-places", "Places…", Icon::Pin)
                        .on_click(cx.listener(|app, _, window, cx| app.open_places(window, cx))),
                )
                .when(self.branch.is_some(), |menu| {
                    menu.child(
                        tree_menu_row("open-branch-map", "Branch event map…", Icon::Pin).on_click(
                            cx.listener(|app, _, window, cx| app.open_place_map(None, window, cx)),
                        ),
                    )
                })
                .child(
                    tree_menu_row("open-tags", "Tags…", Icon::Bookmark).on_click(
                        cx.listener(|app, _, window, cx| app.open_tags(None, window, cx)),
                    ),
                )
            })
            .when(can_export, |menu| {
                menu.child(
                    tree_menu_row("open-printable-reports", "Printable reports…", Icon::Tree)
                        .on_click(
                            cx.listener(|app, _, window, cx| app.open_report(None, window, cx)),
                        ),
                )
            })
            .when(can_export && self.family().people.len() > 1, |menu| {
                menu.child(
                    tree_menu_row("open-kinship", "Find relationship…", Icon::Person).on_click(
                        cx.listener(|app, _, window, cx| app.open_kinship(None, window, cx)),
                    ),
                )
            })
            .when(self.current_load_error().is_none(), |menu| {
                menu.child(
                    tree_menu_row("open-source-library", "Source library…", Icon::Search).on_click(
                        cx.listener(|app, _, window, cx| app.open_source_library(window, cx)),
                    ),
                )
            })
            .child(
                tree_menu_row("keyboard-shortcuts", "Keyboard shortcuts", Icon::Info)
                    .aria_keyshortcuts("F1")
                    .on_click(cx.listener(|app, _, window, cx| app.open_shortcuts(window, cx))),
            )
            .focus_trap("tree-menu-focus", &self.panel_focus)
    }

    fn card_menu(
        &self,
        id: PersonId,
        anchor: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let can_show_summary = self.profile_history.is_empty();
        let show_parents = can_show_summary
            && !self.pedigree_active()
            && self.relationship_trace.is_none()
            && self
                .family()
                .get(id)
                .is_some_and(|person| !person.parents.is_empty());
        let show_group = self.family_groups.len() > 1;
        let show_compare = self.family().people.len() > 1;
        let add_relatives = self.add_relative_rows(id, cx);
        let rows = 5
            + add_relatives.len()
            + usize::from(show_group)
            + usize::from(show_parents)
            + usize::from(show_compare);
        person_menu_popup("card-menu", anchor, rows, false, window)
            .aria_label("Person actions")
            .when(can_show_summary, |menu| {
                menu.child(
                    h_flex()
                        .id("card-quick-summary")
                        .role(Role::MenuItem)
                        .tab_stop(true)
                        .aria_label("Quick summary")
                        .h(px(34.))
                        .gap_2()
                        .px_2()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(SURFACE)))
                        .focus(|style| style.bg(rgb(SURFACE)))
                        .tooltip(control_tooltip("Quick summary"))
                        .child(icon(Icon::Person, 13., ACCENT))
                        .child(label("Quick summary", 13., TEXT))
                        .on_click(
                            cx.listener(move |app, _, window, cx| app.show_summary(id, window, cx)),
                        ),
                )
            })
            .when(!can_show_summary, |menu| {
                menu.child(
                    tree_menu_row("show-person-on-tree", "Show on tree", Icon::Pin).on_click(
                        cx.listener(move |app, _, window, cx| {
                            app.show_person_on_tree(id, window, cx);
                        }),
                    ),
                )
            })
            .children(add_relatives)
            .child(
                tree_menu_row("manage-card-relatives", "Manage relationships…", Icon::Edit)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_relationships(id, window, cx)
                    })),
            )
            .child(rule())
            .when(show_parents, |menu| {
                menu.child(
                    tree_menu_row("show-card-parents", "Show parent links", Icon::Tree).on_click(
                        cx.listener(move |app, _, window, cx| {
                            app.dismiss_panel(window, cx);
                            app.located_person = None;
                            app.viewport.parent_focus = Some(id);
                            cx.notify();
                        }),
                    ),
                )
            })
            .children(Direction::ALL.into_iter().map(|direction| {
                tree_menu_row(
                    ("card-lineage", direction as usize),
                    direction.action(),
                    Icon::Tree,
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.show_lineage(id, direction, window, cx);
                }))
            }))
            .child(
                tree_menu_row("open-card-pedigree", "Pedigree view", Icon::Tree).on_click(
                    cx.listener(move |app, _, window, cx| app.show_pedigree(id, window, cx)),
                ),
            )
            .when(show_group, |menu| {
                menu.child(
                    tree_menu_row("open-card-family-group", "View family group", Icon::Tree)
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.show_family_group(id, window, cx);
                        })),
                )
            })
            .when(show_compare, |menu| {
                menu.child(
                    tree_menu_row(
                        "compare-person-duplicate",
                        "Compare duplicate…",
                        Icon::Person,
                    )
                    .on_click(
                        cx.listener(move |app, _, window, cx| app.open_merge(id, window, cx)),
                    ),
                )
            })
            .focus_trap("card-menu-focus", &self.panel_focus)
    }

    fn add_relative_menu(
        &self,
        id: PersonId,
        anchor: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let actions = self.add_relative_rows(id, cx);
        person_menu_popup("add-relative-menu", anchor, actions.len(), true, window)
            .aria_label("Add relative")
            .children(actions)
            .focus_trap("add-relative-menu-focus", &self.panel_focus)
    }

    fn add_relative_rows(&self, id: PersonId, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        [
            ("quick-add-mother", RelativeKind::Parent, Gender::Female),
            ("quick-add-father", RelativeKind::Parent, Gender::Male),
            ("quick-add-daughter", RelativeKind::Child, Gender::Female),
            ("quick-add-son", RelativeKind::Child, Gender::Male),
            ("quick-add-partner", RelativeKind::Partner, Gender::Unknown),
        ]
        .into_iter()
        .filter(|&(_, kind, gender)| match kind {
            RelativeKind::Parent => self.family().can_quick_add_parent(id, gender),
            RelativeKind::Child => true,
            RelativeKind::Partner => self.family().partners_of(id).next().is_none(),
        })
        .map(|(action, kind, gender)| {
            tree_menu_row(action, relative_action(kind, gender), Icon::Plus)
                .role(Role::MenuItem)
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.open_relative_with_gender(
                        Relative { person: id, kind },
                        gender,
                        window,
                        cx,
                    );
                }))
        })
        .collect()
    }

    fn show_lineage(
        &mut self,
        id: PersonId,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_relationship_trace(window, cx);
        if self.branch.as_ref().is_some_and(|branch| {
            branch.lineage.root == id && branch.lineage.direction == direction
        }) {
            self.return_to_tree(window, cx);
            return;
        }
        let lineage = Lineage {
            root: id,
            direction,
            depth: DEFAULT_DEPTH,
        };
        let Some(branch) = lineage.layout(self.family()) else {
            return;
        };
        self.viewport.start_branch();
        self.viewport.parent_focus = None;
        self.group_anchor = None;
        self.branch = Some(branch);
        self.drag = None;
        let area = graph_area(window);
        let rows = self.graph_rows();
        let zoom = self.graph_zoom(&rows, area);
        if zoom < 0.65 {
            let layout = graph::Layout::new(&rows, 0.65);
            if let Some((x, y)) = layout.card_center(id) {
                self.viewport.pan = point(px(layout.width / 2. - x), px(layout.height / 2. - y));
                self.viewport.zoom = Some(0.65);
            }
        }
        self.return_to_tree(window, cx);
    }

    pub fn restore_full_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.branch.is_none() && self.group_anchor.is_none() {
            return;
        }
        self.branch = None;
        if self.group_anchor.take().is_some() {
            self.located_person = None;
        }
        self.viewport.back_to_full_tree();
        self.drag = None;
        self.return_to_tree(window, cx);
    }

    fn set_lineage_depth(&mut self, depth: usize, window: &Window, cx: &mut Context<Self>) {
        let Some(branch) = self.branch.as_ref() else {
            return;
        };
        let lineage = Lineage {
            depth,
            ..branch.lineage
        };
        let Some(next) = lineage.layout(self.family()) else {
            return;
        };
        let area = graph_area(window);
        let old_rows = self.graph_rows();
        let zoom = self.graph_zoom(&old_rows, area);
        let old = graph::Layout::new(&old_rows, zoom);
        let old_center = old
            .card_center(lineage.root)
            .map(|(x, y)| graph_origin(area, &old, self.viewport.pan) + point(px(x), px(y)));

        self.branch = Some(next);
        let new = graph::Layout::new(&self.graph_rows(), zoom);
        if let (Some(anchor), Some((x, y))) = (old_center, new.card_center(lineage.root)) {
            let current = graph_origin(area, &new, self.viewport.pan) + point(px(x), px(y));
            self.viewport.pan += anchor - current;
        }
        self.viewport.zoom = Some(zoom);
        cx.notify();
    }

    fn lineage_controls(&self, branch: &BranchLayout, cx: &mut Context<Self>) -> Div {
        let lineage = branch.lineage;
        let depth = branch.visible_depth;
        let name = self
            .family()
            .get(lineage.root)
            .map(|person| person.name.clone())
            .unwrap_or_default();
        h_flex()
            .absolute()
            .left_3()
            .top_3()
            .gap_1()
            .p_1()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .child(
                button("whole-tree", "Full tree", Some(Icon::Back), false)
                    .h(px(32.))
                    .on_click(cx.listener(|app, _, window, cx| app.restore_full_tree(window, cx))),
            )
            .child(div().h(px(21.)).w(px(1.)).bg(rgb(LINE)))
            .child(
                button("branch-profile", name, None, false)
                    .h(px(32.))
                    .max_w(px(210.))
                    .overflow_hidden()
                    .aria_label("Open focus person’s profile")
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_profile(lineage.root, window, cx)
                    })),
            )
            .children(Direction::ALL.into_iter().map(|direction| {
                button(
                    ("branch-direction", direction as usize),
                    direction.label(),
                    None,
                    lineage.direction == direction,
                )
                .h(px(32.))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.show_lineage(lineage.root, direction, window, cx)
                }))
            }))
            .child(
                icon_button("export-visible-branch", Icon::Arrow, "Export this branch").on_click(
                    cx.listener(move |app, _, window, cx| {
                        app.open_branch_export(
                            crate::branch_export_view::Origin::Visible(lineage),
                            window,
                            cx,
                        );
                    }),
                ),
            )
            .when(depth == 0 && !branch.has_more, |bar| {
                let kind = match lineage.direction {
                    Direction::Ancestors => RelativeKind::Parent,
                    Direction::Descendants => RelativeKind::Child,
                };
                bar.child(div().h(px(21.)).w(px(1.)).bg(rgb(LINE))).child(
                    button(
                        "add-first-branch-relative",
                        relative_action(kind, Gender::Unknown),
                        Some(Icon::Plus),
                        false,
                    )
                    .h(px(32.))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_relative(
                            Relative {
                                person: lineage.root,
                                kind,
                            },
                            window,
                            cx,
                        );
                    })),
                )
            })
            .when(branch.has_more || depth > 1, |bar| {
                bar.child(div().h(px(21.)).w(px(1.)).bg(rgb(LINE)))
                    .when(depth > 1, |bar| {
                        bar.child(
                            icon_button(
                                "fewer-generations",
                                Icon::Minus,
                                "Show one fewer generation",
                            )
                            .on_click(cx.listener(
                                move |app, _, window, cx| {
                                    app.set_lineage_depth(depth - 1, window, cx)
                                },
                            )),
                        )
                    })
                    .child(label(format!("{} generations", depth + 1), 12., SECONDARY).px_1())
                    .when(branch.has_more, |bar| {
                        bar.child(
                            icon_button("more-generations", Icon::Plus, "Show one more generation")
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.set_lineage_depth(depth + 1, window, cx)
                                })),
                        )
                    })
            })
    }
    pub fn reveal_person(&mut self, id: PersonId, window: &Window, cx: &mut Context<Self>) -> bool {
        let rows = self.graph_rows();
        let area = graph_area(window);
        let layout = graph::Layout::new(&rows, self.graph_zoom(&rows, area));
        let Some((x, y)) = layout.card_center(id) else {
            return false;
        };
        let origin = graph_origin(area, &layout, self.viewport.pan);
        let current = origin + point(px(x), px(y));
        let right_edge = if matches!(self.panel, Some(Panel::Summary(_))) {
            area.0 - PROFILE_WIDTH - 100.
        } else {
            area.0 - 100.
        };
        if current.x < px(100.)
            || current.x > px(right_edge)
            || current.y < px(50.)
            || current.y > px(area.1 - 50.)
        {
            let target = point(px(right_edge / 2. + 50.), px(area.1 / 2.));
            self.viewport.pan += target - current;
            cx.notify();
        }
        true
    }

    pub fn show_person_on_tree(
        &mut self,
        id: PersonId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.family().get(id).is_none() {
            return;
        }
        if self.relationship_trace.as_ref().is_some_and(|trace| {
            !trace.show_context && trace.path.steps.iter().all(|step| step.person != id)
        }) {
            self.leave_relationship_trace(window, cx);
        }
        self.return_to_tree(window, cx);
        if self.relationship_trace.is_none()
            && (self.branch.is_some() || self.group_anchor.is_some())
            && self
                .graph_row_indices()
                .iter()
                .flatten()
                .all(|&index| self.family().people[index].id != id)
        {
            self.restore_full_tree(window, cx);
        }
        self.center_canvas_person(id, window, cx);
    }

    fn center_canvas_person(&mut self, id: PersonId, window: &Window, cx: &mut Context<Self>) {
        if self.pan_canvas_to_person(id, window) {
            self.located_person = Some(id);
            cx.notify();
        }
    }

    fn pan_canvas_to_person(&mut self, id: PersonId, window: &Window) -> bool {
        self.refresh_tree_canvas();
        let Some(cache) = &self.canvas_cache else {
            return false;
        };
        let layout = &cache.scene.layout;
        let Some((x, y)) = layout.card_center(id) else {
            return false;
        };
        let zoom = self
            .zoom_or_fit(fit_zoom((layout.width, layout.height), graph_area(window)))
            .max(0.75);
        self.viewport.pan = point(
            px((layout.width / 2. - x) * zoom),
            px((layout.height / 2. - y) * zoom),
        );
        self.viewport.zoom = Some(zoom);
        true
    }

    pub fn step_tag_highlight(&mut self, backwards: bool, window: &Window, cx: &mut Context<Self>) {
        self.refresh_tree_canvas();
        let Some(highlights) = self
            .canvas_cache
            .as_ref()
            .and_then(|cache| cache.scene.tag_highlights())
        else {
            return;
        };
        let len = highlights.order.len();
        if len == 0 {
            return;
        }
        let current = self
            .viewport
            .tag_cursor
            .and_then(|id| highlights.order.iter().position(|&person| person == id));
        let next = match (current, backwards) {
            (Some(index), true) => (index + len - 1) % len,
            (Some(index), false) => (index + 1) % len,
            (None, true) => len - 1,
            (None, false) => 0,
        };
        let id = highlights.order[next];
        if self.pan_canvas_to_person(id, window) {
            self.viewport.tag_cursor = Some(id);
            cx.notify();
        }
    }

    pub fn show_family_group(&mut self, id: PersonId, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_relationship_trace(window, cx);
        if self.family_groups.with_person(id).is_none() {
            return;
        }
        self.viewport.start_branch();
        self.branch = None;
        self.group_anchor = Some(id);
        self.located_person = Some(id);
        self.drag = None;
        if self.graph_zoom(&self.graph_rows(), graph_area(window)) < 0.65 {
            self.center_canvas_person(id, window, cx);
        }
        self.return_to_tree(window, cx);
    }

    pub fn fit_relationship_path(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.refresh_tree_canvas();
        let Some(cache) = &self.canvas_cache else {
            return;
        };
        let Some(bounds) = cache.scene.trace_bounds() else {
            return;
        };
        let layout = &cache.scene.layout;
        let zoom = fit_zoom(
            (
                f32::from(bounds.size.width) + 60.,
                f32::from(bounds.size.height) + 112.,
            ),
            graph_area(window),
        );
        self.viewport.zoom = Some(zoom);
        self.viewport.pan =
            (point(px(layout.width / 2.), px(layout.height / 2.)) - bounds.center()) * zoom
                + point(px(0.), px(20.));
        self.viewport.overview_drag = None;
        cx.notify();
    }

    fn zoom_at(
        &mut self,
        current: f32,
        factor: f32,
        minimum: f32,
        anchor: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let next = (current * factor).clamp(minimum, MAX_ZOOM);
        self.viewport.pan = anchor + (self.viewport.pan - anchor) * (next / current);
        self.viewport.zoom = Some(next);
        cx.notify();
    }
    fn graph_zoom(&self, rows: &[Vec<&Person>], area: (f32, f32)) -> f32 {
        self.zoom_or_fit(fit_zoom(graph::dimensions(rows), area))
    }

    fn zoom_or_fit(&self, fit: f32) -> f32 {
        self.viewport
            .zoom
            .map_or(fit, |zoom| zoom.max(fit.min(MIN_ZOOM)))
    }

    fn canvas_projection(
        &self,
        layout: &graph::Layout,
        area: (f32, f32),
    ) -> (Bounds<Pixels>, f32, f32) {
        let fit = fit_zoom((layout.width, layout.height), area);
        let zoom = self.zoom_or_fit(fit);
        let origin = graph_center(area)
            - point(px(layout.width * zoom) / 2., px(layout.height * zoom) / 2.)
            + self.viewport.pan;
        (
            Bounds::new(origin, size(px(area.0), px(area.1))),
            zoom,
            fit.min(MIN_ZOOM),
        )
    }

    fn navigate_person_cards(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cache) = &self.canvas_cache else {
            return;
        };
        let scene = &cache.scene;
        let area = graph_area(window);
        let (view, zoom, _) = self.canvas_projection(&scene.layout, area);
        let selected = self
            .located_person
            .filter(|&person| scene.layout.card_bounds(person).is_some());
        let direction = match key {
            "left" => CardDirection::Left,
            "right" => CardDirection::Right,
            "up" => CardDirection::Up,
            "down" => CardDirection::Down,
            "f10" => {
                if self.focus.is_focused(window)
                    && let Some(id) = selected
                    && let Some((x, y)) = scene.layout.card_center(id)
                {
                    let anchor = view.origin + point(px(x * zoom), px(HEADER + y * zoom));
                    let screen = Bounds::new(point(px(0.), px(HEADER)), view.size);
                    self.open_card_menu(
                        id,
                        anchor.clamp(&screen.origin, &screen.bottom_right()),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }
                return;
            }
            _ => return,
        };
        let index = match selected {
            Some(id) => scene.adjacent_card(id, direction),
            None => scene.closest_card(view, zoom),
        };
        cx.stop_propagation();
        let Some(index) = index else {
            return;
        };
        let id = self.family().people[index].id;
        if let Some(bounds) = scene.layout.card_bounds(id) {
            let screen = Bounds::new(Point::default(), view.size);
            let top_left = view.origin + bounds.origin * zoom;
            let bottom_right = view.origin + bounds.bottom_right() * zoom;
            if zoom < 0.75 || !screen.contains(&top_left) || !screen.contains(&bottom_right) {
                self.pan_canvas_to_person(id, window);
            }
        }
        self.located_person = Some(id);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn capture_saved_camera(&self, window: &Window) -> SavedCamera {
        let rows = self.graph_rows();
        let layout = graph::Layout::new(&rows, 1.);
        let zoom = self.graph_zoom(&rows, graph_area(window));
        let pan = self.viewport.pan;
        let center = point(px(layout.width / 2.), px(layout.height / 2.)) - pan / zoom;
        let anchor = if self.viewport.zoom.is_none() && pan == Point::default() {
            None
        } else {
            layout
                .cards()
                .min_by(|(_, first), (_, second)| {
                    let distance = |point: Point<Pixels>| {
                        let offset = point - center;
                        f32::from(offset.x).powi(2) + f32::from(offset.y).powi(2)
                    };
                    distance(first.center()).total_cmp(&distance(second.center()))
                })
                .map(|(person, bounds)| {
                    let offset = center - bounds.center();
                    CameraAnchor {
                        person,
                        offset: [f32::from(offset.x), f32::from(offset.y)],
                    }
                })
        };
        SavedCamera {
            pan: [f32::from(pan.x), f32::from(pan.y)],
            zoom: self.viewport.zoom,
            overview: self.viewport.show_overview,
            anchor,
        }
    }

    pub fn restore_saved_camera(&mut self, camera: SavedCamera, window: &Window) {
        self.viewport.zoom = camera.zoom;
        self.viewport.show_overview = camera.overview;
        self.viewport.overview_drag = None;
        self.viewport.pan = point(px(camera.pan[0]), px(camera.pan[1]));
        if let Some(anchor) = camera.anchor {
            let rows = self.graph_rows();
            let layout = graph::Layout::new(&rows, 1.);
            if let Some((x, y)) = layout.card_center(anchor.person) {
                let zoom = self.graph_zoom(&rows, graph_area(window));
                let adjusted = [
                    (layout.width / 2. - x - anchor.offset[0]) * zoom,
                    (layout.height / 2. - y - anchor.offset[1]) * zoom,
                ];
                if adjusted.iter().all(|coordinate| coordinate.is_finite())
                    && adjusted
                        .iter()
                        .zip(camera.pan)
                        .any(|(actual, saved)| (actual - saved).abs() >= 0.01)
                {
                    self.viewport.pan = point(px(adjusted[0]), px(adjusted[1]));
                }
            }
        }
    }

    pub fn navigate_tree_keyboard(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_profile().is_some()
            || self.review_active()
            || self.panel.is_some()
            || self.modal_open()
            || self.family().people.is_empty()
        {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if modifiers
            == (Modifiers {
                shift: true,
                ..Modifiers::none()
            })
            && !self.pedigree_active()
        {
            self.navigate_person_cards(key, window, cx);
            return;
        }
        if modifiers.modified() {
            return;
        }
        if self.pedigree_active() {
            self.navigate_pedigree_keyboard(event, window, cx);
            return;
        }
        let delta = match key {
            "left" => point(px(85.), px(0.)),
            "right" => point(px(-85.), px(0.)),
            "up" => point(px(0.), px(85.)),
            "down" => point(px(0.), px(-85.)),
            "enter" if self.focus.is_focused(window) => {
                if let Some(id) = self.located_person
                    && self
                        .canvas_cache
                        .as_ref()
                        .is_some_and(|cache| cache.scene.layout.card_bounds(id).is_some())
                {
                    self.open_profile(id, window, cx);
                    cx.stop_propagation();
                }
                return;
            }
            "home" => {
                if self.relationship_trace.is_some() {
                    self.fit_relationship_path(window, cx);
                } else {
                    self.fit(cx);
                }
                cx.stop_propagation();
                return;
            }
            "-" | "=" => {
                let Some(cache) = &self.canvas_cache else {
                    return;
                };
                let area = graph_area(window);
                let fit = fit_zoom((cache.scene.layout.width, cache.scene.layout.height), area);
                let current = self.zoom_or_fit(fit);
                let minimum = fit.min(MIN_ZOOM);
                let factor = if event.keystroke.key == "=" {
                    1.2
                } else {
                    1. / 1.2
                };
                self.zoom_at(current, factor, minimum, Point::default(), cx);
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        self.viewport.pan += delta;
        cx.notify();
        cx.stop_propagation();
    }

    pub fn welcome_view(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .flex_1()
            .justify_center()
            .items_center()
            .p_6()
            .gap_4()
            .child(
                h_flex()
                    .size(px(56.))
                    .justify_center()
                    .bg(rgb(TINT))
                    .rounded(px(4.))
                    .child(icon(Icon::Tree, 27., ACCENT)),
            )
            .child(serif_title("Welcome to Geyn", 30.))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(280.))
                    .gap_2()
                    .child(
                        button("welcome-create", "Create a tree", Some(Icon::Plus), true)
                            .on_click(cx.listener(|app, _, window, cx| app.new_tree(window, cx))),
                    )
                    .child(
                        button("welcome-import", "Import a tree", Some(Icon::Arrow), false)
                            .on_click(
                                cx.listener(|app, _, window, cx| app.choose_import(window, cx)),
                            ),
                    )
                    .child(
                        button("welcome-sample", "Try the sample", Some(Icon::Tree), false)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.switch_workspace(Workspace::Sample, window, cx);
                            })),
                    ),
            )
    }

    pub fn tree_view(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let area = graph_area(window);
        let mut viewport = graph::frame();
        if self.canvas_cache.is_none() {
            let error = self.current_load_error();
            viewport = viewport.child(
                v_flex()
                    .absolute()
                    .size_full()
                    .justify_center()
                    .items_center()
                    .p_5()
                    .gap_3()
                    .child(
                        h_flex()
                            .size(px(56.))
                            .justify_center()
                            .bg(rgb(TINT))
                            .rounded(px(4.))
                            .child(icon(Icon::Tree, 25., ACCENT)),
                    )
                    .when_some(error, |panel, error| {
                        panel.child(title("Could not open your tree", 18.)).child(
                            label(error.to_owned(), 13., SECONDARY)
                                .max_w(px(330.))
                                .text_center(),
                        )
                    })
                    .when(error.is_none(), |panel| {
                        panel.child(
                            button("first-person", "Add first person", Some(Icon::Plus), true)
                                .mt_2()
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.open_editor(None, window, cx)
                                })),
                        )
                    }),
            );
        } else if let Some(cache) = &self.canvas_cache {
            let entity = cx.weak_entity();
            let layout = &cache.scene.layout;
            let (view, zoom, minimum) = self.canvas_projection(layout, area);
            let tree_size = size(px(layout.width * zoom), px(layout.height * zoom));
            let show_overview = self
                .viewport
                .show_overview
                .unwrap_or_else(|| tree_is_clipped(tree_size, view));
            let overview = show_overview.then(|| {
                self.tree_overview(
                    &cache.overview,
                    cache.scene.overview_person(),
                    tree_size,
                    view.size,
                    window,
                    cx,
                )
            });
            let controls = h_flex()
                .absolute()
                .right_3()
                .bottom_3()
                .gap_1()
                .p_1()
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgb(PANEL))
                .child(
                    icon_button("zoom-out", Icon::Minus, "Zoom out").on_click(cx.listener(
                        move |app, _, _, cx| {
                            app.zoom_at(zoom, 1. / 1.2, minimum, Point::default(), cx);
                        },
                    )),
                )
                .child(
                    label(format!("{:.0}%", zoom * 100.), 12., SECONDARY)
                        .w(px(43.))
                        .text_center(),
                )
                .child(
                    icon_button("zoom-in", Icon::Plus, "Zoom in").on_click(cx.listener(
                        move |app, _, _, cx| {
                            app.zoom_at(zoom, 1.2, minimum, Point::default(), cx);
                        },
                    )),
                )
                .child(div().h(px(21.)).w(px(1.)).bg(rgb(LINE)))
                .child(
                    icon_button(
                        "fit",
                        Icon::Fit,
                        if self.relationship_trace.is_some() {
                            "Fit path"
                        } else {
                            "Fit tree"
                        },
                    )
                    .on_click(cx.listener(|app, _, window, cx| {
                        if app.relationship_trace.is_some() {
                            app.fit_relationship_path(window, cx);
                        } else {
                            app.fit(cx);
                        }
                    })),
                )
                .child(
                    icon_button(
                        "toggle-tree-overview",
                        Icon::Overview,
                        if show_overview {
                            "Hide tree overview"
                        } else {
                            "Show tree overview"
                        },
                    )
                    .when(show_overview, |button| button.bg(rgb(TINT)))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.viewport.show_overview = Some(!show_overview);
                        app.viewport.overview_drag = None;
                        cx.notify();
                    })),
                )
                .child(
                    icon_button("open-saved-views", Icon::Bookmark, "Saved views").on_click(
                        cx.listener(|app, _, window, cx| app.open_saved_views(window, cx)),
                    ),
                )
                .when(self.relationship_trace.is_none(), |controls| {
                    controls.child(
                        icon_button(
                            "open-tag-highlight",
                            Icon::Tag,
                            "Highlight tags on the tree",
                        )
                        .when(!self.viewport.tag_filter.is_empty(), |button| {
                            button.bg(rgb(TINT))
                        })
                        .on_click(
                            cx.listener(|app, _, window, cx| app.open_tag_highlight(window, cx)),
                        ),
                    )
                });
            let center = point(px(0.), px(HEADER)) + graph_center(area);
            let pinch = {
                let entity = entity.clone();
                move |event: &PinchEvent, _: &mut Window, cx: &mut App| {
                    let _ = entity.update(cx, |app, cx| {
                        app.zoom_at(zoom, 1. + event.delta, minimum, event.position - center, cx);
                    });
                    cx.stop_propagation();
                }
            };

            let cursor = if self.drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            };
            let backdrop = div()
                .id("pan-background")
                .absolute()
                .inset_0()
                .cursor(cursor)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, event: &MouseDownEvent, _, cx| {
                        app.drag = Some((event.position, app.viewport.pan));
                        cx.notify();
                    }),
                );
            viewport = viewport
                .child(
                    div()
                        .id("tree-canvas")
                        .absolute()
                        .size_full()
                        .cursor(cursor)
                        .on_scroll(cx.listener(move |app, event: &ScrollEvent, _, cx| {
                            let delta = event.delta.pixel_delta(px(28.));
                            if event.modifiers.control
                                || event.modifiers.platform
                                || (!event.delta.precise() && delta.y != px(0.))
                            {
                                let factor = (f32::from(delta.y) / 450.).exp();
                                app.zoom_at(zoom, factor, minimum, event.position - center, cx);
                            } else {
                                app.viewport.pan += delta;
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }))
                        .on_pinch(pinch.clone())
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(|app, event: &MouseDownEvent, _, cx| {
                                app.drag = Some((event.position, app.viewport.pan));
                                cx.notify();
                            }),
                        )
                        .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                            if matches!(
                                event.pressed_button,
                                Some(MouseButton::Left | MouseButton::Middle)
                            ) && let Some((origin, pan)) = app.drag
                            {
                                app.viewport.pan = pan + event.position - origin;
                                cx.notify();
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|app, event: &MouseUpEvent, window, cx| {
                                if let Some((origin, _)) = app.drag.take() {
                                    let delta = event.position - origin;
                                    if delta.x.abs() < px(4.) && delta.y.abs() < px(4.) {
                                        app.located_person = None;
                                        app.dismiss_panel(window, cx);
                                    }
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Middle,
                            cx.listener(|app, _, _, cx| {
                                if app.drag.take().is_some() {
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                if app.drag.take().is_some() {
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_up_out(
                            MouseButton::Middle,
                            cx.listener(|app, _, _, cx| {
                                if app.drag.take().is_some() {
                                    cx.notify();
                                }
                            }),
                        )
                        .child(backdrop)
                        .child(graph::diagram(
                            &cache.scene,
                            self.family(),
                            zoom,
                            view,
                            self.viewport.tag_cursor,
                            move |action, window, cx| {
                                let _ = entity.update(cx, |app, cx| match action {
                                    graph::CardAction::Open(id) => app.open_profile(id, window, cx),
                                    graph::CardAction::Menu(id, anchor) => {
                                        app.open_card_menu(id, anchor, window, cx)
                                    }
                                });
                            },
                            pinch,
                        )),
                )
                .when_some(overview, |canvas, overview| canvas.child(overview))
                .child(controls)
                .when_some(cache.scene.tag_highlights(), |canvas, highlights| {
                    canvas.child(self.tag_highlight_controls(highlights, cx))
                })
                .when_some(cache.scene.parent_spotlight(), |canvas, parents| {
                    canvas.child(self.parent_spotlight_panel(parents, cx))
                })
                .child(if let Some(trace) = &self.relationship_trace {
                    self.relationship_trace_controls(trace, cx)
                } else if let Some(branch) = &self.branch {
                    self.lineage_controls(branch, cx)
                } else if let Some(group) = self
                    .group_anchor
                    .and_then(|id| self.family_groups.with_person(id))
                {
                    self.family_group_controls(group, cx)
                } else {
                    div()
                });
        }
        #[cfg(all(test, target_os = "windows"))]
        let viewport = viewport.child(crate::windows_ui_tests::target("tree-frame".into()));
        v_flex().flex_1().min_h_0().child(viewport)
    }

    fn parent_spotlight_panel(
        &self,
        spotlight: &graph::ParentSpotlight,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let subject = spotlight.person;
        let name = &self
            .family()
            .get(subject)
            .expect("visible focus person")
            .name;
        div()
            .id("parent-spotlight")
            .absolute()
            .left_3()
            .bottom_3()
            .w(px(286.))
            .occlude()
            .block_mouse_except_scroll()
            .child(
                v_flex()
                    .gap_1()
                    .p_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(PANEL))
                    .child(
                        h_flex()
                            .gap_1()
                            .justify_between()
                            .px_1()
                            .child(
                                title(format!("Parents of {name}"), 13.)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                icon_button(
                                    "locate-spotlight-child",
                                    Icon::Pin,
                                    format!("Locate {name} on the tree"),
                                )
                                .flex_shrink_0()
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.center_canvas_person(subject, window, cx);
                                    },
                                )),
                            )
                            .child(
                                icon_button(
                                    "close-parent-spotlight",
                                    Icon::Close,
                                    "Close parent links",
                                )
                                .flex_shrink_0()
                                .on_click(cx.listener(
                                    |app, _, _, cx| {
                                        app.viewport.parent_focus = None;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        v_flex()
                            .id("parent-spotlight-list")
                            .max_h(px(180.))
                            .overflow_y_scroll()
                            .gap_1()
                            .children(spotlight.parents.iter().filter_map(|&(id, kind)| {
                                let parent = self.family().get(id)?;
                                Some(
                                    h_flex()
                                        .gap_1()
                                        .px_1()
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_1()
                                                .child(title(parent.name.clone(), 12.).truncate())
                                                .child(label(kind.label(), 11., SECONDARY)),
                                        )
                                        .child(
                                            icon_button(
                                                ("locate-spotlight-parent", id),
                                                Icon::Pin,
                                                format!("Locate {} on the tree", parent.name),
                                            )
                                            .flex_shrink_0()
                                            .on_click(
                                                cx.listener(move |app, _, window, cx| {
                                                    app.show_person_on_tree(id, window, cx)
                                                }),
                                            ),
                                        ),
                                )
                            })),
                    ),
            )
    }

    fn profile(&self, person: &Person, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = person.id;
        let area = graph_area(window);
        let popup_on_left = self.canvas_cache.as_ref().is_some_and(|cache| {
            let layout = &cache.scene.layout;
            let zoom = self.zoom_or_fit(fit_zoom((layout.width, layout.height), area));
            layout.card_center(id).is_some_and(|(x, _)| {
                let center = graph_center(area).x + self.viewport.pan.x;
                center + px((x - layout.width / 2.) * zoom) > px(area.0 - PROFILE_WIDTH - 106.)
            })
        });
        let parents = person
            .parents
            .iter()
            .filter_map(|&id| self.family().get(id));
        let children = self.family().children_of(id);
        let partners = self.family().partners_of(id);
        let relatives: Vec<_> = parents
            .map(|p| (RelativeKind::Parent.person_label(p.gender), p))
            .chain(partners.map(|p| ("Partner", p)))
            .chain(children.map(|p| (RelativeKind::Child.person_label(p.gender), p)))
            .collect();
        let has_dates = !person.born.is_empty() || !person.died.is_empty();
        let profile = v_flex()
            .gap_4()
            .p_5()
            .child(
                h_flex()
                    .justify_between()
                    .items_start()
                    .child(person_avatar(person, 56., true))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                icon_button("profile-add-relative", Icon::Plus, "Add relative")
                                    .on_click(cx.listener(
                                        move |app, event: &ClickEvent, window, cx| {
                                            app.open_card_menu(id, event.position(), window, cx);
                                        },
                                    )),
                            )
                            .child(
                                icon_button("edit-person", Icon::Edit, "Edit person").on_click(
                                    cx.listener(move |app, _, window, cx| {
                                        app.open_editor(Some(id), window, cx)
                                    }),
                                ),
                            )
                            .child(
                                icon_button("close-profile", Icon::Close, "Close profile")
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.dismiss_panel(window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(title(person.name.clone(), 23.))
                    .when(has_dates, |profile| {
                        profile.child(detail_row(Icon::Calendar, person.lifespan()))
                    })
                    .when(!person.place.is_empty(), |profile| {
                        profile.child(detail_row(Icon::Pin, person.place.clone()))
                    }),
            )
            .when(!relatives.is_empty(), |profile| {
                profile
                    .child(rule())
                    .child(v_flex().gap_2().child(eyebrow("RELATIVES")).children(
                        relatives.into_iter().map(|(relation, person)| {
                            let id = person.id;
                            person_row("relative", person, false, true)
                                .child(label(relation, 11., MUTED).flex_shrink_0())
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.open_profile(id, window, cx)
                                }))
                        }),
                    ))
            })
            .when(!person.notes.is_empty(), |profile| {
                profile.child(rule()).child(
                    v_flex().gap_2().child(eyebrow("NOTES")).child(
                        label(person.notes.clone(), 13., SECONDARY)
                            .line_height(crate::settings::line_height(21.)),
                    ),
                )
            })
            .child(
                button("open-profile", "Open profile", Some(Icon::Arrow), true)
                    .w_full()
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_profile(id, window, cx);
                    })),
            );
        div()
            .id("person-profile")
            .track_focus(&self.panel_focus)
            .occlude()
            .absolute()
            .top(px(HEADER + 12.))
            .when(popup_on_left, |panel| panel.left_5())
            .when(!popup_on_left, |panel| panel.right_5())
            .w(px(PROFILE_WIDTH))
            .rounded(px(10.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .id("details-scroll")
                    .max_h(px(495.))
                    .overflow_y_scroll()
                    .child(profile),
            )
    }
    pub fn editor_view(&self, editor: &Editor, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = match editor.relative {
            Some(link) => relative_action(link.kind, editor.gender),
            None if editor.id == 0 => "Add person",
            None => "Edit person",
        };
        let link_summary = editor.relative.and_then(|link| {
            self.family().get(link.person).map(|person| {
                format!(
                    "{} of {}",
                    link.kind.person_label(editor.gender),
                    person.name
                )
            })
        });
        let historical_birth = editor.historical_birth(cx);
        let birth_date = field(&editor.born, None);
        #[cfg(all(test, target_os = "windows"))]
        let birth_date = birth_date
            .relative()
            .child(crate::windows_ui_tests::target("editor-birth-date".into()));
        let birth_date = field_label("Birth date", birth_date);
        let mut form = v_flex()
            .gap_4()
            .when_some(link_summary, |form, summary| {
                form.child(
                    h_flex()
                        .gap_2()
                        .p_2()
                        .rounded(px(6.))
                        .bg(rgb(TINT))
                        .child(icon(Icon::Tree, 15., ACCENT))
                        .child(label(summary, 13., TEXT)),
                )
            })
            .child(
                h_flex()
                    .gap_4()
                    .p_3()
                    .rounded(px(10.))
                    .bg(rgb(BASE))
                    .child(
                        portrait(
                            name_initials(&editor.name.read(cx).value()),
                            editor.portrait.as_ref(),
                            72.,
                            false,
                        )
                        .rounded_full(),
                    )
                    .child(
                        v_flex()
                            .gap_2()
                            .min_w_0()
                            .flex_1()
                            .child(title("Profile photo", 14.))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .child(
                                        button(
                                            "choose-photo",
                                            if editor.loading_photo {
                                                "Loading photo…"
                                            } else if editor.portrait.is_some() {
                                                "Change photo"
                                            } else {
                                                "Choose photo"
                                            },
                                            Some(Icon::Image),
                                            false,
                                        )
                                        .h(px(32.))
                                        .on_click(
                                            cx.listener(|app, _, _, cx| app.choose_portrait(cx)),
                                        ),
                                    )
                                    .when(
                                        editor.portrait.is_some() && !editor.loading_photo,
                                        |actions| {
                                            actions.child(
                                                button("remove-photo", "Remove", None, false)
                                                    .h(px(32.))
                                                    .bg(rgb(BASE))
                                                    .border_color(rgb(BASE))
                                                    .on_click(cx.listener(|app, _, _, cx| {
                                                        app.remove_portrait(cx)
                                                    })),
                                            )
                                        },
                                    ),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(label("Full name", 12., SECONDARY))
                            .child(
                                h_flex()
                                    .id("editor-name-help")
                                    .aria_label(BIRTH_NAME_HINT)
                                    .size(px(19.))
                                    .justify_center()
                                    .child(icon(Icon::Info, 14., MUTED))
                                    .tooltip(control_tooltip(BIRTH_NAME_HINT)),
                            ),
                    )
                    .child(field(&editor.name, None)),
            )
            .child(
                h_flex().gap_3().child(birth_date.flex_1().min_w_0()).child(
                    field_label("Birthplace", field(&editor.place, None))
                        .flex_1()
                        .min_w_0(),
                ),
            )
            .child(field_label(
                "Gender",
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .children(Gender::ALL.into_iter().map(|gender| {
                        let selected = editor.gender == gender;
                        button(
                            format!("editor-gender-{}", gender.label()),
                            gender.label(),
                            None,
                            false,
                        )
                        .h(px(32.))
                        .aria_toggled(if selected {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                        .when(selected, |option| {
                            option.bg(rgb(TINT)).border_color(rgb(ACCENT))
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(editor) = app.editor.as_mut() {
                                editor.gender = gender;
                                cx.notify();
                            }
                        }))
                    })),
            ))
            .when(!historical_birth, |form| {
                let set_deceased = cx.listener(|app: &mut Geyn, state: &CheckboxState, _, cx| {
                    if let Some(editor) = app.editor.as_mut() {
                        editor.deceased = *state == CheckboxState::Checked;
                        cx.notify();
                    }
                });
                let checkbox = Checkbox::new("editor-deceased")
                    .checked(editor.deceased)
                    .accessibility_label("Deceased")
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(28.))
                    .cursor_pointer()
                    .child(
                        h_flex()
                            .size(px(16.))
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(if editor.deceased { ACCENT } else { MUTED }))
                            .when(editor.deceased, |mark| {
                                mark.bg(rgb(TINT)).child(icon(Icon::Check, 13., ACCENT))
                            }),
                    )
                    .child(label("Deceased", 13., SECONDARY))
                    .on_change(move |state, _, window, cx| set_deceased(&state, window, cx));
                #[cfg(all(test, target_os = "windows"))]
                let checkbox = checkbox
                    .relative()
                    .child(crate::windows_ui_tests::target("editor-deceased".into()));
                form.child(checkbox)
            })
            .when(historical_birth || editor.deceased, |form| {
                let fields = h_flex()
                    .gap_3()
                    .child(
                        field_label("Death date", field(&editor.died, None))
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        field_label("Place of death", field(&editor.death_place, None))
                            .flex_1()
                            .min_w_0(),
                    );
                #[cfg(all(test, target_os = "windows"))]
                let fields = fields.relative().child(crate::windows_ui_tests::target(
                    "editor-death-fields".into(),
                ));
                form.child(fields)
            });
        let parents =
            v_flex()
                .gap_2()
                .child(title("Parents", 13.))
                .child(
                    h_flex()
                        .gap_2()
                        .children(editor.parents.iter().enumerate().map(|(slot, id)| {
                            let name = id
                                .and_then(|id| self.family().get(id))
                                .map(|person| person.name.clone());
                            let text = name
                                .clone()
                                .unwrap_or_else(|| format!("Choose parent {}", slot + 1));
                            let fixed = editor.fixed_parent(slot);
                            h_flex()
                                .id(("parent-picker", slot))
                                .aria_label(text.clone())
                                .when(!fixed, |field| field.role(Role::Button).tab_stop(true))
                                .h(px(36.))
                                .flex_1()
                                .min_w_0()
                                .px_2()
                                .gap_2()
                                .rounded(px(6.))
                                .bg(rgb(BASE))
                                .border_1()
                                .border_color(rgb(if editor.picking == Some(slot) {
                                    ACCENT
                                } else {
                                    LINE
                                }))
                                .when(!fixed, |field| {
                                    field
                                        .hover(|style| style.border_color(rgb(RUST)))
                                        .focus(|style| style.border_color(rgb(ACCENT)))
                                        .cursor_pointer()
                                })
                                .child(icon(
                                    if name.is_some() {
                                        Icon::Person
                                    } else {
                                        Icon::Plus
                                    },
                                    14.,
                                    ACCENT,
                                ))
                                .child(label(text, 12., SECONDARY).flex_1().truncate())
                                .when(!fixed, |field| {
                                    field.on_click(cx.listener(move |app, _, window, cx| {
                                        app.pick_parent(slot, window, cx)
                                    }))
                                })
                        })),
                );
        form = form.child(parents);
        if let Some(slot) = editor.picking {
            let query = editor.parent_query.read(cx).value().trim().to_lowercase();
            let descendant_of = editor
                .relative
                .filter(|link| link.kind == RelativeKind::Parent)
                .map_or(editor.id, |link| link.person);
            let excluded = self.family().descendants(descendant_of);
            let candidates = self.family().people.iter().filter(|person| {
                person.id != editor.id
                    && editor.parents[1 - slot] != Some(person.id)
                    && self.family().get(editor.id).is_none_or(|original| {
                        !original
                            .parents
                            .iter()
                            .skip(2)
                            .any(|&parent| person.id == parent)
                    })
                    && person.name.to_lowercase().contains(&query)
                    && !excluded.contains(&person.id)
            });
            let menu = v_flex()
                .gap_1()
                .child(
                    button("clear-parent", "No parent selected", None, false).on_click(
                        cx.listener(|app, _, window, cx| app.set_parent(None, window, cx)),
                    ),
                )
                .children(candidates.map(|person| {
                    let id = person.id;
                    person_row("parent-option", person, false, false).on_click(
                        cx.listener(move |app, _, window, cx| app.set_parent(Some(id), window, cx)),
                    )
                }));
            form = form.child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .rounded(px(7.))
                    .bg(rgb(SURFACE))
                    .child(field(&editor.parent_query, Some(Icon::Search)))
                    .child(
                        div()
                            .id("parent-options-scroll")
                            .max_h(px(139.))
                            .overflow_y_scroll()
                            .child(menu),
                    ),
            );
        }
        dialog_overlay("editor-overlay", cx).child(
            dialog_surface("person-editor", heading, 560.)
                .child(
                    dialog_header(heading).child(
                        icon_button("close-editor", Icon::Close, "Close editor").on_click(
                            cx.listener(|app, _, window, cx| app.close_editor(window, cx)),
                        ),
                    ),
                )
                .child(dialog_scroll("editor-scroll", form.p_5()))
                .child(
                    v_flex()
                        .flex_shrink_0()
                        .px_5()
                        .py_3()
                        .gap_2()
                        .when_some(editor.error.clone(), |panel, error| {
                            panel.child(label(error, 13., 0xFDA98E))
                        })
                        .child(
                            h_flex()
                                .justify_end()
                                .flex_wrap()
                                .gap_2()
                                .when(editor.id != 0 && !editor.loading_photo, |actions| {
                                    actions
                                        .child(
                                            button(
                                                "review-person-removal",
                                                "Remove person…",
                                                None,
                                                false,
                                            )
                                            .border_color(rgb(RUST))
                                            .on_click(
                                                cx.listener(|app, _, window, cx| {
                                                    app.preview_person_removal(window, cx);
                                                }),
                                            ),
                                        )
                                        .child(div().flex_1())
                                })
                                .child(button("cancel-editor", "Cancel", None, false).on_click(
                                    cx.listener(|app, _, window, cx| app.close_editor(window, cx)),
                                ))
                                .child(
                                    button(
                                        "save-editor",
                                        if editor.loading_photo {
                                            "Loading photo…"
                                        } else {
                                            "Save person"
                                        },
                                        None,
                                        true,
                                    )
                                    .on_click(
                                        cx.listener(|app, _, window, cx| {
                                            app.save_editor(window, cx)
                                        }),
                                    ),
                                ),
                        ),
                )
                .focus_trap("editor-focus", &editor.focus),
        )
    }
}

const BIRTH_NAME_HINT: &str = "Enter the name given at birth.";

fn person_menu_popup(
    id: &'static str,
    anchor: Point<Pixels>,
    rows: usize,
    align_to_button: bool,
    window: &Window,
) -> Stateful<Div> {
    let viewport = window.viewport_size();
    let width = px(196.);
    let max_height = (viewport.height - px(HEADER + 14.)).max(px(0.));
    let height = px(15. + 39. * rows as f32).min(max_height);
    let margin = if align_to_button { px(18.) } else { px(6.) };
    let left = if align_to_button {
        anchor.x - width + px(17.)
    } else {
        anchor.x
    };
    let left = left.clamp(px(8.), (viewport.width - width - px(8.)).max(px(8.)));
    let top = if anchor.y + margin + height + px(4.) <= viewport.height {
        anchor.y + margin
    } else {
        (anchor.y - height - margin).max(px(HEADER + 6.))
    };
    v_flex()
        .id(id)
        .role(Role::Menu)
        .absolute()
        .left(left)
        .top(top)
        .w(width)
        .max_h(max_height)
        .overflow_y_scroll()
        .gap_1()
        .p_1()
        .rounded(px(9.))
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(LINE))
        .occlude()
}

fn tree_menu_row(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    symbol: Icon,
) -> Stateful<Div> {
    let name = name.into();
    let id = id.into();
    #[cfg(all(test, target_os = "windows"))]
    let marker = crate::windows_ui_tests::target(id.to_string());
    let row = h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(name.clone())
        .tab_stop(true)
        .h(px(35.))
        .gap_2()
        .px_2()
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(SURFACE)))
        .focus(|style| style.bg(rgb(TINT)))
        .tooltip(control_tooltip(name.clone()))
        .child(icon(symbol, 14., SECONDARY))
        .child(label(name, 13., TEXT).flex_1().min_w_0().truncate());
    #[cfg(all(test, target_os = "windows"))]
    let row = row.child(marker);
    row
}

fn relative_action(kind: RelativeKind, gender: Gender) -> &'static str {
    match (kind, gender) {
        (RelativeKind::Parent, Gender::Female) => "Add mother",
        (RelativeKind::Parent, Gender::Male) => "Add father",
        (RelativeKind::Parent, Gender::Unknown) => "Add parent",
        (RelativeKind::Child, Gender::Female) => "Add daughter",
        (RelativeKind::Child, Gender::Male) => "Add son",
        (RelativeKind::Child, Gender::Unknown) => "Add child",
        (RelativeKind::Partner, _) => "Add partner",
    }
}

pub(crate) fn person_row(
    id: &'static str,
    person: &Person,
    active: bool,
    compact: bool,
) -> Stateful<Div> {
    h_flex()
        .id((id, person.id))
        .role(Role::Button)
        .tab_stop(true)
        .aria_label(person.name.clone())
        .tooltip(control_tooltip(person.name.clone()))
        .h(px(if compact { 38. } else { 43. }))
        .px_2()
        .gap_2()
        .rounded(px(7.))
        .cursor_pointer()
        .border_1()
        .border_color(rgb(if active { RUST } else { PANEL }))
        .when(active, |row| row.bg(rgb(TINT)))
        .hover(move |style| style.bg(rgb(if active { 0x402A20 } else { SURFACE })))
        .focus(|style| style.border_color(rgb(ACCENT)))
        .child(person_avatar(
            person,
            if compact { 25. } else { 29. },
            active,
        ))
        .child(
            title(person.name.clone(), 12.)
                .flex_1()
                .min_w_0()
                .truncate(),
        )
}

fn detail_row(symbol: Icon, text: String) -> Div {
    h_flex()
        .gap_2()
        .child(icon(symbol, 14., MUTED))
        .child(label(text, 13., SECONDARY).flex_1().min_w_0())
}

#[cfg(test)]
mod tests {
    use super::{MIN_ZOOM, fit_zoom};
    use crate::{
        graph::{Layout, dimensions},
        model::Person,
    };

    #[test]
    fn fit_shows_an_entire_wide_generation_below_the_normal_zoom_floor() {
        let people: Vec<_> = (1..=1200)
            .map(|id| Person {
                id,
                name: format!("Person {id}"),
                ..Person::default()
            })
            .collect();
        let rows = [people.iter().collect()];
        let area = (1280., 720.);
        let zoom = fit_zoom(dimensions(&rows), area);
        assert!(zoom < MIN_ZOOM);
        let layout = Layout::new(&rows, zoom);
        assert!((layout.width - area.0).abs() < 0.01);
        assert!(layout.height < area.1);
    }
}
