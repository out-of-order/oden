use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use comrak_gpui::MarkdownPreview;
use gpui::{
    Action, Animation, AnimationExt, AnyElement, AnyView, App, AppContext, Bounds, Context, Div,
    Empty, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, SharedString, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, Task, Window, canvas, div, ease_in_out, prelude::FluentBuilder, px,
    size,
};
use gpui_base::ResizeHandleContext;
use gpui_component::{
    ActiveTheme, Icon, IconName as ComponentIconName, Sizable,
    button::{Button, ButtonVariants},
    dock::{
        BasePanel, BasePanelView, DockArea, DockAreaRenderer, DockContext, DockLayout, DockSkin,
        DragPanel, DropIndicator, NodeId, Panel, PanelControl, PanelEvent, PanelHandle,
        TabGroupContext, TabGroupRenderer, panel_handle,
    },
    h_flex,
    input::{Editor, EditorState},
    scroll::ScrollableElement,
};

use crate::{
    actions::{ToggleEditorZoom, TogglePreviewZoom},
    icons::IconName,
    state::{FocusModeState, FontSizeState},
};

const TILE_MARGIN: Pixels = px(3.);
const TITLE_BAR_HEIGHT: Pixels = px(30.);
const ZOOM_DURATION: Duration = Duration::from_millis(280);
const EASE_IN_SHARE: f32 = 0.3;
const FOCUS_DURATION: Duration = Duration::from_millis(280);

fn zoom_easing(delta: f32) -> f32 {
    if delta < EASE_IN_SHARE {
        EASE_IN_SHARE * (delta / EASE_IN_SHARE).powi(4)
    } else {
        let ease_out_share = 1. - EASE_IN_SHARE;
        1. - ease_out_share * ((1. - delta) / ease_out_share).powi(4)
    }
}

pub(crate) fn hide_in_focus_mode<E: Styled + IntoElement + 'static>(
    id: &'static str,
    focus_mode: FocusModeState,
    element: E,
    resize: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if focus_mode.transitions == 0 {
        return element.into_any_element();
    }
    element
        .with_animation(
            (id, focus_mode.transitions),
            Animation::new(FOCUS_DURATION).with_easing(ease_in_out),
            move |element, delta| {
                let visibility = if focus_mode.active { 1. - delta } else { delta };
                if visibility >= 1. {
                    element
                } else if visibility <= 0. {
                    element.hidden()
                } else {
                    resize(element.overflow_hidden(), visibility)
                }
            },
        )
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tile {
    Editor,
    Preview,
}

impl Tile {
    fn from_panel_name(name: &str) -> Option<Self> {
        match name {
            "EditorPanel" => Some(Tile::Editor),
            "PreviewPanel" => Some(Tile::Preview),
            _ => None,
        }
    }

