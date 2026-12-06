use std::{collections::HashSet, path::PathBuf, sync::Arc};

use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, Textarea, TextareaState},
    v_flex,
};

use crate::{
    Geyn,
    family_review::{Correction, Field, Queue, ReviewCopy, Suggestion, Transfer},
    files::{FileWorkflow, prompt_export},
    life::GalleryPhoto,
    model::Family,
    photo::{self, Portrait},
    storage,
    ui::*,
};

pub enum FamilyReview {
    Copy(CopyView),
    Queue(QueueView),
}

pub struct CopyView {
    copy: Arc<ReviewCopy>,
    preview_revision: Option<u64>,
    branch_export: Option<Box<crate::branch_export_view::BranchExportView>>,
    person: usize,
    scans: bool,
    draft: Option<Draft>,
    suggestions: Vec<Suggestion>,
    pending: bool,
    notice: Option<String>,
}

struct Draft {
    fact: Option<usize>,
    field: Option<Field>,
    value: Entity<TextareaState>,
    note: Entity<TextareaState>,
    scan: Option<GalleryPhoto>,
}

pub struct QueueView {
    queue: Queue,
    selected: HashSet<[u8; 16]>,
    importing: bool,
    notice: Option<String>,
}

impl CopyView {
    fn new(copy: ReviewCopy, preview_revision: Option<u64>) -> Self {
        Self {
            copy: Arc::new(copy),
            preview_revision,
            branch_export: None,
            person: 0,
            scans: false,
            draft: None,
            suggestions: Vec::new(),
            pending: false,
            notice: None,
        }
    }

    fn baseline(&self, fact: Option<usize>, field: Field) -> &str {
        let person = &self.copy.people[self.person];
        match fact {
            Some(index) => field
                .fact_value(&person.facts[index].values)
                .unwrap_or_default(),
            None if field == Field::Name => &person.name,
            None => &person.notes,
        }
    }
}

impl FamilyReview {
    pub fn heading(&self) -> &'static str {
        match self {
            Self::Copy(view) if view.preview_revision.is_some() => "Preview family review copy",
            Self::Copy(_) => "Family review copy",
            Self::Queue(_) => "Family suggestions",
        }
    }

    pub fn busy(&self) -> bool {
        match self {
            Self::Copy(view) => view.pending,
            Self::Queue(view) => view.importing,
        }
    }
}

