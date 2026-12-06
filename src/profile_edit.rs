use std::collections::{BTreeSet, HashSet};

use gpui::{prelude::*, *};
use gpui_base::{
    FocusTrapElement, Textarea, h_flex,
    input::{InputAccessibility, InputEvent, InputState, TextareaState},
    v_flex,
};

use crate::{
    Geyn,
    life::{DateFilter, EventKey, EventKind, LifeEvent, TimelineFilter, WebLink, is_web_url},
    merge::search_key,
    model::{Citation, CitationScope, Person, PersonId},
    names::{AlternateName, NameKind},
    tags::{PRESET_GROUPS, preset_matches, tag_key},
    ui::*,
};

#[derive(Clone, Copy)]
pub enum ProfileAction {
    SelectEvent,
    Event(EventKind, Option<EventKey>),
    PreferVital(usize),
    FilterTimeline,
    Biography,
    AlternateName(Option<usize>),
    Tags,
    Link(Option<usize>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveProfileAction {
    Save,
    CiteHousehold,
    PreferName,
}

impl ProfileAction {
    fn edit_label(self) -> &'static str {
        match self {
            Self::SelectEvent | Self::Event(_, _) => "timeline edit",
            Self::PreferVital(_) => "preferred record change",
            Self::Biography => "biography edit",
            Self::AlternateName(_) => "alternate name edit",
            Self::Tags => "tag change",
            Self::Link(_) => "web link edit",
            Self::FilterTimeline => "profile edit",
        }
    }
}

pub struct ProfileEditor {
    pub(crate) places_origin: Option<crate::places_view::PlaceRecordReturn>,
    person: PersonId,
    action: ProfileAction,
    first: Entity<InputState>,
    second: Entity<InputState>,
    third: Entity<InputState>,
    note: Entity<TextareaState>,
    partner: Option<PersonId>,
    people_query: Entity<InputState>,
    picking_partner: bool,
    personal_event: bool,
    household: Option<HouseholdSelection>,
    name_kind: NameKind,
    timeline_filter: TimelineFilter,
    error: Option<String>,
    removing: bool,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
}

#[derive(Default)]
struct HouseholdSelection {
    people: BTreeSet<PersonId>,
    open: bool,
}

impl Geyn {
    fn add_timeline_event(&mut self, kind: EventKind, window: &mut Window, cx: &mut Context<Self>) {
        if kind == EventKind::Census
            && let Some(id) = self.current_profile().map(|person| person.id)
        {
            self.open_census_record(id, None, window, cx);
            return;
        }
        let destination = self.current_profile().and_then(|person| {
            (kind.unique() && person.has_primary_event(kind))
                .then_some(EventKey::Additional(person.profile.events.len()))
        });
        self.open_profile_action(ProfileAction::Event(kind, destination), window, cx);
    }