    fn zoom_action(self) -> &'static dyn Action {
        match self {
            Tile::Editor => &ToggleEditorZoom,
            Tile::Preview => &TogglePreviewZoom,
        }
    }

    fn title(self, cx: &App) -> AnyElement {
        let (icon, label) = match self {
            Tile::Editor => (Icon::new(IconName::Pencil), "Editor"),
            Tile::Preview => (Icon::new(ComponentIconName::Eye), "Preview"),
        };
        h_flex()
            .gap_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(icon.small())
            .child(label)
            .into_any_element()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ZoomPhase {
    Expanding,
    Expanded,
    Collapsing,
}

#[derive(Default)]
struct TileZoom {
    active: Option<(Tile, ZoomPhase)>,
    area_bounds: Rc<Cell<Bounds<Pixels>>>,
    editor_bounds: Rc<Cell<Bounds<Pixels>>>,
    preview_bounds: Rc<Cell<Bounds<Pixels>>>,
    transitions: usize,
    transition_task: Option<Task<()>>,
}

impl TileZoom {
    fn covers(&self, tile: Tile) -> bool {
        self.active.is_some_and(|(zoomed, _)| zoomed == tile)
    }

    fn bounds_cell(&self, tile: Tile) -> Rc<Cell<Bounds<Pixels>>> {
        match tile {
            Tile::Editor => self.editor_bounds.clone(),
            Tile::Preview => self.preview_bounds.clone(),
        }
    }

    fn zoom_in(&mut self, tile: Tile, cx: &mut Context<Self>) {
        self.transition(tile, ZoomPhase::Expanding, Some(ZoomPhase::Expanded), cx);
    }

    fn zoom_out(&mut self, tile: Tile, cx: &mut Context<Self>) {
        self.transition(tile, ZoomPhase::Collapsing, None, cx);
    }

    fn toggle(&mut self, tile: Tile, cx: &mut Context<Self>) {
        match self.active {
            Some((zoomed, phase)) if zoomed == tile && phase != ZoomPhase::Collapsing => {
                self.zoom_out(tile, cx)
            }
            _ => self.zoom_in(tile, cx),
        }
    }

    fn transition(
        &mut self,
        tile: Tile,
        phase: ZoomPhase,
        next: Option<ZoomPhase>,
        cx: &mut Context<Self>,
    ) {
        self.active = Some((tile, phase));
        self.transitions += 1;
        self.transition_task = Some(cx.spawn(async move |zoom, cx| {
            cx.background_executor().timer(ZOOM_DURATION).await;
            if let Err(error) = zoom.update(cx, |zoom, cx| {
                zoom.active = next.map(|phase| (tile, phase));
                cx.notify();
            }) {
                eprintln!("failed to finish zoom transition: {error}");
            }
        }));
        cx.notify();
    }
}

struct EditorPanel {
    input_state: Entity<EditorState>,
    zoom: Entity<TileZoom>,
}

struct PreviewPanel {
    preview: Entity<MarkdownPreview>,
    focus_handle: FocusHandle,
    zoom: Entity<TileZoom>,
}

fn editor_content(input_state: &Entity<EditorState>, cx: &App) -> AnyElement {
    Editor::new(input_state)
        .h_full()
        .border_0()
        .font_family("JetBrainsMono Nerd Font")
        .text_size(FontSizeState::get(cx).size())
        .into_any_element()
}

fn preview_content(preview: &Entity<MarkdownPreview>, cx: &App) -> AnyElement {
    div()
        .relative()
        .size_full()
        .child(
            preview
                .clone()
                .cached(StyleRefinement::default().size_full()),
        )
        .vertical_scrollbar(preview.read(cx).list_state())
        .into_any_element()
}

impl BasePanel for EditorPanel {
    fn panel_name(&self) -> &'static str {
        "EditorPanel"
    }

    fn closable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for EditorPanel {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        Some("Editor".into())
    }

    fn title(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Tile::Editor.title(cx)
    }

    fn zoom_control(&self, _cx: &App) -> Option<PanelControl> {
        None::<PanelControl>
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for EditorPanel {}

impl Focusable for EditorPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input_state.read(cx).focus_handle(cx)
    }
}

impl Render for EditorPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.zoom.read(cx).covers(Tile::Editor) {
            Empty.into_any_element()
        } else {
            editor_content(&self.input_state, cx)
        }
    }
}

impl BasePanel for PreviewPanel {
    fn panel_name(&self) -> &'static str {
        "PreviewPanel"
    }

    fn closable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for PreviewPanel {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        Some("Preview".into())
    }

    fn title(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Tile::Preview.title(cx)
    }

    fn zoom_control(&self, _cx: &App) -> Option<PanelControl> {
        None::<PanelControl>
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for PreviewPanel {}

impl Focusable for PreviewPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PreviewPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.zoom.read(cx).covers(Tile::Preview) {
            Empty.into_any_element()
        } else {
            preview_content(&self.preview, cx)
        }
    }
}

struct DragTitle {
    panel: Arc<dyn BasePanelView>,
}

impl Render for DragTitle {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .py_1()
            .px_3()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .bg(cx.theme().background)
            .opacity(0.75)
            .children(PanelHandle::of(&self.panel).map(|handle| handle.title(window, cx)))
    }
}

pub(crate) fn record_bounds(bounds_cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |bounds, _, _| bounds_cell.set(bounds), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

struct TileSkin {
    skin: Rc<DockSkin>,
    zoom: Entity<TileZoom>,
}

impl DockAreaRenderer for TileSkin {
    fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.skin.frame(window, cx)
    }

    fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.skin.center_frame(window, cx)
    }

    fn split_frame(
        &self,
        node: NodeId,
        axis: gpui::Axis,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.skin.split_frame(node, axis, window, cx)
    }

    fn render_split_handle(
        &self,
        _handle: &ResizeHandleContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        Some(Empty.into_any_element())
    }

    fn render_dock(
        &self,
        dock: &DockContext,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.skin.render_dock(dock, content, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(TileGroupSkin {
            skin: self.skin.tab_group_renderer(),
            zoom: self.zoom.clone(),
        })
    }
}

