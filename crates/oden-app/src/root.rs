#![allow(dead_code)]

use gpui::{
    AnyElement, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme, Icon,
    button::{Button, ButtonVariants},
};
use uuid::Uuid;

use crate::{
    actions::{
        self, DecreaseFontSize, GraphMode, IncreaseFontSize, IssueLogs, ListMode, ResetFontSize,
        SearchMode, SelectItem, Settings,
    },
    icons::IconName,
    state::{AppMode, FontSizeState, SelectedIdState},
    views::{issuelogs::IssueLogsView, list::ListView, titlebar::Titlebar},
};
use crate::{
    actions::{ToggleEditorZoom, ToggleList, TogglePreviewZoom},
    views::{graph::GraphView, panels::Tile},
};

const APP_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

pub struct AppRoot {
    pub(crate) app_mode: Entity<AppMode>,
    pub(crate) selected_id_state: Entity<SelectedIdState>,
    pub(crate) titlebar: Entity<Titlebar>,
    pub(crate) list_view: Entity<ListView>,
    pub(crate) graph_view: Entity<GraphView>,
    pub(crate) issue_logs_view: Entity<IssueLogsView>,
    pub(crate) focus: FocusHandle,
    pub(crate) _state_sub: Subscription,
}

impl AppRoot {
    pub fn new(
        app_mode: Entity<AppMode>,
        selected_id_state: Entity<SelectedIdState>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list_view =
            cx.new(|cx| ListView::new(window, cx, cx.focus_handle(), selected_id_state.clone()));
        let show_list = list_view.read(cx).entities.show_list_state.clone();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            _state_sub: cx.observe(&app_mode, |_, _, cx| {
                cx.notify();
            }),
            app_mode: app_mode.clone(),
            list_view,
            graph_view: cx.new(|cx| GraphView::new(cx, window)),
            issue_logs_view: cx.new(|cx| IssueLogsView::new(cx, window)),
            titlebar: cx.new(|cx| Titlebar::new(cx, window, show_list, focus.clone())),
            selected_id_state,
            focus,
        }
    }

    fn nav_button(&self, icon: IconName, mode: AppMode, tooltip: &'static str) -> Button {
        let focus = self.focus.clone();
        Button::new(tooltip)
            .icon(Icon::new(icon))
            .ghost()
            .on_click(move |_event, window, cx| {
                focus.focus(window, cx);
                match mode {
                    AppMode::List => window.dispatch_action(Box::new(actions::ListMode), cx),
                    AppMode::Search => window.dispatch_action(Box::new(actions::SearchMode), cx),
                    AppMode::Settings => window.dispatch_action(Box::new(actions::Settings), cx),
                    AppMode::Graph => window.dispatch_action(Box::new(actions::GraphMode), cx),
                    AppMode::IssueLogs => window.dispatch_action(Box::new(actions::IssueLogs), cx),
                }
            })
            .tooltip(tooltip)
    }

    fn render_sidebar(&self, cx: &mut gpui::Context<Self>) -> impl IntoElement + use<> {
        let sidebar_bg = cx.theme().background;
        let muted_color = cx.theme().muted_foreground;

        let icon_rail = vec![
            self.nav_button(IconName::List, AppMode::List, "List Mode"),
            self.nav_button(IconName::Search, AppMode::Search, "Search Mode"),
            self.nav_button(IconName::Graph, AppMode::Graph, "Graph Mode"),
        ];

        let focus = self.focus.clone();

        div()
            .relative()
            .h_full()
            .w(px(56.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(sidebar_bg)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .p_2()
                    .children(icon_rail),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .p_2()
                    .child(
                        div()
                            .child(APP_VERSION)
                            .text_color(muted_color)
                            .text_size(px(10.)),
                    )
                    .child(
                        Button::new("settings")
                            .ghost()
                            .tooltip("Settings")
                            .icon(Icon::new(IconName::Settings))
                            .on_click(move |_event, window, cx| {
                                focus.focus(window, cx);
                                window.dispatch_action(Box::new(actions::Settings), cx)
                            }),
                    ),
            )
    }

    fn update_mode(&mut self, mode: AppMode, window: &mut Window, cx: &mut Context<Self>) {
        let changed = self.app_mode.update(cx, |app_mode, cx| {
            if *app_mode == mode {
                return false;
            }
            *app_mode = mode;
            cx.notify();
            true
        });
        if changed && mode == AppMode::Graph {
            self.graph_view
                .update(cx, |graph_view, cx| graph_view.restart(cx, window));
        }
    }

    fn update_selected_id(&mut self, selected_id: Uuid, cx: &mut Context<Self>) {
        self.selected_id_state.update(cx, |selected_id_state, cx| {
            if selected_id_state.selected_id != Some(selected_id) {
                selected_id_state.selected_id = Some(selected_id);
                cx.notify();
            }
        })
    }
}

