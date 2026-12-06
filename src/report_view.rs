use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{
    Geyn,
    files::{ExportPayload, FileWorkflow},
    lineage::Direction,
    merge::search_key,
    model::PersonId,
    reports::{PrintableReport, ReportKind, ReportOptions, family_report_partners},
    ui::*,
    views::person_row,
};

pub struct ReportDraft {
    options: ReportOptions,
    query: Entity<InputState>,
    choosing_person: bool,
    choosing_partner: bool,
}

impl Geyn {
    pub fn open_report(
        &mut self,
        root: Option<PersonId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some() || self.current_load_error().is_some() {
            return;
        }
        let root = root
            .or_else(|| self.current_profile().map(|person| person.id))
            .or_else(|| self.branch.as_ref().map(|branch| branch.lineage.root))
            .or_else(|| self.family().people.first().map(|person| person.id));
        let Some(root) = root.filter(|&root| self.family().get(root).is_some()) else {
            return;
        };
        let query = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Find someone by name…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput))
                    .with_label(Some("Find a focus person for the report".into())),
            );
            field
        });
        cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let mut options = ReportOptions::new(root);
        if let Some(branch) = &self.branch
            && self.current_profile().is_none()
            && branch.lineage.root == root
            && branch.lineage.direction == Direction::Descendants
        {
            options.kind = ReportKind::DescendantRegister;
            let limits = options.kind.generation_limits().unwrap();
            options.generations = (branch.lineage.depth + 1).clamp(*limits.start(), *limits.end());
        }
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Report(Box::new(ReportDraft {
            options,
            query,
            choosing_person: false,
            choosing_partner: false,
        })));
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn prepare_report(&self) -> Result<PrintableReport, String> {
        let Some(FileWorkflow::Report(draft)) = &self.file_workflow else {
            return Err("Open Printable reports to choose the report options.".into());
        };
        PrintableReport::prepare(
            self.family(),
            draft.options,
            chrono::Utc::now().date_naive(),
        )
    }

    fn save_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.prepare_report() {
            Ok(report) => {
                let name = report.kind.filename();
                self.save_export(ExportPayload::Report(report), &name, window, cx);
            }
            Err(error) => self.file_message("Could not export the report", error, window, cx),
        }
    }

    fn report_people_picker(&self, draft: &ReportDraft, cx: &mut Context<Self>) -> Div {
        let query = search_key(draft.query.read(cx).value().trim());
        let mut people: Vec<_> = self
            .family()
            .people
            .iter()
            .filter(|person| search_key(&person.name).contains(&query))
            .collect();
        people.sort_by_cached_key(|person| (person.name.to_lowercase(), person.id));
        v_flex()
            .gap_1()
            .child(field(&draft.query, Some(Icon::Search)))
            .child(
                div()
                    .id("report-people")
                    .max_h(px(164.))
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .gap_1()
                            .when(people.is_empty(), |body| {
                                body.child(label("No matching people.", 12., MUTED))
                            })
                            .children(people.into_iter().take(40).map(|person| {
                                let id = person.id;
                                person_row("report-person", person, id == draft.options.root, false)
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        if let Some(FileWorkflow::Report(draft)) =
                                            &mut app.file_workflow
                                        {
                                            draft.options.root = id;
                                            draft.options.partner = None;
                                            draft.choosing_person = false;
                                            app.file_focus.focus(window, cx);
                                            cx.notify();
                                        }
                                    }))
                            })),
                    ),
            )
    }

    fn report_partner_picker(&self, draft: &ReportDraft, cx: &mut Context<Self>) -> Div {
        let partners = family_report_partners(self.family(), draft.options.root);
        let selected = draft.options.partner.and_then(|id| self.family().get(id));
        v_flex()
            .gap_1()
            .child(eyebrow("Household"))
            .child(
                button(
                    "choose-report-partner",
                    selected.map_or_else(
                        || "All partners and children".to_owned(),
                        |person| person.name.clone(),
                    ),
                    Some(Icon::ChevronDown),
                    false,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(FileWorkflow::Report(draft)) = &mut app.file_workflow {
                        draft.choosing_partner = !draft.choosing_partner;
                        draft.choosing_person = false;
                        cx.notify();
                    }
                })),
            )
            .when(draft.choosing_partner, |body| {
                body.child(
                    div()
                        .id("report-partners")
                        .max_h(px(144.))
                        .overflow_y_scroll()
                        .child(
                            v_flex().gap_1().children(
                                std::iter::once((None, "All partners and children".to_owned()))
                                    .chain(
                                        partners
                                            .into_iter()
                                            .map(|person| (Some(person.id), person.name.clone())),
                                    )
                                    .map(|(id, name)| {
                                        button(
                                            ("report-partner", id.unwrap_or(0)),
                                            name,
                                            None,
                                            draft.options.partner == id,
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                if let Some(FileWorkflow::Report(draft)) =
                                                    &mut app.file_workflow
                                                {
                                                    draft.options.partner = id;
                                                    draft.choosing_partner = false;
                                                    cx.notify();
                                                }
                                            }),
                                        )
                                    }),
                            ),
                        ),
                )
            })
    }

    pub fn report_draft(&self, draft: &ReportDraft, cx: &mut Context<Self>) -> Div {
        let options = draft.options;
        let focus = self
            .family()
            .get(options.root)
            .map(|person| person.name.clone())
            .unwrap_or_default();
        v_flex().p_5().gap_3()
            .child(v_flex().gap_1()
                .child(eyebrow("Report"))
                .child(h_flex().gap_2().flex_wrap().children(ReportKind::ALL.into_iter().map(|kind| {
                    button(("report-kind", kind as usize), kind.label(), None, options.kind == kind)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(FileWorkflow::Report(draft)) = &mut app.file_workflow {
                                draft.options.kind = kind;
                                if let Some(limits) = kind.generation_limits() {
                                    draft.options.generations = draft.options.generations.clamp(*limits.start(), *limits.end());
                                }
                                draft.choosing_partner = false;
                                cx.notify();
                            }
                        }))
                }))))
            .child(v_flex().gap_1().child(eyebrow("Focus person"))
                .child(button("choose-report-focus", focus, Some(Icon::ChevronDown), false)
                    .on_click(cx.listener(|app, _, window, cx| {
                        if let Some(FileWorkflow::Report(draft)) = &mut app.file_workflow {
                            draft.choosing_person = !draft.choosing_person;
                            draft.choosing_partner = false;
                            if draft.choosing_person {
                                draft.query.read(cx).focus_handle(cx).focus(window, cx);
                            }
                            cx.notify();
                        }
                    })))
                .when(draft.choosing_person, |body| body.child(self.report_people_picker(draft, cx))))
            .when_some(options.kind.generation_limits(), |body, generations| {
                body.child(v_flex().gap_1().child(eyebrow("Generations"))
                    .child(h_flex().gap_2().flex_wrap().children(generations.map(|depth| {
                        button(("report-depth", depth), depth.to_string(), None, options.generations == depth)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(FileWorkflow::Report(draft)) = &mut app.file_workflow {
                                    draft.options.generations = depth;
                                    cx.notify();
                                }
                            }))
                    }))))
            })
            .when(options.kind == ReportKind::FamilySheet, |body| body.child(self.report_partner_picker(draft, cx)))
            .child(rule())
            .child(h_flex().gap_2()
                .child(button("toggle-report-private", "Private copy", options.private.then_some(Icon::Check), options.private)
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(FileWorkflow::Report(draft)) = &mut app.file_workflow {
                            draft.options.private = !draft.options.private;
                            cx.notify();
                        }
                    })))
                .when(!options.private, |row| {
                    row.child(button("toggle-report-photos", "Portraits", options.photos.then_some(Icon::Check), options.photos)
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(FileWorkflow::Report(draft)) = &mut app.file_workflow {
                                draft.options.photos = !draft.options.photos;
                                cx.notify();
                            }
                        })))
                    .child(button("toggle-report-sources", "Citations", options.sources.then_some(Icon::Check), options.sources)
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(FileWorkflow::Report(draft)) = &mut app.file_workflow {
                                draft.options.sources = !draft.options.sources;
                                cx.notify();
                            }
                        })))
                }))
            .when(options.private, |body| body.child(label(
                "Keeps family links and historical names and years. Omits photos, places, citations, and relationship events.",
                12., MUTED,
            )))
            .child(h_flex().gap_2().justify_end().pt_2()
                .child(button("cancel-report", "Cancel", None, false)
                    .on_click(cx.listener(|app, _, window, cx| app.dismiss_file(window, cx))))
                .child(button("save-printable-report", "Save printable report…", None, true)
                    .on_click(cx.listener(|app, _, window, cx| app.save_report(window, cx)))))
    }
}
