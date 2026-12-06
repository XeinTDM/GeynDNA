use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    files::FileWorkflow,
    saved_views::{
        self, CanvasSnapshot, LastCanvas, LastPage, SavedCamera, SavedCatalog, ViewScope,
    },
    ui::*,
};

enum Mode {
    Browse,
    Name {
        id: Option<u64>,
        input: Entity<InputState>,
    },
    Remove(u64),
}

pub struct SavedViewsDraft {
    catalog: SavedCatalog,
    snapshot: CanvasSnapshot,
    mode: Mode,
    error: Option<String>,
}

impl Geyn {
    pub fn remember_canvas(&mut self, window: &Window) {
        if self.current_load_error().is_some() || self.graph_row_indices().is_empty() {
            return;
        }
        let view = LastCanvas {
            snapshot: self.capture_canvas_snapshot(window),
            page: if self.review_active() {
                Some(LastPage::Review)
            } else if let Some(view) = self.pedigree.as_ref().filter(|_| self.pedigree_active()) {
                Some(LastPage::Pedigree(view.root()))
            } else {
                self.current_profile().map(|person| LastPage::Profile {
                    person: person.id,
                    tab: self.profile_tab,
                })
            },
            full_tree_camera: self
                .viewport
                .full_tree_camera()
                .map(|(pan, zoom)| SavedCamera {
                    pan: [f32::from(pan.x), f32::from(pan.y)],
                    zoom,
                    overview: None,
                    anchor: None,
                }),
        };
        if let Some(tree) = self.recovery_tree_path() {
            // Remembering an optional view must never prevent a tree switch or window close.
            let _ = saved_views::save_last_canvas(&tree, &view);
        } else {
            self.sample_last_canvas = Some(view);
        }
    }

    pub fn resume_canvas(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        restore_page: bool,
    ) {
        if self.current_load_error().is_some() || self.family().people.is_empty() {
            return;
        }
        let view = match self.recovery_tree_path() {
            Some(tree) => saved_views::load_last_canvas(&tree).ok().flatten(),
            None => self.sample_last_canvas.clone(),
        };
        let Some(view) = view else { return };
        if self.apply_saved_view(view.snapshot, window, cx).is_ok()
            && let Some(camera) = view.full_tree_camera
            && (self.branch.is_some() || self.group_anchor.is_some())
        {
            self.viewport
                .restore_full_tree_camera(point(px(camera.pan[0]), px(camera.pan[1])), camera.zoom);
        }
        if restore_page {
            match view.page {
                Some(LastPage::Profile { person, tab }) if self.family().get(person).is_some() => {
                    self.open_profile(person, window, cx);
                    self.profile_tab = tab;
                }
                Some(LastPage::Pedigree(root)) => self.show_pedigree(root, window, cx),
                Some(LastPage::Review) => self.open_tree_review(window, cx),
                _ => {}
            }
        }
    }

