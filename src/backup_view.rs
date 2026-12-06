use std::path::{Path, PathBuf};

use gpui::{prelude::*, *};
use gpui_base::{
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};
use zeroize::Zeroizing;

use super::{ExportPayload, FileWorkflow, Incoming, export_basename};
use crate::{
    Geyn,
    portable_backup::{EXTENSION, PortableBackup},
    ui::*,
};

enum BackupAction {
    Export,
    Restore(PathBuf),
}

pub struct BackupPassword {
    action: BackupAction,
    password: Entity<InputState>,
    confirmation: Option<Entity<InputState>>,
    error: Option<String>,
}

impl BackupPassword {
    pub(super) fn heading(&self) -> &'static str {
        match self.action {
            BackupAction::Export => "Export encrypted backup",
            BackupAction::Restore(_) => "Unlock encrypted backup",
        }
    }
}

impl Geyn {
    pub fn open_backup_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open()
            || self.family().people.is_empty()
            || self.current_load_error().is_some()
        {
            return;
        }
        self.show_backup_password(BackupAction::Export, None, window, cx);
    }

    pub(super) fn open_backup_restore(
        &mut self,
        path: PathBuf,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_backup_password(BackupAction::Restore(path), error, window, cx);
    }

    fn show_backup_password(
        &mut self,
        action: BackupAction,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut input = |name| {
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
        let password = input("Backup password");
        let confirmation =
            matches!(action, BackupAction::Export).then(|| input("Confirm password"));
        let next = confirmation.clone();
        cx.subscribe_in(
            &password,
            window,
            move |app, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    if let Some(next) = &next {
                        next.read(cx).focus_handle(cx).focus(window, cx);
                    } else {
                        app.submit_backup_password(window, cx);
                    }
                }
            },
        )
        .detach();
        if let Some(confirmation) = &confirmation {
            cx.subscribe_in(
                confirmation,
                window,
                |app, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        app.submit_backup_password(window, cx);
                    }
                },
            )
            .detach();
        }
        self.panel = None;
        password.read(cx).focus_handle(cx).focus(window, cx);
        self.file_workflow = Some(FileWorkflow::BackupPassword(Box::new(BackupPassword {
            action,
            password,
            confirmation,
            error,
        })));
        cx.notify();
    }

    fn submit_backup_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::BackupPassword(draft)) = &mut self.file_workflow else {
            return;
        };
        let password = Zeroizing::new(draft.password.read(cx).text().to_string());
        let error = if password.trim().is_empty() {
            Some("Enter a backup password.")
        } else if draft.confirmation.as_ref().is_some_and(|field| {
            let confirmation = Zeroizing::new(field.read(cx).text().to_string());
            *confirmation != *password
        }) {
            Some("The passwords don’t match.")
        } else {
            None
        };
        if let Some(error) = error {
            draft.error = Some(error.into());
            cx.notify();
            return;
        }
        match &draft.action {
            BackupAction::Export => {
                let name = self.family_name().to_owned();
                let filename = format!("{} - Geyn backup.{EXTENSION}", export_basename(&name));
                let backup = PortableBackup {
                    name,
                    family: self.family().clone(),
                };
                self.save_export(
                    ExportPayload::EncryptedBackup(backup, password),
                    &filename,
                    window,
                    cx,
                );
            }
            BackupAction::Restore(path) => {
                let path = path.clone();
                let worker_path = path.clone();
                self.run_transfer(
                    "Unlocking encrypted backup",
                    "Opening the backup…",
                    move |job| {
                        read_backup_transfer(&worker_path, password.as_bytes(), Some(&job))
                            .map_err(|error| error.to_string())
                    },
                    move |app, result, window, cx| match result {
                        Ok(tree) => app.show_tree_draft(Some(tree), window, cx),
                        Err(error) => app.open_backup_restore(path, Some(error), window, cx),
                    },
                    window,
                    cx,
                );
            }
        }
    }

    pub(super) fn backup_password_view(
        &self,
        draft: &BackupPassword,
        cx: &mut Context<Self>,
    ) -> Div {
        let exporting = matches!(draft.action, BackupAction::Export);
        let password = field(&draft.password, None);
        #[cfg(all(test, target_os = "windows"))]
        let password = password
            .relative()
            .child(crate::windows_ui_tests::target("backup-password".into()));
        v_flex()
            .min_h_0()
            .child(dialog_scroll(
                "backup-password-form",
                v_flex()
                    .p_5()
                    .gap_3()
                    .when_some(
                        match &draft.action {
                            BackupAction::Export => None,
                            BackupAction::Restore(path) => path
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned()),
                        },
                        |body, name| body.child(label(name, 13., SECONDARY)),
                    )
                    .when(exporting, |body| {
                        body.child(label(
                            "Use a long, unique passphrase. You’ll need it to restore this file.",
                            13.,
                            SECONDARY,
                        ))
                    })
                    .child(field_label("Password", password))
                    .when_some(draft.confirmation.as_ref(), |body, confirmation| {
                        let input = field(confirmation, None);
                        #[cfg(all(test, target_os = "windows"))]
                        let input = input.relative().child(crate::windows_ui_tests::target(
                            "backup-confirmation".into(),
                        ));
                        body.child(field_label("Confirm password", input))
                    })
                    .when_some(draft.error.clone(), |body, error| {
                        let error = label(error, 13., ACCENT)
                            .id("backup-password-error")
                            .role(Role::Alert);
                        #[cfg(all(test, target_os = "windows"))]
                        let error = error.relative().child(crate::windows_ui_tests::target(
                            "backup-password-error".into(),
                        ));
                        body.child(error)
                    }),
            ))
            .child(
                dialog_footer()
                    .justify_end()
                    .child(
                        button("cancel-backup-password", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    )
                    .child(
                        button(
                            "submit-backup-password",
                            if exporting {
                                "Choose save location…"
                            } else {
                                "Unlock backup"
                            },
                            None,
                            true,
                        )
                        .on_click(
                            cx.listener(|app, _, window, cx| {
                                app.submit_backup_password(window, cx)
                            }),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
fn read_backup(path: &Path, password: &[u8]) -> std::io::Result<Incoming> {
    read_backup_transfer(path, password, None)
}

fn read_backup_transfer(
    path: &Path,
    password: &[u8],
    job: Option<&crate::transfer::Transfer>,
) -> std::io::Result<Incoming> {
    let backup = PortableBackup::read_transfer(path, password, job)?;
    Ok(Incoming {
        name: backup.name,
        file: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        family: backup.family,
        format: "Geyn encrypted backup".into(),
        review: Default::default(),
        parent_review: Default::default(),
        recovery: false,
    })
}

#[cfg(test)]
mod tests {
    use super::{ExportPayload, PortableBackup, read_backup};
    use crate::{files::ImportSelection, library::Library, model::Family};
    use std::{fs, io};
    use zeroize::Zeroizing;

    #[test]
    fn encrypted_backup_restores_from_a_copied_file_and_rejects_bad_credentials_or_damage() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let original = source.path().join("family.geynbackup");
        let copied = target.path().join("renamed.json");
        let name = "Portable family records";
        let password = "example-test-passphrase";
        let family = Family::sample();
        let payload = ExportPayload::EncryptedBackup(
            PortableBackup {
                name: name.into(),
                family: family.clone(),
            },
            Zeroizing::new(password.into()),
        );
        payload.write(&original).unwrap();
        let data = fs::read(&original).unwrap();
        for secret in [name, &family.people[0].name, password] {
            assert!(
                !data
                    .windows(secret.len())
                    .any(|window| window == secret.as_bytes())
            );
        }
        fs::copy(&original, &copied).unwrap();
        assert!(
            matches!(ImportSelection::read(copied.clone(), true, &crate::transfer::Transfer::new("Opening file…")).unwrap(), ImportSelection::Encrypted(path) if path == copied)
        );
        let wrong = read_backup(&copied, b"wrong password").err().unwrap();
        assert_eq!(wrong.kind(), io::ErrorKind::InvalidData);
        let input = read_backup(&copied, password.as_bytes()).unwrap();
        assert_eq!(input.name, name);
        assert_eq!(input.family, family);
        let personal = target.path().join("tree.json");
        let id = Library::open(&personal)
            .unwrap()
            .add(input.name, &input.family)
            .unwrap();
        assert_eq!(Library::open(&personal).unwrap().load(id).unwrap(), family);
        let mut damaged = data;
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&copied, damaged).unwrap();
        assert_eq!(
            read_backup(&copied, password.as_bytes())
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