    pub fn open_profile_action(
        &mut self,
        action: ProfileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.is_some()
            || self.citation_editor.is_some()
            || self.file_workflow.is_some()
            || self.merge_dialog.is_some()
            || self.relationship_editor.is_some()
            || self.current_load_error().is_some()
        {
            return;
        }
        let Some(person) = self.current_profile() else {
            return;
        };
        let mut action = action;
        let mut values = [String::new(), String::new(), String::new()];
        let mut note = String::new();
        let mut partner = None;
        let mut personal_event = false;
        let mut name_kind = NameKind::default();
        match action {
            ProfileAction::Event(kind, key) => {
                let key = key.or_else(|| {
                    let primary = EventKey::Primary(kind);
                    person
                        .event(primary)
                        .filter(|event| kind.unique() || event.is_empty())
                        .map(|_| primary)
                });
                action = ProfileAction::Event(kind, key);
                personal_event = matches!(key, Some(EventKey::Additional(_)));
                if key.is_none() && kind.relationship_tag().is_some() {
                    let mut partners = self.family().partners_of(person.id);
                    let first = partners.next();
                    if partners.next().is_none() {
                        partner = first.map(|person| person.id);
                    }
                }
                if let Some(event) = key.and_then(|key| self.family().profile_event(person, key)) {
                    values = [event.title, event.date, event.place];
                    note = event.note;
                }
            }
            ProfileAction::PreferVital(index) => {
                if person
                    .event(EventKey::Additional(index))
                    .is_none_or(|event| !event.kind.unique() || event.is_empty())
                {
                    return;
                }
            }
            ProfileAction::Biography => {
                values[0].clone_from(&person.details.birth_name);
                note.clone_from(&person.notes);
            }
            ProfileAction::AlternateName(Some(index)) => {
                let Some(name) = person.profile.alternate_names.get(index) else {
                    return;
                };
                values[0].clone_from(&name.name);
                values[1].clone_from(&name.detail);
                note.clone_from(&name.note);
                name_kind = name.kind;
            }
            ProfileAction::FilterTimeline => {
                let [from, through] = self.profile_filter.dates.fields();
                values[0] = from;
                values[1] = through;
                values[2].clone_from(&self.profile_filter.query);
            }
            ProfileAction::Link(Some(index)) => {
                let Some(link) = person.profile.links.get(index) else {
                    return;
                };
                values[0].clone_from(&link.title);
                values[1].clone_from(&link.url);
            }
            _ => {}
        }
        let household = match action {
            ProfileAction::Event(kind, key)
                if kind.supports_household()
                    && (key.is_none()
                        || (key == Some(EventKey::Primary(kind))
                            && !person.has_primary_event(kind))) =>
            {
                Some(HouseholdSelection::default())
            }
            _ => None,
        };
        let person = person.id;
        let previous_focus = self.profile_editor.as_ref().map_or_else(
            || window.focused(cx),
            |editor| editor.previous_focus.clone(),
        );
        let [first, second, third] = values;
        let specs = match action {
            ProfileAction::Event(EventKind::Occupation, _) => [
                ("Occupation", "e.g. Carpenter"),
                ("Date", "e.g. 12 MAR 1914"),
                ("Place", "City, region, country"),
            ],
            ProfileAction::Event(kind, _) if kind.relationship_tag().is_some() => [
                ("Type detail", "Optional, e.g. Civil"),
                ("Date", "e.g. 12 MAR 1914"),
                ("Place", "City, region, country"),
            ],
            ProfileAction::Event(_, _) => [
                ("Event name", "e.g. Family reunion"),
                ("Date", "e.g. 12 MAR 1914"),
                ("Place", "City, region, country"),
            ],
            ProfileAction::SelectEvent => [
                ("Search event types", "Search event types…"),
                ("", ""),
                ("", ""),
            ],
            ProfileAction::PreferVital(_) => [("", ""); 3],
            ProfileAction::FilterTimeline => [
                ("From date", "Year or YYYY-MM-DD"),
                ("Through date", "Year or YYYY-MM-DD"),
                ("Search timeline", "Event, place, notes, or citation…"),
            ],
            ProfileAction::Biography => [("Birth name", "Name at birth"), ("", ""), ("", "")],
            ProfileAction::AlternateName(_) => [
                ("Alternate name", "Name as recorded"),
                ("Type detail", "Optional label"),
                ("", ""),
            ],
            ProfileAction::Tags => [
                ("Find or create a tag", "Find or create a tag…"),
                ("", ""),
                ("", ""),
            ],
            ProfileAction::Link(_) => [
                ("Link title", "e.g. Digitized parish register"),
                ("Web address", "https://…"),
                ("", ""),
            ],
        };
        let mut input = |value: String, (label, placeholder): (&'static str, &'static str)| {
            cx.new(|cx| {
                let mut field = InputState::new(window, cx).placeholder(placeholder);
                field.set_value(value, window, cx);
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::TextInput)).with_label(Some(label.into())),
                );
                field
            })
        };
        let has_event_name = !first.is_empty();
        let editor = ProfileEditor {
            places_origin: None,
            person,
            action,
            first: input(first, specs[0]),
            second: input(second, specs[1]),
            third: input(third, specs[2]),
            people_query: input(
                String::new(),
                (
                    if household.is_some() {
                        "Find household members"
                    } else {
                        "Find partner"
                    },
                    "Search by name…",
                ),
            ),
            partner,
            picking_partner: false,
            personal_event,
            household,
            name_kind,
            timeline_filter: self.profile_filter.clone(),
            note: cx.new(|cx| {
                let biography = matches!(action, ProfileAction::Biography);
                let alternate_name = matches!(action, ProfileAction::AlternateName(_));
                let mut field = TextareaState::new(window, cx)
                    .rows(if biography { 6 } else { 3 })
                    .placeholder(if biography {
                        "Write about their life…"
                    } else if alternate_name {
                        "Where was this name recorded?"
                    } else {
                        "What happened?"
                    });
                field.set_value(note, window, cx);
                field.set_accessibility(
                    InputAccessibility::new(Some(Role::MultilineTextInput)).with_label(Some(
                        if biography {
                            "Biography"
                        } else if alternate_name {
                            "Name notes"
                        } else {
                            "Event notes"
                        }
                        .into(),
                    )),
                );
                field
            }),
            error: None,
            removing: false,
            focus: cx.focus_handle(),
            previous_focus,
        };
        match action {
            ProfileAction::PreferVital(_) => editor.focus.focus(window, cx),
            ProfileAction::Event(kind, _)
                if !matches!(kind, EventKind::Custom | EventKind::Occupation)
                    && !has_event_name =>
            {
                editor.second.read(cx).focus_handle(cx).focus(window, cx);
            }
            _ => editor.first.read(cx).focus_handle(cx).focus(window, cx),
        }
        cx.subscribe(&editor.people_query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        if matches!(action, ProfileAction::SelectEvent) {
            cx.subscribe_in(
                &editor.first,
                window,
                |app, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => {
                        let choice = event_search_choice(input.read(cx).value().as_ref());
                        if let Some(kind) = choice {
                            app.add_timeline_event(kind, window, cx);
                        }
                    }
                    _ => {}
                },
            )
            .detach();
        } else if matches!(action, ProfileAction::Tags) {
            cx.subscribe(&editor.first, |app, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(editor) = app.profile_editor.as_mut() {
                        editor.error = None;
                    }
                    cx.notify();
                }
            })
            .detach();
        }
        self.profile_editor = Some(editor);
        cx.notify();
    }

    pub fn close_profile_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.profile_editor.take() {
            if let Some(origin) = editor.places_origin {
                self.restore_place_record(origin, window, cx);
                return;
            }
            if self.resume_review_after_editor(window, cx) {
                return;
            }
            editor
                .previous_focus
                .unwrap_or_else(|| self.focus.clone())
                .focus(window, cx);
            cx.notify();
        }
    }

    pub fn update_profile(
        &mut self,
        id: PersonId,
        description: &'static str,
        update: impl FnOnce(&mut Person) -> Result<(), &'static str>,
    ) -> Result<(), String> {
        let mut person = self
            .family()
            .get(id)
            .cloned()
            .ok_or("This person is no longer in the tree.")?;
        update(&mut person)?;
        let (family, _) = self.family().with_person(person, None)?;
        self.store_family(family, description)
    }

    fn submit_profile_action(
        &mut self,
        save: SaveProfileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &self.profile_editor else {
            return;
        };
        let first = editor.first.read(cx).value().trim().to_owned();
        let second = editor.second.read(cx).value().trim().to_owned();
        let third = editor.third.read(cx).value().trim().to_owned();
        let note = editor.note.read(cx).value().trim().to_owned();
        let id = editor.person;
        let label = editor.action.edit_label();
        let result = match editor.action {
            ProfileAction::SelectEvent => return,
            ProfileAction::FilterTimeline => DateFilter::parse(&first, &second)
                .map(|dates| {
                    self.profile_filter = TimelineFilter {
                        dates,
                        query: third,
                        ..editor.timeline_filter.clone()
                    }
                })
                .map_err(str::to_owned),
            ProfileAction::Event(kind, key) => {
                let historical_place = key
                    .and_then(|key| {
                        self.family()
                            .get(id)
                            .and_then(|person| self.family().profile_event(person, key))
                    })
                    .filter(|event| event.place.trim() == third)
                    .and_then(|event| event.historical_place);
                let event = LifeEvent {
                    kind,
                    title: first,
                    date: second,
                    place: third,
                    historical_place,
                    note,
                    ..LifeEvent::default()
                };
                if kind == EventKind::Custom && event.title.is_empty() {
                    Err("Give the event a name.".into())
                } else if matches!(key, Some(EventKey::Relationship(_)))
                    || (kind.relationship_tag().is_some() && !editor.personal_event)
                {
                    self.family()
                        .with_relationship_event(id, key, editor.partner, Some(event))
                        .map_err(str::to_owned)
                        .and_then(|family| self.store_family(family, label))
                } else if event.is_empty() {
                    Err("Enter a date, place, or note.".into())
                } else if let Some(household) = &editor.household
                    && !household.people.is_empty()
                {
                    let result = self
                        .family()
                        .with_household_event(id, &household.people, event)
                        .map_err(str::to_owned)
                        .and_then(|(family, targets)| {
                            self.store_family(family, "household event")?;
                            Ok(targets)
                        });
                    match result {
                        Ok(targets) if save == SaveProfileAction::CiteHousehold => {
                            self.close_profile_action(window, cx);
                            self.cite_household_events(targets, window, cx);
                            return;
                        }
                        result => result.map(|_| ()),
                    }
                } else {
                    self.update_profile(id, label, |person| {
                        person.set_event(
                            key.unwrap_or(EventKey::Additional(person.profile.events.len())),
                            Some(event),
                        )
                    })
                }
            }
            ProfileAction::PreferVital(index) => self
                .family()
                .with_preferred_vital(id, index)
                .map_err(str::to_owned)
                .and_then(|family| self.store_family(family, label)),
            ProfileAction::Biography => self.update_profile(id, label, |person| {
                person.details.birth_name = first;
                person.notes = note;
                Ok(())
            }),
            ProfileAction::AlternateName(index) => {
                let name = AlternateName {
                    name: first,
                    kind: editor.name_kind,
                    detail: second,
                    note,
                    ..AlternateName::default()
                };
                if save == SaveProfileAction::PreferName
                    && let Some(index) = index
                {
                    self.update_profile(id, "display name change", |person| {
                        person.save_alternate_name(Some(index), name)?;
                        person.prefer_alternate_name(index)
                    })
                } else {
                    self.update_profile(id, label, |person| person.save_alternate_name(index, name))
                }
            }
            ProfileAction::Tags => return,
            ProfileAction::Link(index) => self.update_profile(id, label, |person| {
                if !is_web_url(&second) {
                    return Err("Enter a complete HTTP or HTTPS address.");
                }
                let link = WebLink {
                    title: if first.is_empty() {
                        second.clone()
                    } else {
                        first
                    },
                    url: second,
                };
                if let Some(index) = index {
                    *person
                        .profile
                        .links
                        .get_mut(index)
                        .ok_or("This link is no longer available.")? = link;
                } else {
                    person.profile.links.push(link);
                }
                Ok(())
            }),
        };
        self.finish_profile_action(result, window, cx);
    }

    fn keep_preferred_vital(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.profile_editor else {
            return;
        };
        let ProfileAction::PreferVital(index) = editor.action else {
            return;
        };
        let Some(key) = self.family().pending_vital_conflict(editor.person, index) else {
            return;
        };
        let mut family = self.family().clone();
        family.review_dismissals.push(key);
        let result = self.store_family(family, "review decision");
        self.finish_profile_action(result, window, cx);
    }

    fn change_profile_tag(
        &mut self,
        label: &str,
        custom: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self
            .profile_editor
            .as_ref()
            .filter(|editor| matches!(editor.action, ProfileAction::Tags))
        else {
            return;
        };
        let input = editor.first.clone();
        let key = tag_key(label);
        let result = self.update_profile(editor.person, editor.action.edit_label(), |person| {
            if !custom && person.profile.tags.iter().any(|tag| tag_key(tag) == key) {
                person.profile.tags.retain(|tag| tag_key(tag) != key);
                Ok(())
            } else {
                person.add_tag(label)
            }
        });
        if result.is_ok() && custom {
            input.update(cx, |input, cx| input.set_value("", window, cx));
            input.read(cx).focus_handle(cx).focus(window, cx);
        }
        if let Some(editor) = &mut self.profile_editor {
            editor.error = result.err();
        }
        cx.notify();
    }

    fn remove_profile_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.profile_editor else {
            return;
        };
        if !editor.removing {
            editor.removing = true;
            cx.notify();
            return;
        }
        let id = editor.person;
        let action = editor.action;
        let result = if let ProfileAction::Event(_, Some(EventKey::Relationship(event_index))) =
            action
        {
            self.family()
                .with_relationship_event(id, Some(EventKey::Relationship(event_index)), None, None)
                .map_err(str::to_owned)
                .and_then(|family| self.store_family(family, "timeline edit"))
        } else {
            self.update_profile(id, action.edit_label(), |person| match action {
                ProfileAction::Event(_, Some(key)) => person.set_event(key, None),
                ProfileAction::AlternateName(Some(index)) => person.remove_alternate_name(index),
                ProfileAction::Link(Some(index)) => remove_at(&mut person.profile.links, index),
                _ => Err("This item is no longer available."),
            })
        };
        self.finish_profile_action(result, window, cx);
    }

    fn finish_profile_action(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => self.close_profile_action(window, cx),
            Err(error) => {
                if let Some(editor) = &mut self.profile_editor {
                    editor.error = Some(error);
                    editor.removing = false;
                }
                cx.notify();
            }
        }
    }

    fn household_fields(
        &self,
        editor: &ProfileEditor,
        selection: &HouseholdSelection,
        cx: &mut Context<Self>,
    ) -> Div {
        let caption = if selection.people.is_empty() {
            "Add people".into()
        } else {
            format!("{} selected", selection.people.len())
        };
        let fields = v_flex().gap_2().child(
            h_flex()
                .justify_between()
                .gap_2()
                .child(label("Also record for", 13., SECONDARY))
                .child(
                    button(
                        "event-household",
                        caption,
                        Some(Icon::Person),
                        selection.open,
                    )
                    .on_click(cx.listener(|app, _, window, cx| {
                        if let Some(editor) = &mut app.profile_editor
                            && let Some(selection) = &mut editor.household
                        {
                            selection.open = !selection.open;
                            if selection.open {
                                editor
                                    .people_query
                                    .read(cx)
                                    .focus_handle(cx)
                                    .focus(window, cx);
                            }
                            cx.notify();
                        }
                    })),
                ),
        );
        if !selection.open {
            return fields;
        }
        let family = self.family();
        let Some(anchor) = family.get(editor.person) else {
            return fields;
        };
        let query = search_key(&editor.people_query.read(cx).value());
        let partners: HashSet<_> = family
            .partners_of(anchor.id)
            .map(|person| person.id)
            .collect();
        let mut results: Vec<_> = family
            .people
            .iter()
            .filter(|person| {
                person.id != anchor.id
                    && (selection.people.contains(&person.id)
                        || if query.is_empty() {
                            anchor.parents.contains(&person.id)
                                || person.parents.contains(&anchor.id)
                                || partners.contains(&person.id)
                                || anchor.sibling_relationship(person).is_some()
                        } else {
                            search_key(&person.name).contains(&query)
                        })
            })
            .collect();
        results.sort_by(|left, right| {
            selection
                .people
                .contains(&right.id)
                .cmp(&selection.people.contains(&left.id))
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.id.cmp(&right.id))
        });
        fields
            .child(field(&editor.people_query, Some(Icon::Search)))
            .when(results.is_empty(), |row| {
                row.child(label(
                    if query.is_empty() {
                        "Search the tree for household members."
                    } else {
                        "No people match the name."
                    },
                    12.,
                    MUTED,
                ))
            })
            .child(
                v_flex()
                    .id("event-household-people")
                    .max_h(px(124.))
                    .overflow_y_scroll()
                    .gap_1()
                    .children(results.into_iter().take(selection.people.len() + 40).map(
                        |person| {
                            let id = person.id;
                            let checked = selection.people.contains(&id);
                            let caption = if person.born.is_empty() && person.died.is_empty() {
                                person.name.clone()
                            } else {
                                format!("{} · {}", person.name, person.lifespan())
                            };
                            button(
                                ("event-household-person", id),
                                caption,
                                checked.then_some(Icon::Check),
                                checked,
                            )
                            .aria_label(if checked {
                                format!("Remove {}", person.name)
                            } else {
                                format!("Add {}", person.name)
                            })
                            .w_full()
                            .justify_start()
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    if let Some(editor) = &mut app.profile_editor
                                        && let Some(selection) = &mut editor.household
                                    {
                                        if !selection.people.remove(&id) {
                                            selection.people.insert(id);
                                        }
                                        editor.error = None;
                                        cx.notify();
                                    }
                                },
                            ))
                        },
                    )),
            )
    }

    fn relationship_fields(
        &self,
        editor: &ProfileEditor,
        key: Option<EventKey>,
        cx: &mut Context<Self>,
    ) -> Div {
        let existing_shared = matches!(key, Some(EventKey::Relationship(_)));
        if let Some(EventKey::Relationship(index)) = key
            && let Some(partner) = self.family().relationship_partner(editor.person, index)
        {
            return div().child(label(
                format!("Shared with {}", partner.name),
                13.,
                SECONDARY,
            ));
        }
        let family = self.family();
        let selected = editor.partner.and_then(|id| family.get(id));
        let current: Vec<_> = family
            .partners_of(editor.person)
            .map(|person| person.id)
            .collect();
        let query = editor.people_query.read(cx).value().trim().to_lowercase();
        let mut matches: Vec<_> = family
            .people
            .iter()
            .filter(|person| {
                person.id != editor.person
                    && if query.is_empty() {
                        current.contains(&person.id)
                    } else {
                        person.name.to_lowercase().contains(&query)
                    }
            })
            .collect();
        matches.sort_by_cached_key(|person| {
            (!current.contains(&person.id), person.name.to_lowercase())
        });
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button(
                            "choose-shared-partner",
                            if !editor.personal_event {
                                selected.map_or_else(
                                    || "Choose partner".into(),
                                    |person| person.name.clone(),
                                )
                            } else {
                                "Choose partner".into()
                            },
                            Some(Icon::ChevronDown),
                            !editor.personal_event,
                        )
                        .min_w_0()
                        .flex_1()
                        .on_click(cx.listener(|app, _, window, cx| {
                            if let Some(editor) = &mut app.profile_editor {
                                editor.personal_event = false;
                                editor.picking_partner = !editor.picking_partner;
                                editor.error = None;
                                if editor.picking_partner {
                                    editor
                                        .people_query
                                        .read(cx)
                                        .focus_handle(cx)
                                        .focus(window, cx);
                                }
                                cx.notify();
                            }
                        })),
                    )
                    .when(!existing_shared, |row| {
                        row.child(
                            button(
                                "record-personal-event",
                                "Profile only",
                                None,
                                editor.personal_event,
                            )
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(editor) = &mut app.profile_editor {
                                    editor.personal_event = true;
                                    editor.picking_partner = false;
                                    editor.error = None;
                                    cx.notify();
                                }
                            })),
                        )
                    }),
            )
            .when(
                !editor.personal_event
                    && selected.is_some_and(|person| !current.contains(&person.id)),
                |row| {
                    row.child(label(
                        "Saving also links this person as a partner.",
                        12.,
                        SECONDARY,
                    ))
                },
            )
            .when(editor.picking_partner, |row| {
                row.child(field(&editor.people_query, Some(Icon::Search)))
                    .when(matches.is_empty(), |row| {
                        row.child(label(
                            if query.is_empty() {
                                "Search the tree for a partner."
                            } else {
                                "No people match the name."
                            },
                            12.,
                            MUTED,
                        ))
                    })
                    .child(
                        div()
                            .id("relationship-partner-results")
                            .max_h(px(138.))
                            .overflow_y_scroll()
                            .child(v_flex().gap_1().children(matches.into_iter().take(40).map(
                                |person| {
                                    let id = person.id;
                                    let text = if current.contains(&id) {
                                        person.name.clone()
                                    } else {
                                        format!("Link {}", person.name)
                                    };
                                    button(
                                        ("relationship-partner-result", id),
                                        text,
                                        Some(Icon::Person),
                                        editor.partner == Some(id),
                                    )
                                    .on_click(cx.listener(
                                        move |app, _, window, cx| {
                                            if let Some(editor) = &mut app.profile_editor {
                                                editor.partner = Some(id);
                                                editor.picking_partner = false;
                                                editor.error = None;
                                                editor
                                                    .second
                                                    .read(cx)
                                                    .focus_handle(cx)
                                                    .focus(window, cx);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                },
                            ))),
                    )
            })
    }
    fn profile_tag_picker(&self, editor: &ProfileEditor, cx: &mut Context<Self>) -> Div {
        let Some(person) = self.family().get(editor.person) else {
            return div();
        };
        let search = editor.first.read(cx).value();
        let query = tag_key(&search);
        let terms: Vec<_> = query.split_whitespace().collect();
        let presets = || {
            PRESET_GROUPS
                .iter()
                .flat_map(|(_, tags)| tags.iter().copied())
        };
        let is_preset = |key: &str| presets().any(|label| tag_key(label) == key);
        let assigned: HashSet<_> = person.profile.tags.iter().map(|tag| tag_key(tag)).collect();
        let custom_tags: Vec<_> = person
            .profile
            .tags
            .iter()
            .filter(|tag| {
                let key = tag_key(tag);
                !is_preset(&key) && terms.iter().all(|term| key.contains(term))
            })
            .map(String::as_str)
            .collect();
        let can_create = !query.is_empty() && !is_preset(&query) && !assigned.contains(&query);
        let input = field(&editor.first, Some(Icon::Search));
        #[cfg(all(test, target_os = "windows"))]
        let input = input
            .relative()
            .child(crate::windows_ui_tests::target("profile-tag-search".into()));
        let mut picker = v_flex()
            .gap_3()
            .child(input)
            .when_some(editor.error.clone(), |picker, error| {
                picker.child(label(error, 13., ACCENT))
            });
        for &(heading, labels) in PRESET_GROUPS {
            let found = labels
                .iter()
                .copied()
                .filter(|label| preset_matches(label, &terms))
                .collect::<Vec<_>>();
            if !found.is_empty() {
                picker = picker.child(profile_tag_group(heading, &found, &assigned, cx));
            }
        }
        if !custom_tags.is_empty() {
            picker = picker.child(profile_tag_group(
                "Custom tags",
                &custom_tags,
                &assigned,
                cx,
            ));
        }
        if can_create {
            let name = search.trim().to_owned();
            picker = picker.child(
                h_flex().child(
                    button(
                        "create-profile-tag",
                        "Create custom tag",
                        Some(Icon::Plus),
                        false,
                    )
                    .aria_label(format!("Create custom tag {name}"))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.change_profile_tag(&name, true, window, cx);
                    })),
                ),
            );
        }
        picker
    }

    pub fn profile_overlay(
        &self,
        editor: &ProfileEditor,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let heading = match editor.action {
            ProfileAction::SelectEvent => "Choose an event type",
            ProfileAction::Event(_, _) => "Timeline event",
            ProfileAction::PreferVital(_) => "Choose preferred record",
            ProfileAction::FilterTimeline => "Filter timeline",
            ProfileAction::Biography => "Edit biography and birth name",
            ProfileAction::AlternateName(None) => "Add alternate name",
            ProfileAction::AlternateName(Some(_)) => "Edit alternate name",
            ProfileAction::Tags => "Profile tags",
            ProfileAction::Link(None) => "Add web link",
            ProfileAction::Link(Some(_)) => "Edit web link",
        };
        let mut body = v_flex().p_5().gap_3();
        let mut remove = false;
        let mut submit = Some("Save");
        match editor.action {
            ProfileAction::SelectEvent => {
                submit = None;
                body = body.child(self.event_picker(editor, cx));
            }
            ProfileAction::PreferVital(index) => {
                submit = Some("Use this record");
                body = body.child(self.compare_vital_records(editor.person, index));
            }
            ProfileAction::Event(kind, key) => {
                remove = key
                    .zip(self.family().get(editor.person))
                    .is_some_and(|(key, person)| match key {
                        EventKey::Relationship(index) => {
                            self.family().relationship_event(person.id, index).is_some()
                        }
                        EventKey::Primary(EventKind::Death) if person.profile.deceased => true,
                        _ => person.event(key).is_some_and(|event| !event.is_empty()),
                    });
                let has_event_name = !editor.first.read(cx).value().is_empty();
                let label_text = if kind.unique() && matches!(key, Some(EventKey::Additional(_))) {
                    format!("Alternate {}", kind.label().to_lowercase())
                } else {
                    kind.label().to_owned()
                };
                body = body
                    .child(label(label_text, 14., ACCENT))
                    .when(kind.relationship_tag().is_some(), |body| {
                        body.child(self.relationship_fields(editor, key, cx))
                    })
                    .when(
                        kind == EventKind::Custom
                            || (has_event_name
                                && kind != EventKind::Occupation
                                && kind.relationship_tag().is_none()),
                        |body| body.child(field_label("Event name", field(&editor.first, None))),
                    )
                    .when(kind.relationship_tag().is_some(), |body| {
                        body.child(field_label("Type detail", field(&editor.first, None)))
                    })
                    .when(kind == EventKind::Occupation, |body| {
                        body.child(field_label("Occupation", field(&editor.first, None)))
                    })
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                field_label("Date", field(&editor.second, Some(Icon::Calendar)))
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(
                                field_label("Place", field(&editor.third, Some(Icon::Pin)))
                                    .flex_1()
                                    .min_w_0(),
                            ),
                    )
                    .child(field_label("Notes", Textarea::new(&editor.note)))
                    .when_some(editor.household.as_ref(), |body, selection| {
                        body.child(self.household_fields(editor, selection, cx))
                    });
            }
            ProfileAction::Biography => {
                body = body
                    .child(field_label("Birth name", field(&editor.first, None)))
                    .child(field_label("Biography", Textarea::new(&editor.note)));
            }
            ProfileAction::AlternateName(index) => {
                remove = index.is_some();
                body =
                    body.child(field_label("Name", field(&editor.first, None)))
                        .child(v_flex().gap_2().child(eyebrow("Name type")).child(
                            div().flex().flex_wrap().gap_2().children(
                                NameKind::ALL.into_iter().map(|kind| {
                                    button(
                                        ("alternate-name-kind", kind as usize),
                                        kind.label(),
                                        None,
                                        false,
                                    )
                                    .when(editor.name_kind == kind, |button| {
                                        button.bg(rgb(TINT)).border_color(rgb(RUST))
                                    })
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| {
                                            if let Some(editor) = app.profile_editor.as_mut() {
                                                editor.name_kind = kind;
                                                cx.notify();
                                            }
                                        },
                                    ))
                                }),
                            ),
                        ))
                        .child(field_label("Type detail", field(&editor.second, None)))
                        .child(field_label("Notes", Textarea::new(&editor.note)));
                if editor.removing
                    && let Some(index) = index
                    && self
                        .family()
                        .get(editor.person)
                        .and_then(|person| person.profile.alternate_names.get(index))
                        .is_some_and(|name| !name.citations.is_empty())
                {
                    body = body.child(label(
                        "The citations will stay in Sources as general evidence.",
                        13.,
                        SECONDARY,
                    ));
                }
            }
            ProfileAction::FilterTimeline => {
                submit = Some("Apply filter");
                let search = field(&editor.third, Some(Icon::Search)).relative();
                #[cfg(all(test, target_os = "windows"))]
                let search = search.child(crate::windows_ui_tests::target(
                    "timeline-text-filter".into(),
                ));
                body = body
                    .child(field_label("Search events", search))
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                field_label("From date", field(&editor.first, None))
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(
                                field_label("Through date", field(&editor.second, None))
                                    .flex_1()
                                    .min_w_0(),
                            ),
                    )
                    .child(self.timeline_filter_options(editor, cx));
            }
            ProfileAction::Tags => {
                submit = None;
                body = body.child(self.profile_tag_picker(editor, cx));
            }
            ProfileAction::Link(index) => {
                remove = index.is_some();
                body = body
                    .child(field_label("Link title", field(&editor.first, None)))
                    .child(field_label("Web address", field(&editor.second, None)));
            }
        }
        if editor.removing
            && let ProfileAction::Event(_, Some(key)) = editor.action
            && let Some(person) = self.family().get(editor.person)
            && let Some(event) = self.family().profile_event(person, key)
        {
            let shared = matches!(key, EventKey::Relationship(_));
            let cited = person.event_citation_count(key, &event) > 0;
            if shared && cited {
                body = body.child(label("The event will be removed from its participants’ timelines. Its citations will stay under Sources.", 13., SECONDARY));
            } else if shared {
                body = body.child(label(
                    "The event will be removed from its participants’ timelines.",
                    13.,
                    SECONDARY,
                ));
            } else if cited {
                body = body.child(label(
                    "The citations will stay in Sources as general evidence.",
                    13.,
                    SECONDARY,
                ));
            }
        }
        let managing_tags = matches!(editor.action, ProfileAction::Tags);
        if !managing_tags {
            body = body.when_some(editor.error.clone(), |body, error| {
                body.child(label(error, 13., ACCENT))
            });
        }
        let footer = dialog_footer()
            .when(remove, |row| {
                row.child(
                    button(
                        "remove-profile-item",
                        if editor.removing {
                            "Confirm removal"
                        } else {
                            "Remove"
                        },
                        None,
                        false,
                    )
                    .on_click(
                        cx.listener(|app, _, window, cx| app.remove_profile_item(window, cx)),
                    ),
                )
            })
            .child(div().flex_1())
            .child(
                button(
                    "cancel-profile-action",
                    if managing_tags { "Done" } else { "Cancel" },
                    None,
                    managing_tags,
                )
                .on_click(cx.listener(|app, _, window, cx| app.close_profile_action(window, cx))),
            )
            .when(
                matches!(editor.action, ProfileAction::PreferVital(index)
                    if self.family().pending_vital_conflict(editor.person, index).is_some()),
                |row| {
                    row.child(
                        button("keep-preferred-vital", "Keep current", None, false).on_click(
                            cx.listener(|app, _, window, cx| {
                                app.keep_preferred_vital(window, cx);
                            }),
                        ),
                    )
                },
            )
            .when_some(submit, |row, text| {
                row.child(
                    button("submit-profile-action", text, None, true).on_click(cx.listener(
                        |app, _, window, cx| {
                            app.submit_profile_action(SaveProfileAction::Save, window, cx)
                        },
                    )),
                )
            })
            .when(
                matches!(editor.action, ProfileAction::AlternateName(Some(_))) && !editor.removing,
                |row| {
                    row.child(
                        button("use-display-name", "Use as display name", None, false).on_click(
                            cx.listener(|app, _, window, cx| {
                                app.submit_profile_action(SaveProfileAction::PreferName, window, cx)
                            }),
                        ),
                    )
                },
            )
            .when(
                editor
                    .household
                    .as_ref()
                    .is_some_and(|household| !household.people.is_empty()),
                |row| {
                    row.child(
                        button("save-and-cite-household", "Save and cite", None, false).on_click(
                            cx.listener(|app, _, window, cx| {
                                app.submit_profile_action(
                                    SaveProfileAction::CiteHousehold,
                                    window,
                                    cx,
                                )
                            }),
                        ),
                    )
                },
            );

        dialog_overlay("profile-action-overlay", cx).child(
            dialog_surface("profile-action", heading, 520.)
                .child(dialog_header(heading).child(
                    icon_button("close-profile-action", Icon::Close, "Close dialog").on_click(
                        cx.listener(|app, _, window, cx| app.close_profile_action(window, cx)),
                    ),
                ))
                .child(dialog_scroll("profile-action-scroll", body))
                .child(footer)
                .focus_trap("profile-action-focus", &editor.focus),
        )
    }

    fn compare_vital_records(&self, id: PersonId, index: usize) -> Div {
        let Some(person) = self.family().get(id) else {
            return div();
        };
        let Some(alternate) = person.event(EventKey::Additional(index)) else {
            return div();
        };
        let kind = alternate.kind;
        let Some(preferred) = person.event(EventKey::Primary(kind)) else {
            return div();
        };
        let scope = CitationScope::for_primary(kind);
        let preferred_citations = person
            .citations
            .iter()
            .filter(|citation| Some(citation.scope) == scope)
            .collect::<Vec<_>>();
        let alternate_citations = alternate.citations.iter().collect::<Vec<_>>();
        v_flex().gap_3().child(title(kind.label(), 16.)).child(
            h_flex()
                .items_start()
                .gap_3()
                .child(
                    self.vital_record_summary(
                        "Current preferred",
                        &preferred,
                        &preferred_citations,
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(
                    self.vital_record_summary("Alternate record", &alternate, &alternate_citations)
                        .flex_1()
                        .min_w_0()
                        .border_color(rgb(RUST)),
                ),
        )
    }

    fn vital_record_summary(
        &self,
        heading: &'static str,
        event: &LifeEvent,
        citations: &[&Citation],
    ) -> Div {
        v_flex()
            .gap_2()
            .p_3()
            .rounded(px(7.))
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(LINE))
            .child(eyebrow(heading))
            .child(title(
                if event.date.is_empty() {
                    "Date unknown".into()
                } else {
                    event.date.clone()
                },
                15.,
            ))
            .when(!event.place.is_empty(), |record| {
                record.child(label(event.place.clone(), 13., SECONDARY))
            })
            .when(!event.note.is_empty(), |record| {
                record.child(label(event.note.clone(), 13., SECONDARY))
            })
            .when(!citations.is_empty(), |record| {
                record
                    .child(rule())
                    .children(citations.iter().take(3).filter_map(|citation| {
                        let source = self.family().source(citation.source)?;
                        let text = if citation.locator.is_empty() {
                            source.title.clone()
                        } else {
                            format!("{} · {}", source.title, citation.locator)
                        };
                        Some(label(text, 12., SECONDARY))
                    }))
                    .when(citations.len() > 3, |record| {
                        record.child(label(
                            format!("{} more citations", citations.len() - 3),
                            12.,
                            MUTED,
                        ))
                    })
            })
    }

    fn event_picker(&self, editor: &ProfileEditor, cx: &mut Context<Self>) -> Div {
        let query = search_key(editor.first.read(cx).value().as_ref());
        let person = self.family().get(editor.person);
        let results: Vec<_> = EventKind::ALL
            .into_iter()
            .filter(|kind| event_type_matches(*kind, &query))
            .collect();
        v_flex()
            .gap_4()
            .child(field(&editor.first, Some(Icon::Search)))
            .when(results.is_empty(), |body| {
                body.child(label("No matching event types.", 13., SECONDARY))
            })
            .children(EventGroup::ALL.into_iter().filter_map(|group| {
                let kinds: Vec<_> = results
                    .iter()
                    .copied()
                    .filter(|kind| EventGroup::for_kind(*kind) == group)
                    .collect();
                if kinds.is_empty() {
                    return None;
                }
                Some(
                    v_flex().gap_2().child(eyebrow(group.label())).child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(kinds.into_iter().map(|kind| {
                                let recorded = kind.unique()
                                    && person.is_some_and(|person| person.has_primary_event(kind));
                                let text = if recorded {
                                    format!("Add alternate {}", kind.label().to_lowercase())
                                } else {
                                    kind.label().to_owned()
                                };
                                button(("event-type", kind as usize), text, None, false).on_click(
                                    cx.listener(move |app, _, window, cx| {
                                        app.add_timeline_event(kind, window, cx);
                                    }),
                                )
                            })),
                    ),
                )
            }))
    }

    fn timeline_filter_options(&self, editor: &ProfileEditor, cx: &mut Context<Self>) -> Div {
        let include_family =
            self.profile_tab == crate::profile::ProfileTab::Timeline && self.timeline_family;
        let events = self
            .family()
            .get(editor.person)
            .map(|person| self.family().timeline_entries(person, include_family))
            .unwrap_or_default();
        let filter = &editor.timeline_filter;
        let kinds = EventKind::ALL.into_iter().filter(|kind| {
            Some(*kind) == filter.kind || events.iter().any(|entry| entry.event().kind == *kind)
        });
        v_flex()
            .gap_3()
            .child(
                v_flex().gap_2().child(eyebrow("Event type")).child(
                    div().flex().flex_wrap().gap_2().children(
                        std::iter::once(None)
                            .chain(kinds.map(Some))
                            .enumerate()
                            .map(|(index, kind)| {
                                let label = kind.map_or("All types", EventKind::label);
                                let active = filter.kind == kind;
                                button(
                                    ("timeline-kind", index),
                                    label,
                                    active.then_some(Icon::Check),
                                    false,
                                )
                                .when(active, |button| {
                                    button.bg(rgb(TINT)).border_color(rgb(RUST))
                                })
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if let Some(editor) = app.profile_editor.as_mut() {
                                            editor.timeline_filter.kind = kind;
                                            editor.error = None;
                                            cx.notify();
                                        }
                                    },
                                ))
                            }),
                    ),
                ),
            )
            .child(
                button(
                    "timeline-include-undated",
                    "Include undated in date range",
                    filter.include_undated.then_some(Icon::Check),
                    false,
                )
                .self_start()
                .when(filter.include_undated, |button| {
                    button.bg(rgb(TINT)).border_color(rgb(RUST))
                })
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(editor) = app.profile_editor.as_mut() {
                        editor.timeline_filter.include_undated =
                            !editor.timeline_filter.include_undated;
                        cx.notify();
                    }
                })),
            )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EventGroup {
    Vital,
    Family,
    Ceremonies,
    Work,
    Places,
    Records,
}

