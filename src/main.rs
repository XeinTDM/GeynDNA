#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![cfg_attr(test, recursion_limit = "256")]

mod automatic_backup;
mod automatic_backup_view;
mod branch_export;
mod branch_export_view;
mod census;
mod census_view;
mod citations;
#[cfg(all(windows, feature = "desktop-comparison"))]
mod desktop_comparison;
mod edit_history;
mod encryption;
mod family_groups;
mod family_review;
mod family_review_view;
mod files;
mod gallery;
mod gedcom;
mod gedzip;
mod graph;
mod groups_view;
mod historical_records;
mod historical_records_view;
mod history;
mod history_view;
mod kinship;
mod kinship_view;
#[cfg(test)]
mod large_tree_benchmark;
mod library;
mod life;
mod lineage;
mod marriage_record;
mod marriage_record_view;
mod merge;
mod merge_edit;
mod model;
mod names;
mod navigator;
mod pedigree;
mod pedigree_view;
mod person_removal;
mod person_removal_view;
mod person_search;
mod photo;
mod places;
mod places_view;
mod portable_backup;
mod profile;
mod profile_edit;
mod relationship_edit;
mod relationship_trace;
mod relationships;
mod report_view;
mod reports;
mod research;
mod research_evidence;
mod research_report;
mod research_report_view;
mod research_view;
mod review;
mod review_view;
mod saved_views;
mod saved_views_view;
mod settings;
mod settings_view;
mod share;
mod source_library;
mod sources;
mod storage;
mod tag_highlight_view;
mod tags;
mod tags_view;
mod transfer;
mod tree_import;
mod ui;
mod views;
#[cfg(all(test, target_os = "windows"))]
mod windows_ui_tests;

use std::{cell::OnceCell, path::PathBuf};

use chrono::Datelike;
use gpui::{prelude::*, *};
use gpui_base::input::{InputAccessibility, InputEvent, InputState};
use gpui_base::{ColorTokens, Root, Theme, ThemeAppearance};

use citations::CitationEditor;
use files::FileWorkflow;
use library::Library;
use lineage::BranchLayout;
use merge_edit::MergeDialog;
use model::{Family, Gender, Person, PersonId, Relative, RelativeKind};
use photo::Portrait;
use profile::ProfileTab;
use profile_edit::ProfileEditor;
use relationship_edit::RelationshipEditor;
use review_view::TreeReview;
use ui::*;

