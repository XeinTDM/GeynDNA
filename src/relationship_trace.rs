use std::collections::HashSet;

use gpui::{prelude::*, *};
use gpui_base::{h_flex, v_flex};
use serde::{Deserialize, Serialize};

use crate::{
    Geyn, ProfileVisit,
    graph::Viewport,
    kinship::{ChosenPath, LinkScope, TraceChoice, find},
    life::TimelineFilter,
    model::PersonId,
    pedigree_view::PedigreeView,
    profile::ProfileTab,
    review_view::TreeReview,
    ui::*,
};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct TraceRequest {
    pub first: PersonId,
    pub second: PersonId,
    pub scope: LinkScope,
    pub choice: TraceChoice,
}

pub struct RelationshipTrace {
    pub request: TraceRequest,
    pub path: ChosenPath,
    pub rows: Vec<Vec<usize>>,
    pub show_context: bool,
    revision: u64,
    original: TraceOrigin,
}

struct TraceOrigin {
    viewport: Viewport,
    profile_history: Vec<ProfileVisit>,
    profile_tab: ProfileTab,
    profile_filter: TimelineFilter,
    pedigree: Option<PedigreeView>,
    review: Option<TreeReview>,
    located: Option<PersonId>,
    scoped_canvas: bool,
}

impl Geyn {
    pub(crate) fn resolve_relationship_trace(
        &self,
        request: TraceRequest,
    ) -> Option<(ChosenPath, Vec<Vec<usize>>)> {
        let path = find(self.family(), request.first, request.second, request.scope)?
            .path(request.choice)?;
        let people: HashSet<_> = path.steps.iter().map(|step| step.person).collect();
        let rows = self
            .generation_indices
            .iter()
            .filter_map(|row| {
                let traced: Vec<_> = row
                    .iter()
                    .copied()
                    .filter(|&index| people.contains(&self.family().people[index].id))
                    .collect();
                (!traced.is_empty()).then_some(traced)
            })
            .collect();
        Some((path, rows))
    }

    pub fn show_relationship_trace(
        &mut self,
        request: TraceRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((path, rows)) = self.resolve_relationship_trace(request) else {
            return false;
        };
        let original = self.relationship_trace.take().map_or_else(
            || TraceOrigin {
                viewport: std::mem::take(&mut self.viewport),
                profile_history: std::mem::take(&mut self.profile_history),
                profile_tab: self.profile_tab,
                profile_filter: self.profile_filter.clone(),
                pedigree: self.pedigree.take(),
                review: self.tree_review.take(),
                located: self.located_person.take(),
                scoped_canvas: self.branch.is_some() || self.group_anchor.is_some(),
            },
            |trace| trace.original,
        );
        self.profile_history.clear();
        self.profile_forward.clear();
        self.pedigree = None;
        self.tree_review = None;
        self.relationship_trace = Some(RelationshipTrace {
            request,
            path,
            rows,
            original,
            show_context: false,
            revision: self.family_revision,
        });
        self.dismiss_file(window, cx);
        self.panel = None;
        self.drag = None;
        self.located_person = None;
        self.canvas_cache = None;
        self.fit_relationship_path(window, cx);
        true
    }

    pub fn refresh_relationship_trace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(trace) = &self.relationship_trace else {
            return;
        };
        if trace.revision == self.family_revision {
            return;
        }
        let Some((path, rows)) = self.resolve_relationship_trace(trace.request) else {
            self.leave_relationship_trace(window, cx);
            return;
        };
        if let Some(trace) = &mut self.relationship_trace {
            trace.path = path;
            trace.rows = rows;
            trace.revision = self.family_revision;
        }
        self.canvas_cache = None;
    }

    pub fn leave_relationship_trace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(RelationshipTrace { original, .. }) = self.relationship_trace.take() else {
            return;
        };
        self.profile_forward.clear();
        let alive: HashSet<_> = self
            .family()
            .people
            .iter()
            .map(|person| person.id)
            .collect();
        self.profile_history = original
            .profile_history
            .into_iter()
            .filter(|visit| alive.contains(&visit.person))
            .collect();
        self.viewport = original.viewport;
        if original.scoped_canvas && self.branch.is_none() && self.group_anchor.is_none() {
            self.viewport.back_to_full_tree();
        }
        self.profile_tab = original.profile_tab;
        self.profile_filter = original.profile_filter;
        self.pedigree = original.pedigree;
        self.tree_review = original.review;
        self.located_person = original.located.filter(|person| alive.contains(person));
        self.canvas_cache = None;
        self.panel = None;
        self.drag = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn relationship_trace_controls(
        &self,
        trace: &RelationshipTrace,
        cx: &mut Context<Self>,
    ) -> Div {
        let start = self.family().get(trace.request.first);
        let end = self.family().get(trace.request.second);
        h_flex()
            .absolute()
            .left_3()
            .top_3()
            .gap_2()
            .p_1()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .child(
                button("close-relationship-trace", "Back", Some(Icon::Back), false)
                    .h(px(32.))
                    .on_click(
                        cx.listener(|app, _, window, cx| app.leave_relationship_trace(window, cx)),
                    ),
            )
            .child(div().h(px(21.)).w(px(1.)).bg(rgb(LINE)))
            .child(
                v_flex()
                    .min_w_0()
                    .max_w(px(330.))
                    .child(title(trace.path.relation.label(), 13.).truncate())
                    .when_some(start.zip(end), |name, (start, end)| {
                        name.child(
                            label(format!("{} → {}", start.name, end.name), 11., SECONDARY)
                                .truncate(),
                        )
                    }),
            )
            .child(
                button(
                    "toggle-relationship-context",
                    if trace.show_context {
                        "Show path only"
                    } else {
                        "Show full tree"
                    },
                    None,
                    false,
                )
                .h(px(32.))
                .flex_shrink_0()
                .on_click(cx.listener(|app, _, window, cx| {
                    if let Some(trace) = &mut app.relationship_trace {
                        trace.show_context = !trace.show_context;
                        app.canvas_cache = None;
                        app.fit_relationship_path(window, cx);
                    }
                })),
            )
    }
}