impl EventGroup {
    const ALL: [Self; 6] = [
        Self::Vital,
        Self::Family,
        Self::Ceremonies,
        Self::Work,
        Self::Places,
        Self::Records,
    ];

    fn for_kind(kind: EventKind) -> Self {
        use EventKind::*;
        match kind {
            Birth | Death | Burial | Cremation => Self::Vital,
            Baptism | Christening | AdultChristening | Blessing | Confirmation | FirstCommunion
            | Ordination | BarMitzvah | BatMitzvah => Self::Ceremonies,
            Education | Graduation | Employment | Occupation | Military | Retirement => Self::Work,
            Residence | Immigration | Emigration | Naturalization => Self::Places,
            Census | Probate | Will | Custom => Self::Records,
            Adoption | Marriage | Divorce | Engagement | Annulment | DivorceFiling
            | MarriageBanns | MarriageContract | MarriageLicense | MarriageSettlement => {
                Self::Family
            }
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Vital => "Vital events",
            Self::Family => "Family events",
            Self::Ceremonies => "Ceremonies",
            Self::Work => "Education, work & service",
            Self::Places => "Residence & migration",
            Self::Records => "Other records",
        }
    }
}

fn profile_tag_group(
    heading: &str,
    labels: &[&str],
    assigned: &HashSet<String>,
    cx: &mut Context<Geyn>,
) -> Div {
    v_flex().gap_2().child(eyebrow(heading.to_owned())).child(
        h_flex()
            .flex_wrap()
            .gap_2()
            .children(labels.iter().map(|&name| {
                let selected = assigned.contains(&tag_key(name));
                let action_name = name.to_owned();
                button(
                    format!("profile-tag-option-{name}"),
                    name.to_owned(),
                    Some(if selected { Icon::Check } else { Icon::Plus }),
                    false,
                )
                .h(px(30.))
                .aria_toggled(if selected {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .when(selected, |option| {
                    option.bg(rgb(TINT)).border_color(rgb(RUST))
                })
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.change_profile_tag(&action_name, false, window, cx);
                }))
            })),
    )
}

