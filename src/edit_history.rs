use std::collections::VecDeque;

use gpui::{Context, Window};

use crate::{
    Geyn,
    lineage::Lineage,
    model::{Family, PersonId},
};

const HISTORY_LIMIT: usize = 12;

#[derive(Clone, Copy)]
pub enum Direction {
    Undo,
    Redo,
}

impl Direction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Undo => "Undo",
            Self::Redo => "Redo",
        }
    }

    fn opposite(self) -> Self {
        match self {
            Self::Undo => Self::Redo,
            Self::Redo => Self::Undo,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Edit {
    Standard(&'static str),
    Merge {
        anchor: PersonId,
        keeper: PersonId,
        removed: PersonId,
        previous_branch: Option<Lineage>,
    },
}

impl Edit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard(label) => label,
            Self::Merge { .. } => "profile merge",
        }
    }
}

#[derive(Default)]
pub struct EditHistory {
    undo: VecDeque<(Family, Edit)>,
    redo: VecDeque<(Family, Edit)>,
}

impl EditHistory {
    fn stack(&self, direction: Direction) -> &VecDeque<(Family, Edit)> {
        match direction {
            Direction::Undo => &self.undo,
            Direction::Redo => &self.redo,
        }
    }

    fn stack_mut(&mut self, direction: Direction) -> &mut VecDeque<(Family, Edit)> {
        match direction {
            Direction::Undo => &mut self.undo,
            Direction::Redo => &mut self.redo,
        }
    }

    pub fn next_edit(&self, direction: Direction) -> Option<Edit> {
        self.stack(direction).back().map(|(_, edit)| *edit)
    }

    pub fn record(&mut self, previous: Family, edit: Edit) {
        self.redo.clear();
        self.undo.push_back((previous, edit));
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.pop_front();
        }
    }

    fn step(&mut self, direction: Direction, previous: Family) {
        if let Some((_, edit)) = self.stack_mut(direction).pop_back() {
            self.stack_mut(direction.opposite())
                .push_back((previous, edit));
        }
    }
}

impl Geyn {
    pub fn can_step_edit_history(&self) -> bool {
        self.editor.is_none()
            && self.profile_editor.is_none()
            && self.citation_editor.is_none()
            && self.relationship_editor.is_none()
            && self.merge_dialog.is_none()
            && self.file_workflow.is_none()
            && !self.gallery_pending
            && self.source_document_pending.is_none()
    }

    pub fn step_edit_history(
        &mut self,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_step_edit_history() {
            return;
        }
        let Some((family, edit)) = self.edit_history.stack(direction).back() else {
            return;
        };
        let edit = *edit;
        let active_branch = self.branch.as_ref().map(|branch| branch.lineage);
        match self.replace_family(family.clone()) {
            Ok(previous) => {
                self.edit_history.step(direction, previous);
                self.restore_edit_navigation(direction, edit, active_branch);
                self.panel = None;
                self.focus.focus(window, cx);
                cx.notify();
            }
            Err(error) => {
                let heading = match direction {
                    Direction::Undo => "Could not undo the tree edit",
                    Direction::Redo => "Could not redo the tree edit",
                };
                self.file_message(heading, error, window, cx);
            }
        }
    }

    fn restore_edit_navigation(
        &mut self,
        direction: Direction,
        edit: Edit,
        active_branch: Option<Lineage>,
    ) {
        if let Edit::Merge {
            anchor,
            keeper,
            removed,
            previous_branch,
        } = edit
        {
            let (before, after) = match direction {
                Direction::Undo => {
                    if let Some(visit) = self.profile_history.last_mut()
                        && visit.person == keeper
                    {
                        visit.person = anchor;
                    }
                    (keeper, removed)
                }
                Direction::Redo => {
                    for visit in &mut self.profile_history {
                        if visit.person == removed {
                            visit.person = keeper;
                        }
                    }
                    (removed, keeper)
                }
            };
            if let Some(branch) = active_branch.filter(|branch| branch.root == before)
                && (matches!(direction, Direction::Redo)
                    || previous_branch.is_some_and(|branch| branch.root == removed))
            {
                self.branch = Lineage {
                    root: after,
                    ..branch
                }
                .layout(self.family());
            }
            self.profile_history.dedup_by_key(|visit| visit.person);
        }
        if active_branch.is_some() && self.branch.is_none() {
            self.viewport.back_to_full_tree();
        }
        self.prune_profile_navigation();
    }

    pub(crate) fn prune_profile_navigation(&mut self) {
        while self
            .profile_history
            .last()
            .is_some_and(|visit| self.family().get(visit.person).is_none())
        {
            let _ = self.pop_profile_visit();
        }
        let live: std::collections::HashSet<_> = self
            .family()
            .people
            .iter()
            .map(|person| person.id)
            .collect();
        self.profile_history
            .retain(|visit| live.contains(&visit.person));
        self.profile_forward
            .retain(|entry| live.contains(&entry.visit.person));
        if self.located_person.is_some_and(|id| !live.contains(&id)) {
            self.located_person = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Person;

    fn revision(id: u64) -> Family {
        Family {
            people: vec![Person {
                id,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn history_replays_in_order_and_discards_redo_after_a_new_edit() {
        let mut history = EditHistory::default();
        let edit = Edit::Standard("test edit");
        for id in 1..=16 {
            history.record(revision(id), edit);
        }
        assert_eq!(history.undo.len(), HISTORY_LIMIT);
        assert_eq!(history.undo.front().unwrap().0.people[0].id, 5);
        history.step(Direction::Undo, revision(17));
        history.step(Direction::Undo, revision(16));
        assert_eq!(history.redo.back().unwrap().0.people[0].id, 16);
        history.step(Direction::Redo, revision(15));
        assert_eq!(history.redo.back().unwrap().0.people[0].id, 17);
        assert_eq!(history.undo.back().unwrap().0.people[0].id, 15);
        history.record(revision(16), edit);
        assert!(history.next_edit(Direction::Redo).is_none());
    }
}
