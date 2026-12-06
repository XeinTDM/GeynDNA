use gpui::{prelude::*, *};
use gpui_base::{
    Textarea, h_flex,
    input::{InputAccessibility, TextareaState},
    v_flex,
};

use crate::{
    Geyn,
    files::{FileWorkflow, prompt_export},
    model::PersonId,
    reports::ReportKind,
    research_report::{EvidenceRole, ResearchReport, ResearchReportDetails},
    ui::*,
};

pub struct ResearchReportPreview {
    report: ResearchReport,
    question: Entity<TextareaState>,
    conclusion: Entity<TextareaState>,
    scan: Option<usize>,
    previous: Option<FileWorkflow>,
    error: Option<String>,
}

fn text_area(
    label: &'static str,
    value: &str,
    window: &mut Window,
    cx: &mut Context<Geyn>,
) -> Entity<TextareaState> {
    cx.new(|cx| {
        let mut field = TextareaState::new(window, cx).rows(2);
        field.set_accessibility(
            InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(label.into())),
        );
        field.set_value(value, window, cx);
        field
    })
}

impl Geyn {
    pub(crate) fn open_research_report(
        &mut self,
        person: PersonId,
        task: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .file_workflow
            .as_ref()
            .is_some_and(|workflow| !matches!(workflow, FileWorkflow::Research(_)))
        {
            return;
        }
        let Ok(report) = ResearchReport::from_task(self.family(), person, task) else {
            return;
        };
        let question = text_area("Question in exported report", &report.question, window, cx);
        let conclusion = text_area(
            "Conclusion in exported report",
            &report.conclusion,
            window,
            cx,
        );
        let previous = self.file_workflow.take();
        self.file_workflow = Some(FileWorkflow::ResearchReport(Box::new(
            ResearchReportPreview {
                report,
                question,
                conclusion,
                scan: None,
                previous,
                error: None,
            },
        )));
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    fn research_report_preview(&mut self) -> Option<&mut ResearchReportPreview> {
        match self.file_workflow.as_mut()? {
            FileWorkflow::ResearchReport(preview) => Some(preview),
            _ => None,
        }
    }

    pub(crate) fn return_from_research_report(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(previous) = self
            .research_report_preview()
            .and_then(|preview| preview.previous.take())
        else {
            return false;
        };
        self.file_workflow = Some(previous);
        self.file_focus.focus(window, cx);
        cx.notify();
        true
    }

    pub(crate) fn prepare_research_report(&self, cx: &App) -> Result<ResearchReport, &'static str> {
        let Some(FileWorkflow::ResearchReport(preview)) = &self.file_workflow else {
            return Err("Open a research report preview first.");
        };
        let mut report = preview.report.clone();
        report.question = preview.question.read(cx).value().trim().to_owned();
        report.conclusion = preview.conclusion.read(cx).value().trim().to_owned();
        if report.question.is_empty() {
            return Err("Enter a question for the exported report.");
        }
        Ok(report)
    }