fn event_type_matches(kind: EventKind, query: &str) -> bool {
    let aliases = match kind {
        EventKind::Baptism => "baptized baptised",
        EventKind::Burial => "funeral cemetery interment",
        EventKind::Education => "school college university",
        EventKind::Graduation => "degree diploma",
        EventKind::Employment | EventKind::Occupation => "job work profession",
        EventKind::Residence => "address home lived",
        EventKind::Military => "army navy draft enlistment",
        EventKind::Marriage => "wedding",
        EventKind::MarriageLicense => "licence",
        EventKind::Naturalization => "naturalisation citizenship",
        EventKind::Probate => "estate",
        EventKind::Will => "testament",
        _ => "",
    };
    let keywords = format!("{} {aliases}", search_key(kind.label()));
    query.split_whitespace().all(|word| keywords.contains(word))
}

fn event_search_choice(query: &str) -> Option<EventKind> {
    let query = search_key(query);
    if query.is_empty() {
        return None;
    }
    let exact = EventKind::ALL
        .into_iter()
        .find(|kind| search_key(kind.label()) == query);
    exact.or_else(|| {
        let mut matches = EventKind::ALL
            .into_iter()
            .filter(|kind| event_type_matches(*kind, &query));
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    })
}

fn remove_at<T>(items: &mut Vec<T>, index: usize) -> Result<(), &'static str> {
    if index >= items.len() {
        return Err("This item is no longer available.");
    }
    items.remove(index);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::event_search_choice;
    use crate::life::EventKind;

    #[test]
    fn keyboard_choice_resolves_exact_matches_and_unique_aliases() {
        assert_eq!(event_search_choice("marriage"), Some(EventKind::Marriage));
        assert_eq!(
            event_search_choice("CHRISTENING"),
            Some(EventKind::Christening)
        );
        assert_eq!(event_search_choice("baptised"), Some(EventKind::Baptism));
        assert_eq!(
            event_search_choice("citizenship"),
            Some(EventKind::Naturalization)
        );
        assert_eq!(
            event_search_choice("licence marriage"),
            Some(EventKind::MarriageLicense)
        );
        assert_eq!(event_search_choice("job"), None);
        assert_eq!(event_search_choice(""), None);
        assert_eq!(event_search_choice("rickshaw"), None);
    }
}