impl Render for AppRoot {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let bg = cx.theme().background;
        let sidebar = self.render_sidebar(cx);
        let mode = self.app_mode.read(cx);
        div()
            .track_focus(&self.focus)
            .key_context("ROOT")
            .on_action(cx.listener(|this, _action: &ListMode, window, cx| {
                this.update_mode(AppMode::List, window, cx)
            }))
            .on_action(cx.listener(|this, _action: &SearchMode, window, cx| {
                this.update_mode(AppMode::Search, window, cx)
            }))
            .on_action(cx.listener(|this, _action: &GraphMode, window, cx| {
                this.update_mode(AppMode::Graph, window, cx);
            }))
            .on_action(cx.listener(|this, _action: &IssueLogs, window, cx| {
                this.update_mode(AppMode::IssueLogs, window, cx)
            }))
            .on_action(cx.listener(|this, _action: &Settings, window, cx| {
                this.update_mode(AppMode::Settings, window, cx)
            }))
            .on_action(cx.listener(|this, action: &SelectItem, _window, cx| {
                this.update_selected_id(action.selected_id, cx);
            }))
            .on_action(
                cx.listener(|_this, _action: &IncreaseFontSize, window, cx| {
                    cx.global_mut::<FontSizeState>().increase();
                    window.refresh();
                }),
            )
            .on_action(
                cx.listener(|_this, _action: &DecreaseFontSize, window, cx| {
                    cx.global_mut::<FontSizeState>().decrease();
                    window.refresh();
                }),
            )
            .on_action(cx.listener(|_this, _action: &ResetFontSize, window, cx| {
                cx.global_mut::<FontSizeState>().reset();
                window.refresh();
            }))
            .on_action(cx.listener(|this, _action: &ToggleEditorZoom, window, cx| {
                if *this.app_mode.read(cx) == AppMode::List {
                    let editor = this.list_view.read(cx).editor();
                    editor.update(cx, |editor, cx| {
                        editor.toggle_zoom(Tile::Editor, window, cx)
                    });
                }
            }))
            .on_action(
                cx.listener(|this, _action: &TogglePreviewZoom, window, cx| {
                    if *this.app_mode.read(cx) == AppMode::List {
                        let editor = this.list_view.read(cx).editor();
                        editor.update(cx, |editor, cx| {
                            editor.toggle_zoom(Tile::Preview, window, cx)
                        });
                    }
                }),
            )
            .on_action(cx.listener(|this, _action: &ToggleList, window, cx| {
                let show_list_state = this.list_view.read(cx).entities.show_list_state.clone();
                show_list_state.update(cx, |show_list, _cx| {
                    *show_list = !*show_list;
                });
                this.focus.focus(window, cx);
                cx.notify();
            }))
            .flex()
            .flex_col()
            .h_full()
            .w_full()
            .bg(bg)
            .child(self.titlebar.clone())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .bg(bg)
                    .child(sidebar)
                    .child(div().w_full().h_full().p_1().child(self.render_mode(*mode))),
            )
    }
}

impl AppRoot {
    fn render_mode(&self, mode: AppMode) -> AnyElement {
        match mode {
            AppMode::List => self.list_view.clone().into_any_element(),
            AppMode::Graph => self.graph_view.clone().into_any_element(),
            AppMode::IssueLogs => self.issue_logs_view.clone().into_any_element(),
            _ => SharedString::from(mode.to_string()).into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use crate::{actions, state::AppMode, testutils::setup};

    #[gpui::test]
    fn test_icon_rail_navigation(cx: &mut TestAppContext) {
        let (window, app_mode_state, _selected_id_state) = setup(cx);

        let cases: Vec<(Box<dyn gpui::Action>, AppMode)> = vec![
            (Box::new(actions::SearchMode), AppMode::Search),
            (Box::new(actions::GraphMode), AppMode::Graph),
            (Box::new(actions::Settings), AppMode::Settings),
            (Box::new(actions::ListMode), AppMode::List),
        ];

        for (action, expected_mode) in cases {
            window
                .update(cx, |root, window, cx| {
                    root.focus.focus(window, cx);
                    window.dispatch_action(action, cx);
                })
                .unwrap();
            cx.update(|cx| {
                assert_eq!(
                    *app_mode_state.read(cx),
                    expected_mode,
                    "failed for {expected_mode}"
                );
            });
        }
    }
}