    fn save_research_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let report = match self.prepare_research_report(cx) {
            Ok(report) => report,
            Err(error) => {
                if let Some(preview) = self.research_report_preview() {
                    preview.error = Some(error.into());
                    cx.notify();
                }
                return;
            }
        };
        let Some(FileWorkflow::ResearchReport(mut preview)) = self.file_workflow.take() else {
            return;
        };
        self.file_workflow = Some(FileWorkflow::Busy("Exporting report"));
        self.file_focus.focus(window, cx);
        cx.notify();
        let selection = prompt_export(
            &ReportKind::Research.filename(),
            move |path| {
                report.printable().write_when(&path, || Ok(()))?;
                Ok(path)
            },
            cx,
        );
        cx.spawn_in(window, async move |app, cx| {
            let result = selection.await;
            let _ = app.update_in(cx, |app, window, cx| {
                app.file_workflow = Some(match result {
                    Ok(Some(path)) => FileWorkflow::ReportSaved(path),
                    result => {
                        preview.error = result.err();
                        FileWorkflow::ResearchReport(preview)
                    }
                });
                app.file_focus.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn research_report_content(
        &self,
        preview: &ResearchReportPreview,
        cx: &mut Context<Self>,
    ) -> Div {
        let report = &preview.report;
        let citations = report.included_citations();
        let scans = report.available_scans(&citations);
        let options: [(_, _, fn(&mut ResearchReportDetails) -> &mut bool); 4] = [
            ("Names", report.details.names, |details| &mut details.names),
            ("Personal dates", report.details.dates, |details| {
                &mut details.dates
            }),
            ("Personal places", report.details.places, |details| {
                &mut details.places
            }),
            (
                "Transcriptions and notes",
                report.details.notes,
                |details| &mut details.notes,
            ),
        ];
        let body = v_flex()
            .gap_3()
            .child(field_label("Question", Textarea::new(&preview.question)))
            .child(field_label("Conclusion", Textarea::new(&preview.conclusion)))
            .child(label("Edits to the question and conclusion apply to this copy. Review the source references and search history below.", 12., SECONDARY))
            .child(
                v_flex().gap_1()
                    .child(eyebrow("Personal details to include"))
                    .child(h_flex().gap_2().flex_wrap().children(options.into_iter().enumerate().map(
                        |(index, (name, checked, field))| {
                            button(("research-report-detail", index), name, checked.then_some(Icon::Check), checked)
                                .aria_label(format!("{name}, {}", if checked { "included" } else { "excluded" }))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if let Some(preview) = app.research_report_preview() {
                                        let value = field(&mut preview.report.details);
                                        *value = !*value;
                                        cx.notify();
                                    }
                                }))
                        },
                    ))),
            )
            .when(!report.evidence.is_empty(), |body| {
                body.child(rule()).child(title("Evidence", 16.))
                    .child(label("Choose how each item relates to your conclusion.", 12., SECONDARY)).children(
                    report.evidence.iter().enumerate().map(|(index, item)| {
                        let number = item.citations.iter().filter_map(|id| {
                            citations.iter().position(|active| active == id).map(|i| (i + 1).to_string())
                        }).collect::<Vec<_>>().join(", ");
                        v_flex().gap_1().p_2().rounded(px(7.)).bg(rgb(BASE))
                            .child(label(item.caption(&report.details), 13., TEXT))
                            .when(!number.is_empty() && item.role != EvidenceRole::Omit, |row| {
                                row.child(label(format!("Citations · {number}"), 12., SECONDARY))
                            })
                            .child(h_flex().gap_1().flex_wrap().children(
                                EvidenceRole::ALL.into_iter().enumerate().map(|(role_index, role)| {
                                    button(("research-report-evidence", index * EvidenceRole::ALL.len() + role_index),
                                        role.label(), None, item.role == role)
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            if let Some(preview) = app.research_report_preview() {
                                                preview.report.evidence[index].role = role;
                                                cx.notify();
                                            }
                                        }))
                                }),
                            ))
                    }),
                )
            })
            .when(!report.searches.is_empty(), |body| {
                body.child(rule()).child(title("Search history", 16.)).children(report.searches.iter().map(|search| {
                    v_flex().gap_1()
                        .child(label([search.collection.as_str(), search.outcome.label(), &search.date_range]
                            .into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · "), 13., TEXT))
                        .when(report.details.notes && !search.notes.is_empty(), |row| row.child(label(search.notes.clone(), 12., SECONDARY)))
                }))
            })
            .when(!citations.is_empty(), |body| {
                body.child(rule()).child(title("Citations", 16.)).children(citations.iter().enumerate().map(|(number, &index)| {
                    let citation = &report.citations[index];
                    v_flex().gap_1()
                        .child(label(format!("{}. {}", number + 1, citation.reference), 13., TEXT))
                        .when_some(citation.link.as_ref(), |row, (url, _)| row.child(label(url.clone(), 12., SECONDARY)))
                        .when(report.details.notes, |row| row.children([&citation.transcription, &citation.note].into_iter()
                            .filter(|text| !text.is_empty()).map(|text| label(text.clone(), 12., SECONDARY))))
                }))
            })
            .when(!scans.is_empty(), |body| {
                body.child(rule()).child(title("Scans to include", 16.)).children(scans.iter().map(|&index| {
                    let scan = &report.scans[index];
                    let viewing = preview.scan == Some(index);
                    v_flex().gap_1()
                        .child(label(scan.title.clone(), 13., TEXT))
                        .child(
                            h_flex().gap_2().flex_wrap()
                                .child(button(("research-report-scan", index), if scan.include { "Included" } else { "Include scan" },
                                    scan.include.then_some(Icon::Check), scan.include)
                                    .aria_label(format!("{} {}", if scan.include { "Exclude" } else { "Include" }, scan.title))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if let Some(preview) = app.research_report_preview() {
                                            let scan = &mut preview.report.scans[index];
                                            scan.include = !scan.include;
                                            cx.notify();
                                        }
                                    })))
                                .child(button(("research-report-view-scan", index), if viewing { "Hide preview" } else { "Preview scan" },
                                    None, viewing)
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if let Some(preview) = app.research_report_preview() {
                                            preview.scan = (!viewing).then_some(index);
                                            cx.notify();
                                        }
                                    }))),
                        )
                        .when(viewing, |row| row.child(
                            img(scan.image.image()).w_full().h(px(360.)).object_fit(ObjectFit::Contain).bg(rgb(BASE)),
                        ))
                }))
            });
        v_flex()
            .p_4()
            .gap_3()
            .flex_1()
            .min_h_0()
            .child(dialog_scroll("research-report-scroll", body).flex_1())
            .when_some(preview.error.as_ref(), |body, error| {
                body.child(label(error.clone(), 13., ACCENT))
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .flex_shrink_0()
                    .child(
                        button("research-report-cancel", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    )
                    .child(
                        button("research-report-save", "Export printable HTML", None, true)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.save_research_report(window, cx)
                            })),
                    ),
            )
    }
}
