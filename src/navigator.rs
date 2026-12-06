use std::{
    collections::{BTreeSet, HashSet},
    rc::Rc,
};

use gpui::{prelude::*, *};

use crate::{
    Geyn,
    graph::Layout,
    model::PersonId,
    ui::{ACCENT, LINE, PANEL, accent_alpha},
};

const WIDTH: f32 = 188.;
const HEIGHT: f32 = 122.;
const RIGHT: f32 = 12.;
const BOTTOM: f32 = 62.;
const INSET: f32 = 9.;

fn scaled_size(bounds: Size<Pixels>, factor: f32) -> Size<Pixels> {
    size(bounds.width * factor, bounds.height * factor)
}

#[derive(Clone, Copy)]
struct OverviewProjection {
    frame: Bounds<Pixels>,
    tree: Bounds<Pixels>,
    viewport: Size<Pixels>,
    scale: f32,
}

impl OverviewProjection {
    fn new(frame: Bounds<Pixels>, tree: Size<Pixels>, viewport: Size<Pixels>) -> Self {
        let interior = frame.inset(px(INSET));
        let scale = (interior.size.width / tree.width).min(interior.size.height / tree.height);
        let size = scaled_size(tree, scale);
        let origin = frame.center() - point(size.width / 2., size.height / 2.);
        Self {
            frame,
            tree: Bounds::new(origin, size),
            viewport,
            scale,
        }
    }

    fn for_window(tree: Size<Pixels>, viewport: Size<Pixels>, window: &Window) -> Self {
        let window_size = window.viewport_size();
        Self::new(
            Bounds::new(
                point(
                    window_size.width - px(WIDTH + RIGHT),
                    window_size.height - px(HEIGHT + BOTTOM),
                ),
                size(px(WIDTH), px(HEIGHT)),
            ),
            tree,
            viewport,
        )
    }

    fn bounds_for(self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds::new(
            self.tree.origin + bounds.origin * self.scale,
            scaled_size(bounds.size, self.scale),
        )
    }

    fn viewport_center(self, pan: Point<Pixels>) -> Point<Pixels> {
        self.tree.center() - pan * self.scale
    }

    fn viewport_outline(self, pan: Point<Pixels>) -> Bounds<Pixels> {
        let size = scaled_size(self.viewport, self.scale);
        let center = self.viewport_center(pan);
        Bounds::new(center - point(size.width / 2., size.height / 2.), size)
    }

    fn pan_at(self, position: Point<Pixels>) -> Point<Pixels> {
        let difference = self.tree.center() - position;
        point(difference.x / self.scale, difference.y / self.scale)
    }
}

pub fn tree_is_clipped(tree: Size<Pixels>, view: Bounds<Pixels>) -> bool {
    let edge = view.origin + point(tree.width, tree.height);
    let tolerance = px(2.);
    view.origin.x < -tolerance
        || view.origin.y < -tolerance
        || edge.x > view.size.width + tolerance
        || edge.y > view.size.height + tolerance
}

pub struct OverviewPreview {
    cards: Rc<[Bounds<Pixels>]>,
    tagged: Rc<[Bounds<Pixels>]>,
    projection: OverviewProjection,
}

impl OverviewPreview {
    pub fn new(layout: &Layout, tags: Option<&HashSet<PersonId>>) -> Self {
        let frame = Bounds::new(Point::default(), size(px(WIDTH), px(HEIGHT)));
        let projection =
            OverviewProjection::new(frame, size(px(layout.width), px(layout.height)), frame.size);
        let mut pixels = BTreeSet::new();
        let mut tagged = BTreeSet::new();
        let cards = layout
            .cards()
            .filter_map(|(id, bounds)| {
                let card = projection.bounds_for(bounds);
                if tags.is_some_and(|tags| tags.contains(&id)) {
                    let center = card.center();
                    tagged.insert((
                        f32::from(center.x).round() as i32,
                        f32::from(center.y).round() as i32,
                    ));
                }
                if card.size.width < px(1.) && card.size.height < px(1.) {
                    let x = f32::from(card.origin.x).floor() as i32;
                    let y = f32::from(card.origin.y).floor() as i32;
                    return pixels.insert((x, y)).then(|| {
                        Bounds::new(point(px(x as f32), px(y as f32)), size(px(1.), px(1.)))
                    });
                }
                Some(Bounds::new(
                    card.origin,
                    size(card.size.width.max(px(1.)), card.size.height.max(px(1.))),
                ))
            })
            .collect::<Vec<_>>()
            .into();
        let tagged = tagged
            .into_iter()
            .map(|(x, y)| {
                Bounds::new(
                    point(px(x as f32 - 1.), px(y as f32 - 1.)),
                    size(px(3.), px(3.)),
                )
            })
            .collect::<Vec<_>>()
            .into();
        Self {
            cards,
            tagged,
            projection,
        }
    }

    fn marker(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let card = self.projection.bounds_for(bounds);
        let size = size(card.size.width.max(px(5.)), card.size.height.max(px(5.)));
        Bounds::new(
            card.center() - point(size.width / 2., size.height / 2.),
            size,
        )
    }
}

