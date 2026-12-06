use crate::{Geyn, model::Person, photo::Portrait};
use gpui::{prelude::*, *};
use gpui_base::input::InputState;
use gpui_base::{Input, h_flex, v_flex};

pub const BASE: u32 = 0x121212;
pub const PANEL: u32 = 0x1B1B1A;
pub const SURFACE: u32 = 0x252524;
pub const LINE: u32 = 0x3B3B38;
pub const TEXT: u32 = 0xF1EEE7;
pub const SECONDARY: u32 = 0xC6C1B8;
pub const MUTED: u32 = 0xA6A39C;
pub const ACCENT: u32 = 0xE19861;
pub const TINT: u32 = 0x32271F;
pub const RUST: u32 = 0x98633F;

const SERIF: &str = if cfg!(target_os = "linux") {
    "DejaVu Serif"
} else {
    "Georgia"
};

pub fn label(text: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(crate::settings::text_size(size))
        .text_color(rgb(color))
        .child(text.into())
}

pub fn eyebrow(text: impl Into<SharedString>) -> Div {
    label(text, 11., MUTED).font_weight(FontWeight::SEMIBOLD)
}

pub fn title(text: impl Into<SharedString>, size: f32) -> Div {
    label(text, size, TEXT).font_weight(FontWeight::SEMIBOLD)
}

pub fn serif_title(text: impl Into<SharedString>, size: f32) -> Div {
    label(text, size, TEXT).font_family(SERIF)
}

pub fn accent_alpha(alpha: u8) -> Rgba {
    rgba((ACCENT << 8) | u32::from(alpha))
}

#[derive(Clone, Copy)]
pub enum Icon {
    Tree,
    Search,
    Plus,
    Minus,
    Fit,
    Overview,
    Document,
    Image,
    Info,
    Person,
    Edit,
    ChevronDown,
    Check,
    More,
    Arrow,
    Back,
    Close,
    Pin,
    Calendar,
    Bookmark,
    Tag,
    RotateLeft,
    RotateRight,
}

