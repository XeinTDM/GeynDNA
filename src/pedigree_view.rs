use gpui::{prelude::*, *};
use gpui_base::{h_flex, v_flex};

use crate::{
    Geyn,
    life::TimelineFilter,
    model::{Person, PersonId, Relative, RelativeKind},
    pedigree::{CARD_HEIGHT, CARD_WIDTH, Entry, Node, Pedigree},
    profile::ProfileTab,
    relationships::ParentKind,
    ui::*,
    views::HEADER,
};

const INITIAL_DEPTH: usize = 2;
const MAX_DEPTH: usize = 5;
const CONTROLS: f32 = 55.;

fn chart_viewport(window: &Window) -> Size<Pixels> {
    let mut area = window.viewport_size();
    area.height = (area.height - px(HEADER + CONTROLS)).max(px(1.));
    area
}

pub struct PedigreeView {
    root: PersonId,
    profile_depth: usize,
    origin_tab: ProfileTab,
    origin_filter: TimelineFilter,
    depth: usize,
    revision: u64,
    chart: Pedigree,
    scroll: ScrollHandle,
    zoom: f32,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
}

impl PedigreeView {
    pub fn root(&self) -> PersonId {
        self.root
    }

    fn center(&self, window: &Window) {
        let available = f32::from(chart_viewport(window).height);
        let center = (self.chart.nodes[0].y + CARD_HEIGHT / 2.) * self.zoom;
        let maximum = (self.chart.height * self.zoom - available).max(0.);
        self.scroll.set_offset(point(
            px(0.),
            px(-(center - available / 2.).clamp(0., maximum)),
        ));
    }

    fn pan_to(&self, offset: Point<Pixels>) {
        let max = self.scroll.max_offset();
        self.scroll.set_offset(point(
            offset.x.clamp(-max.x, px(0.)),
            offset.y.clamp(-max.y, px(0.)),
        ));
    }
}

impl Geyn {
    pub fn pedigree_active(&self) -> bool {
        self.pedigree
            .as_ref()
            .is_some_and(|view| view.profile_depth == self.profile_history.len())
    }

    pub fn profile_returns_to_pedigree(&self) -> bool {
        self.pedigree
            .as_ref()
            .is_some_and(|view| view.profile_depth + 1 == self.profile_history.len())
    }

