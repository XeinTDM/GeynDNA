use std::{
    collections::{BTreeMap, HashSet},
    future::Future,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{prelude::*, *};
use gpui_base::{
    FocusTrapElement, h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};
use zeroize::Zeroizing;

use crate::{
    Geyn, Workspace, gedcom, gedzip,
    kinship_view::KinshipDraft,
    model::{Family, PersonId},
    portable_backup::{self, PortableBackup},
    report_view::ReportDraft,
    reports::PrintableReport,
    share::{HistoricalName, PrivateShare, ShareBranch, ShareMode, historical_names},
    storage,
    transfer::{Status, Transfer},
    ui::*,
};

#[path = "backup_view.rs"]
mod backup_view;
#[path = "import_combine_view.rs"]
mod combine;

pub enum FileWorkflow {
    Settings {
        error: Option<String>,
    },
    AutomaticBackup(Box<crate::automatic_backup_view::AutomaticBackupDraft>),
    Shortcuts,
    Busy(&'static str),
    Transfer {
        heading: &'static str,
        job: Transfer,
    },
    Draft(TreeDraft),
    BackupPassword(Box<backup_view::BackupPassword>),
    Share(Box<ShareReview>),
    BranchExport(Box<crate::branch_export_view::BranchExportView>),
    FamilyReview(Box<crate::family_review_view::FamilyReview>),
    SavedViews(Box<crate::saved_views_view::SavedViewsDraft>),
    Report(Box<ReportDraft>),
    ReportSaved(PathBuf),
    Kinship(Box<KinshipDraft>),
    SourceLibrary(Box<crate::source_library::SourceLibrary>),
    EventEvidence(crate::citations::EventEvidence),
    Census(Box<crate::census_view::CensusDraft>),
    Places(Box<crate::places_view::PlacesView>),
    Tags(Box<crate::tags_view::TagsView>),
    TagHighlight(Box<crate::tag_highlight_view::HighlightDraft>),
    Gallery(Box<crate::gallery::GalleryViewer>),
    Research(Box<crate::research_view::ResearchQueue>),
    ResearchReport(Box<crate::research_report_view::ResearchReportPreview>),
    HistoricalSearch(Box<crate::historical_records_view::HistoricalSearch>),
    RecordReview(Box<crate::historical_records_view::RecordReview>),
    Recovery(Box<crate::history_view::RecoveryDraft>),
    Message {
        heading: &'static str,
        detail: String,
    },
}

pub struct TreeDraft {
    name: Entity<InputState>,
    incoming: Option<Box<Incoming>>,
    combine: Option<Box<combine::CombineDraft>>,
    error: Option<String>,
}

pub struct ShareReview {
    today: chrono::NaiveDate,
    mode: ShareMode,
    focus_person: Option<PersonId>,
    branch: ShareBranch,
    included: Option<HashSet<PersonId>>,
    total: usize,
    eligible: Vec<HistoricalName>,
    hidden: HashSet<PersonId>,
    query: Entity<InputState>,
}
pub(super) struct Incoming {
    name: String,
    format: String,
    file: String,
    pub(crate) family: Family,
    review: gedcom::ImportReview,
    parent_review: gedcom::ParentImportReview,
    recovery: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportKind {
    Gedcom,
    Gedzip,
    Backup,
}

impl ExportKind {
    pub(crate) fn suggested_file(self, label: &str) -> String {
        let name = export_basename(label);
        match self {
            Self::Gedcom => format!("{name}.ged"),
            Self::Gedzip => format!("{name}.gdz"),
            Self::Backup => format!("{name} - Geyn backup.json"),
        }
    }
}

fn export_basename(label: &str) -> String {
    let name: String = label
        .chars()
        .filter(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_'))
        .collect();
    if name.trim().is_empty() {
        "family-tree".to_owned()
    } else {
        name.trim().to_owned()
    }
}

pub(crate) enum ExportPayload {
    Full(ExportKind, Family),
    EncryptedBackup(PortableBackup, Zeroizing<String>),
    Private(PrivateShare),
    Report(PrintableReport),
}

impl ExportPayload {
    #[cfg(test)]
    pub(crate) fn write(&self, path: &Path) -> Result<(), String> {
        self.write_transfer(path, &Transfer::new("Preparing export…"))
    }

    fn write_transfer(&self, path: &Path, job: &Transfer) -> Result<(), String> {
        let commit = || job.commit();
        let phase = |message| job.advance(message).map_err(|error| error.to_string());
        match self {
            Self::Full(ExportKind::Gedcom, family) => {
                phase("Writing GEDCOM records…")?;
                gedcom::write_when(family, path, commit)
            }
            Self::Full(ExportKind::Gedzip, family) => {
                phase("Writing GEDCOM records…")?;
                gedzip::write_when(family, path, Some(job), commit)
            }
            Self::Full(ExportKind::Backup, family) => {
                phase("Writing tree and embedded scans…")?;
                storage::write_atomic_when(
                    path,
                    false,
                    |file| storage::write_pretty_json(family, file),
                    commit,
                )
                .map_err(|error| error.to_string())
            }
            Self::Private(share) => {
                phase("Writing GEDCOM records…")?;
                share.write_when(path, commit)
            }
            Self::Report(report) => {
                phase("Writing the report…")?;
                report.write_when(path, commit)
            }
            Self::EncryptedBackup(backup, password) => {
                phase("Deriving the backup key…")?;
                backup
                    .write_when(
                        path,
                        password.as_bytes(),
                        || job.advance("Encrypting tree and scans…"),
                        commit,
                    )
                    .map_err(|error| error.to_string())
            }
        }
    }

    fn result_heading(&self) -> &'static str {
        match self {
            Self::Private(_) => "Private copy exported",
            Self::Report(_) => "Report saved",
            Self::Full(..) => "Tree exported",
            Self::EncryptedBackup(..) => "Encrypted backup exported",
        }
    }
}

enum ImportSelection {
    Plain(Box<Incoming>),
    Encrypted(PathBuf),
}

impl ImportSelection {
    fn read(path: PathBuf, encrypted_only: bool, job: &Transfer) -> Result<Self, String> {
        job.advance("Checking the file format…")
            .map_err(|error| error.to_string())?;
        if portable_backup::recognizes(&path).map_err(|error| error.to_string())? {
            Ok(Self::Encrypted(path))
        } else if encrypted_only {
            Err("Choose a Geyn encrypted backup (.geynbackup).".into())
        } else {
            Incoming::read_transfer(&path, Some(job)).map(|tree| Self::Plain(Box::new(tree)))
        }
    }
}

pub(crate) fn prompt_export<W>(
    proposed: &str,
    write: W,
    cx: &App,
) -> impl Future<Output = Result<Option<PathBuf>, String>> + use<W>
where
    W: FnOnce(PathBuf) -> Result<PathBuf, String> + Send + 'static,
{
    let folder = dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default();
    let selection = cx.prompt_for_new_path(&folder, Some(proposed));
    let background = cx.background_executor().clone();
    async move {
        match selection.await {
            Ok(Ok(Some(path))) => background.spawn(async move { write(path).map(Some) }).await,
            Ok(Ok(None)) | Err(_) => Ok(None),
            Ok(Err(error)) => Err(error.to_string()),
        }
    }
}
impl Incoming {
    #[cfg(test)]
    pub(crate) fn read(path: &Path) -> Result<Self, String> {
        Self::read_transfer(path, None)
    }

    pub(super) fn read_transfer(path: &Path, job: Option<&Transfer>) -> Result<Self, String> {
        let phase = |message| -> Result<(), String> {
            if let Some(job) = job {
                job.advance(message).map_err(|error| error.to_string())?;
            }
            Ok(())
        };
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .trim()
            .to_owned();
        let name = if name.is_empty() {
            "Imported tree".to_owned()
        } else {
            name
        };
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        let (family, format, review, parent_review) = if extension.eq_ignore_ascii_case("json") {
            phase("Reading tree and embedded scans…")?;
            let family: Family = storage::read_json(path).map_err(|error| error.to_string())?;
            phase("Checking the tree…")?;
            family.validate().map_err(str::to_owned)?;
            (
                family,
                "Geyn backup".into(),
                Default::default(),
                Default::default(),
            )
        } else {
            let packaged = extension.eq_ignore_ascii_case("gdz");
            let imported = if packaged {
                gedzip::read_transfer(path, job)?
            } else {
                gedcom::read_transfer(path, job)?
            };
            let format = if packaged { "GEDZIP" } else { "GEDCOM" };
            (
                imported.family,
                format!("{format} {}", imported.version),
                imported.review,
                imported.parent_review,
            )
        };
        Ok(Self {
            name,
            format,
            file,
            family,
            review,
            parent_review,
            recovery: false,
        })
    }
}

impl Geyn {
    pub fn open_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open() {
            return;
        }
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Shortcuts);
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    pub fn file_message(
        &mut self,
        heading: &'static str,
        detail: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Message { heading, detail });
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    pub fn dismiss_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(&self.file_workflow, Some(FileWorkflow::FamilyReview(view)) if view.busy()) {
            return;
        }
        if let Some(FileWorkflow::Transfer { job, .. }) = &self.file_workflow {
            if job.cancel() {
                self.finish_file(window, cx);
            }
            return;
        }
        if matches!(self.file_workflow, Some(FileWorkflow::Busy(_))) {
            return;
        }
        if self.return_from_gallery(window, cx)
            || self.return_from_record_review(window, cx)
            || self.return_from_research_report(window, cx)
            || self.return_from_family_suggestion(window, cx)
        {
            return;
        }
        if let Some(FileWorkflow::EventEvidence(view)) = &mut self.file_workflow
            && let Some(origin) = view.places_origin.take()
        {
            self.file_workflow = Some(FileWorkflow::Places(origin));
            self.refresh_places(cx);
            self.file_focus.focus(window, cx);
            cx.notify();
            return;
        }
        self.finish_file(window, cx);
    }

    fn finish_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.file_workflow = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn new_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.is_none() {
            self.unavailable_library(window, cx);
            return;
        }
        self.show_tree_draft(None, window, cx);
    }

    fn unavailable_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self
            .library_error
            .clone()
            .unwrap_or_else(|| "The local tree library is unavailable.".to_owned());
        self.file_message("Tree library unavailable", message, window, cx);
    }

    pub(super) fn show_tree_draft(
        &mut self,
        incoming: Option<Incoming>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Tree name");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput)).with_label(Some("Tree name".into())),
            );
            if let Some(tree) = &incoming {
                field.set_value(tree.name.clone(), window, cx);
            }
            field
        });
        self.panel = None;
        name.read(cx).focus_handle(cx).focus(window, cx);
        self.file_workflow = Some(FileWorkflow::Draft(TreeDraft {
            name,
            incoming: incoming.map(Box::new),
            combine: None,
            error: None,
        }));
        cx.notify();
    }

    pub fn review_recovery_copy(
        &mut self,
        name: String,
        captured: String,
        family: Family,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_tree_draft(
            Some(Incoming {
                name,
                file: captured,
                format: "Recovery point".into(),
                family,
                review: Default::default(),
                parent_review: Default::default(),
                recovery: true,
            }),
            window,
            cx,
        );
    }

    pub fn choose_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_import_file(false, window, cx);
    }

    pub(crate) fn choose_import_file(
        &mut self,
        encrypted_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.library.is_none() && !self.can_combine_import() {
            self.unavailable_library(window, cx);
            return;
        }
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Busy("Opening tree file"));
        self.file_focus.focus(window, cx);
        cx.notify();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if encrypted_only {
                    "Open an encrypted Geyn backup"
                } else {
                    "Open a GEDCOM, GEDZIP, or Geyn backup"
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |app, cx| {
            let selection = selection.await;
            let _ = app.update_in(cx, |app, window, cx| match selection {
                Ok(Ok(Some(paths))) if !paths.is_empty() => {
                    let path = paths.into_iter().next().unwrap();
                    app.run_transfer(
                        "Importing tree",
                        "Opening file…",
                        move |job| ImportSelection::read(path, encrypted_only, &job),
                        |app, result, window, cx| match result {
                            Ok(ImportSelection::Plain(tree)) => {
                                app.show_tree_draft(Some(*tree), window, cx)
                            }
                            Ok(ImportSelection::Encrypted(path)) => {
                                app.open_backup_restore(path, None, window, cx)
                            }
                            Err(error) => {
                                app.file_message("Could not import the tree", error, window, cx)
                            }
                        },
                        window,
                        cx,
                    );
                }
                Ok(Err(error)) => {
                    app.file_message("Could not import the tree", error.to_string(), window, cx)
                }
                _ => app.finish_file(window, cx),
            });
        })
        .detach();
    }

    fn owns_transfer(&self, current: &Transfer) -> bool {
        matches!(&self.file_workflow, Some(FileWorkflow::Transfer { job, .. }) if job.same_job(current))
    }

    pub(super) fn run_transfer<T: Send + 'static>(
        &mut self,
        heading: &'static str,
        stage: &'static str,
        work: impl FnOnce(Transfer) -> Result<T, String> + Send + 'static,
        finish: impl FnOnce(&mut Self, Result<T, String>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let job = Transfer::new(stage);
        let mut displayed = job.status();
        self.file_workflow = Some(FileWorkflow::Transfer {
            heading,
            job: job.clone(),
        });
        self.file_focus.focus(window, cx);
        cx.notify();
        let background = cx.background_executor().clone();
        let observed = job.clone();
        let timer = background.clone();
        cx.spawn_in(window, async move |app, cx| {
            loop {
                timer.timer(Duration::from_millis(100)).await;
                let active = app.update_in(cx, |app, _, cx| {
                    if !app.owns_transfer(&observed) {
                        return false;
                    }
                    let status = observed.status();
                    if status != displayed {
                        displayed = status;
                        cx.notify();
                    }
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |app, cx| {
            let worker = job.clone();
            let result = background
                .spawn(async move {
                    worker.check().map_err(|error| error.to_string())?;
                    work(worker)
                })
                .await;
            let _ = app.update_in(cx, |app, window, cx| {
                if app.owns_transfer(&job) {
                    finish(app, result, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn commit_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Draft(draft)) = &mut self.file_workflow else {
            return;
        };
        if draft.combine.is_some() {
            return;
        }
        let name = draft.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            draft.error = Some("Enter a tree name.".to_owned());
            cx.notify();
            return;
        }
        let Some(mut library) = self.library.clone() else {
            return;
        };
        let family = draft
            .incoming
            .as_ref()
            .map(|tree| tree.family.clone())
            .unwrap_or_default();
        let draft = self.file_workflow.take();
        self.run_transfer(
            "Saving tree",
            "Preparing the local tree…",
            move |job| {
                let id = library
                    .add_when(name, &family, || job.commit())
                    .map_err(|error| error.to_string())?;
                Ok((id, family, library))
            },
            move |app, result, window, cx| match result {
                Ok((id, family, library)) => {
                    app.library = Some(library);
                    app.activate_workspace(Workspace::Named(id), family, window, cx);
                    app.finish_file(window, cx);
                }
                Err(error) => {
                    app.file_workflow = draft;
                    if let Some(FileWorkflow::Draft(draft)) = &mut app.file_workflow {
                        draft.error = Some(format!("Could not save this tree. {error}"));
                        draft.name.read(cx).focus_handle(cx).focus(window, cx);
                    }
                    cx.notify();
                }
            },
            window,
            cx,
        );
    }

    pub fn review_private_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.family().people.is_empty() || self.current_load_error().is_some() {
            return;
        }
        let today = chrono::Utc::now().date_naive();
        let query = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Find a name to hide…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput))
                    .with_label(Some("Find a name to hide".into())),
            );
            field
        });
        cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.file_workflow = Some(FileWorkflow::Share(Box::new(ShareReview {
            today,
            mode: ShareMode::HistoricalNames,
            focus_person: self.current_profile().map(|person| person.id),
            branch: ShareBranch::WholeTree,
            included: None,
            total: self.family().people.len(),
            eligible: historical_names(self.family(), today),
            hidden: HashSet::new(),
            query,
        })));
        self.panel = None;
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    fn commit_private_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Share(review)) = &self.file_workflow else {
            return;
        };
        let prepared = PrivateShare::prepare(
            self.family(),
            review.mode,
            review.branch,
            &review.hidden,
            review.today,
        );
        match prepared {
            Ok(share) => {
                let name = share.suggested_name();
                self.save_export(ExportPayload::Private(share), name, window, cx);
            }
            Err(error) => {
                self.file_message("Could not export a private copy", error.into(), window, cx)
            }
        }
    }
    pub fn export_tree(&mut self, kind: ExportKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.family().people.is_empty() || self.current_load_error().is_some() {
            return;
        }
        let proposed = kind.suggested_file(self.family_name());
        self.save_export(
            ExportPayload::Full(kind, self.family().clone()),
            &proposed,
            window,
            cx,
        );
    }

    pub(crate) fn save_export(
        &mut self,
        payload: ExportPayload,
        proposed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Busy("Choose where to save"));
        self.file_focus.focus(window, cx);
        cx.notify();
        let folder = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let selection = cx.prompt_for_new_path(&folder, Some(proposed));
        cx.spawn_in(window, async move |app, cx| {
            let selection = selection.await;
            let _ = app.update_in(cx, |app, window, cx| match selection {
                Ok(Ok(Some(path))) => {
                    let is_report = matches!(&payload, ExportPayload::Report(_));
                    let heading = payload.result_heading();
                    app.run_transfer(
                        if is_report {
                            "Exporting report"
                        } else {
                            "Exporting tree"
                        },
                        "Preparing export…",
                        move |job| {
                            payload.write_transfer(&path, &job)?;
                            Ok(path)
                        },
                        move |app, result, window, cx| match result {
                            Ok(path) if is_report => {
                                app.file_workflow = Some(FileWorkflow::ReportSaved(path));
                                app.file_focus.focus(window, cx);
                                cx.notify();
                            }
                            Ok(path) => {
                                app.file_message(heading, path.display().to_string(), window, cx)
                            }
                            Err(error) => {
                                app.file_message("Could not export the tree", error, window, cx)
                            }
                        },
                        window,
                        cx,
                    );
                }
                Ok(Err(error)) => {
                    app.file_message("Could not export the tree", error.to_string(), window, cx)
                }
                _ => app.finish_file(window, cx),
            });
        })
        .detach();
    }

    pub fn file_overlay(
        &self,
        workflow: &FileWorkflow,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let heading = match workflow {
            FileWorkflow::Settings { .. } => "Settings",
            FileWorkflow::AutomaticBackup(_) => "Automatic encrypted backups",
            FileWorkflow::Shortcuts => "Keyboard and mouse shortcuts",
            FileWorkflow::Busy(heading)
            | FileWorkflow::Transfer { heading, .. }
            | FileWorkflow::Message { heading, .. } => *heading,
            FileWorkflow::Share(_) => "Share a private copy",
            FileWorkflow::BranchExport(_) => "Export branch",
            FileWorkflow::FamilyReview(view) => view.heading(),
            FileWorkflow::SavedViews(_) => "Saved views",
            FileWorkflow::Report(_) => "Printable reports",
            FileWorkflow::ResearchReport(_) => "Research report preview",
            FileWorkflow::ReportSaved(_) => "Report saved",
            FileWorkflow::Kinship(_) => "Find relationship",
            FileWorkflow::SourceLibrary(_) => "Source library",
            FileWorkflow::EventEvidence(_) => "Event citations",
            FileWorkflow::Census(_) => "Household census",
            FileWorkflow::BackupPassword(draft) => draft.heading(),
            FileWorkflow::Places(_) => "Places",
            FileWorkflow::Tags(_) => "Tags",
            FileWorkflow::TagHighlight(_) => "Highlight tags",
            FileWorkflow::Gallery(viewer) => viewer.heading(),
            FileWorkflow::Research(_) => "Research log",
            FileWorkflow::HistoricalSearch(_) => "Search historical records",
            FileWorkflow::RecordReview(_) => "Record review",
            FileWorkflow::Recovery(_) => "Recovery history",
            FileWorkflow::Draft(draft) => {
                if draft
                    .incoming
                    .as_ref()
                    .is_some_and(|incoming| incoming.recovery)
                {
                    "Save recovery copy"
                } else if draft.combine.is_some() {
                    "Add to current tree"
                } else if draft.incoming.is_some() {
                    "Review tree import"
                } else {
                    "New tree"
                }
            }
        };
        let content = match workflow {
            FileWorkflow::Settings { error } => self
                .settings_content(error.as_deref(), cx)
                .into_any_element(),
            FileWorkflow::AutomaticBackup(draft) => {
                self.automatic_backup_content(draft, cx).into_any_element()
            }
            FileWorkflow::Shortcuts => self.shortcut_guide(cx).into_any_element(),
            FileWorkflow::Busy(_) => div().into_any_element(),
            FileWorkflow::Transfer { job, .. } => {
                let (stage, progress, cancellable) = match job.status() {
                    Status::Working(stage, None) => (stage.to_owned(), None, true),
                    Status::Working(stage, Some((done, total))) => (
                        format!("{stage} {done} of {total}"),
                        Some(done as f32 / total.max(1) as f32),
                        true,
                    ),
                    Status::Committing => ("Finishing the save…".to_owned(), None, false),
                    Status::Cancelled => ("Cancelling…".to_owned(), None, false),
                };
                let track = div()
                    .relative()
                    .h(px(4.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(rgb(LINE));
                let fill = div().h_full().bg(rgb(ACCENT));
                let track = match progress {
                    Some(progress) => track.child(fill.w(relative(progress))),
                    None => track.child(
                        fill.absolute().w(relative(0.25)).with_animation(
                            "tree-transfer-progress",
                            Animation::new(Duration::from_millis(1200))
                                .repeat()
                                .with_max_fps(12.),
                            |fill, progress| fill.left(relative(0.75 * progress)),
                        ),
                    ),
                };
                v_flex()
                    .p_5()
                    .gap_4()
                    .child(label(stage, 14., SECONDARY))
                    .child(track)
                    .when(cancellable, |body| {
                        body.child(h_flex().justify_end().child(
                            button("cancel-tree-transfer", "Cancel", None, false).on_click(
                                cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                            ),
                        ))
                    })
                    .into_any_element()
            }
            FileWorkflow::Share(review) => self.share_review(review, cx).into_any_element(),
            FileWorkflow::BranchExport(view) => {
                self.branch_export_content(view, cx).into_any_element()
            }
            FileWorkflow::FamilyReview(view) => {
                self.family_review_content(view, cx).into_any_element()
            }
            FileWorkflow::SavedViews(draft) => {
                self.saved_views_content(draft, cx).into_any_element()
            }
            FileWorkflow::Report(draft) => div()
                .id("report-options-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .child(self.report_draft(draft, cx))
                .into_any_element(),
            FileWorkflow::Kinship(draft) => div()
                .id("kinship-options-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .child(self.kinship_draft(draft, cx))
                .into_any_element(),
            FileWorkflow::SourceLibrary(library) => {
                self.source_library(library, cx).into_any_element()
            }
            FileWorkflow::EventEvidence(view) => self.event_evidence(view, cx).into_any_element(),
            FileWorkflow::Census(view) => self.census_view(view, cx).into_any_element(),
            FileWorkflow::BackupPassword(draft) => {
                self.backup_password_view(draft, cx).into_any_element()
            }
            FileWorkflow::Places(view) => self.places_content(view, cx).into_any_element(),
            FileWorkflow::Tags(view) => self.tag_library_content(view, cx).into_any_element(),
            FileWorkflow::TagHighlight(draft) => {
                self.tag_highlight_content(draft, cx).into_any_element()
            }
            FileWorkflow::Gallery(viewer) => self.gallery_view(viewer, cx).into_any_element(),
            FileWorkflow::Research(queue) => self.research_content(queue, cx).into_any_element(),
            FileWorkflow::ResearchReport(preview) => {
                self.research_report_content(preview, cx).into_any_element()
            }
            FileWorkflow::HistoricalSearch(search) => self
                .historical_search_content(search, cx)
                .into_any_element(),
            FileWorkflow::RecordReview(review) => {
                self.record_review_content(review, cx).into_any_element()
            }
            FileWorkflow::Recovery(draft) => div()
                .id("recovery-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .child(self.recovery_content(draft, cx))
                .into_any_element(),
            FileWorkflow::ReportSaved(path) => {
                let uri = url::Url::from_file_path(path).ok();
                v_flex()
                    .p_5()
                    .gap_3()
                    .child(label(path.display().to_string(), 13., SECONDARY))
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(button("close-report-saved", "Done", None, false).on_click(
                                cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                            ))
                            .when_some(uri, |row, uri| {
                                row.child(
                                    button(
                                        "open-saved-report",
                                        "Open report",
                                        Some(Icon::Arrow),
                                        true,
                                    )
                                    .on_click(move |_, _, cx| cx.open_url(uri.as_str())),
                                )
                            }),
                    )
                    .into_any_element()
            }
            FileWorkflow::Message { detail, heading } => v_flex()
                .p_5()
                .gap_4()
                .child(label(detail.clone(), 13., SECONDARY))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .when(
                            *heading == "Profiles merged"
                                && matches!(
                                    self.edit_history
                                        .next_edit(crate::edit_history::Direction::Undo),
                                    Some(crate::edit_history::Edit::Merge { .. })
                                ),
                            |row| {
                                row.child(
                                    button(
                                        "undo-merge-message",
                                        "Undo merge",
                                        Some(Icon::Back),
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        |app, _, window, cx| app.undo_merge_message(window, cx),
                                    )),
                                )
                            },
                        )
                        .child(button("close-file-message", "Done", None, true).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        )),
                )
                .into_any_element(),
            FileWorkflow::Draft(draft) => self.file_draft(draft, cx).into_any_element(),
        };
        let width = if matches!(
            workflow,
            FileWorkflow::SourceLibrary(_)
                | FileWorkflow::Places(_)
                | FileWorkflow::Tags(_)
                | FileWorkflow::Census(_)
        ) || matches!(workflow, FileWorkflow::Draft(draft) if draft.combine.is_some())
        {
            856.
        } else if matches!(
            workflow,
            FileWorkflow::Kinship(_)
                | FileWorkflow::BranchExport(_)
                | FileWorkflow::FamilyReview(_)
                | FileWorkflow::Research(_)
                | FileWorkflow::ResearchReport(_)
                | FileWorkflow::HistoricalSearch(_)
                | FileWorkflow::RecordReview(_)
                | FileWorkflow::Recovery(_)
                | FileWorkflow::EventEvidence(_)
        ) {
            744.
        } else {
            512.
        };
        let close = match workflow {
            FileWorkflow::FamilyReview(view) if view.busy() => None,
            FileWorkflow::Busy(_) | FileWorkflow::Transfer { .. } => None,
            FileWorkflow::Gallery(_) => Some(("close-gallery", "Close gallery viewer")),
            FileWorkflow::EventEvidence(_) => {
                Some(("close-event-evidence", "Close event citations"))
            }
            _ => Some(("close-file-dialog", "Close dialog")),
        };
        dialog_overlay("file-overlay", cx).child(
            dialog_surface("file-dialog", heading, width)
                .when(
                    matches!(workflow, FileWorkflow::ResearchReport(_)),
                    |dialog| dialog.h_full().max_h(px(850.)),
                )
                .when(matches!(workflow, FileWorkflow::Gallery(_)), |dialog| {
                    dialog
                        .max_w(px(1160.))
                        .h_full()
                        .max_h(px(850.))
                        .on_key_down(cx.listener(|app, event: &KeyDownEvent, window, cx| {
                            app.gallery_key(event, window, cx);
                        }))
                })
                .child(dialog_header(heading).when_some(close, |row, (id, name)| {
                    row.child(icon_button(id, Icon::Close, name).on_click(cx.listener(
                        |app, _, window, cx| {
                            if !app.cancel_gallery_draft(window, cx) {
                                app.dismiss_file(window, cx);
                            }
                        },
                    )))
                }))
                .child(content)
                .focus_trap("file-focus", &self.file_focus),
        )
    }

    fn shortcut_guide(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let find = if cfg!(target_os = "macos") {
            "⌘ F"
        } else {
            "Ctrl + F"
        };
        let add = if cfg!(target_os = "macos") {
            "⌘ N"
        } else {
            "Ctrl + N"
        };
        let groups: &[(&str, &[(&str, &str)])] = &[
            (
                "Navigation",
                &[
                    ("Back", "Alt + ← / Mouse 4"),
                    ("Forward", "Alt + → / Mouse 5"),
                    ("Move focus", "Tab / Shift + Tab"),
                    ("Focus the tree or profile", "F6"),
                    ("Activate focused control", "Enter / Space"),
                    ("Close dialog or menu", "Esc"),
                ],
            ),
            (
                "Family tree",
                &[
                    ("Find a person", find),
                    ("Add a person", add),
                    ("Pan the tree", "Arrow keys"),
                    ("Move between people", "Shift + arrow keys"),
                    ("Person actions", "Shift + F10"),
                    ("Zoom out or in", "− / ="),
                    ("Fit the tree", "Home"),
                ],
            ),
            (
                "Profile",
                &[
                    ("Switch tabs when a tab is focused", "← / →"),
                    ("First or last tab", "Home / End"),
                ],
            ),
        ];
        v_flex()
            .min_h_0()
            .child(dialog_scroll(
                "shortcut-guide",
                v_flex()
                    .gap_4()
                    .p_5()
                    .children(groups.iter().map(|&(heading, shortcuts)| {
                        v_flex().gap_2().child(serif_title(heading, 17.)).children(
                            shortcuts.iter().map(|&(action, keys)| {
                                h_flex()
                                    .justify_between()
                                    .gap_3()
                                    .child(label(action, 13., TEXT).flex_1().min_w_0())
                                    .child(label(keys, 12., SECONDARY).text_right())
                            }),
                        )
                    })),
            ))
            .child(
                dialog_footer().justify_end().child(
                    button("close-shortcut-guide", "Done", None, true)
                        .on_click(cx.listener(|app, _, window, cx| app.dismiss_file(window, cx))),
                ),
            )
    }

    fn share_review(&self, review: &ShareReview, cx: &mut Context<Self>) -> Div {
        let eligible: Vec<_> = review
            .eligible
            .iter()
            .filter(|person| {
                review
                    .included
                    .as_ref()
                    .is_none_or(|included| included.contains(&person.id))
            })
            .collect();
        let name_count = match review.mode {
            ShareMode::HistoricalNames => eligible
                .iter()
                .filter(|person| !review.hidden.contains(&person.id))
                .count(),
            ShareMode::HideAll => 0,
        };
        let total = review.included.as_ref().map_or(review.total, HashSet::len);
        let private_count = total - name_count;
        let query = review.query.read(cx).value().trim().to_lowercase();
        let matches: Vec<_> = eligible
            .iter()
            .copied()
            .filter(|person| person.name.to_lowercase().contains(&query))
            .collect();
        v_flex()
            .p_5().gap_3()
            .child(label("Keeps parent and partner links. Leaves out photos, sources, notes, and event details.", 13., SECONDARY))
            .when_some(review.focus_person, |body, person| {
                body.child(v_flex().gap_1()
                    .child(eyebrow("People to include"))
                    .child(h_flex().gap_2().children([
                        (ShareBranch::WholeTree, "Whole tree"),
                        (ShareBranch::Ancestors(person), "Ancestors"),
                        (ShareBranch::Descendants(person), "Descendants"),
                    ].into_iter().enumerate().map(|(index, (branch, text))| {
                        button(("share-branch", index), text, None, review.branch == branch)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let included = branch.people(app.family());
                                if let Some(FileWorkflow::Share(review)) = &mut app.file_workflow {
                                    review.branch = branch;
                                    review.included = included;
                                    cx.notify();
                                }
                            }))
                    }))))
            })
            .child(h_flex().gap_2().children([
                (ShareMode::HistoricalNames, "Historical names"),
                (ShareMode::HideAll, "Hide every name"),
            ].into_iter().map(|(mode, text)| {
                button(("share-mode", mode as usize), text, None, review.mode == mode)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(FileWorkflow::Share(review)) = &mut app.file_workflow {
                            review.mode = mode;
                            cx.notify();
                        }
                    }))
            })))
            .child(label(format!("{name_count} names and vital years visible · {private_count} private profiles"), 13., TEXT))
            .when(review.mode == ShareMode::HistoricalNames, |body| {
                body.child(label("Shows names with a recorded past death or a birth over 120 years ago.", 12., MUTED))
                    .when(!eligible.is_empty(), |body| {
                        body.child(field(&review.query, Some(Icon::Search)))
                        .child(div().id("private-share-names").max_h(px(190.)).overflow_y_scroll()
                            .child(v_flex().gap_1()
                                .when(matches.is_empty(), |list| list.child(label("No matching names.", 12., MUTED)))
                                .children(matches.iter().take(40).map(|person| {
                                    let id = person.id;
                                    let name = &person.name;
                                    let hidden = review.hidden.contains(&id);
                                    h_flex().justify_between().gap_2().p_1().rounded(px(6.)).bg(rgb(BASE))
                                        .child(label(name.clone(), 13., if hidden { MUTED } else { TEXT }).min_w_0().flex_1().truncate())
                                        .child(label(person.years.clone(), 12., MUTED).flex_shrink_0())
                                        .child(button(("include-share-person", id), if hidden { "Include" } else { "Hide" }, None, false)
                                            .h(px(28.)).aria_label(format!("{} {name}, {}", if hidden { "Include" } else { "Hide" }, person.years))
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                if let Some(FileWorkflow::Share(review)) = &mut app.file_workflow {
                                                    if !review.hidden.remove(&id) { review.hidden.insert(id); }
                                                    cx.notify();
                                                }
                                            })))
                                }))
                                .when(matches.len() > 40, |list| list.child(label("Search to review more names.", 12., MUTED)))))
                    })
            })
            .child(rule())
            .child(h_flex().gap_2().justify_end()
                .child(button("cancel-private-share", "Cancel", None, false)
                    .on_click(cx.listener(|app, _, window, cx| app.dismiss_file(window, cx))))
                .child(button("export-private-share", "Save private GEDCOM…", None, true)
                    .on_click(cx.listener(|app, _, window, cx| app.commit_private_share(window, cx)))))
    }
    fn incoming_transfer_review(&self, incoming: &Incoming) -> Div {
        use crate::life::EventKind;

        let family = &incoming.family;
        let mut parents = 0;
        let mut facts = BTreeMap::<_, usize>::new();
        let mut names = 0;
        let mut portraits = 0;
        let mut gallery = 0;
        for person in &family.people {
            parents += person.parents.len();
            let primary = EventKind::PRIMARY
                .into_iter()
                .filter(|kind| person.has_primary_event(*kind));
            let additional = person
                .profile
                .events
                .iter()
                .filter(|event| !event.primary)
                .map(|event| event.kind);
            for kind in primary.chain(additional) {
                *facts.entry(kind.label()).or_default() += 1;
            }
            names += usize::from(!person.details.birth_name.is_empty())
                + person.profile.alternate_names.len();
            portraits += usize::from(person.portrait.is_some());
            gallery += person.profile.photos.len();
        }
        let source_media = family
            .sources
            .iter()
            .map(|source| source.documents.len())
            .sum();
        let stats = [
            ("People", family.people.len()),
            ("Other names", names),
            ("Parent links", parents),
            ("Partnerships", family.partnerships.len()),
            ("Profile facts", facts.values().sum()),
            ("Family events", family.relationship_events.len()),
            ("Sources", family.sources.len()),
            ("Citations", family.all_citations().count()),
            ("Portraits", portraits),
            ("Gallery photos", gallery),
            ("Source files", source_media),
        ];
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(title(incoming.file.clone(), 15.))
                    .child(label(
                        if incoming.review.exporter.is_empty() {
                            incoming.format.clone()
                        } else {
                            format!("{} · {}", incoming.format, incoming.review.exporter)
                        },
                        12.,
                        MUTED,
                    )),
            )
            .child(
                v_flex()
                    .gap_2()
                    .p_3()
                    .rounded(px(7.))
                    .bg(rgb(BASE))
                    .child(title("Ready to transfer", 13.))
                    .children(stats.chunks(4).map(|row| {
                        h_flex().gap_2().children(row.iter().map(|(name, count)| {
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(title(count.to_string(), 16.))
                                .child(label(*name, 11., MUTED))
                        }))
                    }))
                    .when(!facts.is_empty(), |stats| {
                        let breakdown = facts.iter()
                            .map(|(kind, count)| format!("{kind} ({count})"))
                            .collect::<Vec<_>>().join(" · ");
                        stats.child(label(breakdown, 12., SECONDARY))
                    }),
            )
            .children(
                [
                    (
                        "Disproven parent links skipped",
                        &incoming.parent_review.disproven,
                    ),
                    (
                        "Adoption records with unresolved parent links",
                        &incoming.parent_review.unresolved_adoption,
                    ),
                ]
                .into_iter()
                .enumerate()
                .filter(|(_, (_, people))| !people.is_empty())
                .map(|(index, (heading, people))| {
                    let mut names = people
                        .iter()
                        .take(6)
                        .filter_map(|&id| family.get(id).map(|person| person.name.as_str()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    if people.len() > 6 {
                        names.push_str(&format!(" and {} more", people.len() - 6));
                    }
                    let notice = v_flex()
                        .id(("parent-import-notice", index))
                        .gap_1()
                        .p_3()
                        .rounded(px(7.))
                        .bg(rgb(TINT))
                        .child(title(heading, 13.))
                        .child(label(names, 12., SECONDARY));
                    #[cfg(all(test, target_os = "windows"))]
                    let notice = notice.child(crate::windows_ui_tests::target(format!(
                        "parent-import-notice-{index}"
                    )));
                    notice
                }),
            )
            .when(!incoming.review.missing_people.is_empty(), |body| {
                body.child(
                    v_flex()
                        .gap_2()
                        .p_3()
                        .rounded(px(7.))
                        .bg(rgb(TINT))
                        .child(title(format!("Family links to missing people ({})", incoming.review.missing_people.len()), 13.))
                        .child(label("These links were skipped. Check the family record and export the missing people if available.", 12., SECONDARY))
                        .child(div()
                            .id("missing-import-people")
                            .max_h(px(120.))
                            .overflow_y_scroll()
                            .child(v_flex().gap_1().children(incoming.review.missing_people.iter().map(|reference| {
                                label(reference.clone(), 12., TEXT)
                            })))),
                )
            })
            .when(!incoming.review.media.is_empty(), |body| {
                body.child(
                    v_flex()
                        .gap_2()
                        .p_3()
                        .rounded(px(7.))
                        .bg(rgb(TINT))
                        .child(title("Media files needing attention", 13.))
                        .children(incoming.review.media.iter().map(
                            |((reference, reason), count)| {
                                let reference = if reference.is_empty() {
                                    "Unnamed media"
                                } else {
                                    reference
                                };
                                v_flex()
                                    .gap_1()
                                    .child(label(format!("{reference} · {count}"), 12., TEXT))
                                    .child(label(reason.clone(), 12., SECONDARY))
                            },
                        )),
                )
            })
            .when(!incoming.review.fields.is_empty(), |body| {
                body.child(
                    v_flex()
                        .gap_2()
                        .p_3()
                        .rounded(px(7.))
                        .bg(rgb(TINT))
                        .child(title("Fields that will not transfer", 13.))
                        .child(label(
                            "Each path shows where to find the field in your GEDCOM.",
                            12.,
                            SECONDARY,
                        ))
                        .children(
                            incoming.review.fields.iter().map(|(field, count)| {
                                label(format!("{field} · {count}"), 12., TEXT)
                            }),
                        ),
                )
            })
    }

    fn file_draft(&self, draft: &TreeDraft, cx: &mut Context<Self>) -> Div {
        if let (Some(incoming), Some(combine)) = (&draft.incoming, &draft.combine) {
            return self.combine_import_content(incoming, combine, draft.error.as_deref(), cx);
        }
        let can_combine = self.can_combine_import()
            && draft
                .incoming
                .as_ref()
                .is_some_and(|tree| !tree.recovery && !tree.family.people.is_empty());
        let review = v_flex()
            .p_5()
            .gap_4()
            .when_some(draft.incoming.as_ref(), |review, incoming| {
                review.child(self.incoming_transfer_review(incoming))
            })
            .when(self.library.is_some(), |review| {
                review.child(field_label(
                    if can_combine {
                        "Name for a new tree"
                    } else {
                        "Tree name"
                    },
                    field(&draft.name, None),
                ))
            })
            .when_some(draft.error.as_ref(), |review, error| {
                review.child(label(error.clone(), 13., 0xFDA98E))
            });
        v_flex()
            .min_h_0()
            .child(
                div()
                    .id("file-review-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(review),
            )
            .child(
                dialog_footer()
                    .justify_end()
                    .child(
                        button("cancel-tree-draft", "Cancel", None, false).on_click(
                            cx.listener(|app, _, window, cx| app.dismiss_file(window, cx)),
                        ),
                    )
                    .when(can_combine, |actions| {
                        actions.child(
                            button(
                                "review-combine-import",
                                "Add to current tree",
                                Some(Icon::Plus),
                                false,
                            )
                            .on_click(cx.listener(
                                |app, _, window, cx| app.begin_combine_import(window, cx),
                            )),
                        )
                    })
                    .when(self.library.is_some(), |actions| {
                        actions.child(
                            button(
                                "save-tree-draft",
                                if draft
                                    .incoming
                                    .as_ref()
                                    .is_some_and(|incoming| incoming.recovery)
                                {
                                    "Save as new tree"
                                } else if draft.incoming.is_some() {
                                    "Import as new tree"
                                } else {
                                    "Create tree"
                                },
                                None,
                                true,
                            )
                            .on_click(
                                cx.listener(|app, _, window, cx| app.commit_tree(window, cx)),
                            ),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Family, Incoming, gedcom, gedzip, storage};
    use crate::{
        library::Library,
        model::{Citation, CitationTarget, Person, SourceRecord},
    };

    #[test]
    fn family_records_round_trip_shared_events_and_evidence() {
        use crate::life::{EventKey, EventKind, LifeEvent};

        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("Family dates.ged");
        std::fs::write(&original, concat!(
            "0 HEAD\n1 GEDC\n2 VERS 7.0\n",
            "0 @I1@ INDI\n1 NAME Casey /Example/\n1 FAMS @F1@\n",
            "0 @I2@ INDI\n1 NAME Rowan /Example/\n1 FAMS @F1@\n",
            "0 @I3@ INDI\n1 NAME Sam /Example/\n1 FAMS @F2@\n",
            "0 @F1@ FAM\n1 HUSB @I1@\n1 WIFE @I2@\n",
            "1 MARR\n2 TYPE Civil\n2 DATE 8 JUN 1908\n2 PLAC Example City\n2 SOUR @S1@\n3 PAGE Folio 3\n",
            "1 DIV\n2 DATE 1919\n",
            "0 @F2@ FAM\n1 HUSB @I3@\n1 MARR Y\n",
            "0 @S1@ SOUR\n1 TITL Marriage register\n0 TRLR\n",
        )).unwrap();
        let imported = gedcom::read(&original).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let family = imported.family;
        assert_eq!(family.partnerships, [[1, 2]]);
        assert_eq!(family.relationship_events.len(), 3);
        let a = family.get(1).unwrap();
        let b = family.get(2).unwrap();
        assert_eq!(family.profile_timeline(a), family.profile_timeline(b));
        let (_, wedding) = &family.profile_timeline(a)[0];
        assert_eq!(wedding.kind, EventKind::Marriage);
        assert_eq!(wedding.title, "Civil");
        assert_eq!(wedding.citations[0].locator, "Folio 3");
        assert_eq!(family.profile_timeline(family.get(3).unwrap()).len(), 1);
        assert!(family.relationship_partner(3, 2).is_none());
        let updated = family
            .with_relationship_event(
                3,
                Some(EventKey::Relationship(2)),
                Some(2),
                Some(LifeEvent {
                    kind: EventKind::Marriage,
                    date: "1925".into(),
                    ..Default::default()
                }),
            )
            .unwrap();
        assert_eq!(updated.relationship_partner(3, 2).unwrap().id, 2);
        assert!(updated.partnerships.contains(&[2, 3]));
        assert_eq!(updated.relationship_events.len(), 3);
        assert_eq!(updated.profile_timeline(updated.get(2).unwrap()).len(), 3);

        let backup = directory.path().join("Family dates.json");
        storage::save_json(&family, &backup, false).unwrap();
        assert_eq!(Family::load(&backup).unwrap(), family);
        let archive = directory.path().join("Family dates.gdz");
        gedzip::write(&family, &archive).unwrap();
        let exchanged = gedzip::read(&archive).unwrap();
        assert!(exchanged.warnings.is_empty(), "{:?}", exchanged.warnings);
        assert_eq!(exchanged.family, family);
        let text = directory.path().join("Family dates export.ged");
        gedcom::write(&family, &text).unwrap();
        let exported = std::fs::read_to_string(&text).unwrap();
        assert!(
            exported.contains(
                "1 MARR\n2 TYPE Civil\n2 DATE 8 JUN 1908\n2 PLAC Example City\n2 SOUR @S1@"
            )
        );
        assert!(exported.contains("1 MARR Y"));
        assert!(!exported.contains("2 TYPE Marriage"));
        assert_eq!(gedcom::read(&text).unwrap().family, family);
    }
    #[test]
    fn new_profile_data_round_trips_through_backup_gedcom_and_gedzip() {
        use crate::life::{EventKey, EventKind, GalleryPhoto, LifeEvent, PhotoDetails, WebLink};
        use crate::photo::Portrait;

        let mut person = Person {
            id: 1,
            name: "Fictional Example".into(),
            ..Person::default()
        };
        person
            .set_event(
                EventKey::Primary(EventKind::Birth),
                Some(LifeEvent {
                    date: "1911-04-04".into(),
                    place: "Exampleville".into(),
                    note: "The register gives this date.".into(),
                    ..LifeEvent::default()
                }),
            )
            .unwrap();
        for (kind, title, date) in [
            (EventKind::Occupation, "Printer", "ABT 1930"),
            (EventKind::Census, "", "1931"),
            (EventKind::Census, "", "1941"),
            (EventKind::Custom, "Marriage", "1934"),
            (EventKind::Marriage, "", "1937"),
        ] {
            let index = person.profile.events.len();
            person
                .set_event(
                    EventKey::Additional(index),
                    Some(LifeEvent {
                        kind,
                        title: title.into(),
                        date: date.into(),
                        ..LifeEvent::default()
                    }),
                )
                .unwrap();
        }
        person.profile.tags.push("Research lead".into());
        person
            .save_research_task(crate::research::ResearchTask {
                question: "Check the baptism registers".into(),
                notes: "No entry in the north parish book.".into(),
                status: crate::research::ResearchStatus::NoResult,
                ..Default::default()
            })
            .unwrap();
        person.profile.links.push(WebLink {
            title: "Birth record".into(),
            url: "https://example.org/records/1".into(),
        });
        let directory = tempfile::tempdir().unwrap();
        let image = directory.path().join("photo.png");
        image::DynamicImage::new_rgb8(2600, 1300)
            .save(&image)
            .unwrap();
        person.profile.photos.push(GalleryPhoto {
            scan_id: String::new(),
            title: "Register photo".into(),
            image: Portrait::from_gallery_file(&image).unwrap(),
            details: PhotoDetails {
                date: "circa 1914".into(),
                place: "Bristol".into(),
                caption: "Left-hand page.\nEntry 15 is in the second row.".into(),
                ..PhotoDetails::default()
            },
        });
        let family = Family {
            people: vec![person.clone()],
            ..Family::default()
        };
        let census_keys: Vec<_> = person
            .timeline()
            .into_iter()
            .filter(|(_, event)| event.kind == EventKind::Census)
            .map(|(key, _)| key)
            .collect();
        let family = family
            .with_citation(
                CitationTarget::event(1, census_keys[0]),
                None,
                Citation {
                    locator: "Schedule 4".into(),
                    transcription: "F. Example, printer".into(),
                    note: "Address matches the trade directory.".into(),
                    quality: Some(3),
                    ..Default::default()
                },
                Some(SourceRecord {
                    title: "Census indexes".into(),
                    ..Default::default()
                }),
            )
            .unwrap()
            .with_citation(
                CitationTarget::event(1, census_keys[1]),
                None,
                Citation {
                    source: 1,
                    locator: "Schedule 12".into(),
                    quality: Some(2),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        person = family.people[0].clone();
        let backup = directory.path().join("tree.json");
        storage::save_json(&family, &backup, false).unwrap();
        assert_eq!(Incoming::read(&backup).unwrap().family, family);

        let archive = directory.path().join("tree.gdz");
        gedzip::write(&family, &archive).unwrap();
        let imported = gedzip::read(&archive).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let mut from_archive = imported.family.people[0].clone();
        assert!(from_archive.profile.research.is_empty());
        assert!(from_archive.portrait.is_none());
        assert_eq!(from_archive.profile.photos[0].title, "Register photo");
        assert_eq!(
            from_archive.profile.photos[0].details,
            person.profile.photos[0].details
        );
        assert_eq!(
            from_archive.profile.photos[0].image.dimensions(),
            (2400, 1200)
        );
        from_archive.profile.photos.clear();

        let text = directory.path().join("tree.ged");
        gedcom::write(&family, &text).unwrap();
        let from_text = gedcom::read(&text).unwrap().family.people.remove(0);
        assert_eq!(from_text, from_archive);
        person.profile.photos.clear();
        person.profile.research.clear();
        assert_eq!(from_archive, person);
        assert_eq!(imported.family.sources, family.sources);
    }
    #[test]
    fn imports_official_fixture_when_supplied_and_exchanges_saved_tree() {
        let directory = tempfile::tempdir().unwrap();
        let personal = directory.path().join("personal.json");
        let primary = Family {
            people: vec![Person {
                id: 1,
                name: "Primary tree".into(),
                ..Person::default()
            }],
            ..Family::default()
        };
        storage::save_json(&primary, &personal, true).unwrap();

        let fixture = if let Some(path) = std::env::var_os("GEYN_VERIFY_GEDCOM") {
            std::path::PathBuf::from(path)
        } else {
            let path = directory.path().join("External tree.ged");
            std::fs::write(
                &path,
                "0 HEAD\n1 GEDC\n2 VERS 7.0\n0 @I1@ INDI\n1 NAME One /Example/\n0 TRLR\n",
            )
            .unwrap();
            path
        };

        let preview = Incoming::read(&fixture).unwrap();
        assert!(!preview.family.people.is_empty());
        let mut library = Library::open(&personal).unwrap();
        let id = library.add(preview.name, &preview.family).unwrap();
        assert_eq!(library.load(id).unwrap(), preview.family);
        assert_eq!(Family::load(&personal).unwrap(), primary);

        let backup = directory.path().join("Backup.json");
        storage::save_json(&preview.family, &backup, false).unwrap();
        assert_eq!(Incoming::read(&backup).unwrap().family, preview.family);
        let package = directory.path().join("Export.gdz");
        gedzip::write(&preview.family, &package).unwrap();
        assert_eq!(
            Incoming::read(&package).unwrap().family.people.len(),
            preview.family.people.len()
        );
        let gedcom = directory.path().join("Export.ged");
        gedcom::write(&preview.family, &gedcom).unwrap();
        assert_eq!(
            gedcom::read(&gedcom).unwrap().family.people.len(),
            preview.family.people.len()
        );
    }
}