    pub fn open_saved_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_workflow.is_some() || self.graph_row_indices().is_empty() {
            return;
        }
        let catalog = match self.recovery_tree_path() {
            Some(tree) => saved_views::load(&tree).map_err(|error| error.to_string()),
            None => Ok(self.sample_views.clone()),
        };
        let catalog = match catalog {
            Ok(catalog) => catalog,
            Err(error) => {
                self.file_message("Could not open saved views", error, window, cx);
                return;
            }
        };
        let snapshot = self.capture_canvas_snapshot(window);
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::SavedViews(Box::new(SavedViewsDraft {
            catalog,
            snapshot,
            mode: Mode::Browse,
            error: None,
        })));
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    fn capture_canvas_snapshot(&self, window: &Window) -> CanvasSnapshot {
        let scope = if let Some(trace) = &self.relationship_trace {
            ViewScope::Relationship {
                request: trace.request,
                show_context: trace.show_context,
            }
        } else if let Some(branch) = &self.branch {
            ViewScope::Lineage(branch.lineage)
        } else if let Some(group) = self.group_anchor {
            ViewScope::FamilyGroup(group)
        } else {
            ViewScope::FullTree
        };
        CanvasSnapshot {
            scope,
            camera: self.capture_saved_camera(window),
            focused_person: self.located_person,
            tag_filter: self.viewport.tag_filter.clone(),
            tag_cursor: self.viewport.tag_cursor,
        }
    }

    fn set_saved_views_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::SavedViews(draft)) = &mut self.file_workflow {
            match &mode {
                Mode::Name { input, .. } => input.read(cx).focus_handle(cx).focus(window, cx),
                _ => self.file_focus.focus(window, cx),
            }
            draft.mode = mode;
            draft.error = None;
            cx.notify();
        }
    }

    fn name_saved_view(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::SavedViews(draft)) = &self.file_workflow else {
            return;
        };
        let value = id
            .and_then(|id| draft.catalog.views.iter().find(|view| view.id == id))
            .map_or("", |view| view.name.as_str());
        let input = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Name this view");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput))
                    .with_label(Some("Saved view name".into())),
            );
            field.set_value(value, window, cx);
            field
        });
        cx.subscribe_in(&input, window, |app, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                app.commit_saved_view(window, cx);
            }
        })
        .detach();
        self.set_saved_views_mode(Mode::Name { id, input }, window, cx);
    }

    fn commit_saved_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::SavedViews(draft)) = &self.file_workflow else {
            return;
        };
        let snapshot = draft.snapshot.clone();
        let update = match &draft.mode {
            Mode::Name { id, input } => {
                let name = input.read(cx).value().trim().to_owned();
                if let Some(id) = id {
                    SavedEdit::Rename(*id, name)
                } else {
                    SavedEdit::Add(name, snapshot)
                }
            }
            Mode::Remove(id) => SavedEdit::Remove(*id),
            Mode::Browse => return,
        };
        let result = if let Some(tree) = self.recovery_tree_path() {
            saved_views::change(&tree, |catalog| update.apply(catalog))
                .map_err(|error| error.to_string())
        } else {
            update
                .apply(&mut self.sample_views)
                .map_err(str::to_owned)
                .map(|()| self.sample_views.clone())
        };
        if let Some(FileWorkflow::SavedViews(draft)) = &mut self.file_workflow {
            match result {
                Ok(catalog) => {
                    draft.catalog = catalog;
                    draft.mode = Mode::Browse;
                    draft.error = None;
                    self.file_focus.focus(window, cx);
                }
                Err(error) => draft.error = Some(error),
            }
            cx.notify();
        }
    }

    fn open_saved_view(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::SavedViews(draft)) = &self.file_workflow else {
            return;
        };
        let Some(snapshot) = draft
            .catalog
            .views
            .iter()
            .find(|view| view.id == id)
            .map(|view| view.snapshot.clone())
        else {
            return;
        };
        if let Err(error) = self.apply_saved_view(snapshot, window, cx)
            && let Some(FileWorkflow::SavedViews(draft)) = &mut self.file_workflow
        {
            draft.error = Some(error.into());
            cx.notify();
        }
    }

    fn apply_saved_view(
        &mut self,
        snapshot: CanvasSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        match snapshot.scope {
            ViewScope::Relationship {
                request,
                show_context,
            } => {
                if !self.show_relationship_trace(request, window, cx) {
                    return Err("This relationship path is no longer available.");
                }
                if let Some(trace) = &mut self.relationship_trace {
                    trace.show_context = show_context;
                }
            }
            scope => {
                let mut branch = None;
                let mut group = None;
                match scope {
                    ViewScope::Lineage(lineage) => {
                        branch =
                            Some(lineage.layout(self.family()).ok_or(
                                "The focus person of this branch is no longer available.",
                            )?);
                    }
                    ViewScope::FamilyGroup(id) => {
                        self.family_groups
                            .with_person(id)
                            .ok_or("The focus person of this group is no longer available.")?;
                        group = Some(id);
                    }
                    _ => {}
                }
                self.leave_relationship_trace(window, cx);
                if branch.is_some() || group.is_some() {
                    self.viewport.start_branch();
                } else if self.branch.is_some() || self.group_anchor.is_some() {
                    self.viewport.back_to_full_tree();
                }
                self.branch = branch;
                self.group_anchor = group;
                self.return_to_tree(window, cx);
                self.dismiss_file(window, cx);
            }
        }
        self.located_person = snapshot
            .focused_person
            .filter(|&id| self.family().get(id).is_some());
        self.viewport.parent_focus = None;
        self.viewport.tag_filter = snapshot.tag_filter;
        self.viewport.tag_cursor = snapshot
            .tag_cursor
            .filter(|&id| self.family().get(id).is_some());
        self.restore_saved_camera(snapshot.camera, window);
        self.drag = None;
        self.canvas_cache = None;
        cx.notify();
        Ok(())
    }

    pub fn saved_views_content(&self, draft: &SavedViewsDraft, cx: &mut Context<Self>) -> Div {
        let body = match &draft.mode {
            Mode::Browse => self.saved_views_browser(draft, cx),
            Mode::Name { id, input } => v_flex()
                .p_4()
                .gap_3()
                .child(title(
                    if id.is_some() {
                        "Rename saved view"
                    } else {
                        "Save current view"
                    },
                    16.,
                ))
                .child(field_label("Name", field(input, Some(Icon::Bookmark))))
                .child(self.saved_view_actions("Save view", cx)),
            Mode::Remove(id) => {
                let view = draft.catalog.views.iter().find(|view| view.id == *id);
                v_flex()
                    .p_4()
                    .gap_3()
                    .when_some(view, |body, view| {
                        body.child(title(format!("Remove “{}”?", view.name), 16.))
                    })
                    .child(self.saved_view_actions("Remove view", cx))
            }
        };
        v_flex()
            .min_h_0()
            .when_some(draft.error.as_ref(), |panel, error| {
                panel.child(label(error.clone(), 13., ACCENT).px_4().pt_3())
            })
            .child(
                div()
                    .id("saved-views-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .when(matches!(draft.mode, Mode::Browse), |panel| {
                panel.child(
                    h_flex()
                        .flex_shrink_0()
                        .justify_end()
                        .gap_2()
                        .p_4()
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .child(button("close-saved-views", "Done", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ))
                        .child(
                            button(
                                "save-current-view",
                                "Save current view",
                                Some(Icon::Plus),
                                true,
                            )
                            .on_click(cx.listener(
                                |app, _, window, cx| {
                                    app.name_saved_view(None, window, cx);
                                },
                            )),
                        ),
                )
            })
    }

    fn saved_view_actions(&self, label: &'static str, cx: &mut Context<Self>) -> Div {
        h_flex()
            .justify_end()
            .gap_2()
            .child(
                button("cancel-saved-view-edit", "Cancel", None, false).on_click(cx.listener(
                    |app, _, window, cx| app.set_saved_views_mode(Mode::Browse, window, cx),
                )),
            )
            .child(
                button("commit-saved-view", label, None, true)
                    .on_click(cx.listener(|app, _, window, cx| app.commit_saved_view(window, cx))),
            )
    }

    fn saved_views_browser(&self, draft: &SavedViewsDraft, cx: &mut Context<Self>) -> Div {
        v_flex()
            .p_4()
            .gap_2()
            .when(draft.catalog.views.is_empty(), |body| {
                body.child(label("No saved views yet.", 13., SECONDARY).py_2())
            })
            .children(draft.catalog.views.iter().rev().map(|view| {
                let id = view.id;
                h_flex()
                    .gap_2()
                    .p_2()
                    .rounded(px(7.))
                    .bg(rgb(BASE))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(title(view.name.clone(), 14.).truncate())
                            .child(label(view.snapshot.scope.label(), 12., SECONDARY)),
                    )
                    .child(
                        icon_button(
                            ("rename-saved-view", id as usize),
                            Icon::Edit,
                            "Rename saved view",
                        )
                        .aria_label(format!("Rename {}", view.name))
                        .on_click(cx.listener(
                            move |app, _, window, cx| app.name_saved_view(Some(id), window, cx),
                        )),
                    )
                    .child(
                        icon_button(
                            ("remove-saved-view", id as usize),
                            Icon::Close,
                            "Remove saved view",
                        )
                        .aria_label(format!("Remove {}", view.name))
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                app.set_saved_views_mode(Mode::Remove(id), window, cx)
                            },
                        )),
                    )
                    .child(
                        button(
                            ("open-saved-view", id as usize),
                            "Open",
                            Some(Icon::Arrow),
                            false,
                        )
                        .aria_label(format!("Open {}", view.name))
                        .on_click(cx.listener(
                            move |app, _, window, cx| app.open_saved_view(id, window, cx),
                        )),
                    )
            }))
    }
}

enum SavedEdit {
    Add(String, CanvasSnapshot),
    Rename(u64, String),
    Remove(u64),
}

impl SavedEdit {
    fn apply(self, catalog: &mut SavedCatalog) -> Result<(), &'static str> {
        match self {
            Self::Add(name, snapshot) => catalog.save_view(&name, snapshot),
            Self::Rename(id, name) => catalog.rename(id, &name),
            Self::Remove(id) => catalog.remove(id),
        }
    }
}