impl Geyn {
    fn set_family_review(
        &mut self,
        view: FamilyReview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_workflow = Some(FileWorkflow::FamilyReview(Box::new(view)));
        self.panel = None;
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    fn copy_view_mut(&mut self) -> Option<&mut CopyView> {
        match self.file_workflow.as_mut() {
            Some(FileWorkflow::FamilyReview(view)) => match view.as_mut() {
                FamilyReview::Copy(view) => Some(view),
                _ => None,
            },
            _ => None,
        }
    }

    fn queue_view_mut(&mut self) -> Option<&mut QueueView> {
        match self.file_workflow.as_mut() {
            Some(FileWorkflow::FamilyReview(view)) => match view.as_mut() {
                FamilyReview::Queue(view) => Some(view),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn return_from_family_suggestion(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self.copy_view_mut() else {
            return false;
        };
        if view.pending || view.draft.take().is_none() {
            return false;
        }
        view.notice = None;
        self.file_focus.focus(window, cx);
        cx.notify();
        true
    }

    fn family_queue_path(&self) -> Result<PathBuf, String> {
        self.recovery_tree_path()
            .map(|path| path.with_extension("family-review.json"))
            .ok_or_else(|| "The local data directory is unavailable.".to_owned())
    }

    pub fn preview_family_copy(
        &mut self,
        branch: Family,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = (|| {
            let path = self.family_queue_path()?;
            let _lock =
                storage::lock(&path.with_extension("lock")).map_err(|error| error.to_string())?;
            let queue = Queue::load(&path)?;
            ReviewCopy::prepare(title, self.family(), &branch, &queue.key)
        })();
        match result {
            Ok(copy) => {
                let mut view = CopyView::new(copy, Some(self.family_revision));
                if let Some(FileWorkflow::BranchExport(branch)) = self.file_workflow.take() {
                    view.branch_export = Some(branch);
                }
                self.set_family_review(FamilyReview::Copy(view), window, cx);
            }
            Err(error) => self.file_message(
                "Could not prepare the family review copy",
                error,
                window,
                cx,
            ),
        }
    }

    pub fn open_family_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = (|| {
            let path = self.family_queue_path()?;
            let _lock =
                storage::lock(&path.with_extension("lock")).map_err(|error| error.to_string())?;
            Queue::load(&path)
        })();
        match result {
            Ok(queue) => self.set_family_review(
                FamilyReview::Queue(QueueView {
                    queue,
                    selected: HashSet::new(),
                    importing: false,
                    notice: None,
                }),
                window,
                cx,
            ),
            Err(error) => self.file_message("Could not open family suggestions", error, window, cx),
        }
    }

    pub fn open_family_transfer(
        &mut self,
        import: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = if import {
            "Open returned family suggestions"
        } else {
            "Open a family review copy"
        };
        if import {
            let Some(view) = self.queue_view_mut() else {
                return;
            };
            if view.importing {
                return;
            }
            view.importing = true;
            cx.notify();
        } else {
            self.panel = None;
            self.file_workflow = Some(FileWorkflow::Busy(prompt));
            self.file_focus.focus(window, cx);
            cx.notify();
        }
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        let background = cx.background_executor().clone();
        let workspace = self.workspace;
        cx.spawn_in(window, async move |app, cx| {
            let result = match selection.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => background
                        .spawn(async move { Transfer::read(&path) })
                        .await
                        .map(Some),
                    None => Ok(None),
                },
                Ok(Ok(None)) | Err(_) => Ok(None),
                Ok(Err(error)) => Err(error.to_string()),
            };
            let _ = app.update_in(cx, |app, window, cx| {
                if app.workspace != workspace {
                    return;
                }
                if import {
                    let Some(view) = app.queue_view_mut() else {
                        return;
                    };
                    view.importing = false;
                    cx.notify();
                    let result = match result {
                        Ok(Some(Transfer::Suggestions(entries))) => {
                            app.import_family_suggestions(entries)
                        }
                        Ok(Some(_)) => Err("Choose a returned suggestions file.".to_owned()),
                        Ok(None) => return,
                        Err(error) => Err(error),
                    };
                    if let Some(view) = app.queue_view_mut() {
                        view.notice = Some(match result {
                            Ok((queue, count)) => {
                                view.queue = queue;
                                view.selected.retain(|id| {
                                    view.queue.entries.iter().any(|entry| &entry.id == id)
                                });
                                format!("Imported {count} new suggestions.")
                            }
                            Err(error) => error,
                        });
                        cx.notify();
                    }
                } else {
                    match result {
                        Ok(Some(Transfer::Copy(copy))) => app.set_family_review(
                            FamilyReview::Copy(CopyView::new(copy, None)),
                            window,
                            cx,
                        ),
                        Ok(Some(_)) => app.file_message(
                            "Could not open family review copy",
                            "Open returned suggestions from Family suggestions.".into(),
                            window,
                            cx,
                        ),
                        Ok(None) => {
                            app.file_workflow = None;
                            app.focus.focus(window, cx);
                            cx.notify();
                        }
                        Err(error) => {
                            app.file_message("Could not open family review copy", error, window, cx)
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn import_family_suggestions(
        &self,
        entries: Vec<Suggestion>,
    ) -> Result<(Queue, usize), String> {
        let path = self.family_queue_path()?;
        let _lock =
            storage::lock(&path.with_extension("lock")).map_err(|error| error.to_string())?;
        let mut queue = Queue::load(&path)?;
        let count = queue.import(entries)?;
        queue.save(&path)?;
        Ok((queue, count))
    }

    fn finish_family_suggestions(
        &mut self,
        approve: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.queue_view_mut() else {
            return;
        };
        let ids = view.selected.clone();
        if view.importing || ids.is_empty() {
            return;
        }
        let mut saved_tree = false;
        let result = (|| {
            let path = self.family_queue_path()?;
            let _lock =
                storage::lock(&path.with_extension("lock")).map_err(|error| error.to_string())?;
            let mut queue = Queue::load(&path)?;
            if approve {
                if let Some(error) = self.current_load_error() {
                    return Err(error.to_owned());
                }
                let candidate = queue.apply(self.family(), &ids)?;
                if &candidate != self.family() {
                    self.store_family(candidate, "family review suggestions")?;
                    saved_tree = true;
                }
            }
            queue.finish(&ids);
            queue.save(&path)?;
            Ok::<_, String>(queue)
        })();
        match result {
            Ok(queue) => {
                if approve {
                    let detail = if saved_tree {
                        format!(
                            "Approved {} suggestions in one tree edit. Use Undo in the Tree menu to reverse it.",
                            ids.len()
                        )
                    } else {
                        "The tree already reflects the selected suggestions.".to_owned()
                    };
                    self.file_message("Family suggestions approved", detail, window, cx);
                } else if let Some(view) = self.queue_view_mut() {
                    view.queue = queue;
                    view.selected.clear();
                    view.notice = Some(format!("Dismissed {} suggestions.", ids.len()));
                }
            }
            Err(error) => {
                if let Some(view) = self.queue_view_mut() {
                    view.notice = Some(if saved_tree {
                        format!("The tree edit was saved. The queue could not be updated. {error}")
                    } else {
                        error
                    });
                }
            }
        }
        cx.notify();
    }

    fn start_family_suggestion(
        &mut self,
        fact: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.copy_view_mut() else {
            return;
        };
        view.notice = None;
        view.draft = Some(Draft {
            fact,
            field: None,
            value: review_input("Proposed value", window, cx),
            note: review_input("Evidence or explanation", window, cx),
            scan: None,
        });
        cx.notify();
    }

    fn choose_review_field(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.copy_view_mut() else {
            return;
        };
        let Some(draft) = &view.draft else { return };
        if draft.field == Some(field) {
            return;
        }
        let baseline = view.baseline(draft.fact, field).to_owned();
        if let Some(draft) = &mut view.draft {
            draft.field = Some(field);
            draft.value.update(cx, |input, cx| {
                input.set_value(baseline, window, cx);
                input.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn attach_family_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.copy_view_mut() else {
            return;
        };
        if view.pending {
            return;
        }
        view.pending = true;
        cx.notify();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Attach an evidence scan".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |app, cx| {
            let result = match selection.await {
                Ok(Ok(Some(paths))) => {
                    background
                        .spawn(async move {
                            let (mut scans, error) = photo::read_scans(paths);
                            match error {
                                Some(error) => Err(error),
                                None => Ok(scans.pop()),
                            }
                        })
                        .await
                }
                Ok(Ok(None)) | Err(_) => Ok(None),
                Ok(Err(error)) => Err(error.to_string()),
            };
            let _ = app.update_in(cx, |app, _, cx| {
                if let Some(view) = app.copy_view_mut() {
                    view.pending = false;
                    match result {
                        Ok(Some(scan)) => {
                            if let Some(draft) = &mut view.draft {
                                draft.scan = Some(scan);
                                view.notice = None;
                            }
                        }
                        Ok(None) => {}
                        Err(error) => view.notice = Some(error),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn add_family_suggestion(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.copy_view_mut() else {
            return;
        };
        let Some(draft) = &view.draft else { return };
        if view.pending {
            return;
        }
        let person = &view.copy.people[view.person];
        let token = draft
            .fact
            .map_or(&person.token, |index| &person.facts[index].token);
        let correction = draft.field.and_then(|field| {
            let value = draft.value.read(cx).value().to_string();
            (value != view.baseline(draft.fact, field)).then_some(Correction { field, value })
        });
        match Suggestion::new(
            token.clone(),
            correction,
            draft.note.read(cx).value().to_string(),
            draft.scan.clone(),
        ) {
            Ok(suggestion) => {
                view.suggestions.push(suggestion);
                view.draft = None;
                view.notice = None;
            }
            Err(error) => view.notice = Some(error),
        }
        cx.notify();
    }

    fn save_family_transfer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let revision = self.family_revision;
        let Some(view) = self.copy_view_mut() else {
            return;
        };
        if view.pending || view.draft.is_some() {
            return;
        }
        let copy = Arc::clone(&view.copy);
        let suggestions = view.suggestions.clone();
        let is_copy = view.preview_revision.is_some();
        if view
            .preview_revision
            .is_some_and(|preview| preview != revision)
        {
            view.notice = Some(
                "The tree changed while preparing this copy. Reopen the branch export.".into(),
            );
            cx.notify();
            return;
        }
        if !is_copy && suggestions.is_empty() {
            return;
        }
        view.pending = true;
        view.notice = None;
        cx.notify();
        let name = if is_copy {
            "Family review.geynreview"
        } else {
            "Family suggestions.geynsuggestions"
        };
        let export = prompt_export(
            name,
            move |path| {
                let transfer = if is_copy {
                    Transfer::Copy(Arc::unwrap_or_clone(copy))
                } else {
                    Transfer::Suggestions(suggestions)
                };
                transfer.write(&path)?;
                Ok(path)
            },
            cx,
        );
        cx.spawn_in(window, async move |app, cx| {
            let result = export.await;
            let _ = app.update_in(cx, |app, _, cx| {
                if let Some(view) = app.copy_view_mut() {
                    view.pending = false;
                    view.notice = match result {
                        Ok(Some(path)) => Some(format!("Saved {}", path.display())),
                        Ok(None) => None,
                        Err(error) => Some(error),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn family_review_content(&self, view: &FamilyReview, cx: &mut Context<Self>) -> Div {
        match view {
            FamilyReview::Copy(view) => self.review_copy_content(view, cx),
            FamilyReview::Queue(view) => self.family_queue_content(view, cx),
        }
    }

    fn review_copy_content(&self, view: &CopyView, cx: &mut Context<Self>) -> Div {
        if let Some(draft) = &view.draft {
            return self.review_draft_content(view, draft, cx);
        }
        let preview = view.preview_revision.is_some();
        let people = view.copy.people.len();
        let navigation = h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                button("review-people", "People and facts", None, !view.scans).on_click(
                    cx.listener(|app, _, _, cx| {
                        if let Some(view) = app.copy_view_mut() {
                            view.scans = false;
                            cx.notify();
                        }
                    }),
                ),
            )
            .child(
                button("review-scans", "Source scans", None, view.scans).on_click(cx.listener(
                    |app, _, _, cx| {
                        if let Some(view) = app.copy_view_mut() {
                            view.scans = true;
                            cx.notify();
                        }
                    },
                )),
            )
            .when(!view.scans && people > 0, |row| {
                row.when(view.person > 0, |row| {
                    row.child(
                        icon_button("review-previous", Icon::Back, "Previous person").on_click(
                            cx.listener(|app, _, _, cx| {
                                if let Some(view) = app.copy_view_mut() {
                                    view.person = view.person.saturating_sub(1);
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                })
                .child(label(
                    format!("Person {} of {people}", view.person + 1),
                    13.,
                    SECONDARY,
                ))
                .when(view.person + 1 < people, |row| {
                    row.child(
                        icon_button("review-next", Icon::Arrow, "Next person").on_click(
                            cx.listener(|app, _, _, cx| {
                                if let Some(view) = app.copy_view_mut() {
                                    view.person = (view.person + 1).min(view.copy.people.len() - 1);
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                })
            });
        let contents = if view.scans {
            v_flex()
                .gap_4()
                .when(view.copy.sources.is_empty(), |body| {
                    body.child(label("No source scans in this copy.", 13., SECONDARY))
                })
                .children(view.copy.sources.iter().map(|source| {
                    v_flex()
                        .gap_2()
                        .child(title(source.title.clone(), 15.))
                        .children(source.scans.iter().map(scan_card))
                }))
        } else if let Some(person) = view.copy.people.get(view.person) {
            v_flex()
                .gap_3()
                .child(title(person.name.clone(), 18.))
                .when(!person.notes.is_empty(), |body| {
                    body.child(value_row("Profile notes", &person.notes))
                })
                .children(
                    person
                        .relatives
                        .iter()
                        .map(|(kind, name)| value_row(kind, name)),
                )
                .when(!preview && !view.pending, |body| {
                    body.child(
                        button(
                            "suggest-person",
                            "Suggest a profile change or add evidence",
                            None,
                            false,
                        )
                        .self_start()
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.start_family_suggestion(None, window, cx)
                        })),
                    )
                })
                .children(person.facts.iter().enumerate().map(|(index, fact)| {
                    v_flex()
                        .gap_1()
                        .p_3()
                        .bg(rgb(BASE))
                        .rounded(px(5.))
                        .child(title(fact.values.kind.label(), 14.))
                        .when(!fact.participants.is_empty(), |card| {
                            card.child(value_row("With", &fact.participants.join(", ")))
                        })
                        .children(Field::FACT.into_iter().filter_map(|field| {
                            let value = field.fact_value(&fact.values)?;
                            (!value.is_empty()).then(|| value_row(field.label(), value))
                        }))
                        .when(!preview && !view.pending, |card| {
                            card.child(
                                button(
                                    ("suggest-fact", index),
                                    "Suggest a fact change or add evidence",
                                    None,
                                    false,
                                )
                                .self_start()
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.start_family_suggestion(Some(index), window, cx)
                                    },
                                )),
                            )
                        })
                }))
                .when_some(person.portrait.as_ref(), |body, portrait| {
                    body.child(title("Portrait", 14.))
                        .child(review_image(portrait))
                })
                .children(person.photos.iter().map(scan_card))
        } else {
            v_flex().child(label("No people in this copy.", 13., SECONDARY))
        };
        v_flex().min_h_0()
            .child(v_flex().flex_shrink_0().p_4().gap_2()
                .child(title(view.copy.title.clone(), 17.))
                .child(label(if preview {
                    "This preview shows the contents of the read-only copy."
                } else {
                    "Read-only copy. Add suggestions, then save them to a file to return to the tree owner."
                }, 13., SECONDARY))
                .child(navigation))
            .child(h_flex().min_h_0().items_stretch()
                .when(!view.scans && people > 1, |row| {
                    row.child(div().id("review-people-list").min_h_0().w(px(172.)).flex_shrink_0()
                        .overflow_y_scroll().pl_4().pb_4()
                        .child(v_flex().gap_1().children(view.copy.people.iter().enumerate().map(|(index, person)| {
                            button(("review-person", index), person.name.clone(), None, index == view.person)
                                .w_full().justify_start()
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if let Some(view) = app.copy_view_mut() {
                                        view.person = index;
                                        cx.notify();
                                    }
                                }))
                        }))))
                })
                .child(div().id(("family-review-contents", if view.scans { 0 } else { view.person + 1 }))
                    .overflow_y_scroll().min_h_0().min_w_0().flex_1().px_4().pb_4().child(contents)))
            .child(v_flex().flex_shrink_0().border_t_1().border_color(rgb(LINE)).p_4().gap_2()
                .when_some(view.notice.clone(), |row, notice| row.child(label(notice, 13., SECONDARY)))
                .child(h_flex().gap_2().justify_end()
                    .when(preview && !view.pending, |row| row.child(
                        button("back-to-branch-export", "Back to branch options", Some(Icon::Back), false)
                            .on_click(cx.listener(|app, _, window, cx| {
                                if let Some(branch) = app.copy_view_mut().and_then(|view| view.branch_export.take()) {
                                    app.file_workflow = Some(FileWorkflow::BranchExport(branch));
                                    app.file_focus.focus(window, cx);
                                    cx.notify();
                                }
                            })),
                    ))
                    .when(!preview, |row| row.child(label(
                        format!("{} suggestions", view.suggestions.len()), 13., SECONDARY)))
                    .when(!preview && !view.pending && !view.suggestions.is_empty(), |row| {
                        row.child(button("remove-last-suggestion", "Remove last", None, false)
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(view) = app.copy_view_mut() {
                                    view.suggestions.pop();
                                    view.notice = None;
                                    cx.notify();
                                }
                            })))
                    })
                    .when(!view.pending && (preview || !view.suggestions.is_empty()), |row| {
                        row.child(button("save-family-transfer",
                            if preview { "Export read-only copy" } else { "Save suggestions file" }, None, true)
                            .on_click(cx.listener(|app, _, window, cx| app.save_family_transfer(window, cx))))
                    })
                    .when(view.pending, |row| row.child(label("Saving…", 13., SECONDARY)))))
    }

    fn review_draft_content(&self, view: &CopyView, draft: &Draft, cx: &mut Context<Self>) -> Div {
        let person = &view.copy.people[view.person];
        let heading = draft.fact.map_or_else(
            || person.name.clone(),
            |index| {
                let fact = &person.facts[index].values;
                format!("{} · {}", person.name, fact.kind.label())
            },
        );
        let fields: &[Field] = if draft.fact.is_some() {
            &Field::FACT
        } else {
            &Field::PERSON
        };
        div().min_h_0().child(
            div()
                .id("review-suggestion-draft")
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    v_flex()
                        .p_4()
                        .gap_3()
                        .child(title(heading, 17.))
                        .child(h_flex().gap_2().flex_wrap().children(
                            fields.iter().copied().enumerate().map(|(i, candidate)| {
                                button(
                                    ("review-field", i),
                                    candidate.label(),
                                    None,
                                    draft.field == Some(candidate),
                                )
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.choose_review_field(candidate, window, cx)
                                    },
                                ))
                            }),
                        ))
                        .when_some(draft.field, |body, selected| {
                            body.child(value_row(
                                "Shared value",
                                view.baseline(draft.fact, selected),
                            ))
                            .child(review_text_field("Proposed value", &draft.value))
                        })
                        .child(review_text_field("Evidence or explanation", &draft.note))
                        .when_some(draft.scan.as_ref(), |body, scan| {
                            body.child(scan_card(scan))
                        })
                        .when_some(view.notice.clone(), |body, notice| {
                            body.child(label(notice, 13., ACCENT))
                        })
                        .when(!view.pending, |body| {
                            body.child(
                                h_flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .child(
                                        button(
                                            "attach-family-scan",
                                            if draft.scan.is_some() {
                                                "Replace scan…"
                                            } else {
                                                "Attach scan…"
                                            },
                                            None,
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(|app, _, window, cx| {
                                                app.attach_family_scan(window, cx)
                                            }),
                                        ),
                                    )
                                    .when(draft.scan.is_some(), |row| {
                                        row.child(
                                            button(
                                                "remove-family-scan",
                                                "Remove scan",
                                                None,
                                                false,
                                            )
                                            .on_click(
                                                cx.listener(|app, _, _, cx| {
                                                    if let Some(draft) = app
                                                        .copy_view_mut()
                                                        .and_then(|view| view.draft.as_mut())
                                                    {
                                                        draft.scan = None;
                                                        cx.notify();
                                                    }
                                                }),
                                            ),
                                        )
                                    })
                                    .child(
                                        button("cancel-family-suggestion", "Cancel", None, false)
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                if let Some(view) = app.copy_view_mut() {
                                                    view.draft = None;
                                                    view.notice = None;
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                    .child(
                                        button(
                                            "add-family-suggestion",
                                            "Add suggestion",
                                            None,
                                            true,
                                        )
                                        .on_click(
                                            cx.listener(|app, _, _, cx| {
                                                app.add_family_suggestion(cx)
                                            }),
                                        ),
                                    ),
                            )
                        }),
                ),
        )
    }

    fn family_queue_content(&self, view: &QueueView, cx: &mut Context<Self>) -> Div {
        let mut can_approve =
            !view.importing && self.current_load_error().is_none() && !view.selected.is_empty();
        let cards = view
            .queue
            .entries
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let id = entry.id;
                let selected = view.selected.contains(&id);
                let mut card = v_flex().gap_2().p_3().bg(rgb(BASE)).rounded(px(5.)).child(
                    button(
                        ("select-family-suggestion", i),
                        if selected { "Selected" } else { "Select" },
                        selected.then_some(Icon::Check),
                        selected,
                    )
                    .self_start()
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(view) = app.queue_view_mut() {
                            if !view.selected.remove(&id) {
                                view.selected.insert(id);
                            }
                            cx.notify();
                        }
                    })),
                );
                match view.queue.compare(self.family(), entry) {
                    Ok(comparison) => {
                        card = card
                            .child(title(comparison.person, 15.))
                            .when_some(comparison.fact, |card, fact| {
                                card.child(label(fact, 13., SECONDARY))
                            });
                        if let Some(change) = &entry.correction {
                            card = card
                                .child(title(change.field.label(), 13.))
                                .child(
                                    h_flex()
                                        .gap_3()
                                        .items_start()
                                        .child(comparison_cell(
                                            "Current value",
                                            comparison.current.as_deref().unwrap_or("Unavailable"),
                                        ))
                                        .child(comparison_cell("Proposed value", &change.value)),
                                )
                                .when(comparison.baseline != comparison.current, |card| {
                                    card.child(value_row(
                                        "Shared value",
                                        comparison.baseline.as_deref().unwrap_or_default(),
                                    ))
                                });
                        }
                        if let Some(problem) = comparison.problem {
                            can_approve &= !selected;
                            card = card.child(label(problem, 13., ACCENT));
                        }
                    }
                    Err(error) => {
                        can_approve &= !selected;
                        card = card.child(label(error, 13., ACCENT));
                    }
                }
                card.when(!entry.note.trim().is_empty(), |card| {
                    card.child(value_row("Evidence", &entry.note))
                })
                .when_some(entry.scan.as_ref(), |card, scan| {
                    card.child(scan_card(scan))
                })
            })
            .collect::<Vec<_>>();
        v_flex()
            .min_h_0()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .p_4()
                    .gap_3()
                    .when(!view.importing, |row| {
                        row.child(
                            button(
                                "import-family-suggestions",
                                "Import suggestions file…",
                                None,
                                false,
                            )
                            .on_click(cx.listener(
                                |app, _, window, cx| app.open_family_transfer(true, window, cx),
                            )),
                        )
                    })
                    .when(view.importing, |row| {
                        row.child(label("Opening suggestions…", 13., SECONDARY))
                    })
                    .child(label(
                        format!("{} pending", view.queue.entries.len()),
                        13.,
                        SECONDARY,
                    )),
            )
            .child(
                div()
                    .id("family-queue-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .pb_4()
                    .child(
                        v_flex()
                            .gap_3()
                            .children(cards)
                            .when(view.queue.entries.is_empty(), |body| {
                                body.child(label("No suggestions to review.", 13., SECONDARY))
                            }),
                    ),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .p_4()
                    .gap_2()
                    .when_some(view.notice.clone(), |row, notice| {
                        row.child(label(notice, 13., SECONDARY))
                    })
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .when(!view.importing && !view.selected.is_empty(), |row| {
                                row.child(
                                    button(
                                        "dismiss-family-suggestions",
                                        "Dismiss selected",
                                        None,
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        |app, _, window, cx| {
                                            app.finish_family_suggestions(false, window, cx)
                                        },
                                    )),
                                )
                            })
                            .when(can_approve, |row| {
                                row.child(
                                    button(
                                        "approve-family-suggestions",
                                        "Approve and save selected",
                                        None,
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        |app, _, window, cx| {
                                            app.finish_family_suggestions(true, window, cx)
                                        },
                                    )),
                                )
                            }),
                    ),
            )
    }
}

fn review_input(
    label: &'static str,
    window: &mut Window,
    cx: &mut Context<Geyn>,
) -> Entity<TextareaState> {
    cx.new(|cx| {
        let mut input = TextareaState::new(window, cx).rows(2).placeholder(label);
        input.set_accessibility(
            InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(label.into())),
        );
        input
    })
}

fn review_text_field(name: &str, input: &Entity<TextareaState>) -> Div {
    field_label(
        name,
        div()
            .p_2()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(BASE))
            .child(Textarea::new(input)),
    )
}

fn value_row(name: &str, value: &str) -> Div {
    v_flex()
        .min_w_0()
        .gap_0p5()
        .child(label(name.to_owned(), 12., SECONDARY))
        .child(label(
            if value.is_empty() {
                "Empty".to_owned()
            } else {
                value.to_owned()
            },
            13.,
            TEXT,
        ))
}

fn comparison_cell(name: &str, value: &str) -> Div {
    value_row(name, value)
        .flex_1()
        .p_2()
        .border_1()
        .border_color(rgb(LINE))
}

fn review_image(image: &Portrait) -> Img {
    img(image.image())
        .w_full()
        .h(px(230.))
        .object_fit(ObjectFit::Contain)
}

fn scan_card(scan: &GalleryPhoto) -> Div {
    v_flex()
        .gap_1()
        .child(title(scan.title.clone(), 14.))
        .children(
            [
                ("Date", &scan.details.date),
                ("Place", &scan.details.place),
                ("Caption", &scan.details.caption),
            ]
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(name, value)| value_row(name, value)),
        )
        .child(review_image(scan.display_image()))
}
