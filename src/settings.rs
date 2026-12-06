use std::{io, path::Path};

use gpui::{App, DefiniteLength, Window, px, rems};
use gpui_base::{ReduceMotionPreference, set_reduce_motion_preference};
use serde::{Deserialize, Serialize};

use crate::storage;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    #[default]
    Standard,
    Large,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    #[default]
    System,
    Reduced,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub text_size: TextSize,
    pub motion: Motion,
    pub reopen_tree: bool,
    pub restore_view: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            text_size: TextSize::Standard,
            motion: Motion::System,
            reopen_tree: true,
            restore_view: true,
        }
    }
}

impl Settings {
    pub fn load(tree: &Path) -> io::Result<Self> {
        storage::read_or_default(&tree.with_extension("settings.json"))
    }

    pub fn change(tree: &Path, update: impl FnOnce(&mut Self)) -> io::Result<Self> {
        let path = tree.with_extension("settings.json");
        let _lock = storage::lock(&path.with_extension("lock"))?;
        let mut settings: Self = storage::read_or_default(&path)?;
        update(&mut settings);
        storage::save_local_json(&settings, &path, true)?;
        Ok(settings)
    }

    pub fn apply(self, window: &mut Window, cx: &mut App) {
        window.set_rem_size(px(match self.text_size {
            TextSize::Standard => 16.,
            TextSize::Large => 18.,
        }));
        set_reduce_motion_preference(
            match self.motion {
                Motion::System => ReduceMotionPreference::System,
                Motion::Reduced => ReduceMotionPreference::Reduce,
            },
            cx,
        );
        window.refresh();
    }
}

pub fn text_size(pixels_at_default: f32) -> gpui::Rems {
    rems(pixels_at_default / 16.)
}

pub fn line_height(pixels_at_default: f32) -> DefiniteLength {
    text_size(pixels_at_default).into()
}
