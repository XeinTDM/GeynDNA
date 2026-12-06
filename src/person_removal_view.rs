use gpui::{prelude::*, *};
use gpui_base::{FocusTrapElement, v_flex};

use crate::{Editor, Geyn, person_removal::RemovalImpact, ui::*};

pub struct RemovalDraft {
    impact: RemovalImpact,
    revision: u64,
    error: Option<String>,
}

impl Geyn {
    pub fn preview_person_removal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        if editor.id == 0 || editor.loading_photo {
            return;
        }
        let result = self.family().removal_impact(editor.id);
        if let Some(editor) = &mut self.editor {
            match result {
                Ok(impact) => {
                    editor.removal = Some(RemovalDraft {
                        impact,
                        revision: self.family_revision,
                        error: None,
                    });
                    editor.focus.focus(window, cx);
                }
                Err(error) => editor.error = Some(error.into()),
            }
            cx.notify();
        }
    }

    pub fn cancel_person_removal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.removal = None;
            editor.name.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    fn remove_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let Some(draft) = &editor.removal else { return };
        if draft.revision != self.family_revision {
            self.preview_person_removal(window, cx);
            if let Some(draft) = self
                .editor
                .as_mut()
                .and_then(|editor| editor.removal.as_mut())
            {
                draft.error = Some(
                    "The tree changed. Review the current details before removing this person."
                        .into(),
                );
            }
            return;
        }
        let had_branch = self.branch.is_some();
        let result = self
            .family()
            .without_person(editor.id)
            .map_err(str::to_owned)
            .and_then(|family| self.store_family(family, "person removal"));
        match result {
            Ok(()) => {
                self.close_editor(window, cx);
                if had_branch && self.branch.is_none() {
                    self.viewport.back_to_full_tree();
                }
                self.prune_profile_navigation();
                self.panel = None;
                self.focus.focus(window, cx);
                cx.notify();
            }
            Err(error) => {
                if let Some(draft) = self
                    .editor
                    .as_mut()
                    .and_then(|editor| editor.removal.as_mut())
                {
                    draft.error = Some(error);
                }
                cx.notify();
            }
        }
    }

    pub fn person_removal_view(
        &self,
        editor: &Editor,
        draft: &RemovalDraft,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let impact = &draft.impact;
        let heading = format!("Remove {}?", impact.name);
        let mut removed_items = Vec::new();
        for (count, singular, plural) in [
            (impact.events, "timeline event", "timeline events"),
            (impact.photos, "photo", "photos"),
            (impact.research_tasks, "research task", "research tasks"),
        ] {
            if count > 0 {
                removed_items.push(format!(
                    "{count} {}",
                    if count == 1 { singular } else { plural }
                ));
            }
        }
        let body = v_flex().p_4().gap_3()
            .child(label("This removes the profile and detaches its family links. You can undo the removal.", 14., SECONDARY))
            .when(!removed_items.is_empty(), |body| {
                body.child(label(format!("Profile contents · {}", removed_items.join(" · ")), 13., SECONDARY))
            })
            .children([
                ("Parents", &impact.parents),
                ("Children", &impact.children),
                ("Partners", &impact.partners),
            ].into_iter().filter(|(_, names)| !names.is_empty()).map(|(label_text, names)| {
                let listing = names.iter().take(4).map(String::as_str).collect::<Vec<_>>().join(", ");
                let listing = if names.len() > 4 { format!("{listing} and {} more", names.len() - 4) } else { listing };
                v_flex().gap_1().p_2().rounded(px(7.)).bg(rgb(BASE))
                    .child(eyebrow(format!("{label_text} · {}", names.len())))
                    .child(label(listing, 13., SECONDARY))
            }))
            .when(impact.shared_events_kept > 0, |body| {
                body.child(label(
                    if impact.shared_events_kept == 1 {
                        "One shared event and its citations stay on the remaining person's timeline.".into()
                    } else {
                        format!("{} shared events and their citations stay on the remaining relatives’ timelines.", impact.shared_events_kept)
                    },
                    13., SECONDARY,
                ))
            })
            .child(label("Source records stay in the source library.", 12., MUTED))
            .when_some(draft.error.as_ref(), |body, error| body.child(label(error.clone(), 13., ACCENT)));
        dialog_overlay("remove-person-overlay", cx).child(
            dialog_surface("remove-person-dialog", heading.clone(), 530.)
                .child(dialog_header(heading).child(
                    icon_button("close-person-removal", Icon::Close, "Cancel removal").on_click(
                        cx.listener(|app, _, window, cx| app.cancel_person_removal(window, cx)),
                    ),
                ))
                .child(dialog_scroll("person-removal-scroll", body))
                .child(
                    dialog_footer()
                        .justify_end()
                        .child(
                            button("cancel-person-removal", "Cancel", None, false).on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.cancel_person_removal(window, cx)
                                }),
                            ),
                        )
                        .child(
                            button("confirm-person-removal", "Remove person", None, true).on_click(
                                cx.listener(|app, _, window, cx| app.remove_person(window, cx)),
                            ),
                        ),
                )
                .focus_trap("person-removal-focus", &editor.focus),
        )
    }
}