actions!(
    geyn,
    [
        FindPerson,
        AddPerson,
        DismissOverlay,
        GoBack,
        GoForward,
        ShowShortcuts,
        FocusMainView,
        UndoTree,
        RedoTree
    ]
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Workspace {
    Sample,
    Personal,
    Named(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Search,
    Trees,
    Groups,
    Summary(PersonId),
    CardMenu(PersonId, Point<Pixels>),
    AddRelative(PersonId, Point<Pixels>),
}

struct Editor {
    relative: Option<Relative>,
    id: PersonId,
    name: Entity<InputState>,
    gender: Gender,
    born: Entity<InputState>,
    died: Entity<InputState>,
    deceased: bool,
    place: Entity<InputState>,
    death_place: Entity<InputState>,
    portrait: Option<Portrait>,
    loading_photo: bool,
    parent_query: Entity<InputState>,
    parents: [Option<PersonId>; 2],
    picking: Option<usize>,
    error: Option<String>,
    removal: Option<person_removal_view::RemovalDraft>,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
}

impl Editor {
    fn historical_birth(&self, cx: &App) -> bool {
        life::historical_birth(&self.born.read(cx).value(), chrono::Utc::now().year())
    }

    fn fixed_parent(&self, slot: usize) -> bool {
        slot == 0
            && self
                .relative
                .is_some_and(|link| link.kind == RelativeKind::Child)
    }
}

struct Geyn {
    workspace: Workspace,
    show_welcome: bool,
    sample: OnceCell<Family>,
    sample_error: Option<String>,
    personal: Family,
    named_family: Family,
    save_revision: storage::SaveRevision,
    generation_indices: Vec<Vec<usize>>,
    family_groups: family_groups::Groups,
    group_anchor: Option<PersonId>,
    group_picker: Option<groups_view::GroupPicker>,
    relationship_trace: Option<relationship_trace::RelationshipTrace>,
    sample_views: saved_views::SavedCatalog,
    sample_last_canvas: Option<saved_views::LastCanvas>,
    branch: Option<BranchLayout>,
    pedigree: Option<pedigree_view::PedigreeView>,
    viewport: graph::Viewport,
    canvas_cache: Option<views::CanvasCache>,
    library: Option<Library>,
    library_error: Option<String>,
    named_error: Option<String>,
    file_workflow: Option<FileWorkflow>,
    file_focus: FocusHandle,
    data_file: Option<PathBuf>,
    settings: settings::Settings,
    automatic_backup: Result<Option<automatic_backup::BackupStatus>, String>,
    backup_schedule_revision: u64,
    _backup_timer: Option<gpui::Task<()>>,
    load_error: Option<String>,
    history_notice: Option<String>,
    panel: Option<Panel>,
    profile_history: Vec<ProfileVisit>,
    profile_forward: Vec<ForwardProfile>,
    profile_heading_focus: FocusHandle,
    profile_tab_focus: [FocusHandle; 4],
    profile_add_relative_focus: FocusHandle,
    profile_tab: ProfileTab,
    profile_filter: life::TimelineFilter,
    timeline_family: bool,
    profile_editor: Option<ProfileEditor>,
    gallery_pending: bool,
    source_document_pending: Option<(Workspace, u64)>,
    gallery_error: Option<String>,
    search: person_search::PersonSearch,
    located_person: Option<PersonId>,
    editor: Option<Editor>,
    citation_editor: Option<CitationEditor>,
    relationship_editor: Option<RelationshipEditor>,
    merge_dialog: Option<MergeDialog>,
    edit_history: edit_history::EditHistory,
    family_revision: u64,
    tree_review: Option<TreeReview>,
    panel_focus: FocusHandle,
    focus: FocusHandle,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
}

struct ProfileVisit {
    person: PersonId,
    previous_tab: ProfileTab,
    previous_filter: life::TimelineFilter,
    scroll: [ScrollHandle; 4],
    record_jump: Option<profile::RecordJump>,
}

struct ForwardProfile {
    visit: ProfileVisit,
    tab: ProfileTab,
    filter: life::TimelineFilter,
}

impl Geyn {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let data_file = std::env::var_os("GEYN_DATA_FILE")
            .map(PathBuf::from)
            .or_else(|| {
                dirs::data_local_dir().map(|directory| directory.join("Geyn").join("tree.json"))
            });
        Self::with_data_file(data_file, window, cx)
    }

    fn with_data_file(
        data_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = data_file
            .as_deref()
            .and_then(|path| settings::Settings::load(path).ok())
            .unwrap_or_default();
        settings.apply(window, cx);
        let saved = data_file.as_ref().is_some_and(|path| path.exists());
        let (personal, load_error) = match &data_file {
            Some(path) => match storage::protect_tree(path).and_then(|()| Family::load(path)) {
                Ok(family) => (family, None),
                Err(error) => (
                    Family::default(),
                    Some(format!("Could not open {}. {error}", path.display())),
                ),
            },
            None => (
                Family::default(),
                Some("The local data directory is unavailable.".to_owned()),
            ),
        };
        let (library, library_error) = match &data_file {
            Some(path) => match Library::open(path) {
                Ok(library) => (Some(library), None),
                Err(error) => (
                    None,
                    Some(format!("Could not open the tree library. {error}")),
                ),
            },
            None => (
                None,
                Some("The local data directory is unavailable.".to_owned()),
            ),
        };
        let sample_path = data_file
            .as_ref()
            .map(|path| path.with_extension("sample.json"));
        let (sample, sample_error) = match sample_path {
            Some(path) => match storage::protect_tree(&path).and_then(|()| {
                if path.try_exists()? {
                    Family::load(&path).map(Some)
                } else {
                    Ok(None)
                }
            }) {
                Ok(Some(family)) => (OnceCell::from(family), None),
                Ok(None) => (OnceCell::new(), None),
                Err(error) => (
                    OnceCell::from(Family::default()),
                    Some(format!("Could not open the sample tree. {error}")),
                ),
            },
            None => (
                OnceCell::new(),
                Some("The local data directory is unavailable.".to_owned()),
            ),
        };
        let active = library.as_ref().and_then(Library::active);
        let show_welcome = !saved
            && load_error.is_none()
            && sample.get().is_none()
            && active.is_none()
            && library
                .as_ref()
                .is_some_and(|library| library.entries().is_empty());
        let default_workspace = if saved || load_error.is_some() || show_welcome {
            Workspace::Personal
        } else {
            Workspace::Sample
        };
        let workspace = if settings.reopen_tree {
            active.unwrap_or(default_workspace)
        } else {
            default_workspace
        };
        let (named_family, named_error) =
            if let (Workspace::Named(id), Some(library)) = (workspace, &library) {
                match library.load(id) {
                    Ok(family) => (family, None),
                    Err(error) => (
                        Family::default(),
                        Some(format!("Could not open this tree. {error}")),
                    ),
                }
            } else {
                (Family::default(), None)
            };
        let search = person_search::PersonSearch::new(window, cx);
        cx.observe_window_bounds(window, |_, _, cx| cx.notify())
            .detach();
        let focus = cx.focus_handle();
        focus.focus(window, cx);

        let family = match workspace {
            Workspace::Sample => sample.get_or_init(Family::sample),
            Workspace::Personal => &personal,
            Workspace::Named(_) => &named_family,
        };
        let generation_indices = family.generation_indices();
        let family_groups = family_groups::Groups::new(family, &generation_indices);
        let mut app = Self {
            workspace,
            show_welcome,
            sample,
            sample_error,
            personal,
            named_family,
            save_revision: Default::default(),
            generation_indices,
            family_groups,
            group_anchor: None,
            group_picker: None,
            relationship_trace: None,
            sample_views: Default::default(),
            sample_last_canvas: None,
            branch: None,
            pedigree: None,
            viewport: graph::Viewport::default(),
            canvas_cache: None,
            library,
            library_error,
            named_error,
            file_workflow: None,
            file_focus: cx.focus_handle(),
            data_file,
            settings,
            automatic_backup: Ok(None),
            backup_schedule_revision: 0,
            _backup_timer: None,
            load_error,
            history_notice: None,
            panel: None,
            profile_history: Vec::new(),
            profile_forward: Vec::new(),
            profile_heading_focus: cx.focus_handle(),
            profile_tab_focus: std::array::from_fn(|_| cx.focus_handle()),
            profile_add_relative_focus: cx.focus_handle(),
            profile_tab: ProfileTab::default(),
            profile_filter: life::TimelineFilter::default(),
            timeline_family: false,
            profile_editor: None,
            gallery_pending: false,
            source_document_pending: None,
            gallery_error: None,
            search,
            located_person: None,
            editor: None,
            citation_editor: None,
            relationship_editor: None,
            merge_dialog: None,
            edit_history: Default::default(),
            family_revision: 0,
            tree_review: None,
            panel_focus: cx.focus_handle(),
            focus,
            drag: None,
        };
        if settings.restore_view {
            app.resume_canvas(window, cx, true);
        }
        let weak = cx.entity().downgrade();
        app._backup_timer = app.start_backup_timer(window, cx);
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |app, _| {
                if let Some(files::FileWorkflow::Transfer { job, .. }) = &app.file_workflow
                    && !job.cancel()
                    && matches!(job.status(), transfer::Status::Committing)
                {
                    return false;
                }
                app.remember_canvas(window);
                true
            })
            .unwrap_or(true)
        });
        app
    }

    fn family(&self) -> &Family {
        match self.workspace {
            Workspace::Sample => self.sample.get_or_init(Family::sample),
            Workspace::Personal => &self.personal,
            Workspace::Named(_) => &self.named_family,
        }
    }

    fn graph_rows(&self) -> Vec<Vec<&Person>> {
        let people = &self.family().people;
        self.graph_row_indices()
            .iter()
            .map(|row| row.iter().map(|&index| &people[index]).collect())
            .collect()
    }

    fn graph_row_indices(&self) -> &[Vec<usize>] {
        if let Some(trace) = &self.relationship_trace {
            if trace.show_context {
                &self.generation_indices
            } else {
                &trace.rows
            }
        } else if let Some(branch) = &self.branch {
            &branch.rows
        } else if let Some(group) = self
            .group_anchor
            .and_then(|id| self.family_groups.with_person(id))
        {
            &group.rows
        } else {
            &self.generation_indices
        }
    }

    fn family_name(&self) -> &str {
        match self.workspace {
            Workspace::Sample => "Whitaker family",
            Workspace::Personal => "My family",
            Workspace::Named(id) => self
                .library
                .as_ref()
                .and_then(|library| library.get(id))
                .map_or("Tree", |entry| entry.name.as_str()),
        }
    }

    fn current_load_error(&self) -> Option<&str> {
        match self.workspace {
            Workspace::Sample => self.sample_error.as_deref(),
            Workspace::Personal => self.load_error.as_deref(),
            Workspace::Named(_) => self.named_error.as_deref(),
        }
    }

    fn switch_workspace(
        &mut self,
        workspace: Workspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_panel(window, cx);
        if self.workspace == workspace {
            return;
        }
        let loaded = match workspace {
            Workspace::Named(id) => self
                .library
                .as_ref()
                .ok_or("The tree library is unavailable.".to_owned())
                .and_then(|library| library.load(id).map_err(|error| error.to_string())),
            _ => Ok(Family::default()),
        };
        match loaded {
            Ok(family) => {
                self.activate_workspace(workspace, family, window, cx);
                if let Some(library) = &mut self.library
                    && let Err(error) = library.set_active(workspace)
                {
                    self.file_message(
                        "Could not remember the selected tree",
                        error.to_string(),
                        window,
                        cx,
                    );
                }
            }
            Err(error) => self.file_message("Could not open the tree", error, window, cx),
        }
    }

    fn activate_workspace(
        &mut self,
        workspace: Workspace,
        named_family: Family,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remember_canvas(window);
        if self.show_welcome {
            self.show_welcome = false;
            self.focus.focus(window, cx);
        }
        self.workspace = workspace;
        self.named_family = named_family;
        self.save_revision = Default::default();
        self.named_error = None;
        self.history_notice = None;
        self.tree_review = None;
        self.edit_history = Default::default();
        self.family_revision = self.family_revision.wrapping_add(1);
        self.branch = None;
        self.group_anchor = None;
        self.group_picker = None;
        self.relationship_trace = None;
        self.pedigree = None;
        self.viewport = graph::Viewport::default();
        self.drag = None;
        self.generation_indices = self.family().generation_indices();
        self.family_groups = family_groups::Groups::new(self.family(), &self.generation_indices);
        self.profile_history.clear();
        self.profile_forward.clear();
        self.fit(cx);
        self.resume_canvas(window, cx, false);
    }
    fn dismiss_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel.take() else {
            return;
        };
        let focus = if matches!(panel, Panel::AddRelative(..)) {
            &self.profile_add_relative_focus
        } else {
            &self.focus
        };
        focus.focus(window, cx);
        cx.notify();
    }

    fn current_profile(&self) -> Option<&Person> {
        if self.pedigree_active() {
            return None;
        }
        self.profile_history
            .last()
            .and_then(|visit| self.family().get(visit.person))
    }

    fn open_profile(&mut self, id: PersonId, window: &mut Window, cx: &mut Context<Self>) {
        if self.family().get(id).is_none() {
            return;
        }
        self.drill_down_from_review();
        self.panel = None;
        if self.pedigree_active()
            || self
                .profile_history
                .last()
                .is_none_or(|visit| visit.person != id)
        {
            self.profile_forward.clear();
            self.profile_history.push(ProfileVisit {
                person: id,
                previous_tab: self.profile_tab,
                previous_filter: self.profile_filter.clone(),
                scroll: std::array::from_fn(|_| ScrollHandle::new()),
                record_jump: None,
            });
            self.reset_profile_view();
        }
        self.profile_heading_focus.focus(window, cx);
        cx.notify();
    }

    fn reset_profile_view(&mut self) {
        self.profile_tab = ProfileTab::Facts;
        self.profile_filter = life::TimelineFilter::default();
        self.gallery_error = None;
    }

    fn modal_open(&self) -> bool {
        self.editor.is_some()
            || self.relationship_editor.is_some()
            || self.merge_dialog.is_some()
            || self.profile_editor.is_some()
            || self.citation_editor.is_some()
            || self.file_workflow.is_some()
    }

    fn dismiss_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Match the top-to-bottom order of the overlays in render.
        if let Some(editor) = &self.editor {
            if editor.removal.is_some() {
                self.cancel_person_removal(window, cx);
            } else {
                self.close_editor(window, cx);
            }
        } else if self.relationship_editor.is_some() {
            self.close_relationships(window, cx);
        } else if self.merge_dialog.is_some() {
            self.close_merge(window, cx);
        } else if self.profile_editor.is_some() {
            self.close_profile_action(window, cx);
        } else if self.citation_editor.is_some() {
            self.close_citation(window, cx);
        } else if self.file_workflow.is_some() {
            if !self.cancel_gallery_draft(window, cx) {
                self.dismiss_file(window, cx);
            }
        } else {
            return false;
        }
        true
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dismiss_modal(window, cx) {
            return;
        }
        if self.panel.is_some() {
            self.dismiss_panel(window, cx);
        } else if self.pedigree_active() {
            self.leave_pedigree(window, cx);
        } else if !self.handle_review_back(window, cx) {
            if let Some(previous) = self.pop_profile_visit() {
                self.profile_forward.push(previous);
                self.focus_navigation_destination(window, cx);
                cx.notify();
            } else if self.relationship_trace.is_some() {
                self.leave_relationship_trace(window, cx);
            } else if self.branch.is_some() || self.group_anchor.is_some() {
                self.restore_full_tree(window, cx);
            }
        }
    }

    fn pop_profile_visit(&mut self) -> Option<ForwardProfile> {
        let visit = self.profile_history.pop()?;
        let tab = self.profile_tab;
        let filter = std::mem::take(&mut self.profile_filter);
        self.reset_profile_view();
        if !self.profile_history.is_empty() {
            self.profile_tab = visit.previous_tab;
            self.profile_filter = visit.previous_filter.clone();
        }
        Some(ForwardProfile { visit, tab, filter })
    }

    fn can_go_forward(&self) -> bool {
        !self.review_active() && !self.profile_forward.is_empty()
    }

    fn forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open() || self.panel.is_some() || !self.can_go_forward() {
            return;
        }
        let Some(mut next) = self.profile_forward.pop() else {
            return;
        };
        next.visit.previous_tab = std::mem::replace(&mut self.profile_tab, next.tab);
        next.visit.previous_filter = std::mem::replace(&mut self.profile_filter, next.filter);
        self.gallery_error = None;
        self.profile_history.push(next.visit);
        self.focus_navigation_destination(window, cx);
    }

    fn focus_navigation_destination(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_profile().is_some() {
            self.profile_heading_focus.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn return_to_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tree_review = None;
        self.pedigree = None;
        self.profile_history.clear();
        self.profile_forward.clear();
        self.panel = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn show_summary(&mut self, id: PersonId, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_focus.focus(window, cx);
        self.panel = Some(Panel::Summary(id));
        cx.notify();
    }
    fn fit(&mut self, cx: &mut Context<Self>) {
        self.viewport.fit();
        self.located_person = None;
        cx.notify();
    }

    fn open_card_menu(
        &mut self,
        id: PersonId,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel = Some(Panel::CardMenu(id, anchor));
        self.panel_focus.focus(window, cx);
        cx.notify();
    }

    fn open_add_relative_menu(
        &mut self,
        id: PersonId,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel = Some(Panel::AddRelative(id, anchor));
        self.panel_focus.focus(window, cx);
        cx.notify();
    }

    fn open_relative(&mut self, relative: Relative, window: &mut Window, cx: &mut Context<Self>) {
        self.open_relative_with_gender(relative, Gender::Unknown, window, cx);
    }

    fn open_relative_with_gender(
        &mut self,
        relative: Relative,
        gender: Gender,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.family().get(relative.person).is_none() {
            return;
        }
        self.dismiss_panel(window, cx);
        self.open_person_editor(None, Some(relative), gender, window, cx);
    }

    fn open_editor(&mut self, id: Option<PersonId>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_person_editor(id, None, Gender::Unknown, window, cx);
    }

    fn open_person_editor(
        &mut self,
        id: Option<PersonId>,
        relative: Option<Relative>,
        initial_gender: Gender,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_open() || self.current_load_error().is_some() {
            return;
        }
        let person = id
            .and_then(|id| self.family().get(id).cloned())
            .unwrap_or_default();
        let deceased = person.profile.deceased
            || !person.died.is_empty()
            || !person.details.death_place.is_empty();
        let previous_focus = window.focused(cx);
        let mut make_input = |name: &'static str, placeholder, value: String| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(placeholder);
                input.set_value(value, window, cx);
                input.set_accessibility(
                    InputAccessibility::new(Some(Role::TextInput)).with_label(Some(name.into())),
                );
                input
            })
        };
        let name = make_input("Full name", "e.g. Amelia Whitaker", person.name);
        let born = make_input("Birth date", "e.g. 16 March 1987", person.born);
        let died = make_input("Death date", "Leave blank if unknown", person.died);
        let place = make_input("Birthplace", "City, country", person.place);
        let parent_query = make_input("Find a parent", "Search for a parent…", String::new());
        let death_place = make_input(
            "Place of death",
            "City, country",
            person.details.death_place,
        );
        let editor = Editor {
            relative,
            id: person.id,
            name,
            gender: if person.id == 0 {
                initial_gender
            } else {
                person.gender
            },
            born,
            died,
            deceased,
            place,
            death_place,
            portrait: person.portrait,
            loading_photo: false,
            parent_query,
            parents: [
                relative
                    .filter(|link| link.kind == RelativeKind::Child)
                    .map(|link| link.person)
                    .or_else(|| person.parents.first().copied()),
                person.parents.get(1).copied(),
            ],
            picking: None,
            error: None,
            removal: None,
            focus: cx.focus_handle(),
            previous_focus,
        };
        for input in [&editor.parent_query, &editor.born, &editor.name] {
            cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
        }
        editor.name.read(cx).focus_handle(cx).focus(window, cx);
        self.editor = Some(editor);
        cx.notify();
    }

    fn choose_portrait(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        if editor.loading_photo || editor.removal.is_some() {
            return;
        }
        editor.loading_photo = true;
        let editor_id = editor.name.entity_id();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a profile photo".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn(async move |app, cx| {
            let result = match selection.await {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        background
                            .spawn(async move { Portrait::from_file(&path) })
                            .await
                            .map(Some)
                    } else {
                        Ok(None)
                    }
                }
                Ok(Ok(None)) => Ok(None),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Ok(None),
            };
            let _ = app.update(cx, |app, cx| {
                if let Some(editor) = &mut app.editor
                    && editor.name.entity_id() == editor_id
                {
                    editor.loading_photo = false;
                    match result {
                        Ok(Some(portrait)) => {
                            editor.portrait = Some(portrait);
                            editor.error = None;
                        }
                        Ok(None) => {}
                        Err(error) => {
                            editor.error = Some(format!("Could not use that photo. {error}"))
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn remove_portrait(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && !editor.loading_photo
        {
            editor.portrait = None;
            editor.error = None;
            cx.notify();
        }
    }

    fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.take() {
            if let Some(focus) = editor.previous_focus {
                focus.focus(window, cx);
            } else {
                self.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn store_family(&mut self, family: Family, description: &'static str) -> Result<(), String> {
        self.store_tree_edit(family, edit_history::Edit::Standard(description))
    }

    fn store_tree_edit(&mut self, family: Family, edit: edit_history::Edit) -> Result<(), String> {
        let changed = self.family() != &family;
        let previous = self.replace_family(family)?;
        if changed {
            self.edit_history.record(previous, edit);
        }
        Ok(())
    }

    fn replace_family(&mut self, mut family: Family) -> Result<Family, String> {
        family.reserve_removed_person_ids(self.family());
        let path = self.workspace_save_path()?;
        let initial = self.initial_family();
        let mut saved_revision = self.save_revision;
        let notice = storage::save_if_unchanged_with_revision(
            self.family(),
            &family,
            &path,
            initial,
            || Ok(()),
            Some(&mut saved_revision),
        )
        .map_err(|error| format!("Could not save your changes. {error}"))?;
        Ok(self.install_saved_family(family, saved_revision, notice))
    }

    fn workspace_save_path(&self) -> Result<PathBuf, String> {
        match self.workspace {
            Workspace::Named(id) => self
                .library
                .as_ref()
                .ok_or("The tree library is unavailable.")?
                .saved_tree_path(id)
                .map_err(|error| format!("Could not save your changes. {error}")),
            Workspace::Sample | Workspace::Personal => {
                let path = self
                    .data_file
                    .as_ref()
                    .ok_or("The local data directory is unavailable.")?;
                Ok(if self.workspace == Workspace::Sample {
                    path.with_extension("sample.json")
                } else {
                    path.clone()
                })
            }
        }
    }

    fn initial_family(&self) -> fn() -> Family {
        match self.workspace {
            Workspace::Sample => Family::sample,
            Workspace::Personal | Workspace::Named(_) => Family::default,
        }
    }

    fn install_saved_family(
        &mut self,
        family: Family,
        saved_revision: storage::SaveRevision,
        notice: Option<String>,
    ) -> Family {
        let active = match self.workspace {
            Workspace::Sample => self.sample.get_mut().expect("The active sample is loaded"),
            Workspace::Personal => &mut self.personal,
            Workspace::Named(_) => &mut self.named_family,
        };
        let previous = std::mem::replace(active, family);
        self.save_revision = saved_revision;
        self.refresh_family_after_save(notice);
        previous
    }

    fn refresh_family_after_save(&mut self, notice: Option<String>) {
        self.history_notice = notice;
        self.family_revision = self.family_revision.wrapping_add(1);
        self.generation_indices = self.family().generation_indices();
        self.family_groups = family_groups::Groups::new(self.family(), &self.generation_indices);
        if self
            .group_anchor
            .is_some_and(|id| self.family_groups.with_person(id).is_none())
        {
            self.group_anchor = None;
            self.viewport.back_to_full_tree();
        }
        if let Some(lineage) = self.branch.as_ref().map(|branch| branch.lineage) {
            self.branch = lineage.layout(self.family());
        }
    }

    fn save_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        if editor.loading_photo || editor.removal.is_some() {
            return;
        }
        let value = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let original = self.family().get(editor.id);
        let mut parents: Vec<_> = editor.parents.into_iter().flatten().collect();
        let mut parent_types = original
            .map(|person| person.parent_types.clone())
            .unwrap_or_default();
        if let Some(original) = original {
            parents.extend(original.parents.iter().skip(editor.parents.len()).copied());
            parent_types.retain(|id, _| parents.contains(id));
        }
        let mut person = original.cloned().unwrap_or_default();
        person.name = value(&editor.name);
        person.gender = editor.gender;
        person.born = value(&editor.born);
        person.place = value(&editor.place);
        person.parents = parents;
        person.parent_types = parent_types;
        person.portrait.clone_from(&editor.portrait);
        if editor.deceased || editor.historical_birth(cx) {
            person.died = value(&editor.died);
            person.details.death_place = value(&editor.death_place);
        } else {
            person.died.clear();
            person.details.death_place.clear();
        }
        person.profile.deceased =
            editor.deceased && person.died.is_empty() && person.details.death_place.is_empty();
        let label = if editor.id == 0 {
            "new person"
        } else {
            "profile edit"
        };
        let updated = self
            .family()
            .with_person(person, editor.relative)
            .map_err(str::to_owned)
            .and_then(|(family, id)| self.store_family(family, label).map(|()| id));
        match updated {
            Ok(id) => {
                self.panel = None;
                self.close_editor(window, cx);
                self.focus.focus(window, cx);
                if self.profile_history.is_empty()
                    && !self.pedigree_active()
                    && !self.reveal_person(id, window, cx)
                {
                    self.open_profile(id, window, cx);
                }
            }
            Err(error) => {
                if let Some(editor) = &mut self.editor {
                    editor.error = Some(error);
                }
                cx.notify();
            }
        }
    }

    fn pick_parent(&mut self, slot: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            if editor.fixed_parent(slot) {
                return;
            }
            if editor.picking == Some(slot) {
                editor.picking = None;
            } else {
                editor.picking = Some(slot);
                editor.parent_query.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                });
            }
            cx.notify();
        }
    }

    fn set_parent(&mut self, id: Option<PersonId>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && let Some(slot) = editor.picking.take()
        {
            editor.parents[slot] = id;
            editor.error = None;
            editor.name.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }
}

impl Render for Geyn {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_source_library();
        self.refresh_gallery_evidence();
        self.refresh_relationship_trace(window, cx);
        self.refresh_branch_export();
        self.refresh_places(cx);
        self.refresh_tags();
        self.refresh_person_search(cx);
        self.refresh_pedigree();
        if self.review_active() {
            self.refresh_tree_review();
        } else if self.current_profile().is_none() && !self.pedigree_active() {
            self.refresh_tree_canvas();
        }
        let app = cx.weak_entity();
        let mouse_navigation = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let app = app.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.capture()
                        && let MouseButton::Navigate(direction) = event.button
                    {
                        let _ = app.update(cx, |app, cx| match direction {
                            NavigationDirection::Back => app.back(window, cx),
                            NavigationDirection::Forward => app.forward(window, cx),
                        });
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        div()
            .id("geyn")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Geyn")
            .track_focus(&self.focus)
            .bg(rgb(BASE))
            .text_color(rgb(TEXT))
            .text_size(settings::text_size(14.))
            .on_key_down(cx.listener(|app, event: &KeyDownEvent, window, cx| {
                app.navigate_tree_keyboard(event, window, cx);
            }))
            .on_action(cx.listener(|app, _: &FindPerson, window, cx| {
                if !app.show_welcome {
                    app.open_search(window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &AddPerson, window, cx| {
                if app.show_welcome {
                    if !app.modal_open() {
                        app.new_tree(window, cx);
                    }
                } else {
                    app.open_editor(None, window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &DismissOverlay, window, cx| {
                if app.dismiss_modal(window, cx) {
                    return;
                }
                if app.panel.is_none()
                    && app.current_profile().is_none()
                    && app.relationship_trace.is_some()
                {
                    app.leave_relationship_trace(window, cx);
                } else if app.panel.is_none()
                    && app.current_profile().is_none()
                    && !app.pedigree_active()
                    && !app.review_active()
                {
                    if app.viewport.parent_focus.take().is_some() {
                        cx.notify();
                    } else if !app.viewport.tag_filter.is_empty() {
                        app.clear_tag_highlight(cx);
                    } else {
                        app.dismiss_panel(window, cx);
                    }
                } else {
                    app.dismiss_panel(window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &GoBack, window, cx| app.back(window, cx)))
            .on_action(cx.listener(|app, _: &GoForward, window, cx| app.forward(window, cx)))
            .on_action(
                cx.listener(|app, _: &ShowShortcuts, window, cx| app.open_shortcuts(window, cx)),
            )
            .on_action(cx.listener(|app, _: &FocusMainView, window, cx| {
                if !app.modal_open() && app.panel.is_none() {
                    app.focus_navigation_destination(window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &UndoTree, window, cx| {
                if !app.modal_open() {
                    app.step_edit_history(edit_history::Direction::Undo, window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &RedoTree, window, cx| {
                if !app.modal_open() {
                    app.step_edit_history(edit_history::Direction::Redo, window, cx);
                }
            }))
            .child(mouse_navigation)
            .when(!self.show_welcome, |element| {
                element.child(self.toolbar(cx))
            })
            .child(if self.show_welcome {
                self.welcome_view(cx).into_any_element()
            } else if let Some(review) = self.tree_review.as_ref().filter(|review| review.active) {
                self.tree_review_page(review, cx).into_any_element()
            } else if let Some(view) = self.pedigree.as_ref().filter(|_| self.pedigree_active()) {
                self.pedigree_page(view, cx).into_any_element()
            } else {
                match self.current_profile() {
                    Some(person) => self.profile_page(person, window, cx).into_any_element(),
                    None => self.tree_view(window, cx).into_any_element(),
                }
            })
            .when_some(self.panel, |app, panel| {
                app.child(self.panel_view(panel, window, cx))
            })
            .when_some(
                self.file_workflow.as_ref().filter(|workflow| {
                    !(self.citation_editor.is_some()
                        && matches!(
                            workflow,
                            FileWorkflow::SourceLibrary(_) | FileWorkflow::EventEvidence(_)
                        ))
                }),
                |element, workflow| element.child(self.file_overlay(workflow, cx)),
            )
            .when_some(self.citation_editor.as_ref(), |element, editor| {
                element.child(self.citation_overlay(editor, cx))
            })
            .when_some(self.profile_editor.as_ref(), |element, editor| {
                element.child(self.profile_overlay(editor, cx))
            })
            .when_some(self.merge_dialog.as_ref(), |element, dialog| {
                element.child(self.merge_overlay(dialog, cx))
            })
            .when_some(self.relationship_editor.as_ref(), |element, editor| {
                element.child(self.relationship_overlay(editor, cx))
            })
            .when_some(self.editor.as_ref(), |element, editor| {
                element.child(if let Some(removal) = &editor.removal {
                    self.person_removal_view(editor, removal, cx)
                        .into_any_element()
                } else {
                    self.editor_view(editor, cx).into_any_element()
                })
            })
    }
}

fn initialize_app(cx: &mut App) {
    gpui_base::init(cx);
    person_search::init(cx);
    {
        let theme = Theme::global_mut(cx);
        theme.appearance = ThemeAppearance::Dark;
        theme.tokens.colors = ColorTokens::dark();
        theme.tokens.colors.background = rgb(BASE).into();
        theme.tokens.colors.surface = rgb(SURFACE).into();
        theme.tokens.colors.surface_foreground = rgb(TEXT).into();
        theme.tokens.colors.foreground = rgb(TEXT).into();
        theme.tokens.colors.muted_foreground = rgb(MUTED).into();
        theme.tokens.colors.primary = rgb(ACCENT).into();
        theme.tokens.colors.ring = rgb(ACCENT).into();
        theme.tokens.colors.border = rgb(LINE).into();
        theme.tokens.colors.input = rgb(BASE).into();
        theme.tokens.colors.accent = rgb(TINT).into();
        theme.tokens.colors.accent_foreground = rgb(TEXT).into();
        theme.tokens.colors.selection = accent_alpha(0x55).into();
    }
    let (find, add) = if cfg!(target_os = "macos") {
        ("cmd-f", "cmd-n")
    } else {
        ("ctrl-f", "ctrl-n")
    };
    cx.bind_keys([
        KeyBinding::new(find, FindPerson, Some("Geyn")),
        KeyBinding::new(add, AddPerson, Some("Geyn")),
        KeyBinding::new("escape", DismissOverlay, Some("Geyn")),
        KeyBinding::new("alt-left", GoBack, Some("Geyn")),
        KeyBinding::new("alt-right", GoForward, Some("Geyn")),
        KeyBinding::new("f1", ShowShortcuts, Some("Geyn")),
        KeyBinding::new("f6", FocusMainView, Some("Geyn")),
    ]);
    let context = Some("Geyn && !Input");
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-z", UndoTree, context),
            KeyBinding::new("cmd-shift-z", RedoTree, context),
        ]);
    } else {
        cx.bind_keys([
            KeyBinding::new("ctrl-z", UndoTree, context),
            KeyBinding::new("ctrl-y", RedoTree, context),
            KeyBinding::new("ctrl-shift-z", RedoTree, context),
        ]);
    }
}

fn main() {
    #[cfg(all(windows, feature = "desktop-comparison"))]
    if desktop_comparison::prepare_requested() {
        return;
    }
    gpui_platform::application().run(|cx| {
        initialize_app(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        #[cfg(all(windows, feature = "desktop-comparison"))]
        let mut benchmark_app = None;
        let _window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1450.), px(880.)),
                        cx,
                    ))),
                    window_min_size: Some(size(px(960.), px(650.))),
                    app_id: Some("Geyn".into()),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Geyn".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let app = cx.new(|cx| Geyn::new(window, cx));
                    #[cfg(all(windows, feature = "desktop-comparison"))]
                    {
                        benchmark_app = Some(app.clone());
                    }
                    cx.new(|cx| Root::new(app, window, cx))
                },
            )
            .expect("could not open the Geyn window");
        cx.activate(true);
        #[cfg(all(windows, feature = "desktop-comparison"))]
        desktop_comparison::start(_window, benchmark_app.unwrap(), cx);
    });
}