impl Geyn {
    pub fn tree_overview(
        &self,
        preview: &OverviewPreview,
        person: Option<Bounds<Pixels>>,
        tree: Size<Pixels>,
        viewport: Size<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let projection = OverviewProjection::for_window(tree, viewport, window);
        let full_outline = projection.viewport_outline(self.viewport.pan);
        let screen = full_outline.intersect(&projection.frame.inset(px(4.)));
        let highlight = person.map(|bounds| preview.marker(bounds));
        let cards = Rc::clone(&preview.cards);
        let tagged = Rc::clone(&preview.tagged);
        let overview = div()
            .id("tree-overview")
            .absolute()
            .right(px(RIGHT))
            .bottom(px(BOTTOM))
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .role(Role::Group)
            .aria_label("Tree overview. Click or drag to pan.")
            .cursor(if self.viewport.overview_drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .block_mouse_except_scroll()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                    let position = event.position;
                    app.drag = None;
                    if screen.size.width > px(0.)
                        && screen.size.height > px(0.)
                        && screen.contains(&position)
                    {
                        app.viewport.overview_drag =
                            Some(position - projection.viewport_center(app.viewport.pan));
                    } else {
                        let mapped = position
                            .clamp(&projection.tree.origin, &projection.tree.bottom_right());
                        app.viewport.pan = projection.pan_at(mapped);
                        app.viewport.overview_drag = Some(position - mapped);
                    }
                    cx.notify();
                    cx.stop_propagation();
                }),
            );
        #[cfg(all(test, target_os = "windows"))]
        let overview = overview.child(crate::windows_ui_tests::target("tree-overview".into()));
        overview
            .on_mouse_move(cx.listener(move |app, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some(offset) = app.viewport.overview_drag
                {
                    app.viewport.pan = projection.pan_at(event.position - offset);
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| app.end_overview_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| app.end_overview_drag(cx)),
            )
            .on_scroll(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .on_pinch(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let delta = bounds.origin - projection.frame.origin;
                        let shift =
                            |rect: Bounds<Pixels>| Bounds::new(rect.origin + delta, rect.size);
                        window.paint_quad(quad(
                            bounds,
                            px(8.),
                            rgb(PANEL),
                            px(1.),
                            rgb(LINE),
                            BorderStyle::Solid,
                        ));
                        for card in cards.iter() {
                            window.paint_quad(fill(
                                Bounds::new(bounds.origin + card.origin, card.size),
                                rgb(0x707070),
                            ));
                        }
                        for card in tagged.iter() {
                            window.paint_quad(fill(
                                Bounds::new(bounds.origin + card.origin, card.size),
                                rgb(ACCENT),
                            ));
                        }
                        if let Some(card) = highlight {
                            window.paint_quad(fill(
                                Bounds::new(bounds.origin + card.origin, card.size),
                                rgb(ACCENT),
                            ));
                        }
                        if screen.size.width > px(0.) && screen.size.height > px(0.) {
                            let screen = shift(screen);
                            window.paint_quad(fill(screen, accent_alpha(0x22)));
                            window.paint_quad(outline(screen, rgb(ACCENT), BorderStyle::Solid));
                        } else {
                            let edge = projection.frame.inset(px(5.));
                            let center = full_outline
                                .center()
                                .clamp(&edge.origin, &edge.bottom_right());
                            window.paint_quad(fill(
                                shift(Bounds::new(
                                    center - point(px(2.), px(2.)),
                                    size(px(4.), px(4.)),
                                )),
                                rgb(ACCENT),
                            ));
                        }
                    },
                )
                .size_full(),
            )
    }

    fn end_overview_drag(&mut self, cx: &mut Context<Self>) {
        if self.viewport.overview_drag.take().is_some() {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{OverviewProjection, tree_is_clipped};
    use crate::{graph::Layout, model::Person};
    use gpui::{Bounds, Point, point, px, size};

    #[test]
    fn overview_round_trips_camera_center_and_preserves_shape() {
        let frame = Bounds::new(point(px(900.), px(500.)), size(px(218.), px(118.)));
        let projection =
            OverviewProjection::new(frame, size(px(1000.), px(1000.)), size(px(600.), px(400.)));
        assert_eq!(projection.tree.size, size(px(100.), px(100.)));
        let pan = point(px(200.), px(-100.));
        let camera = projection.viewport_outline(pan);
        assert_eq!(camera.size, size(px(60.), px(40.)));
        assert_eq!(projection.pan_at(camera.center()), pan);
        assert_eq!(
            projection.pan_at(projection.tree.center()),
            Point::default()
        );
    }

    #[test]
    fn overview_auto_opens_when_the_tree_extends_past_either_edge() {
        let person = Person {
            id: 1,
            name: "Ann Ward".into(),
            ..Person::default()
        };
        let layout = Layout::new(&[vec![&person]], 1.);
        let tree = size(px(layout.width), px(layout.height));
        let viewport = size(px(600.), px(440.));
        assert!(!tree_is_clipped(
            tree,
            Bounds::new(point(px(70.), px(40.)), viewport)
        ));
        assert!(tree_is_clipped(
            tree,
            Bounds::new(point(px(500.), px(40.)), viewport)
        ));
        assert!(tree_is_clipped(
            tree,
            Bounds::new(point(px(70.), px(-40.)), viewport)
        ));
    }
}
