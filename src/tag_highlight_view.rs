use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    files::FileWorkflow,
    graph::TagHighlights,
    person_search::search_key,
    tags::{self, TagEntry, TagFilter, TagMatch},
    ui::*,
};

pub struct HighlightDraft {
    catalog: Vec<TagEntry>,
    filter: TagFilter,
    query: Entity<InputState>,
}

impl Geyn {
    pub fn open_tag_highlight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_workflow.is_some() || self.relationship_trace.is_some() {
            return;
        }
        let query = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Find a tag…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::SearchInput))
                    .with_label(Some("Find a tag to highlight".into())),
            );
            field
        });
        cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        query.read(cx).focus_handle(cx).focus(window, cx);
        self.file_workflow = Some(FileWorkflow::TagHighlight(Box::new(HighlightDraft {
            catalog: tags::index(self.family()),
            filter: self.viewport.tag_filter.clone(),
            query,
        })));
        self.panel = None;
        cx.notify();
    }

    fn apply_tag_highlight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::TagHighlight(draft)) = &self.file_workflow else {
            return;
        };
        let filter = draft.filter.clone();
        self.dismiss_file(window, cx);
        self.viewport.parent_focus = None;
        self.viewport.tag_filter = filter;
        self.viewport.tag_cursor = None;
        cx.notify();
    }

    pub fn show_tag_on_canvas(&mut self, tag: String, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_file(window, cx);
        self.leave_relationship_trace(window, cx);
        self.restore_full_tree(window, cx);
        self.return_to_tree(window, cx);
        self.viewport.parent_focus = None;
        self.viewport.tag_filter = TagFilter {
            keys: std::collections::BTreeSet::from([tag]),
            rule: TagMatch::Any,
        };
        self.viewport.tag_cursor = None;
        self.step_tag_highlight(false, window, cx);
    }

    pub fn clear_tag_highlight(&mut self, cx: &mut Context<Self>) {
        self.viewport.tag_filter = TagFilter::default();
        self.viewport.tag_cursor = None;
        cx.notify();
    }

    fn toggle_highlight_tag(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(FileWorkflow::TagHighlight(draft)) = &mut self.file_workflow {
            if !draft.filter.keys.remove(key) {
                draft.filter.keys.insert(key.to_owned());
            }
            cx.notify();
        }
    }

    pub fn tag_highlight_content(&self, draft: &HighlightDraft, cx: &mut Context<Self>) -> Div {
        let catalog = &draft.catalog;
        let query = search_key(&draft.query.read(cx).value());
        let found: Vec<_> = catalog
            .iter()
            .enumerate()
            .filter(|(_, entry)| search_key(&entry.label).contains(&query))
            .collect();
        let selected = draft.filter.keys.len();
        v_flex()
            .min_h_0()
            .child(
                v_flex()
                    .p_4()
                    .gap_2()
                    .flex_shrink_0()
                    .child(field(&draft.query, Some(Icon::Search)))
                    .when(selected > 0, |body| {
                        body.child(div().flex().flex_wrap().gap_1().children(
                            draft.filter.keys.iter().enumerate().map(|(index, key)| {
                                let label = catalog
                                    .iter()
                                    .find(|entry| &entry.key == key)
                                    .map_or_else(|| key.clone(), |entry| entry.label.clone());
                                let key = key.clone();
                                button(
                                    ("remove-highlight-tag", index),
                                    label,
                                    Some(Icon::Close),
                                    false,
                                )
                                .h(px(28.))
                                .on_click(cx.listener(
                                    move |app, _, _, cx| app.toggle_highlight_tag(&key, cx),
                                ))
                            }),
                        ))
                    })
                    .when(selected > 1, |body| {
                        body.child(
                            h_flex().gap_2().children(
                                [
                                    (TagMatch::Any, "Any selected tag"),
                                    (TagMatch::All, "All selected tags"),
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(index, (rule, label))| {
                                    button(
                                        ("highlight-tag-rule", index),
                                        label,
                                        None,
                                        draft.filter.rule == rule,
                                    )
                                    .h(px(30.))
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| {
                                            if let Some(FileWorkflow::TagHighlight(draft)) =
                                                &mut app.file_workflow
                                            {
                                                draft.filter.rule = rule;
                                                cx.notify();
                                            }
                                        },
                                    ))
                                }),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .id("highlight-tag-options")
                    .min_h_0()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .px_4()
                            .pb_3()
                            .gap_1()
                            .when(found.is_empty(), |body| {
                                body.child(label(
                                    if catalog.is_empty() {
                                        "No tags in this tree."
                                    } else {
                                        "No matching tags."
                                    },
                                    13.,
                                    SECONDARY,
                                ))
                            })
                            .children(found.into_iter().map(|(index, entry)| {
                                let key = entry.key.clone();
                                let checked = draft.filter.keys.contains(&key);
                                button(
                                    ("choose-highlight-tag", index),
                                    format!("{} · {}", entry.label, entry.people.len()),
                                    checked.then_some(Icon::Check),
                                    checked,
                                )
                                .justify_start()
                                .overflow_hidden()
                                .on_click(cx.listener(
                                    move |app, _, _, cx| app.toggle_highlight_tag(&key, cx),
                                ))
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .p_4()
                    .flex_shrink_0()
                    .justify_end()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        button("cancel-tag-highlight", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    )
                    .child(
                        button("apply-tag-highlight", "Apply highlight", None, true).on_click(
                            cx.listener(|app, _, window, cx| app.apply_tag_highlight(window, cx)),
                        ),
                    ),
            )
    }

    pub fn tag_highlight_controls(
        &self,
        highlights: &TagHighlights,
        cx: &mut Context<Self>,
    ) -> Div {
        let matches = highlights.order.len();
        let position = self
            .viewport
            .tag_cursor
            .and_then(|id| highlights.order.iter().position(|&person| person == id));
        let status = position.map_or_else(
            || {
                if matches == 1 {
                    "1 match".into()
                } else {
                    format!("{matches} matches")
                }
            },
            |index| format!("{} of {matches}", index + 1),
        );
        h_flex()
            .absolute()
            .left_3()
            .bottom_3()
            .gap_1()
            .p_1()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .child(
                button("edit-tag-highlight", status, Some(Icon::Tag), false)
                    .h(px(32.))
                    .on_click(cx.listener(|app, _, window, cx| app.open_tag_highlight(window, cx))),
            )
            .when(matches > 0, |bar| {
                bar.child(
                    icon_button(
                        "tag-highlight-previous",
                        Icon::Back,
                        "Previous tagged person",
                    )
                    .on_click(
                        cx.listener(|app, _, window, cx| app.step_tag_highlight(true, window, cx)),
                    ),
                )
                .child(
                    icon_button("tag-highlight-next", Icon::Arrow, "Next tagged person").on_click(
                        cx.listener(|app, _, window, cx| app.step_tag_highlight(false, window, cx)),
                    ),
                )
            })
            .child(
                icon_button("clear-tag-highlight", Icon::Close, "Clear tag highlighting")
                    .on_click(cx.listener(|app, _, _, cx| app.clear_tag_highlight(cx))),
            )
    }
}
