use gpui::{prelude::*, *};
use gpui_base::{h_flex, v_flex};

use crate::{
    Geyn,
    files::FileWorkflow,
    settings::{Motion, Settings, TextSize},
    ui::*,
};

impl Geyn {
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open() {
            return;
        }
        self.panel = None;
        if let Some(path) = self.data_file.as_deref() {
            self.backup_schedule_revision += 1;
            self.automatic_backup =
                crate::automatic_backup::read_status(&crate::automatic_backup::schedule_path(path))
                    .map_err(|error| error.to_string());
        }
        self.file_workflow = Some(FileWorkflow::Settings { error: None });
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    fn change_settings(
        &mut self,
        update: impl FnOnce(&mut Settings),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self
            .data_file
            .as_deref()
            .ok_or_else(|| std::io::Error::other("The local storage folder is unavailable."))
            .and_then(|path| Settings::change(path, update));
        if let Some(FileWorkflow::Settings { error }) = &mut self.file_workflow {
            match result {
                Ok(settings) => {
                    *error = None;
                    self.settings = settings;
                    settings.apply(window, cx);
                }
                Err(failure) => *error = Some(format!("Could not save your settings. {failure}")),
            }
            cx.notify();
        }
    }

    pub(crate) fn settings_content(&self, error: Option<&str>, cx: &mut Context<Self>) -> Div {
        let settings = self.settings;
        let storage_path = self
            .data_file
            .as_ref()
            .and_then(|path| path.parent())
            .map(|path| path.display().to_string());
        let can_export = !self.family().people.is_empty() && self.current_load_error().is_none();
        let content = v_flex()
            .p_5()
            .gap_4()
            .child(
                v_flex()
                    .gap_2()
                    .child(serif_title("Accessibility", 19.))
                    .child(settings_row(
                        "Text size",
                        h_flex().gap_1().children(
                            [
                                (TextSize::Standard, "settings-text-standard", "Standard"),
                                (TextSize::Large, "settings-text-large", "Large"),
                            ]
                            .into_iter()
                            .map(|(size, id, label)| {
                                settings_choice(id, label, settings.text_size == size).on_click(
                                    cx.listener(move |app, _, window, cx| {
                                        app.change_settings(
                                            |settings| settings.text_size = size,
                                            window,
                                            cx,
                                        )
                                    }),
                                )
                            }),
                        ),
                    ))
                    .child(settings_row(
                        "Motion",
                        h_flex().gap_1().children(
                            [
                                (Motion::System, "settings-motion-system", "Follow system"),
                                (Motion::Reduced, "settings-motion-reduced", "Reduce"),
                            ]
                            .into_iter()
                            .map(|(motion, id, label)| {
                                settings_choice(id, label, settings.motion == motion).on_click(
                                    cx.listener(move |app, _, window, cx| {
                                        app.change_settings(
                                            |settings| settings.motion = motion,
                                            window,
                                            cx,
                                        )
                                    }),
                                )
                            }),
                        ),
                    ))
                    .child(
                        h_flex().child(
                            button("settings-shortcuts", "Keyboard shortcuts", None, false)
                                .h(px(32.))
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.file_workflow = None;
                                    app.open_shortcuts(window, cx);
                                })),
                        ),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(serif_title("Startup", 19.))
                    .child(settings_row(
                        "Reopen last tree",
                        settings_toggle(
                            "settings-reopen-tree",
                            "Reopen last tree",
                            settings.reopen_tree,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.change_settings(
                                |settings| settings.reopen_tree = !settings.reopen_tree,
                                window,
                                cx,
                            )
                        })),
                    ))
                    .child(settings_row(
                        "Restore last view",
                        settings_toggle(
                            "settings-restore-view",
                            "Restore last view",
                            settings.restore_view,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.change_settings(
                                |settings| settings.restore_view = !settings.restore_view,
                                window,
                                cx,
                            )
                        })),
                    )),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(serif_title("Storage & backups", 19.))
                    .when_some(storage_path, |section, path| {
                        section.child(label(path, 13., SECONDARY)).child(label(
                            if cfg!(windows) {
                                "AES-256-GCM · Windows account protection"
                            } else {
                                "Local JSON storage"
                            },
                            12.,
                            MUTED,
                        ))
                    })
                    .when(self.data_file.is_none(), |section| {
                        section.child(label("Local storage is unavailable.", 13., MUTED))
                    })
                    .child(self.automatic_backup_settings(cx))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .when(can_export, |row| {
                                row.child(
                                    button(
                                        "settings-export-backup",
                                        "Export encrypted backup…",
                                        None,
                                        false,
                                    )
                                    .h(px(32.))
                                    .on_click(cx.listener(
                                        |app, _, window, cx| {
                                            app.file_workflow = None;
                                            app.open_backup_export(window, cx);
                                        },
                                    )),
                                )
                            })
                            .child(
                                button(
                                    "settings-restore-backup",
                                    "Restore encrypted backup…",
                                    None,
                                    false,
                                )
                                .h(px(32.))
                                .on_click(cx.listener(
                                    |app, _, window, cx| app.choose_import_file(true, window, cx),
                                )),
                            ),
                    ),
            )
            .when_some(error, |body, error| {
                body.child(
                    label(error.to_owned(), 13., ACCENT)
                        .id("settings-error")
                        .role(Role::Alert),
                )
            });
        v_flex()
            .min_h_0()
            .child(dialog_scroll("settings-scroll", content))
            .child(
                dialog_footer()
                    .justify_between()
                    .child(label(
                        concat!("Geyn version ", env!("CARGO_PKG_VERSION")),
                        13.,
                        SECONDARY,
                    ))
                    .child(
                        button("close-settings", "Done", None, true).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    ),
            )
    }
}

pub(crate) fn settings_row(caption: &'static str, controls: impl IntoElement) -> Div {
    h_flex()
        .gap_2()
        .justify_between()
        .flex_wrap()
        .child(label(caption, 13., TEXT))
        .child(controls)
}

pub(crate) fn settings_choice(
    id: &'static str,
    caption: &'static str,
    selected: bool,
) -> Stateful<Div> {
    button(id, caption, None, false)
        .h(px(32.))
        .aria_toggled(if selected {
            Toggled::True
        } else {
            Toggled::False
        })
        .when(selected, |button| {
            button.bg(rgb(TINT)).border_color(rgb(RUST))
        })
}

pub(crate) fn settings_toggle(
    id: &'static str,
    name: &'static str,
    enabled: bool,
) -> Stateful<Div> {
    settings_choice(id, if enabled { "On" } else { "Off" }, enabled)
        .aria_label(name)
        .min_w(px(52.))
}
