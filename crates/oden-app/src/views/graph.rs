use crate::store::ItemStore;
use gpui::{
    AppContext, Context, Entity, ParentElement, Render, SharedString, Styled, Subscription, Window,
    div, px,
};
use gpui_component::{ActiveTheme, Theme};
use gpui_d3_graph::{ForceGraph, GraphStyle, Labeled};
use uuid::Uuid;

struct NodeLabel(SharedString);

impl Labeled for NodeLabel {
    fn label(&self) -> SharedString {
        self.0.clone()
    }
}

pub struct GraphView {
    graph: Entity<ForceGraph>,
    _store_sub: Subscription,
    _theme_sub: Subscription,
}

impl GraphView {
    pub fn new(cx: &mut Context<Self>, window: &mut Window) -> Self {
        let style = Self::style_from_theme(cx);
        let graph = cx.new(|_| ForceGraph::new(style));
        let _store_sub = cx.observe_global_in::<ItemStore>(window, |this, _window, cx| {
            this.rebuild(cx);
        });
        let _theme_sub = cx.observe_global::<Theme>(|this, cx| {
            let style = Self::style_from_theme(cx);
            this.graph.update(cx, |graph, cx| {
                graph.set_style(style);
                cx.notify();
            });
        });
        let mut view = Self {
            graph,
            _store_sub,
            _theme_sub,
        };
        view.rebuild(cx);
        view
    }

    pub fn restart(&mut self, cx: &mut Context<Self>, _window: &mut Window) {
        self.rebuild(cx);
        cx.notify();
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let store = cx.global::<ItemStore>();
        let nodes: Vec<(Uuid, NodeLabel)> = store
            .items
            .iter()
            .map(|(id, item)| (*id, NodeLabel(item.name.clone())))
            .collect();
        let links = store.links.clone();
        self.graph
            .update(cx, |graph, cx| graph.set_data(nodes, links, cx));
    }

    fn style_from_theme(cx: &Context<Self>) -> GraphStyle {
        let theme = cx.theme();
        GraphStyle {
            vertex_color: theme.primary,
            edge_color: theme.secondary,
            label_color: theme.foreground,
            font_family: theme.font_family.clone(),
        }
    }
}

impl Render for GraphView {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::prelude::Context<Self>,
    ) -> impl gpui::prelude::IntoElement {
        div()
            .flex_1()
            .min_w(px(360.0))
            .h_full()
            .border(px(1.))
            .rounded_lg()
            .border_color(cx.theme().border)
            .overflow_hidden()
            .child(self.graph.clone())
    }
}