struct TileGroupSkin {
    skin: Rc<dyn TabGroupRenderer>,
    zoom: Entity<TileZoom>,
}

impl TabGroupRenderer for TileGroupSkin {
    fn frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let border = div()
            .absolute()
            .top(TILE_MARGIN)
            .right(TILE_MARGIN)
            .bottom(TILE_MARGIN)
            .left(TILE_MARGIN)
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border);
        let tile = group
            .active_panel()
            .and_then(|panel| Tile::from_panel_name(panel.panel_name(cx)));
        let bounds = tile.map(|tile| self.zoom.read(cx).bounds_cell(tile));
        self.skin
            .frame(group, window, cx)
            .p(TILE_MARGIN + px(1.))
            .when_some(bounds, |this, bounds| this.child(record_bounds(bounds)))
            .child(border)
    }

    fn content_frame(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.skin.content_frame(group, window, cx)
    }

    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let titles: Vec<_> = group
            .panels()
            .iter()
            .enumerate()
            .filter_map(|(index, panel)| {
                let title = PanelHandle::of(panel)?.title(window, cx);
                let drag = group
                    .is_draggable()
                    .then(|| group.drag_panel(index, cx))
                    .flatten();
                let panel = panel.clone();
                let group = group.clone();
                Some(
                    div()
                        .id(("tile-title", index))
                        .when(index != group.active_ix(), |this| this.opacity(0.5))
                        .child(title)
                        .when_some(drag, |this, drag| {
                            this.on_drag(drag, move |drag, offset, _, cx| {
                                cx.stop_propagation();
                                drag.set_drag_offset(offset);
                                drag.set_preview_size(size(px(96.), px(30.)));
                                cx.new(|_| DragTitle {
                                    panel: panel.clone(),
                                })
                            })
                        })
                        .on_click(move |_, window, cx| group.select_tab(index, window, cx)),
                )
            })
            .collect();
        let tile = group
            .active_panel()
            .and_then(|panel| Tile::from_panel_name(panel.panel_name(cx)));
        h_flex()
            .id("tile-title-bar")
            .h(TITLE_BAR_HEIGHT)
            .flex_shrink_0()
            .justify_between()
            .pl_3()
            .pr_2()
            .child(h_flex().gap_3().children(titles))
            .children(tile.map(|tile| {
                let zoom = self.zoom.clone();
                Button::new("zoom-in")
                    .icon(Icon::new(ComponentIconName::Maximize))
                    .xsmall()
                    .ghost()
                    .tab_stop(false)
                    .tooltip_with_action("Zoom In", tile.zoom_action(), Some("ROOT"))
                    .debug_selector(move || match tile {
                        Tile::Editor => "zoom-in-editor".into(),
                        Tile::Preview => "zoom-in-preview".into(),
                    })
                    .on_click(move |_, _, cx| zoom.update(cx, |zoom, cx| zoom.zoom_in(tile, cx)))
            }))
            .when(group.is_droppable(), |this| {
                let group = group.clone();
                this.drag_over::<DragPanel>(|this, _, _, cx| this.bg(cx.theme().tokens.drop_target))
                    .on_drop(move |drag: &DragPanel, window, cx| {
                        group.drop_panel(drag.clone(), None, true, window, cx);
                    })
            })
            .into_any_element()
    }

    fn render_active_panel(
        &self,
        panel: AnyView,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.skin.render_active_panel(panel, group, window, cx)
    }

    fn render_drop_indicator(
        &self,
        indicator: DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.skin.render_drop_indicator(indicator, window, cx)
    }
}

pub(crate) struct EditorWorkspace {
    dock_area: Entity<DockArea>,
    input_state: Entity<EditorState>,
    preview: Entity<MarkdownPreview>,
    preview_focus: FocusHandle,
    zoom: Entity<TileZoom>,
}