pub fn icon(kind: Icon, size: f32, color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let paths: &[&[(f32, f32)]] = match kind {
                Icon::Tree => &[
                    &[(8., 1.5), (10., 3.1), (8., 5.), (6., 3.1), (8., 1.5)],
                    &[(8., 5.), (8., 8.), (3.2, 8.), (3.2, 11.)],
                    &[(8., 8.), (12.8, 8.), (12.8, 11.)],
                    &[(1.5, 11.), (5., 11.), (5., 14.5), (1.5, 14.5), (1.5, 11.)],
                    &[
                        (11., 11.),
                        (14.5, 11.),
                        (14.5, 14.5),
                        (11., 14.5),
                        (11., 11.),
                    ],
                ],
                Icon::Search => &[&[
                    (10.2, 10.2),
                    (8.2, 11.1),
                    (5.5, 11.1),
                    (3.4, 9.5),
                    (2.6, 7.2),
                    (3.3, 4.7),
                    (5.5, 3.),
                    (8.2, 3.),
                    (10.3, 4.7),
                    (11.2, 7.2),
                    (10.2, 10.2),
                    (13.8, 13.8),
                ]],
                Icon::Plus => &[&[(3., 8.), (13., 8.)], &[(8., 3.), (8., 13.)]],
                Icon::Minus => &[&[(3., 8.), (13., 8.)]],
                Icon::Fit => &[
                    &[(2.5, 6.), (2.5, 2.5), (6., 2.5)],
                    &[(10., 2.5), (13.5, 2.5), (13.5, 6.)],
                    &[(13.5, 10.), (13.5, 13.5), (10., 13.5)],
                    &[(6., 13.5), (2.5, 13.5), (2.5, 10.)],
                ],
                Icon::Overview => &[
                    &[(2., 3.), (14., 3.), (14., 13.), (2., 13.), (2., 3.)],
                    &[(8., 7.), (12., 7.), (12., 11.), (8., 11.), (8., 7.)],
                ],
                Icon::Document => &[
                    &[
                        (3., 1.5),
                        (9., 1.5),
                        (13., 5.5),
                        (13., 14.5),
                        (3., 14.5),
                        (3., 1.5),
                    ],
                    &[(9., 1.5), (9., 5.5), (13., 5.5)],
                    &[(5.5, 8.5), (10.5, 8.5)],
                    &[(5.5, 11.5), (10.5, 11.5)],
                ],
                Icon::Image => &[
                    &[(2., 3.), (14., 3.), (14., 13.), (2., 13.), (2., 3.)],
                    &[(2., 11.), (6., 7.), (9., 10.), (11., 8.), (14., 11.)],
                    &[(10.5, 5.5), (11.5, 5.5)],
                ],
                Icon::Info => &[
                    &[
                        (8., 1.8),
                        (12.3, 3.7),
                        (14.2, 8.),
                        (12.3, 12.3),
                        (8., 14.2),
                        (3.7, 12.3),
                        (1.8, 8.),
                        (3.7, 3.7),
                        (8., 1.8),
                    ],
                    &[(8., 7.3), (8., 11.3)],
                    &[(8., 5.), (8.05, 5.)],
                ],
                Icon::Person => &[
                    &[
                        (8., 2.),
                        (9.8, 2.7),
                        (10.6, 4.5),
                        (9.8, 6.3),
                        (8., 7.),
                        (6.2, 6.3),
                        (5.4, 4.5),
                        (6.2, 2.7),
                        (8., 2.),
                    ],
                    &[
                        (2.8, 13.5),
                        (3.4, 11.3),
                        (5.1, 9.8),
                        (10.9, 9.8),
                        (12.6, 11.3),
                        (13.2, 13.5),
                    ],
                ],
                Icon::Edit => &[
                    &[
                        (2.8, 13.2),
                        (3.5, 9.8),
                        (11.2, 2.2),
                        (13.8, 4.8),
                        (6.2, 12.5),
                        (2.8, 13.2),
                    ],
                    &[(9.6, 3.8), (12.2, 6.4)],
                ],
                Icon::ChevronDown => &[&[(3.5, 5.5), (8., 10.), (12.5, 5.5)]],
                Icon::Arrow => &[&[(5.5, 3.5), (10., 8.), (5.5, 12.5)]],
                Icon::Back => &[
                    &[(7., 3.8), (2.8, 8.), (7., 12.2)],
                    &[(2.8, 8.), (13.5, 8.)],
                ],
                Icon::More => &[
                    &[(3., 8.), (4.1, 8.)],
                    &[(7.45, 8.), (8.55, 8.)],
                    &[(11.9, 8.), (13., 8.)],
                ],
                Icon::Check => &[&[(3.5, 8.), (6.6, 11.1), (12.8, 4.9)]],
                Icon::Close => &[&[(4., 4.), (12., 12.)], &[(12., 4.), (4., 12.)]],
                Icon::Pin => &[
                    &[
                        (8., 14.),
                        (3.9, 8.4),
                        (3.5, 6.),
                        (4.5, 3.7),
                        (6.1, 2.6),
                        (9.9, 2.6),
                        (11.5, 3.7),
                        (12.5, 6.),
                        (12.1, 8.4),
                        (8., 14.),
                    ],
                    &[(7.2, 6.2), (8.8, 6.2)],
                ],
                Icon::Bookmark => &[&[
                    (4., 2.5),
                    (12., 2.5),
                    (12., 13.5),
                    (8., 10.6),
                    (4., 13.5),
                    (4., 2.5),
                ]],
                Icon::RotateLeft => &[
                    &[(5., 2.), (2., 5.), (5., 8.)],
                    &[
                        (2., 5.),
                        (9.5, 5.),
                        (12., 6.),
                        (13.5, 8.5),
                        (13., 11.5),
                        (11., 13.5),
                        (7.5, 13.5),
                        (5.5, 12.),
                    ],
                ],
                Icon::RotateRight => &[
                    &[(11., 2.), (14., 5.), (11., 8.)],
                    &[
                        (14., 5.),
                        (6.5, 5.),
                        (4., 6.),
                        (2.5, 8.5),
                        (3., 11.5),
                        (5., 13.5),
                        (8.5, 13.5),
                        (10.5, 12.),
                    ],
                ],
                Icon::Tag => &[
                    &[
                        (2.8, 3.2),
                        (7.4, 3.2),
                        (13.7, 9.5),
                        (9.5, 13.7),
                        (3.2, 7.4),
                        (2.8, 3.2),
                    ],
                    &[(5.6, 5.6), (6.2, 6.2)],
                ],
                Icon::Calendar => &[
                    &[(3., 4.), (13., 4.), (13., 13.2), (3., 13.2), (3., 4.)],
                    &[(3., 7.1), (13., 7.1)],
                    &[(5.6, 2.8), (5.6, 5.)],
                    &[(10.4, 2.8), (10.4, 5.)],
                ],
            };
            let mut path = PathBuilder::stroke(px(size / 11.));
            for points in paths {
                for (index, &(x, y)) in points.iter().enumerate() {
                    let point = bounds.origin + point(px(x * size / 16.), px(y * size / 16.));
                    if index == 0 {
                        path.move_to(point);
                    } else {
                        path.line_to(point);
                    }
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(color));
            }
        },
    )
    .size(px(size))
    .flex_shrink_0()
}

