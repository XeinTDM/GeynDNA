use gpui::{prelude::*, *};
use gpui_base::{
    FocusTrapElement, h_flex,
    input::{InputAccessibility, InputEvent, InputState},
    v_flex,
};

use crate::{Geyn, Panel, family_groups::Group, ui::*, views::HEADER};

const PAGE_SIZE: usize = 6;

pub struct GroupPicker {
    query: Entity<InputState>,
    page: usize,
}

impl Geyn {
    pub fn open_group_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("Find by any family member…");
            input.set_accessibility(
                InputAccessibility::new(Some(Role::SearchInput))
                    .with_label(Some("Find a family group by member name".into())),
            );
            input
        });
        cx.subscribe_in(&query, window, |app, _, event: &InputEvent, window, cx| {
            if app.panel != Some(Panel::Groups) {
                return;
            }
            let Some(picker) = &mut app.group_picker else {
                return;
            };
            match event {
                InputEvent::Change => {
                    picker.page = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    let query = picker.query.read(cx).value();
                    if let [(_, index)] =
                        app.family_groups.matching(app.family(), &query).as_slice()
                    {
                        app.show_family_group(app.family().people[*index].id, window, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();
        query.read(cx).focus_handle(cx).focus(window, cx);
        self.group_picker = Some(GroupPicker { query, page: 0 });
        self.panel = Some(Panel::Groups);
        cx.notify();
    }

    pub fn group_picker_view(&self, cx: &mut Context<Self>) -> Div {
        let Some(picker) = &self.group_picker else {
            return div();
        };
        let family = self.family();
        let query = picker.query.read(cx).value();
        let matching = self.family_groups.matching(family, &query);
        let pages = matching.len().div_ceil(PAGE_SIZE).max(1);
        let page = picker.page.min(pages - 1);
        div()
            .absolute()
            .top(px(HEADER + 7.))
            .left_3()
            .right_3()
            .bottom_3()
            .items_start()
            .justify_center()
            .flex()
            .child(
                v_flex()
                    .id("family-group-picker")
                    .role(Role::Dialog)
                    .aria_label("Family groups")
                    .w(px(432.))
                    .max_w_full()
                    .max_h_full()
                    .min_h_0()
                    .gap_2()
                    .p_3()
                    .rounded(px(9.))
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(LINE))
                    .occlude()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(title("Family groups", 17.))
                            .child(
                                icon_button(
                                    "close-family-groups",
                                    Icon::Close,
                                    "Close family groups",
                                )
                                .on_click(
                                    cx.listener(|app, _, window, cx| app.dismiss_panel(window, cx)),
                                ),
                            ),
                    )
                    .child(field(&picker.query, Some(Icon::Search)))
                    .child(
                        div()
                            .id(("family-group-results", page))
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .when(matching.is_empty(), |results| {
                                        results.child(
                                            label("No matching family groups.", 13., SECONDARY)
                                                .p_2(),
                                        )
                                    })
                                    .children(
                                        matching
                                            .into_iter()
                                            .skip(page * PAGE_SIZE)
                                            .take(PAGE_SIZE)
                                            .map(|(group, hit)| {
                                                let member = &family.people[hit];
                                                let representative =
                                                    &family.people[group.representative];
                                                let count = group.member_count;
                                                let id = member.id;
                                                let name = representative.name.clone();
                                                let detail = if count == 1 {
                                                    "1 person".to_owned()
                                                } else {
                                                    format!("{count} people")
                                                };
                                                let detail = if hit == group.representative {
                                                    detail
                                                } else {
                                                    format!("{detail} · Includes {}", member.name)
                                                };
                                                let selected = self
                                                    .group_anchor
                                                    .and_then(|id| {
                                                        self.family_groups.with_person(id)
                                                    })
                                                    .is_some_and(|active| {
                                                        active.representative
                                                            == group.representative
                                                    });
                                                let row = h_flex()
                                                    .id(("show-family-group", id as usize))
                                                    .role(Role::Button)
                                                    .tab_stop(true)
                                                    .aria_label(format!(
                                                        "Open {name} family group. {detail}"
                                                    ))
                                                    .gap_2()
                                                    .p_2()
                                                    .rounded(px(6.))
                                                    .cursor_pointer()
                                                    .bg(rgb(if selected { TINT } else { BASE }))
                                                    .hover(|style| style.bg(rgb(SURFACE)))
                                                    .focus(|style| style.bg(rgb(TINT)))
                                                    .child(person_avatar(
                                                        representative,
                                                        34.,
                                                        false,
                                                    ))
                                                    .child(
                                                        v_flex()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .child(title(name, 14.).truncate())
                                                            .child(
                                                                label(detail, 12., SECONDARY)
                                                                    .truncate(),
                                                            ),
                                                    )
                                                    .child(icon(Icon::Arrow, 13., MUTED))
                                                    .on_click(cx.listener(
                                                        move |app, _, window, cx| {
                                                            app.show_family_group(id, window, cx)
                                                        },
                                                    ));
                                                #[cfg(all(test, target_os = "windows"))]
                                                let row =
                                                    row.child(crate::windows_ui_tests::target(
                                                        format!("show-family-group-{id}"),
                                                    ));
                                                row
                                            }),
                                    ),
                            ),
                    )
                    .when(pages > 1, |popup| {
                        popup.child(
                            h_flex()
                                .justify_end()
                                .gap_1()
                                .when(page > 0, |row| {
                                    row.child(
                                        icon_button(
                                            "previous-family-groups",
                                            Icon::Back,
                                            "Previous family groups",
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                app.set_group_page(page - 1, cx)
                                            }),
                                        ),
                                    )
                                })
                                .child(label(format!("{} of {pages}", page + 1), 12., SECONDARY))
                                .when(page + 1 < pages, |row| {
                                    row.child(
                                        icon_button(
                                            "next-family-groups",
                                            Icon::Arrow,
                                            "Next family groups",
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                app.set_group_page(page + 1, cx)
                                            }),
                                        ),
                                    )
                                }),
                        )
                    })
                    .focus_trap("family-group-picker-focus", &self.panel_focus),
            )
    }

    fn set_group_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.group_picker {
            picker.page = page;
            cx.notify();
        }
    }

    pub fn family_group_controls(&self, group: &Group, cx: &mut Context<Self>) -> Div {
        let person = &self.family().people[group.representative];
        let anchor = self.group_anchor.unwrap_or(person.id);
        h_flex()
            .absolute()
            .left_3()
            .top_3()
            .gap_1()
            .p_1()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .child(
                button("whole-tree", "Full tree", Some(Icon::Back), false)
                    .h(px(32.))
                    .on_click(cx.listener(|app, _, window, cx| app.restore_full_tree(window, cx))),
            )
            .child(div().h(px(21.)).w(px(1.)).bg(rgb(LINE)))
            .child(
                title(person.name.clone(), 13.)
                    .px_2()
                    .max_w(px(210.))
                    .truncate(),
            )
            .child(
                icon_button(
                    "export-family-group",
                    Icon::Arrow,
                    "Export this family group",
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.open_branch_export(
                        crate::branch_export_view::Origin::Group(anchor),
                        window,
                        cx,
                    );
                })),
            )
    }
}