impl EditorWorkspace {
    pub(crate) fn new(
        input_state: Entity<EditorState>,
        preview: Entity<MarkdownPreview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let zoom = cx.new(|_| TileZoom::default());
        cx.observe(&zoom, |_, _, cx| cx.notify()).detach();
        let dock_area = cx.new(|cx| {
            let skin = DockSkin::new(cx);
            DockArea::new("editor-dock", None, window, cx).with_renderer(Rc::new(TileSkin {
                skin,
                zoom: zoom.clone(),
            }))
        });
        let editor_panel = cx.new(|cx| {
            cx.observe(&zoom, |_, _, cx| cx.notify()).detach();
            EditorPanel {
                input_state: input_state.clone(),
                zoom: zoom.clone(),
            }
        });
        let preview_panel = cx.new(|cx| {
            cx.observe(&zoom, |_, _, cx| cx.notify()).detach();
            PreviewPanel {
                preview: preview.clone(),
                focus_handle: cx.focus_handle(),
                zoom: zoom.clone(),
            }
        });
        let preview_focus = preview_panel.read(cx).focus_handle.clone();
        let layout = DockLayout::h_split()
            .child(
                DockLayout::tabs().panel_view(panel_handle(editor_panel), cx),
                None,
            )
            .child(
                DockLayout::tabs().panel_view(panel_handle(preview_panel), cx),
                None,
            );
        dock_area.update(cx, |dock_area, cx| dock_area.set_center(layout, window, cx));
        EditorWorkspace {
            dock_area,
            input_state,
            preview,
            preview_focus,
            zoom,
        }
    }

    pub(crate) fn toggle_zoom(&mut self, tile: Tile, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match tile {
            Tile::Editor => self.input_state.read(cx).focus_handle(cx),
            Tile::Preview => self.preview_focus.clone(),
        };
        focus.focus(window, cx);
        self.zoom.update(cx, |zoom, cx| zoom.toggle(tile, cx));
    }

    fn zoomed_tile(&self, cx: &App) -> Option<AnyElement> {
        let zoom = self.zoom.read(cx);
        let (tile, phase) = zoom.active?;
        let area = zoom.area_bounds.get();
        let from = zoom.bounds_cell(tile).get();
        let button_zoom = self.zoom.clone();
        let title_bar = h_flex()
            .h(TITLE_BAR_HEIGHT)
            .flex_shrink_0()
            .justify_between()
            .pl_3()
            .pr_2()
            .child(tile.title(cx))
            .child(
                Button::new("zoom-out")
                    .icon(Icon::new(ComponentIconName::Minimize))
                    .xsmall()
                    .ghost()
                    .tab_stop(false)
                    .tooltip_with_action("Zoom Out", tile.zoom_action(), Some("ROOT"))
                    .debug_selector(|| "zoom-out".into())
                    .on_click(move |_, _, cx| {
                        button_zoom.update(cx, |zoom, cx| zoom.zoom_out(tile, cx))
                    }),
            );
        let content = match tile {
            Tile::Editor => editor_content(&self.input_state, cx),
            Tile::Preview => preview_content(&self.preview, cx),
        };
        let body = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(title_bar)
            .child(div().flex_1().min_h_0().child(content));
        let frame = div()
            .absolute()
            .occlude()
            .overflow_hidden()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background);
        if phase == ZoomPhase::Expanded {
            return Some(
                frame
                    .top(TILE_MARGIN)
                    .right(TILE_MARGIN)
                    .bottom(TILE_MARGIN)
                    .left(TILE_MARGIN)
                    .child(body.size_full())
                    .into_any_element(),
            );
        }
        let full_width = area.size.width - TILE_MARGIN * 2.;
        let full_height = area.size.height - TILE_MARGIN * 2.;
        let start_left = from.left() - area.left() + TILE_MARGIN;
        let start_top = from.top() - area.top() + TILE_MARGIN;
        let start_width = from.size.width - TILE_MARGIN * 2.;
        let start_height = from.size.height - TILE_MARGIN * 2.;
        Some(
            frame
                .child(body.w(full_width - px(2.)).h(full_height - px(2.)))
                .with_animation(
                    ("tile-zoom", zoom.transitions),
                    Animation::new(ZOOM_DURATION).with_easing(zoom_easing),
                    move |frame, delta| {
                        let progress = if phase == ZoomPhase::Collapsing {
                            1. - delta
                        } else {
                            delta
                        };
                        frame
                            .left(start_left + (TILE_MARGIN - start_left) * progress)
                            .top(start_top + (TILE_MARGIN - start_top) * progress)
                            .w(start_width + (full_width - start_width) * progress)
                            .h(start_height + (full_height - start_height) * progress)
                    },
                )
                .into_any_element(),
        )
    }
}

impl Render for EditorWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("WORKSPACE")
            .relative()
            .size_full()
            .child(self.dock_area.clone())
            .child(record_bounds(self.zoom.read(cx).area_bounds.clone()))
            .children(self.zoomed_tile(cx))
    }
}