pub fn rule() -> Div {
    div().w_full().h(px(1.)).bg(rgb(LINE)).flex_shrink_0()
}

pub fn dialog_overlay(id: &'static str, cx: &mut Context<Geyn>) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(rgba(0x000000B0))
        .child(
            div()
                .id("dialog-backdrop")
                .absolute()
                .inset_0()
                .on_click(cx.listener(|app, _, window, cx| {
                    app.dismiss_modal(window, cx);
                })),
        )
}

pub fn dialog_surface(
    id: &'static str,
    heading: impl Into<SharedString>,
    width: f32,
) -> Stateful<Div> {
    let surface = v_flex()
        .id(id)
        .role(Role::Dialog)
        .occlude()
        .aria_label(heading)
        .w_full()
        .max_w(px(width))
        .max_h_full()
        .min_h_0()
        .rounded(px(4.))
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(LINE))
        .shadow_lg()
        .overflow_hidden();
    #[cfg(all(test, target_os = "windows"))]
    let surface = surface.child(crate::windows_ui_tests::target(id.into()));
    surface
}

pub fn dialog_header(heading: impl Into<SharedString>) -> Div {
    h_flex()
        .flex_shrink_0()
        .min_h(px(48.))
        .gap_3()
        .px_5()
        .pt_3()
        .child(serif_title(heading, 23.).flex_1().min_w_0())
}

pub fn dialog_scroll(id: &'static str, content: impl IntoElement) -> Stateful<Div> {
    div().id(id).min_h_0().overflow_y_scroll().child(content)
}

pub fn dialog_footer() -> Div {
    h_flex().flex_shrink_0().flex_wrap().gap_2().px_5().py_3()
}

struct ControlTooltip(SharedString);

impl Render for ControlTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("control-tooltip")
            .role(Role::Tooltip)
            .max_w(px(280.))
            .px_3()
            .py_2()
            .rounded(px(3.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .shadow_md()
            .child(label(self.0.clone(), 12., TEXT))
    }
}

pub fn control_tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| ControlTooltip(text.clone())).into()
}