    pub fn show_pedigree(&mut self, root: PersonId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chart) = Pedigree::new(self.family(), root, INITIAL_DEPTH) else {
            return;
        };
        let view = PedigreeView {
            root,
            profile_depth: self.profile_history.len(),
            origin_tab: self.profile_tab,
            origin_filter: self.profile_filter.clone(),
            depth: INITIAL_DEPTH,
            revision: self.family_revision,
            chart,
            scroll: ScrollHandle::new(),
            zoom: 1.,
            drag: None,
        };
        view.center(window);
        self.tree_review = None;
        self.panel = None;
        self.profile_forward.clear();
        self.pedigree = Some(view);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn leave_pedigree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.pedigree.take() {
            self.profile_forward.clear();
            self.profile_tab = view.origin_tab;
            self.profile_filter = view.origin_filter;
            self.panel = None;
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn refresh_pedigree(&mut self) {
        let Some(view) = &self.pedigree else { return };
        if view.revision != self.family_revision {
            let chart = Pedigree::new(self.family(), view.root, view.depth);
            if let Some(chart) = chart
                && let Some(view) = &mut self.pedigree
            {
                view.chart = chart;
                view.revision = self.family_revision;
            } else {
                self.pedigree = None;
            }
        }
    }

    fn focus_pedigree_person(&mut self, id: PersonId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = &self.pedigree else { return };
        let chart = Pedigree::new(self.family(), id, view.depth);
        if let Some(chart) = chart
            && let Some(view) = &mut self.pedigree
        {
            view.root = id;
            view.chart = chart;
            view.revision = self.family_revision;
            view.center(window);
            cx.notify();
        }
    }

    fn step_pedigree(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = &self.pedigree else { return };
        let depth = view.depth.saturating_add_signed(by).clamp(1, MAX_DEPTH);
        let chart = Pedigree::new(self.family(), view.root, depth);
        if let Some(chart) = chart
            && let Some(view) = &mut self.pedigree
        {
            view.depth = depth;
            view.chart = chart;
            view.revision = self.family_revision;
            view.center(window);
            cx.notify();
        }
    }

    fn zoom_pedigree(&mut self, factor: f32, window: &Window, cx: &mut Context<Self>) {
        if let Some(view) = &mut self.pedigree {
            let previous = view.zoom;
            view.zoom = (view.zoom * factor).clamp(0.6, 1.5);
            let area = chart_viewport(window);
            let center = point(area.width / 2., area.height / 2.);
            let offset = center + (view.scroll.offset() - center) * (view.zoom / previous);
            let limit_x = (px(view.chart.width * view.zoom) - area.width).max(px(0.));
            let limit_y = (px(view.chart.height * view.zoom) - area.height).max(px(0.));
            view.scroll.set_offset(point(
                offset.x.clamp(-limit_x, px(0.)),
                offset.y.clamp(-limit_y, px(0.)),
            ));
            cx.notify();
        }
    }

    pub fn navigate_pedigree_keyboard(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = &self.pedigree else { return };
        let delta = match event.keystroke.key.as_str() {
            "left" => point(px(85.), px(0.)),
            "right" => point(px(-85.), px(0.)),
            "up" => point(px(0.), px(85.)),
            "down" => point(px(0.), px(-85.)),
            "home" => {
                view.center(window);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        view.pan_to(view.scroll.offset() + delta);
        cx.notify();
        cx.stop_propagation();
    }

    fn stop_pedigree_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &mut self.pedigree
            && view.drag.take().is_some()
        {
            cx.notify();
        }
    }

    pub fn pedigree_page(&self, view: &PedigreeView, cx: &mut Context<Self>) -> Div {
        let Some(root) = self.family().get(view.root) else {
            return div();
        };
        let zoom = view.zoom;
        let mut lines = [Vec::new(), Vec::new(), Vec::new()];
        for child in &view.chart.nodes {
            for &index in &child.parents {
                let parent = &view.chart.nodes[index];
                let kind = match parent.entry {
                    Entry::Missing { .. } => 0,
                    _ if parent.kind == ParentKind::Unspecified
                        || parent.kind == ParentKind::Biological =>
                    {
                        1
                    }
                    _ => 2,
                };
                lines[kind].push((
                    child.x + CARD_WIDTH,
                    child.y + CARD_HEIGHT / 2.,
                    parent.x,
                    parent.y + CARD_HEIGHT / 2.,
                ));
            }
        }
        let chart = div()
            .relative()
            .w(px(view.chart.width * zoom))
            .h(px(view.chart.height * zoom))
            .flex_shrink_0()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let at = |x: f32, y: f32| bounds.origin + point(px(x * zoom), px(y * zoom));
                        for (links, color) in lines.into_iter().zip([0x3A3A3A, 0x686868, RUST]) {
                            if links.is_empty() {
                                continue;
                            }
                            let mut path = PathBuilder::stroke(px(1.25));
                            for (x, y, next_x, next_y) in links {
                                let middle = (x + next_x) / 2.;
                                path.move_to(at(x, y));
                                path.line_to(at(middle, y));
                                path.line_to(at(middle, next_y));
                                path.line_to(at(next_x, next_y));
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(color));
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(view.chart.nodes.iter().enumerate().map(|(index, node)| {
                let card = match node.entry {
                    Entry::Person { id, .. } => self.family().get(id).map_or_else(
                        || div().into_any_element(),
                        |person| {
                            self.pedigree_card(person, index, view.root == id, node, zoom, cx)
                                .into_any_element()
                        },
                    ),
                    Entry::Missing { child } => {
                        let name = self
                            .family()
                            .get(child)
                            .map_or("person", |person| person.name.as_str());
                        button(
                            ("pedigree-add-parent", index),
                            "Add parent",
                            Some(Icon::Plus),
                            false,
                        )
                        .aria_label(format!("Add parent for {name}"))
                        .w_full()
                        .h_full()
                        .bg(rgb(BASE))
                        .border_color(rgb(LINE))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.open_relative(
                                Relative {
                                    person: child,
                                    kind: RelativeKind::Parent,
                                },
                                window,
                                cx,
                            );
                        }))
                        .into_any_element()
                    }
                };
                div()
                    .absolute()
                    .left(px(node.x * zoom))
                    .top(px(node.y * zoom))
                    .w(px(CARD_WIDTH * zoom))
                    .h(px(CARD_HEIGHT * zoom))
                    .child(card)
            }));
        v_flex()
            .flex_1()
            .min_h_0()
            .bg(rgb(BASE))
            .child(
                h_flex()
                    .h(px(CONTROLS))
                    .flex_shrink_0()
                    .gap_3()
                    .px_4()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(title(root.name.clone(), 17.).flex_1().min_w_0().truncate())
                    .when(view.depth > 1, |row| {
                        row.child(
                            icon_button("pedigree-fewer", Icon::Minus, "Show fewer generations")
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.step_pedigree(-1, window, cx)
                                })),
                        )
                    })
                    .child(label(
                        format!("{} generations", view.depth + 1),
                        12.,
                        SECONDARY,
                    ))
                    .when(view.chart.can_expand && view.depth < MAX_DEPTH, |row| {
                        row.child(
                            icon_button("pedigree-more", Icon::Plus, "Show another generation")
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.step_pedigree(1, window, cx)
                                })),
                        )
                    })
                    .child(div().h(px(22.)).w(px(1.)).bg(rgb(LINE)))
                    .child(
                        icon_button("pedigree-zoom-out", Icon::Minus, "Zoom out").on_click(
                            cx.listener(|app, _, window, cx| {
                                app.zoom_pedigree(1. / 1.2, window, cx)
                            }),
                        ),
                    )
                    .child(label(format!("{:.0}%", zoom * 100.), 12., SECONDARY))
                    .child(
                        icon_button("pedigree-zoom-in", Icon::Plus, "Zoom in").on_click(
                            cx.listener(|app, _, window, cx| app.zoom_pedigree(1.2, window, cx)),
                        ),
                    )
                    .child(
                        icon_button("pedigree-center", Icon::Fit, "Center on focus person")
                            .on_click(cx.listener(|app, _, window, cx| {
                                if let Some(view) = &app.pedigree {
                                    view.center(window);
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .id("pedigree-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_scroll()
                    .track_scroll(&view.scroll)
                    .cursor(if view.drag.is_some() {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, event: &MouseDownEvent, _, cx| {
                            if let Some(view) = &mut app.pedigree {
                                view.drag = Some((event.position, view.scroll.offset()));
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                        if let Some(view) = &app.pedigree
                            && let Some((origin, start)) = view.drag
                            && event.pressed_button == Some(MouseButton::Left)
                        {
                            view.pan_to(start + event.position - origin);
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|app, _, _, cx| app.stop_pedigree_drag(cx)),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|app, _, _, cx| app.stop_pedigree_drag(cx)),
                    )
                    .child(chart),
            )
    }

    fn pedigree_card(
        &self,
        person: &Person,
        index: usize,
        root: bool,
        node: &Node,
        zoom: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = person.id;
        let relation = node.kind;
        let repeated = matches!(node.entry, Entry::Person { repeated: true, .. });
        let mut details = person.lifespan();
        if relation != ParentKind::Unspecified {
            details = format!("{} · {details}", relation.label());
        }
        if repeated {
            details = format!("Shared ancestor · {details}");
        }
        let content = h_flex()
            .id(("pedigree-card", index))
            .role(Role::Button)
            .tab_stop(true)
            .aria_label(format!("Open {} · {details}", person.name))
            .h_full()
            .flex_1()
            .min_w_0()
            .px(px(8. * zoom))
            .gap(px(7. * zoom))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(SURFACE)))
            .focus(|style| style.bg(rgb(TINT)))
            .child(person_avatar(person, 38. * zoom, root))
            .child(
                v_flex()
                    .gap_1()
                    .min_w_0()
                    .flex_1()
                    .child(title(person.name.clone(), (13. * zoom).max(8.)).truncate())
                    .child(
                        label(
                            details,
                            (11. * zoom).max(7.),
                            if repeated { ACCENT } else { SECONDARY },
                        )
                        .truncate(),
                    ),
            )
            .on_click(cx.listener(move |app, _, window, cx| app.open_profile(id, window, cx)));
        #[cfg(all(test, target_os = "windows"))]
        let content = content.child(crate::windows_ui_tests::target(format!(
            "pedigree-card-{index}"
        )));
        h_flex()
            .id(("pedigree-card-shell", index))
            .size_full()
            .gap_1()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(if root { ACCENT } else { LINE }))
            .bg(rgb(if root { TINT } else { PANEL }))
            .block_mouse_except_scroll()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |app, event: &MouseDownEvent, window, cx| {
                    app.open_card_menu(id, event.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(content)
            .when(!root, |row| {
                row.child(
                    icon_button(
                        ("pedigree-focus", index),
                        Icon::Arrow,
                        format!("View {}’s ancestors", person.name),
                    )
                    .size(px(27. * zoom))
                    .mr_1()
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.focus_pedigree_person(id, window, cx)
                    })),
                )
            })
    }
}
