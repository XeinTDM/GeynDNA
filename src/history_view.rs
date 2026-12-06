use std::{collections::BTreeMap, path::PathBuf};

use gpui::{prelude::*, *};
use gpui_base::{h_flex, v_flex};

use crate::{
    Geyn, Workspace,
    files::FileWorkflow,
    history::{self, RecoveryPoint},
    model::Family,
    ui::*,
};

pub struct RecoveryDraft {
    tree: PathBuf,
    tree_name: String,
    points: Vec<RecoveryPoint>,
    selected: Option<u64>,
    loading: bool,
    preview: Option<Box<RecoveryPreview>>,
    error: Option<String>,
}

struct RecoveryPreview {
    captured: u64,
    family: Family,
    changes: Option<ProfileChanges>,
}

#[derive(Default)]
struct ProfileChanges {
    added: usize,
    edited: usize,
    removed: usize,
    examples: Vec<(&'static str, String)>,
}

impl ProfileChanges {
    fn between(earlier: &Family, current: &Family) -> Self {
        let earlier: BTreeMap<_, _> = earlier
            .people
            .iter()
            .map(|person| (person.id, person))
            .collect();
        let current: BTreeMap<_, _> = current
            .people
            .iter()
            .map(|person| (person.id, person))
            .collect();
        let mut changes = Self::default();
        for (&id, person) in &current {
            let change = match earlier.get(&id) {
                None => {
                    changes.added += 1;
                    "Added"
                }
                Some(original) if original != person => {
                    changes.edited += 1;
                    "Edited"
                }
                _ => continue,
            };
            if changes.examples.len() < 5 {
                changes.examples.push((change, person.name.clone()));
            }
        }
        for (&id, person) in &earlier {
            if !current.contains_key(&id) {
                changes.removed += 1;
                if changes.examples.len() < 5 {
                    changes.examples.push(("Removed", person.name.clone()));
                }
            }
        }
        changes
    }
}

fn capture_label(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .map_or_else(
            || "Unknown date".to_owned(),
            |date| date.format("%d %b %Y, %H:%M:%S UTC").to_string(),
        )
}

impl Geyn {
    pub fn recovery_tree_path(&self) -> Option<PathBuf> {
        match self.workspace {
            Workspace::Sample => self
                .data_file
                .as_ref()
                .map(|path| path.with_extension("sample.json")),
            Workspace::Personal => self.data_file.clone(),
            Workspace::Named(id) => self.library.as_ref().map(|library| library.tree_path(id)),
        }
    }

