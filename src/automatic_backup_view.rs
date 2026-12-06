use std::{path::PathBuf, time::Duration};

use chrono::{DateTime, Utc};
use gpui::{prelude::*, *};
use gpui_base::{
    h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};
use zeroize::Zeroizing;

use crate::{
    Geyn, Workspace,
    automatic_backup::{self, BackupSchedule, BackupTree, Frequency},
    files::FileWorkflow,
    settings_view::{settings_choice, settings_row, settings_toggle},
    ui::*,
};

pub(crate) struct AutomaticBackupDraft {
    tree: BackupTree,
    current_tree: Option<BackupTree>,
    saved: Option<BackupSchedule>,
    enabled: bool,
    folder: Option<PathBuf>,
    frequency: Frequency,
    password: Entity<InputState>,
    confirmation: Entity<InputState>,
    error: Option<String>,
}

impl AutomaticBackupDraft {
    fn has_key(&self) -> bool {
        self.saved
            .as_ref()
            .is_some_and(|saved| saved.tree.path == self.tree.path)
    }
}

impl Geyn {
    pub(crate) fn start_backup_timer(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Task<()>> {
        let path = automatic_backup::schedule_path(self.data_file.as_deref()?);
        if !cfg!(windows) {
            return None;
        }
        let background = cx.background_executor().clone();
        Some(cx.spawn_in(window, async move |app, cx| {
            loop {
                let Ok(revision) = app.update_in(cx, |app, _, _| app.backup_schedule_revision)
                else {
                    break;
                };
                let path = path.clone();
                let status = background
                    .spawn(async move { automatic_backup::run_due(&path, Utc::now()) })
                    .await
                    .map_err(|error| error.to_string());
                if app
                    .update_in(cx, |app, _, cx| {
                        if revision == app.backup_schedule_revision
                            && app.automatic_backup != status
                        {
                            app.automatic_backup = status;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                background.timer(Duration::from_secs(30)).await;
            }
        }))
    }

    fn tree_for_automatic_backup(&self) -> Option<BackupTree> {
        let path = self.recovery_tree_path()?;
        if self.family().people.is_empty() || self.current_load_error().is_some() {
            return None;
        }
        Some(BackupTree {
            path,
            name: self.family_name().to_owned(),
            sample: self.workspace == Workspace::Sample,
        })
    }

    pub(crate) fn automatic_backup_settings(&self, cx: &mut Context<Self>) -> Div {
        let mut section = v_flex().gap_1();
        if !cfg!(windows) {
            return section.child(label(
                "Automatic backups require Windows account protection.",
                12.,
                MUTED,
            ));
        }
        let status = self.automatic_backup.as_ref().ok().and_then(Option::as_ref);
        let summary = match status {
            Some(status) if status.schedule.enabled => {
                format!(
                    "{} · {}",
                    status.schedule.tree.name,
                    status.schedule.frequency.label()
                )
            }
            Some(status) => format!("Paused · {}", status.schedule.tree.name),
            None => "Off".into(),
        };
        section = section.child(settings_row(
            "Automatic encrypted backups",
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(label(summary, 12., SECONDARY))
                .when(
                    status.is_some() || self.tree_for_automatic_backup().is_some(),
                    |row| {
                        let control =
                            button("automatic-backup-settings", "Configure…", None, false)
                                .h(px(32.))
                                .aria_label("Configure automatic encrypted backups")
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.open_automatic_backup(window, cx);
                                }));
                        row.child(control)
                    },
                ),
        ));
        if let Some(status) = status {
            section = section.child(label(
                status.schedule.folder.display().to_string(),
                12.,
                MUTED,
            ));
            if let Some(time) = status
                .last_saved
                .and_then(|time| DateTime::from_timestamp(time, 0))
            {
                section = section.child(label(
                    format!("Last backup · {} UTC", time.format("%d %b %Y, %H:%M")),
                    12.,
                    MUTED,
                ));
            }
            if let Some(failure) = &status.failure {
                section = section.child(
                    label(format!("Backup failed. {}", failure.message), 12., ACCENT)
                        .id("automatic-backup-failed")
                        .role(Role::Alert),
                );
            }
        }
        if let Err(error) = &self.automatic_backup {
            section = section.child(
                label(
                    format!("Could not read the backup schedule. {error}"),
                    12.,
                    ACCENT,
                )
                .id("automatic-backup-unreadable")
                .role(Role::Alert),
            );
        }
        section
    }

    fn open_automatic_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self
            .automatic_backup
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .map(|status| &status.schedule);
        let current_tree = self.tree_for_automatic_backup();
        let Some(tree) = saved
            .map(|saved| saved.tree.clone())
            .or_else(|| current_tree.clone())
        else {
            return;
        };
        let mut password_input = |name| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).masked(true);
                input.set_accessibility(
                    InputAccessibility::new(Some(Role::TextInput))
                        .with_label(Some(SharedString::from(name)))
                        .with_value_exposed(false),
                );
                input
            })
        };
        let password = password_input("Automatic backup password");
        let confirmation = password_input("Confirm automatic backup password");
        let next = confirmation.clone();
        cx.subscribe_in(
            &password,
            window,
            move |_, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    next.read(cx).focus_handle(cx).focus(window, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &confirmation,
            window,
            |app, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    app.save_automatic_backup(window, cx);
                }
            },
        )
        .detach();
        self.file_workflow = Some(FileWorkflow::AutomaticBackup(Box::new(
            AutomaticBackupDraft {
                enabled: saved.is_none_or(|saved| saved.enabled),
                folder: saved.map(|saved| saved.folder.clone()),
                frequency: saved.map_or_else(Frequency::default, |saved| saved.frequency),
                saved: saved.cloned(),
                tree,
                current_tree,
                password,
                confirmation,
                error: None,
            },
        )));
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    fn choose_backup_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::AutomaticBackup(draft)) = &self.file_workflow else {
            return;
        };
        let draft_id = draft.password.entity_id();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose an automatic backup folder".into()),
        });
        cx.spawn_in(window, async move |app, cx| {
            let result = selection.await;
            let _ = app.update_in(cx, |app, _, cx| {
                if let Some(FileWorkflow::AutomaticBackup(draft)) = &mut app.file_workflow
                    && draft.password.entity_id() == draft_id
                {
                    match result {
                        Ok(Ok(Some(paths))) => {
                            if let Some(folder) = paths.into_iter().next() {
                                draft.folder = Some(folder);
                                draft.error = None;
                            }
                        }
                        Ok(Err(error)) => draft.error = Some(error.to_string()),
                        _ => {}
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn save_automatic_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self
            .data_file
            .as_deref()
            .map(automatic_backup::schedule_path)
        else {
            return;
        };
        let Some(FileWorkflow::AutomaticBackup(draft)) = &mut self.file_workflow else {
            return;
        };
        let password = Zeroizing::new(draft.password.read(cx).text().to_string());
        let confirmation = Zeroizing::new(draft.confirmation.read(cx).text().to_string());
        let issue = if !draft.enabled && draft.saved.is_none() {
            self.return_to_backup_settings(window, cx);
            return;
        } else if draft.folder.is_none() {
            Some("Choose a backup folder.")
        } else if draft.enabled
            && (!draft.has_key() || !password.is_empty())
            && password.trim().is_empty()
        {
            Some("Enter a backup password.")
        } else if draft.enabled && *password != *confirmation {
            Some("The passwords don’t match.")
        } else {
            None
        };
        if let Some(issue) = issue {
            draft.error = Some(issue.into());
            cx.notify();
            return;
        }
        let schedule = if draft.enabled {
            BackupSchedule {
                tree: draft.tree.clone(),
                folder: draft.folder.clone().expect("folder checked"),
                frequency: draft.frequency,
                enabled: true,
            }
        } else {
            BackupSchedule {
                enabled: false,
                ..draft.saved.clone().expect("saved schedule checked")
            }
        };
        let password = (draft.enabled && !password.is_empty()).then_some(password);
        let Some(FileWorkflow::AutomaticBackup(mut draft)) = self
            .file_workflow
            .replace(FileWorkflow::Busy("Saving backup schedule"))
        else {
            unreachable!("automatic backup form already checked");
        };
        self.backup_schedule_revision += 1;
        self.file_focus.focus(window, cx);
        cx.notify();
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |app, cx| {
            let result = background
                .spawn(async move {
                    automatic_backup::configure(
                        &path,
                        schedule,
                        password.as_ref().map(|secret| secret.as_bytes()),
                    )?;
                    Ok::<_, std::io::Error>(automatic_backup::run_due(&path, Utc::now()))
                })
                .await;
            let _ = app.update_in(cx, |app, window, cx| {
                app.backup_schedule_revision += 1;
                match result {
                    Ok(status) => {
                        app.automatic_backup = status.map_err(|error| error.to_string());
                        app.return_to_backup_settings(window, cx);
                    }
                    Err(error) => {
                        draft.error = Some(format!("Could not save your backup schedule. {error}"));
                        app.file_workflow = Some(FileWorkflow::AutomaticBackup(draft));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn return_to_backup_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.file_workflow = Some(FileWorkflow::Settings { error: None });
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn automatic_backup_content(
        &self,
        draft: &AutomaticBackupDraft,
        cx: &mut Context<Self>,
    ) -> Div {
        let folder = draft.folder.as_ref().map_or_else(
            || "Choose folder…".into(),
            |path| path.display().to_string(),
        );
        let body = v_flex()
            .p_5()
            .gap_3()
            .child(settings_row(
                "Automatic backups",
                settings_toggle(
                    "automatic-backup-enabled",
                    "Automatic backups",
                    draft.enabled,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(FileWorkflow::AutomaticBackup(draft)) = &mut app.file_workflow {
                        draft.enabled = !draft.enabled;
                        draft.error = None;
                        cx.notify();
                    }
                })),
            ))
            .child(label("Due backups run while Geyn is open.", 13., MUTED))
            .when(draft.enabled, |body| {
                body.child(settings_row(
                    "Tree",
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(label(draft.tree.name.clone(), 13., SECONDARY))
                        .when(
                            draft
                                .current_tree
                                .as_ref()
                                .is_some_and(|tree| tree.path != draft.tree.path),
                            |row| {
                                row.child(
                                    button(
                                        "automatic-backup-current-tree",
                                        "Use current tree",
                                        None,
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        |app, _, _, cx| {
                                            if let Some(FileWorkflow::AutomaticBackup(draft)) =
                                                &mut app.file_workflow
                                                && let Some(tree) = &draft.current_tree
                                            {
                                                draft.tree = tree.clone();
                                                cx.notify();
                                            }
                                        },
                                    )),
                                )
                            },
                        ),
                ))
                .child(
                    v_flex()
                        .gap_1()
                        .child(label("Backup folder", 13., TEXT))
                        .child(
                            button("automatic-backup-folder", folder, None, false)
                                .aria_label("Choose automatic backup folder")
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.choose_backup_folder(window, cx)
                                })),
                        ),
                )
                .child(settings_row(
                    "Frequency",
                    h_flex().gap_1().flex_wrap().children(
                        [
                            (Frequency::Daily, "automatic-backup-daily"),
                            (Frequency::Weekly, "automatic-backup-weekly"),
                            (Frequency::Every30Days, "automatic-backup-monthly"),
                        ]
                        .into_iter()
                        .map(|(frequency, id)| {
                            settings_choice(id, frequency.label(), draft.frequency == frequency)
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if let Some(FileWorkflow::AutomaticBackup(draft)) =
                                        &mut app.file_workflow
                                    {
                                        draft.frequency = frequency;
                                        cx.notify();
                                    }
                                }))
                        }),
                    ),
                ))
                .child(label(
                    if draft.has_key() {
                        "Leave the password fields blank to keep your current backup password."
                    } else {
                        "Use a long, unique passphrase. You’ll need it to restore these backups."
                    },
                    13.,
                    MUTED,
                ))
                .child(field_label("Password", field(&draft.password, None)))
                .child(field_label(
                    "Confirm password",
                    field(&draft.confirmation, None),
                ))
            })
            .when_some(draft.error.as_ref(), |body, error| {
                let error = label(error.clone(), 13., ACCENT)
                    .id("automatic-backup-error")
                    .role(Role::Alert);
                #[cfg(all(test, target_os = "windows"))]
                let error = error.relative().child(crate::windows_ui_tests::target(
                    "automatic-backup-error".into(),
                ));
                body.child(error)
            });
        v_flex()
            .min_h_0()
            .child(dialog_scroll("automatic-backup-scroll", body))
            .child(
                dialog_footer()
                    .justify_end()
                    .child(
                        button("cancel-automatic-backup", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| {
                                app.return_to_backup_settings(window, cx)
                            }),
                        ),
                    )
                    .child(
                        button("save-automatic-backup", "Save schedule", None, true).on_click(
                            cx.listener(|app, _, window, cx| app.save_automatic_backup(window, cx)),
                        ),
                    ),
            )
    }
}
