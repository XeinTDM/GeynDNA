use std::{collections::HashMap, path::PathBuf};

use gpui::{prelude::*, *};
use gpui_base::{
    Textarea, h_flex,
    input::{InputAccessibility, InputEvent, InputState, TextareaState},
    v_flex,
};

use crate::{
    Geyn,
    citations::citation_web_button,
    files::{FileWorkflow, prompt_export},
    life::GalleryPhoto,
    marriage_record_view::MarriageDraft,
    model::PersonId,
    person_search::search_key,
    photo::{PhotoTransfer, Portrait},
    sources::SourceUse,
    ui::*,
    views::person_row,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GalleryItem {
    Portrait,
    Photo(usize),
}

#[derive(Clone, Copy)]
enum GalleryOwner {
    Person(PersonId),
    Source(u64),
}

struct Collection<'a> {
    name: &'a str,
    portrait: Option<&'a Portrait>,
    images: &'a [GalleryPhoto],
}

impl GalleryItem {
    fn image<'a>(self, collection: &Collection<'a>) -> Option<&'a Portrait> {
        match self {
            Self::Portrait => collection.portrait,
            Self::Photo(index) => collection
                .images
                .get(index)
                .map(GalleryPhoto::display_image),
        }
    }

    fn from_position(position: usize, collection: &Collection<'_>) -> Option<Self> {
        if collection.portrait.is_some() && position == 0 {
            return Some(Self::Portrait);
        }
        let index = position.checked_sub(usize::from(collection.portrait.is_some()))?;
        (index < collection.images.len()).then_some(Self::Photo(index))
    }

    fn position(self, collection: &Collection<'_>) -> usize {
        match self {
            Self::Portrait => 0,
            Self::Photo(index) => index + usize::from(collection.portrait.is_some()),
        }
    }
}

struct Fields {
    title: Entity<InputState>,
    date: Entity<InputState>,
    place: Entity<InputState>,
    caption: Entity<TextareaState>,
}

enum Mode {
    View,
    Extract(Box<MarriageDraft>),
    Edit(Fields),
    Transfer(PhotoDestination),
    Remove,
}

struct PhotoDestination {
    query: Entity<InputState>,
    selected: Option<PersonId>,
}

enum ImageNotice {
    Copied,
    MarriageSaved,
    Saved(PathBuf),
    Transferred(PhotoTransfer, String),
}

const EVIDENCE_PAGE: usize = 12;

struct GalleryEvidence {
    query: Entity<InputState>,
    revision: u64,
    rows: Vec<GalleryEvidenceRow>,
    limit: usize,
}

struct GalleryEvidenceRow {
    usage: SourceUse,
    people: String,
    search: String,
}

pub(crate) struct ImageExport {
    pub(crate) filename: String,
    image: Portrait,
    original: bool,
}

impl ImageExport {
    pub(crate) fn write(self, path: PathBuf) -> Result<PathBuf, String> {
        if self.original {
            let mut path = path;
            let expected = self
                .image
                .original_extension()
                .ok_or("The original scan is unavailable.")?;
            if path.extension().is_none() {
                path.set_extension(expected);
            } else if !path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case(expected)
                    || (expected == "jpg" && ext.eq_ignore_ascii_case("jpeg"))
            }) {
                return Err(format!("Choose a filename ending in .{expected}."));
            }
            let bytes = self
                .image
                .original()
                .ok_or("The original scan is unavailable.")?;
            crate::storage::write_atomic(&path, false, |file| {
                std::io::Write::write_all(file, bytes)
            })
            .map_err(|error| error.to_string())?;
            Ok(path)
        } else {
            self.image.save_jpeg(path)
        }
    }
}

fn image_filename(prefix: &str, title: &str) -> String {
    let safe: String = title
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '-' | '_') {
                ch
            } else {
                ' '
            }
        })
        .take(60)
        .collect();
    let name = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        format!("{prefix}.jpg")
    } else {
        format!("{prefix} - {name}.jpg")
    }
}

pub struct GalleryViewer {
    owner: GalleryOwner,
    returning_to: Option<FileWorkflow>,
    item: GalleryItem,
    mode: Mode,
    full_size: bool,
    scroll: ScrollHandle,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    error: Option<String>,
    image_notice: Option<ImageNotice>,
    evidence: Option<GalleryEvidence>,
}

impl GalleryViewer {
    pub fn source_id(&self) -> Option<u64> {
        match self.owner {
            GalleryOwner::Source(id) => Some(id),
            GalleryOwner::Person(_) => None,
        }
    }

    pub fn heading(&self) -> &'static str {
        match self.owner {
            GalleryOwner::Person(_) => "Gallery",
            GalleryOwner::Source(_) => "Source documents",
        }
    }

    fn select(&mut self, item: GalleryItem) {
        self.item = item;
        self.mode = Mode::View;
        self.full_size = false;
        self.drag = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.error = None;
        self.image_notice = None;
    }
}

impl Geyn {
    pub fn open_gallery_item(
        &mut self,
        id: PersonId,
        item: GalleryItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_workflow.is_some()
            || self.current_profile().is_none_or(|person| person.id != id)
        {
            return;
        }
        self.show_gallery(GalleryOwner::Person(id), item, None, window, cx);
    }

    pub fn open_source_document(
        &mut self,
        id: u64,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = GalleryOwner::Source(id);
        let item = GalleryItem::Photo(index);
        if self.citation_editor.is_some()
            || self.file_workflow.as_ref().is_some_and(|workflow| {
                !matches!(
                    workflow,
                    FileWorkflow::SourceLibrary(_) | FileWorkflow::EventEvidence(_)
                )
            })
            || self
                .gallery_collection(owner)
                .and_then(|collection| collection.images.get(index))
                .is_none()
        {
            return;
        }
        let returning_to = self.file_workflow.take();
        self.show_gallery(owner, item, returning_to, window, cx);
    }