    pub fn open_recovery_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_workflow.is_some() {
            return;
        }
        let Some(tree) = self.recovery_tree_path() else {
            return;
        };
        let (points, error) = match history::list(&tree) {
            Ok(points) => (points, None),
            Err(error) => (
                Vec::new(),
                Some(format!("Could not read recovery history. {error}")),
            ),
        };
        let latest = points.first().map(|point| point.sequence);
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Recovery(Box::new(RecoveryDraft {
            tree,
            tree_name: self.family_name().to_owned(),
            points,
            selected: None,
            loading: false,
            preview: None,
            error,
        })));
        self.file_focus.focus(window, cx);
        if let Some(latest) = latest {
            self.select_recovery_point(latest, cx);
        }
        cx.notify();
    }

    fn select_recovery_point(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Recovery(draft)) = &mut self.file_workflow else {
            return;
        };
        let Some(point) = draft
            .points
            .iter()
            .find(|point| point.sequence == id)
            .cloned()
        else {
            return;
        };
        if draft.selected == Some(id) && (draft.loading || draft.preview.is_some()) {
            return;
        }
        draft.selected = Some(id);
        draft.loading = true;
        draft.preview = None;
        draft.error = None;
        let tree = draft.tree.clone();
        let current = self
            .current_load_error()
            .is_none()
            .then(|| self.family().clone());
        let background = cx.background_executor().clone();
        cx.spawn(async move |entity, cx| {
            let result = background
                .spawn(async move {
                    let family = point.load().map_err(|error| error.to_string())?;
                    let changes = current
                        .as_ref()
                        .map(|current| ProfileChanges::between(&family, current));
                    Ok::<_, String>(RecoveryPreview {
                        captured: point.captured,
                        family,
                        changes,
                    })
                })
                .await;
            let _ = entity.update(cx, |app, cx| {
                if let Some(FileWorkflow::Recovery(draft)) = &mut app.file_workflow
                    && draft.tree == tree
                    && draft.selected == Some(id)
                {
                    draft.loading = false;
                    match result {
                        Ok(preview) => draft.preview = Some(Box::new(preview)),
                        Err(error) => {
                            draft.error =
                                Some(format!("Could not open this recovery point. {error}"))
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn promote_recovery_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.is_none() {
            return;
        }
        let Some(FileWorkflow::Recovery(draft)) = &mut self.file_workflow else {
            return;
        };
        let Some(preview) = draft.preview.take() else {
            return;
        };
        let captured = capture_label(preview.captured);
        let name = format!("{} · Recovered {}", draft.tree_name, captured);
        self.review_recovery_copy(name, captured, preview.family, window, cx);
    }

    pub fn recovery_content(&self, draft: &RecoveryDraft, cx: &mut Context<Self>) -> Div {
        v_flex()
            .p_4()
            .gap_3()
            .child(title(draft.tree_name.clone(), 15.))
            .when_some(self.history_notice.as_ref(), |body, notice| {
                body.child(label(notice.clone(), 13., ACCENT))
            })
            .when_some(draft.error.as_ref(), |body, error| {
                body.child(label(error.clone(), 13., ACCENT))
            })
            .when(draft.points.is_empty() && draft.error.is_none(), |body| {
                body.child(label(
                    "Recovery points appear after you edit a saved tree.",
                    13.,
                    SECONDARY,
                ))
            })
            .when(draft.preview.is_some() && self.library.is_none(), |body| {
                body.child(label("The tree library is unavailable.", 13., ACCENT))
            })
            .when(!draft.points.is_empty(), |body| {
                body.child(
                    h_flex()
                        .gap_4()
                        .items_start()
                        .child(
                            v_flex()
                                .id("recovery-points")
                                .max_h(px(345.))
                                .w(px(235.))
                                .overflow_y_scroll()
                                .flex_shrink_0()
                                .gap_1()
                                .children(draft.points.iter().map(|point| {
                                    let id = point.sequence;
                                    button(
                                        ("recovery-point", id),
                                        capture_label(point.captured),
                                        Some(Icon::Calendar),
                                        false,
                                    )
                                    .justify_start()
                                    .when(draft.selected == Some(id), |button| {
                                        button.bg(rgb(TINT)).border_color(rgb(RUST))
                                    })
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| app.select_recovery_point(id, cx),
                                    ))
                                })),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_3()
                                .when(draft.loading, |preview| {
                                    preview.child(label("Opening recovery point…", 13., MUTED))
                                })
                                .when_some(draft.preview.as_deref(), |panel, preview| {
                                    panel.child(recovery_preview(preview))
                                }),
                        ),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        button("close-recovery-history", "Close", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    )
                    .when(draft.preview.is_some() && self.library.is_some(), |row| {
                        row.child(
                            button("save-recovery-copy", "Save as new tree…", None, true).on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.promote_recovery_copy(window, cx)
                                }),
                            ),
                        )
                    }),
            )
    }
}

fn recovery_preview(preview: &RecoveryPreview) -> Div {
    let photos: usize = preview
        .family
        .people
        .iter()
        .map(|person| person.profile.photos.len() + usize::from(person.portrait.is_some()))
        .sum();
    let tasks = preview
        .family
        .people
        .iter()
        .map(|person| person.profile.research.len())
        .sum();
    let counts = [
        ("People", preview.family.people.len()),
        ("Sources", preview.family.sources.len()),
        ("Photos", photos),
        ("Research tasks", tasks),
    ];
    v_flex()
        .gap_3()
        .child(
            h_flex()
                .px_3()
                .py_2()
                .gap_3()
                .bg(rgb(BASE))
                .rounded(px(7.))
                .justify_between()
                .children(counts.into_iter().map(|(name, count)| {
                    v_flex()
                        .gap_1()
                        .child(title(count.to_string(), 16.))
                        .child(label(name, 12., SECONDARY))
                })),
        )
        .when_some(preview.changes.as_ref(), |body, changes| {
            let total = changes.added + changes.edited + changes.removed;
            body.child(
                v_flex()
                    .gap_2()
                    .child(title("Profile changes since this point", 14.))
                    .child(label(
                        format!(
                            "{} added · {} edited · {} removed",
                            changes.added, changes.edited, changes.removed
                        ),
                        12.,
                        SECONDARY,
                    ))
                    .children(changes.examples.iter().map(|(kind, name)| {
                        label(format!("{kind} · {name}"), 13., TEXT).truncate()
                    }))
                    .when(total > changes.examples.len(), |body| {
                        body.child(label(
                            format!("{} more changed profiles", total - changes.examples.len()),
                            12.,
                            MUTED,
                        ))
                    }),
            )
        })
}