pub fn button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    symbol: Option<Icon>,
    primary: bool,
) -> Stateful<Div> {
    let text = text.into();
    let id = id.into();
    #[cfg(all(test, target_os = "windows"))]
    let marker = crate::windows_ui_tests::target(id.to_string());
    let color = if primary { 0x21150D } else { TEXT };
    let background = if primary { ACCENT } else { PANEL };
    let hover = if primary { 0xF0AD78 } else { SURFACE };
    let button = h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(text.clone())
        .tab_stop(true)
        .h(px(36.))
        .px_3()
        .gap_2()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if primary { ACCENT } else { LINE }))
        .bg(rgb(background))
        .cursor_pointer()
        .hover(move |style| style.bg(rgb(hover)))
        .focus(move |style| style.bg(rgb(hover)).border_color(rgb(ACCENT)))
        .focus_visible(move |style| style.border_color(rgb(if primary { TEXT } else { ACCENT })))
        .tooltip(control_tooltip(text.clone()))
        .when_some(symbol, |element, symbol| {
            element.child(icon(symbol, 15., color))
        })
        .child(label(text, 13., color).font_weight(FontWeight::SEMIBOLD));
    #[cfg(all(test, target_os = "windows"))]
    let button = button.child(marker);
    button
}

pub fn icon_button(
    id: impl Into<ElementId>,
    symbol: Icon,
    name: impl Into<SharedString>,
) -> Stateful<Div> {
    let id = id.into();
    let name = name.into();
    #[cfg(all(test, target_os = "windows"))]
    let marker = crate::windows_ui_tests::target(id.to_string());
    let button = h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(name.clone())
        .tab_stop(true)
        .size(px(34.))
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(|style| style.bg(rgb(SURFACE)))
        .focus_visible(|style| style.bg(rgb(TINT)).border_color(rgb(ACCENT)))
        .tooltip(control_tooltip(name))
        .child(icon(symbol, 16., SECONDARY));
    #[cfg(all(test, target_os = "windows"))]
    let button = button.child(marker);
    button
}

pub fn person_avatar(person: &Person, size: f32, selected: bool) -> Div {
    portrait(person.initials(), person.portrait.as_ref(), size, selected).rounded(px(size * 0.18))
}

pub fn framed_avatar(person: &Person, size: f32, mat: f32, selected: bool) -> Div {
    h_flex()
        .size(px(size))
        .flex_shrink_0()
        .justify_center()
        .bg(rgb(if selected { TINT } else { BASE }))
        .border_1()
        .border_color(rgb(if selected { RUST } else { LINE }))
        .child(portrait(
            person.initials(),
            person.portrait.as_ref(),
            size - mat * 2.,
            selected,
        ))
}

pub fn portrait(initials: String, photo: Option<&Portrait>, size: f32, selected: bool) -> Div {
    let (background, foreground) = if selected {
        (TINT, ACCENT)
    } else {
        (SURFACE, SECONDARY)
    };
    h_flex()
        .size(px(size))
        .flex_shrink_0()
        .justify_center()
        .overflow_hidden()
        .bg(rgb(background))
        .when_some(photo, |tile, photo| {
            tile.child(img(photo.image()).size_full().object_fit(ObjectFit::Cover))
        })
        .when(photo.is_none(), |tile| {
            if initials.is_empty() {
                tile.child(icon(Icon::Person, size * 0.35, foreground))
            } else {
                tile.child(label(initials, (size * 0.33).max(8.), foreground).font_family(SERIF))
            }
        })
}
pub fn field(input: &Entity<InputState>, leading: Option<Icon>) -> Div {
    h_flex()
        .min_w_0()
        .w_full()
        .h(px(37.))
        .px_3()
        .gap_2()
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(3.))
        .bg(rgb(BASE))
        .when_some(leading, |element, symbol| {
            element.child(icon(symbol, 15., MUTED))
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(crate::settings::text_size(13.))
                .child(Input::new(input)),
        )
}

pub fn field_label(name: &str, content: impl IntoElement) -> Div {
    v_flex()
        .gap_1()
        .child(label(name.to_owned(), 12., SECONDARY))
        .child(content)
}