    fn show_gallery(
        &mut self,
        owner: GalleryOwner,
        item: GalleryItem,
        returning_to: Option<FileWorkflow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .gallery_collection(owner)
            .is_none_or(|collection| item.image(&collection).is_none())
        {
            return;
        }
        self.panel = None;
        self.file_workflow = Some(FileWorkflow::Gallery(Box::new(GalleryViewer {
            owner,
            returning_to,
            item,
            mode: Mode::View,
            full_size: false,
            scroll: ScrollHandle::new(),
            drag: None,
            error: None,
            image_notice: None,
            evidence: None,
        })));
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    fn gallery_collection(&self, owner: GalleryOwner) -> Option<Collection<'_>> {
        match owner {
            GalleryOwner::Person(id) => {
                let person = self.family().get(id)?;
                Some(Collection {
                    name: &person.name,
                    portrait: person.portrait.as_ref(),
                    images: &person.profile.photos,
                })
            }
            GalleryOwner::Source(id) => {
                let source = self.family().source(id)?;
                Some(Collection {
                    name: &source.title,
                    portrait: None,
                    images: &source.documents,
                })
            }
        }
    }

    pub fn return_from_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(workflow) = self
            .gallery_viewer()
            .and_then(|viewer| viewer.returning_to.take())
        else {
            return false;
        };
        self.file_workflow = Some(workflow);
        self.file_focus.focus(window, cx);
        cx.notify();
        true
    }

    fn gallery_viewer(&mut self) -> Option<&mut GalleryViewer> {
        match self.file_workflow.as_mut()? {
            FileWorkflow::Gallery(viewer) => Some(viewer),
            _ => None,
        }
    }

    fn extract_marriage_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return;
        };
        let (Some(source), GalleryItem::Photo(index), Mode::View) =
            (viewer.source_id(), viewer.item, &viewer.mode)
        else {
            return;
        };
        let Some(scan) = self
            .family()
            .source(source)
            .and_then(|source| source.documents.get(index))
        else {
            return;
        };
        let locator = if scan.title.trim().is_empty() {
            format!("Scan {}", index + 1)
        } else {
            scan.title.clone()
        };
        let draft = MarriageDraft::new(&locator, window, cx);
        draft.focus_spouse(0, window, cx);
        if let Some(viewer) = self.gallery_viewer() {
            viewer.mode = Mode::Extract(Box::new(draft));
            viewer.error = None;
            viewer.image_notice = None;
        }
        cx.notify();
    }

    pub(crate) fn marriage_draft(&mut self) -> Option<&mut MarriageDraft> {
        match &mut self.gallery_viewer()?.mode {
            Mode::Extract(draft) => Some(draft),
            _ => None,
        }
    }

    pub(crate) fn edit_marriage_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(draft) = self.marriage_draft() {
            draft.review = None;
        }
        if let Some(viewer) = self.gallery_viewer() {
            viewer.error = None;
        }
        self.file_focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn review_marriage_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.marriage_draft() else {
            return;
        };
        let result = draft
            .read(cx)
            .and_then(|record| self.family().review_marriage_record(record));
        match result {
            Ok(review) => {
                let revision = self.family_revision;
                if let Some(viewer) = self.gallery_viewer()
                    && let Mode::Extract(draft) = &mut viewer.mode
                {
                    draft.review = Some((revision, review));
                    viewer.error = None;
                }
                self.file_focus.focus(window, cx);
            }
            Err(error) => {
                if let Some(viewer) = self.gallery_viewer() {
                    viewer.error = Some(error.into());
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn save_marriage_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return;
        };
        let (Some(source), GalleryItem::Photo(index), Mode::Extract(draft)) =
            (viewer.source_id(), viewer.item, &viewer.mode)
        else {
            return;
        };
        let Some((revision, review)) = &draft.review else {
            return;
        };
        let result = if *revision == self.family_revision {
            self.family()
                .with_marriage_record(source, index, review)
                .and_then(|family| self.store_family(family, "marriage record extraction"))
        } else {
            Err("The tree changed. Go back to details and review the facts again.".into())
        };
        if result.is_ok()
            && let Some(viewer) = self.gallery_viewer()
        {
            viewer.image_notice = Some(ImageNotice::MarriageSaved);
        }
        self.gallery_result(result, window, cx);
    }

    fn gallery_evidence_rows(&self, source: u64) -> Vec<GalleryEvidenceRow> {
        let uses = self
            .family()
            .source_usage()
            .remove(&source)
            .unwrap_or_default();
        let people: HashMap<_, _> = self
            .family()
            .people
            .iter()
            .map(|person| (person.id, person.name.as_str()))
            .collect();
        uses.into_iter()
            .map(|usage| {
                let people = usage
                    .people
                    .iter()
                    .filter_map(|id| people.get(id).copied())
                    .collect::<Vec<_>>()
                    .join(" & ");
                let search = search_key(&format!("{} {} {}", people, usage.fact, usage.locator));
                GalleryEvidenceRow {
                    usage,
                    people,
                    search,
                }
            })
            .collect()
    }

    pub fn refresh_gallery_evidence(&mut self) {
        let revision = self.family_revision;
        let source = self.gallery_viewer().and_then(|viewer| {
            viewer
                .evidence
                .as_ref()
                .filter(|evidence| evidence.revision != revision)?;
            viewer.source_id()
        });
        if let Some(source) = source {
            let rows = self.gallery_evidence_rows(source);
            if let Some(evidence) = self
                .gallery_viewer()
                .and_then(|viewer| viewer.evidence.as_mut())
            {
                evidence.rows = rows;
                evidence.revision = revision;
            }
        }
    }

    fn toggle_gallery_evidence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = self.gallery_viewer() else {
            return;
        };
        let Some(source) = viewer.source_id() else {
            return;
        };
        if viewer.evidence.take().is_some() {
            self.file_focus.focus(window, cx);
            cx.notify();
            return;
        }
        let query = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Person, fact, or reference…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::SearchInput))
                    .with_label(Some("Search citations for this source".into())),
            );
            field
        });
        cx.subscribe(&query, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(evidence) = app
                    .gallery_viewer()
                    .and_then(|viewer| viewer.evidence.as_mut())
            {
                evidence.limit = EVIDENCE_PAGE;
                cx.notify();
            }
        })
        .detach();
        let rows = self.gallery_evidence_rows(source);
        let revision = self.family_revision;
        query.read(cx).focus_handle(cx).focus(window, cx);
        if let Some(viewer) = self.gallery_viewer() {
            viewer.evidence = Some(GalleryEvidence {
                query,
                revision,
                rows,
                limit: EVIDENCE_PAGE,
            });
        }
        cx.notify();
    }

    pub(crate) fn prepare_gallery_export(&self) -> Result<ImageExport, String> {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return Err("Open an image to export it.".into());
        };
        let collection = self
            .gallery_collection(viewer.owner)
            .ok_or("This image is no longer available.")?;
        let (prefix, title, image) = match viewer.item {
            GalleryItem::Portrait => (
                "Portrait",
                collection.name,
                collection
                    .portrait
                    .ok_or("This portrait is no longer available.")?,
            ),
            GalleryItem::Photo(index) => {
                let photo = collection
                    .images
                    .get(index)
                    .ok_or("This image is no longer available.")?;
                let prefix = match viewer.owner {
                    GalleryOwner::Person(_) => "Photo",
                    GalleryOwner::Source(_) => "Scan",
                };
                (prefix, photo.title.as_str(), photo.oriented_image()?)
            }
        };
        Ok(ImageExport {
            filename: image_filename(prefix, title),
            image: image.clone(),
            original: false,
        })
    }

    pub(crate) fn prepare_original_scan(&self) -> Result<ImageExport, String> {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return Err("Open a scan first.".into());
        };
        let GalleryItem::Photo(index) = viewer.item else {
            return Err("The original scan is unavailable.".into());
        };
        let record = self
            .gallery_collection(viewer.owner)
            .and_then(|collection| collection.images.get(index))
            .ok_or("The original scan is unavailable.")?;
        let extension = record
            .image
            .original_extension()
            .ok_or("The original scan is unavailable.")?;
        let filename =
            PathBuf::from(image_filename("Scan", &record.title)).with_extension(extension);
        Ok(ImageExport {
            filename: filename.to_string_lossy().into_owned(),
            image: record.image.clone(),
            original: true,
        })
    }

    fn copy_gallery_image(&mut self, cx: &mut Context<Self>) {
        let result = self.prepare_gallery_export();
        match result {
            Ok(export) => {
                cx.write_to_clipboard(ClipboardItem::new_image(&export.image.image()));
                if let Some(viewer) = self.gallery_viewer() {
                    viewer.error = None;
                    viewer.image_notice = Some(ImageNotice::Copied);
                }
            }
            Err(error) => {
                if let Some(viewer) = self.gallery_viewer() {
                    viewer.error = Some(error);
                }
            }
        }
        cx.notify();
    }

    fn save_gallery_image(&mut self, original: bool, window: &mut Window, cx: &mut Context<Self>) {
        let export = match if original {
            self.prepare_original_scan()
        } else {
            self.prepare_gallery_export()
        } {
            Ok(export) => export,
            Err(error) => {
                if let Some(viewer) = self.gallery_viewer() {
                    viewer.error = Some(error);
                    cx.notify();
                }
                return;
            }
        };
        let Some(FileWorkflow::Gallery(mut viewer)) = self.file_workflow.take() else {
            return;
        };
        self.file_workflow = Some(FileWorkflow::Busy("Saving image"));
        viewer.error = None;
        cx.notify();
        let filename = export.filename.clone();
        let result = prompt_export(&filename, move |path| export.write(path), cx);
        cx.spawn_in(window, async move |app, cx| {
            match result.await {
                Ok(Some(path)) => viewer.image_notice = Some(ImageNotice::Saved(path)),
                Ok(None) => {}
                Err(error) => viewer.error = Some(format!("Could not save image. {error}")),
            }
            let _ = app.update_in(cx, |app, window, cx| {
                app.file_workflow = Some(FileWorkflow::Gallery(viewer));
                app.file_focus.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn step_gallery(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return;
        };
        let Some(collection) = self.gallery_collection(viewer.owner) else {
            return;
        };
        let next = viewer
            .item
            .position(&collection)
            .checked_add_signed(by)
            .and_then(|position| GalleryItem::from_position(position, &collection));
        if let Some(item) = next
            && let Some(viewer) = self.gallery_viewer()
        {
            viewer.select(item);
            self.file_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn gallery_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers.modified()
            || !self.gallery_viewer().is_some_and(|viewer| {
                matches!(viewer.mode, Mode::View)
                    && !viewer.evidence.as_ref().is_some_and(|evidence| {
                        evidence.query.read(cx).focus_handle(cx).is_focused(window)
                    })
            })
        {
            return;
        }
        let by = match event.keystroke.key.as_str() {
            "left" => -1,
            "right" => 1,
            _ => return,
        };
        self.step_gallery(by, window, cx);
        cx.stop_propagation();
    }

    pub fn cancel_gallery_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self
            .gallery_viewer()
            .is_some_and(|viewer| !matches!(viewer.mode, Mode::View))
        {
            self.finish_gallery_edit(window, cx);
            return true;
        }
        false
    }

    fn edit_gallery_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return;
        };
        let GalleryItem::Photo(index) = viewer.item else {
            return;
        };
        let Some(photo) = self
            .gallery_collection(viewer.owner)
            .and_then(|collection| collection.images.get(index))
        else {
            return;
        };
        let mut input = |name: &'static str, text: &str| {
            cx.new(|cx| {
                let mut field = InputState::new(window, cx);
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::TextInput)).with_label(Some(name.into())),
                );
                field.set_value(text, window, cx);
                field
            })
        };
        let fields = Fields {
            title: input("Image title", &photo.title),
            date: input("Image date", &photo.details.date),
            place: input("Image place", &photo.details.place),
            caption: cx.new(|cx| {
                let mut field = TextareaState::new(window, cx).rows(5);
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::MultilineTextInput))
                        .with_label(Some("Image caption".into())),
                );
                field.set_value(photo.details.caption.clone(), window, cx);
                field
            }),
        };
        if let Some(viewer) = self.gallery_viewer() {
            fields.title.read(cx).focus_handle(cx).focus(window, cx);
            viewer.mode = Mode::Edit(fields);
            viewer.error = None;
            cx.notify();
        }
    }

    fn finish_gallery_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(viewer) = self.gallery_viewer() {
            viewer.mode = Mode::View;
            viewer.error = None;
            self.file_focus.focus(window, cx);
            cx.notify();
        }
    }

    fn save_gallery_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return;
        };
        let (GalleryItem::Photo(index), Mode::Edit(fields)) = (viewer.item, &viewer.mode) else {
            return;
        };
        let read = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let title = read(&fields.title);
        let date = read(&fields.date);
        let place = read(&fields.place);
        let caption = fields.caption.read(cx).value().trim().to_owned();
        let result = self.update_gallery_images(viewer.owner, |images| {
            if title.is_empty() {
                return Err("Enter a title for this photo.");
            }
            let photo = images
                .get_mut(index)
                .ok_or("This photo is no longer available.")?;
            photo.title = title;
            photo.details.date = date;
            photo.details.place = place;
            photo.details.caption = caption;
            Ok(())
        });
        self.gallery_result(result, window, cx);
    }

    fn rotate_gallery_item(
        &mut self,
        clockwise: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return;
        };
        let (GalleryItem::Photo(index), Mode::View) = (viewer.item, &viewer.mode) else {
            return;
        };
        let result = self.update_gallery_images(viewer.owner, |images| {
            let photo = images
                .get_mut(index)
                .ok_or("This photo is no longer available.")?;
            let rotated = photo.details.rotation.turn(clockwise);
            photo
                .image
                .oriented(rotated)
                .map_err(|_| "Could not rotate this image.")?;
            photo.details.rotation = rotated;
            Ok(())
        });
        if result.is_ok()
            && let Some(viewer) = self.gallery_viewer()
        {
            viewer.scroll.set_offset(Point::default());
            viewer.drag = None;
            viewer.image_notice = None;
        }
        self.gallery_result(result, window, cx);
    }

    fn update_gallery_images(
        &mut self,
        owner: GalleryOwner,
        update: impl FnOnce(&mut Vec<GalleryPhoto>) -> Result<(), &'static str>,
    ) -> Result<(), String> {
        match owner {
            GalleryOwner::Person(id) => self.update_profile(id, "gallery edit", |person| {
                update(&mut person.profile.photos)
            }),
            GalleryOwner::Source(id) => self
                .family()
                .with_source_documents(id, update)
                .map_err(str::to_owned)
                .and_then(|family| self.store_family(family, "source scan edit")),
        }
    }

    fn remove_gallery_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return;
        };
        let GalleryItem::Photo(index) = viewer.item else {
            return;
        };
        let owner = viewer.owner;
        let result = self.update_gallery_images(owner, |images| {
            if index >= images.len() {
                return Err("This photo is no longer available.");
            }
            images.remove(index);
            Ok(())
        });
        if result.is_err() {
            self.gallery_result(result, window, cx);
            return;
        }
        self.gallery_after_removal(owner, index, window, cx);
    }

    fn gallery_after_removal(
        &mut self,
        owner: GalleryOwner,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = self.gallery_collection(owner).and_then(|collection| {
            if collection.images.is_empty() {
                collection.portrait.map(|_| GalleryItem::Portrait)
            } else {
                Some(GalleryItem::Photo(index.min(collection.images.len() - 1)))
            }
        });
        if let Some(item) = next
            && let Some(viewer) = self.gallery_viewer()
        {
            viewer.select(item);
            self.file_focus.focus(window, cx);
            cx.notify();
        } else {
            self.dismiss_file(window, cx);
        }
    }

    fn choose_gallery_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = self.gallery_viewer() else {
            return;
        };
        if !matches!(
            (viewer.owner, viewer.item, &viewer.mode),
            (GalleryOwner::Person(_), GalleryItem::Photo(_), Mode::View)
        ) {
            return;
        }
        let query = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Find a person…");
            field.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput))
                    .with_label(Some("Find a destination profile".into())),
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
        if let Some(viewer) = self.gallery_viewer() {
            viewer.mode = Mode::Transfer(PhotoDestination {
                query,
                selected: None,
            });
            viewer.error = None;
            cx.notify();
        }
    }

    fn transfer_gallery_photo(
        &mut self,
        transfer: PhotoTransfer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return;
        };
        let (GalleryOwner::Person(owner), GalleryItem::Photo(index), Mode::Transfer(destination)) =
            (viewer.owner, viewer.item, &viewer.mode)
        else {
            return;
        };
        let Some(recipient) = destination.selected else {
            return;
        };
        let name = self
            .family()
            .get(recipient)
            .map(|person| person.name.clone())
            .unwrap_or_default();
        let description = match transfer {
            PhotoTransfer::Copy => "copy gallery photo",
            PhotoTransfer::Move => "move gallery photo",
        };
        let result = self
            .family()
            .transfer_gallery_photo(owner, index, recipient, transfer)
            .map_err(str::to_owned)
            .and_then(|family| self.store_family(family, description));
        if result.is_err() {
            self.gallery_result(result, window, cx);
            return;
        }
        if transfer == PhotoTransfer::Move {
            self.gallery_after_removal(GalleryOwner::Person(owner), index, window, cx);
        } else {
            self.finish_gallery_edit(window, cx);
        }
        if let Some(viewer) = self.gallery_viewer() {
            viewer.image_notice = Some(ImageNotice::Transferred(transfer, name));
            cx.notify();
        }
    }

    fn gallery_destination_form(
        &self,
        owner: PersonId,
        destination: &PhotoDestination,
        name: &str,
        photo: &Portrait,
        cx: &mut Context<Self>,
    ) -> Div {
        let family = self.family();
        let Some(origin) = family.get(owner) else {
            return div();
        };
        let query = search_key(&destination.query.read(cx).value());
        let terms: Vec<_> = query.split_whitespace().collect();
        let partners: Vec<_> = family.partners_of(owner).map(|person| person.id).collect();
        let mut results: Vec<_> = family
            .people
            .iter()
            .filter(|person| {
                person.id != owner
                    && (destination.selected == Some(person.id)
                        || terms.is_empty()
                        || std::iter::once(person.name.as_str())
                            .chain(person.searchable_names().map(|(name, _)| name))
                            .any(|name| {
                                let name = search_key(name);
                                terms.iter().all(|term| name.contains(term))
                            }))
            })
            .collect();
        results.sort_by_cached_key(|person| {
            let relative = origin.parents.contains(&person.id)
                || person.parents.contains(&owner)
                || partners.contains(&person.id)
                || origin.sibling_relationship(person).is_some();
            (
                destination.selected != Some(person.id),
                !relative,
                person.name.to_lowercase(),
                person.id,
            )
        });
        v_flex()
            .flex_1()
            .min_h_0()
            .p_5()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        img(photo.image())
                            .size(px(64.))
                            .object_fit(ObjectFit::Cover)
                            .rounded(px(7.)),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_1()
                            .child(title("Add photo to another gallery", 17.))
                            .child(label(name.to_owned(), 13., SECONDARY)),
                    ),
            )
            .child(field(&destination.query, Some(Icon::Search)))
            .child(
                v_flex()
                    .id("gallery-transfer-people")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_2()
                    .when(results.is_empty(), |list| {
                        list.child(label("No matching profiles.", 13., MUTED))
                    })
                    .children(results.into_iter().take(50).map(|person| {
                        let id = person.id;
                        let row = person_row(
                            "gallery-transfer-person",
                            person,
                            destination.selected == Some(id),
                            false,
                        )
                        .aria_label(format!("{} · {}", person.name, person.lifespan()))
                        .when(!person.born.is_empty() || !person.died.is_empty(), |row| {
                            row.child(label(person.lifespan(), 11., SECONDARY))
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(viewer) = app.gallery_viewer()
                                && let Mode::Transfer(destination) = &mut viewer.mode
                            {
                                destination.selected = Some(id);
                                viewer.error = None;
                                cx.notify();
                            }
                        }));
                        #[cfg(all(test, target_os = "windows"))]
                        let row = row
                            .relative()
                            .child(crate::windows_ui_tests::target(format!(
                                "gallery-transfer-person-{id}"
                            )));
                        row
                    })),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .flex_shrink_0()
                    .child(self.gallery_cancel(cx))
                    .when(destination.selected.is_some(), |row| {
                        row.child(
                            button("gallery-transfer-move", "Move photo", None, false).on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.transfer_gallery_photo(PhotoTransfer::Move, window, cx)
                                }),
                            ),
                        )
                        .child(
                            button("gallery-transfer-copy", "Copy photo", None, true).on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.transfer_gallery_photo(PhotoTransfer::Copy, window, cx)
                                }),
                            ),
                        )
                    }),
            )
    }

    fn use_viewed_portrait(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FileWorkflow::Gallery(viewer)) = &self.file_workflow else {
            return;
        };
        let (GalleryOwner::Person(id), GalleryItem::Photo(index)) = (viewer.owner, viewer.item)
        else {
            return;
        };
        let result = self.update_profile(id, "portrait change", |person| {
            let image = person
                .profile
                .photos
                .get(index)
                .ok_or("This photo is no longer available.")?;
            person.portrait = Some(
                image
                    .oriented_image()
                    .and_then(|picture| {
                        picture
                            .as_portrait()
                            .map_err(|_| "Could not crop the image.")
                    })
                    .map_err(|_| "Could not make a portrait from that photo.")?,
            );
            Ok(())
        });
        if result.is_ok()
            && let Some(viewer) = self.gallery_viewer()
        {
            viewer.select(GalleryItem::Portrait);
        }
        self.gallery_result(result, window, cx);
    }

    fn gallery_result(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => self.finish_gallery_edit(window, cx),
            Err(error) => {
                if let Some(viewer) = self.gallery_viewer() {
                    viewer.error = Some(error);
                    cx.notify();
                }
            }
        }
    }

    pub fn gallery_view(&self, viewer: &GalleryViewer, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(collection) = self.gallery_collection(viewer.owner) else {
            return div().into_any_element();
        };
        let Some(photo) = viewer.item.image(&collection) else {
            return div().into_any_element();
        };
        let record = match viewer.item {
            GalleryItem::Portrait => None,
            GalleryItem::Photo(index) => collection.images.get(index),
        };
        let name = record.map_or("Profile photo", |photo| photo.title.as_str());
        let body = match &viewer.mode {
            Mode::View => {
                let total = collection.images.len() + usize::from(collection.portrait.is_some());
                let position = viewer.item.position(&collection);
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        h_flex()
                            .p_3()
                            .gap_2()
                            .flex_shrink_0()
                            .child(title(name.to_owned(), 15.).flex_1().min_w_0().truncate())
                            .when(position > 0, |row| {
                                row.child(
                                    icon_button("gallery-previous", Icon::Back, "Previous photo")
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.step_gallery(-1, window, cx)
                                        })),
                                )
                            })
                            .child(label(format!("{} / {total}", position + 1), 12., SECONDARY))
                            .when(viewer.source_id().is_some(), |row| {
                                row.child(
                                    button(
                                        "gallery-evidence-toggle",
                                        "Citations",
                                        Some(Icon::Document),
                                        viewer.evidence.is_some(),
                                    )
                                    .on_click(cx.listener(
                                        |app, _, window, cx| {
                                            app.toggle_gallery_evidence(window, cx)
                                        },
                                    )),
                                )
                            })
                            .when(position + 1 < total, |row| {
                                row.child(
                                    icon_button("gallery-next", Icon::Arrow, "Next photo")
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.step_gallery(1, window, cx)
                                        })),
                                )
                            })
                            .when(record.is_some(), |row| {
                                row.child(
                                    icon_button(
                                        "gallery-rotate-left",
                                        Icon::RotateLeft,
                                        "Rotate image left",
                                    )
                                    .on_click(cx.listener(
                                        |app, _, window, cx| {
                                            app.rotate_gallery_item(false, window, cx)
                                        },
                                    )),
                                )
                                .child(
                                    icon_button(
                                        "gallery-rotate-right",
                                        Icon::RotateRight,
                                        "Rotate image right",
                                    )
                                    .on_click(cx.listener(
                                        |app, _, window, cx| {
                                            app.rotate_gallery_item(true, window, cx)
                                        },
                                    )),
                                )
                            })
                            .child(self.gallery_zoom(viewer, cx)),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h_0()
                            .items_stretch()
                            .child(self.gallery_image(photo, viewer, cx))
                            .when_some(viewer.evidence.as_ref(), |row, evidence| {
                                row.child(self.gallery_evidence_pane(evidence, cx))
                            }),
                    )
                    .when_some(record, |pane, record| {
                        let facts = [&record.details.date, &record.details.place]
                            .into_iter()
                            .filter(|value| !value.is_empty())
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join(" · ");
                        pane.child(
                            v_flex()
                                .id("gallery-caption")
                                .max_h(px(100.))
                                .overflow_y_scroll()
                                .px_4()
                                .gap_1()
                                .when(!facts.is_empty(), |pane| {
                                    pane.child(label(facts, 13., SECONDARY))
                                })
                                .when(!record.details.caption.is_empty(), |pane| {
                                    pane.child(label(record.details.caption.clone(), 13., TEXT))
                                }),
                        )
                    })
                    .child(
                        h_flex()
                            .p_3()
                            .gap_2()
                            .flex_wrap()
                            .justify_end()
                            .flex_shrink_0()
                            .when(record.is_some(), |row| {
                                row.child(
                                    button("gallery-remove", "Remove…", None, false)
                                        .mr_auto()
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            if let Some(viewer) = app.gallery_viewer() {
                                                viewer.mode = Mode::Remove;
                                                viewer.error = None;
                                                app.file_focus.focus(window, cx);
                                                cx.notify();
                                            }
                                        })),
                                )
                                .when(matches!(viewer.owner, GalleryOwner::Person(_)), |row| {
                                    row.child(
                                        button("gallery-transfer", "Copy or move…", None, false)
                                            .on_click(cx.listener(|app, _, window, cx| {
                                                app.choose_gallery_destination(window, cx);
                                            })),
                                    )
                                    .child(
                                        button(
                                            "gallery-use-portrait",
                                            "Use as portrait",
                                            None,
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(|app, _, window, cx| {
                                                app.use_viewed_portrait(window, cx)
                                            }),
                                        ),
                                    )
                                })
                                .child(
                                    button("gallery-edit", "Edit details", Some(Icon::Edit), false)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.edit_gallery_details(window, cx)
                                        })),
                                )
                            })
                            .when(viewer.source_id().is_some(), |row| {
                                row.child(
                                    button("gallery-extract", "Extract facts", None, true)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.extract_marriage_record(window, cx);
                                        })),
                                )
                            })
                            .when_some(
                                match (viewer.owner, record.is_none()) {
                                    (GalleryOwner::Person(id), true) => Some(id),
                                    _ => None,
                                },
                                |row, id| {
                                    row.child(
                                        button(
                                            "gallery-change-portrait",
                                            "Change photo",
                                            Some(Icon::Edit),
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, window, cx| {
                                                app.dismiss_file(window, cx);
                                                app.open_editor(Some(id), window, cx);
                                            }),
                                        ),
                                    )
                                },
                            )
                            .child(
                                button("gallery-copy-image", "Copy image", None, false).on_click(
                                    cx.listener(|app, _, _, cx| app.copy_gallery_image(cx)),
                                ),
                            )
                            .child(
                                button("gallery-save-jpeg", "Save JPEG…", None, false).on_click(
                                    cx.listener(|app, _, window, cx| {
                                        app.save_gallery_image(false, window, cx)
                                    }),
                                ),
                            )
                            .when(
                                record.is_some_and(|record| record.image.original().is_some()),
                                |row| {
                                    row.child(
                                        button(
                                            "gallery-save-original",
                                            "Save original…",
                                            None,
                                            false,
                                        )
                                        .on_click(
                                            cx.listener(|app, _, window, cx| {
                                                app.save_gallery_image(true, window, cx)
                                            }),
                                        ),
                                    )
                                },
                            ),
                    )
                    .when_some(viewer.image_notice.as_ref(), |pane, notice| {
                        pane.child(match notice {
                            ImageNotice::Copied => {
                                h_flex()
                                    .px_3()
                                    .pb_3()
                                    .child(label("Image copied", 12., SECONDARY))
                            }
                            ImageNotice::MarriageSaved => h_flex().px_3().pb_3().child(label(
                                "Marriage record facts and citations saved.",
                                12.,
                                SECONDARY,
                            )),
                            ImageNotice::Transferred(transfer, name) => {
                                let action = match transfer {
                                    PhotoTransfer::Copy => "Copied",
                                    PhotoTransfer::Move => "Moved",
                                };
                                h_flex().px_3().pb_3().child(label(
                                    format!("{action} photo to {name}."),
                                    12.,
                                    SECONDARY,
                                ))
                            }
                            ImageNotice::Saved(path) => {
                                let path = path.clone();
                                h_flex()
                                    .px_3()
                                    .pb_3()
                                    .gap_2()
                                    .child(
                                        label(
                                            format!(
                                                "Saved {}",
                                                path.file_name()
                                                    .unwrap_or_default()
                                                    .to_string_lossy()
                                            ),
                                            12.,
                                            SECONDARY,
                                        )
                                        .flex_1()
                                        .min_w_0()
                                        .truncate(),
                                    )
                                    .child(
                                        button(
                                            "reveal-saved-gallery-image",
                                            "Show in folder",
                                            Some(Icon::Arrow),
                                            false,
                                        )
                                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                                    )
                            }
                        })
                    })
                    .into_any_element()
            }
            Mode::Extract(draft) => v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    h_flex()
                        .p_3()
                        .gap_2()
                        .flex_shrink_0()
                        .child(title(name.to_owned(), 15.).flex_1().min_w_0().truncate())
                        .child(self.gallery_zoom(viewer, cx))
                        .child(self.gallery_cancel(cx)),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .items_stretch()
                        .child(self.gallery_image(photo, viewer, cx))
                        .child(self.marriage_record_form(draft, cx).mr_3().mb_3()),
                )
                .into_any_element(),
            Mode::Transfer(destination) => match viewer.owner {
                GalleryOwner::Person(id) => self
                    .gallery_destination_form(id, destination, name, photo, cx)
                    .into_any_element(),
                GalleryOwner::Source(_) => div().into_any_element(),
            },
            Mode::Edit(fields) => v_flex()
                .id("gallery-details-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .p_5()
                .gap_3()
                .child(title("Edit image details", 17.))
                .child(field_label("Title", field(&fields.title, None)))
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            field_label("Date", field(&fields.date, Some(Icon::Calendar)))
                                .flex_1()
                                .min_w_0(),
                        )
                        .child(
                            field_label("Place", field(&fields.place, Some(Icon::Pin)))
                                .flex_1()
                                .min_w_0(),
                        ),
                )
                .child(field_label("Caption", Textarea::new(&fields.caption)))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(self.gallery_cancel(cx))
                        .child(button("gallery-save", "Save details", None, true).on_click(
                            cx.listener(|app, _, window, cx| app.save_gallery_details(window, cx)),
                        )),
                )
                .into_any_element(),
            Mode::Remove => v_flex()
                .p_5()
                .gap_4()
                .child(title("Remove image?", 17.))
                .child(label(
                    format!("Remove “{name}” from {}?", collection.name),
                    13.,
                    SECONDARY,
                ))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(self.gallery_cancel(cx))
                        .child(
                            button("gallery-confirm-remove", "Remove image", None, true).on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.remove_gallery_item(window, cx)
                                }),
                            ),
                        ),
                )
                .into_any_element(),
        };
        v_flex()
            .id("gallery-viewer")
            .flex_1()
            .min_h_0()
            .when_some(viewer.error.as_ref(), |pane, error| {
                pane.child(div().px_4().pt_2().child(label(error.clone(), 13., ACCENT)))
            })
            .child(body)
            .into_any_element()
    }

    fn gallery_cancel(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        button("gallery-cancel", "Cancel", None, false)
            .on_click(cx.listener(|app, _, window, cx| app.finish_gallery_edit(window, cx)))
    }

    fn gallery_zoom(&self, viewer: &GalleryViewer, cx: &mut Context<Self>) -> Stateful<Div> {
        button(
            "gallery-zoom",
            if viewer.full_size { "Fit" } else { "100%" },
            None,
            false,
        )
        .aria_label(if viewer.full_size {
            "Fit photo to window"
        } else {
            "View actual pixels"
        })
        .on_click(cx.listener(|app, _, _, cx| {
            if let Some(viewer) = app.gallery_viewer() {
                viewer.full_size = !viewer.full_size;
                viewer.scroll.set_offset(Point::default());
                viewer.drag = None;
                cx.notify();
            }
        }))
    }

    fn gallery_evidence_pane(&self, evidence: &GalleryEvidence, cx: &mut Context<Self>) -> Div {
        let query = search_key(&evidence.query.read(cx).value());
        let terms: Vec<_> = query.split_whitespace().collect();
        let visible = || {
            evidence
                .rows
                .iter()
                .filter(|row| terms.iter().all(|word| row.search.contains(word)))
        };
        let count = visible().count();
        v_flex()
            .w(px(288.))
            .flex_shrink_0()
            .min_h_0()
            .gap_2()
            .mr_3()
            .mb_3()
            .child(title("Citations for this source", 14.))
            .child(field(&evidence.query, Some(Icon::Search)))
            .child(
                v_flex()
                    .id("gallery-source-citations")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_2()
                    .when(count == 0, |list| {
                        list.child(label(
                            if query.is_empty() {
                                "No citations yet"
                            } else {
                                "No matching citations"
                            },
                            12.,
                            SECONDARY,
                        ))
                    })
                    .children(visible().take(evidence.limit).enumerate().filter_map(
                        |(index, row)| {
                            let usage = &row.usage;
                            let (target, cite_index) = (usage.target, usage.index);
                            let citation = self.family().citation_at(target, cite_index)?;
                            Some(
                                v_flex()
                                    .gap_1()
                                    .p_2()
                                    .rounded(px(7.))
                                    .bg(rgb(BASE))
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .justify_between()
                                            .child(
                                                title(row.people.clone(), 13.).flex_1().min_w_0(),
                                            )
                                            .when_some(
                                                citation_web_button(
                                                    ("gallery-citation-web", index),
                                                    citation,
                                                    self.family().source(citation.source),
                                                ),
                                                |row, link| row.child(link),
                                            )
                                            .child(
                                                icon_button(
                                                    ("gallery-edit-citation", index),
                                                    Icon::Edit,
                                                    format!(
                                                        "Edit {} citation for {}",
                                                        usage.fact, row.people
                                                    ),
                                                )
                                                .flex_shrink_0()
                                                .on_click(cx.listener(
                                                    move |app, _, window, cx| {
                                                        app.open_citation(
                                                            target,
                                                            Some(cite_index),
                                                            window,
                                                            cx,
                                                        )
                                                    },
                                                )),
                                            ),
                                    )
                                    .child(label(usage.fact.clone(), 12., SECONDARY))
                                    .when(!usage.locator.is_empty(), |card| {
                                        card.child(label(usage.locator.clone(), 12., SECONDARY))
                                    })
                                    .when(!citation.transcription.is_empty(), |card| {
                                        card.child(field_label(
                                            "Transcription",
                                            label(citation.transcription.clone(), 12., TEXT),
                                        ))
                                    })
                                    .when(!citation.note.is_empty(), |card| {
                                        card.child(field_label(
                                            "Research note",
                                            label(citation.note.clone(), 12., SECONDARY),
                                        ))
                                    }),
                            )
                        },
                    ))
                    .when(count > evidence.limit, |list| {
                        list.child(
                            button("gallery-more-citations", "Show more", None, false).on_click(
                                cx.listener(|app, _, _, cx| {
                                    if let Some(evidence) = app
                                        .gallery_viewer()
                                        .and_then(|viewer| viewer.evidence.as_mut())
                                    {
                                        evidence.limit =
                                            evidence.limit.saturating_add(EVIDENCE_PAGE);
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                    }),
            )
    }

    fn gallery_image(
        &self,
        photo: &Portrait,
        viewer: &GalleryViewer,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("gallery-image")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .mx_3()
            .mb_3()
            .bg(rgb(BASE))
            .rounded(px(7.))
            .when(!viewer.full_size, |box_| {
                box_.overflow_hidden().child(
                    img(photo.image())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
            })
            .when(viewer.full_size, |box_| {
                let (width, height) = photo.dimensions();
                box_.overflow_scroll()
                    .track_scroll(&viewer.scroll)
                    .cursor_move()
                    .child(
                        img(photo.image())
                            .w(px(width as f32))
                            .h(px(height as f32))
                            .flex_shrink_0(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, event: &MouseDownEvent, _, _| {
                            if let Some(viewer) = app.gallery_viewer() {
                                viewer.drag = Some((event.position, viewer.scroll.offset()));
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                        if let Some(viewer) = app.gallery_viewer()
                            && let Some((origin, start)) = viewer.drag
                            && event.pressed_button == Some(MouseButton::Left)
                        {
                            let offset = start + event.position - origin;
                            let limit = viewer.scroll.max_offset();
                            viewer.scroll.set_offset(point(
                                offset.x.clamp(-limit.x, px(0.)),
                                offset.y.clamp(-limit.y, px(0.)),
                            ));
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|app, _, _, _| {
                            if let Some(viewer) = app.gallery_viewer() {
                                viewer.drag = None;
                            }
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|app, _, _, _| {
                            if let Some(viewer) = app.gallery_viewer() {
                                viewer.drag = None;
                            }
                        }),
                    )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::image_filename;

    #[test]
    fn image_export_suggestions_keep_titles_safe_and_readable() {
        assert_eq!(
            image_filename("Scan", "Église/Bristol (1914)"),
            "Scan - Église Bristol 1914.jpg"
        );
        assert_eq!(image_filename("Photo", "..\\"), "Photo.jpg");
        assert_eq!(image_filename("Portrait", "NUL"), "Portrait - NUL.jpg");
        assert!(image_filename("Photo", &"𐐀".repeat(100)).len() < 255);
    }
}
