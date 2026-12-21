use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, EntityId, IntoElement, ListAlignment, ListState,
    ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div, list, px,
};
use gpui_component::highlighter::HighlightTheme;
use gpui_component::{ActiveTheme, ThemeMode};

use crate::mermaid::MermaidDiagram;
use crate::parser::ParsedMarkdown;
use crate::{LinkClick, RenderArgs, RenderedBlock};

const PARSE_DEBOUNCE: Duration = Duration::from_millis(50);
const LIST_OVERDRAW: f32 = 1000.;

#[derive(Clone, PartialEq)]
struct StyleKey {
    theme_name: SharedString,
    mode: ThemeMode,
    scale_bits: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MermaidKey {
    block_key: u64,
    occurrence: usize,
    index: usize,
}

struct MermaidSlot {
    diagram: Entity<MermaidDiagram>,
    position: usize,
    _observation: Subscription,
}

pub struct MarkdownPreview {
    source: SharedString,
    parsed: Arc<ParsedMarkdown>,
    highlight_theme: Arc<HighlightTheme>,
    requested_highlight_theme: Arc<HighlightTheme>,
    list_state: ListState,
    rendered: HashMap<u64, Rc<RenderedBlock>>,
    mermaid: HashMap<MermaidKey, MermaidSlot>,
    style_key: Option<StyleKey>,
    scale: f32,
    on_link_click: LinkClick,
    pending_parse: Option<Task<Result<()>>>,
}

impl MarkdownPreview {
    pub fn new(
        on_link_click: impl Fn(&str, &mut App, &mut Window) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let highlight_theme = cx.theme().highlight_theme.clone();
        Self {
            source: SharedString::default(),
            parsed: Arc::default(),
            requested_highlight_theme: highlight_theme.clone(),
            highlight_theme,
            list_state: ListState::new(0, ListAlignment::Top, px(LIST_OVERDRAW)).measure_all(),
            rendered: HashMap::new(),
            mermaid: HashMap::new(),
            style_key: None,
            scale: 1.,
            on_link_click: Rc::new(on_link_click),
            pending_parse: None,
        }
    }

    pub fn source(&self) -> &SharedString {
        &self.source
    }

    pub fn list_state(&self) -> &ListState {
        &self.list_state
    }

    pub fn set_source(&mut self, source: SharedString, cx: &mut Context<Self>) {
        if source == self.source {
            return;
        }
        self.source = source;
        self.schedule_parse(PARSE_DEBOUNCE, cx);
    }

    pub fn replace_source(&mut self, source: SharedString, cx: &mut Context<Self>) {
        self.source = source.clone();
        self.pending_parse = None;
        let highlight_theme = cx.theme().highlight_theme.clone();
        self.requested_highlight_theme = highlight_theme.clone();
        let parsed = ParsedMarkdown::parse(
            source,
            &highlight_theme,
            self.reusable_parse(&highlight_theme).as_deref(),
        );
        self.apply(Arc::new(parsed), highlight_theme, true, cx);
    }

    pub fn set_scale(&mut self, scale: f32, cx: &mut Context<Self>) {
        if self.scale != scale {
            self.scale = scale;
            cx.notify();
        }
    }

    fn reusable_parse(&self, highlight_theme: &Arc<HighlightTheme>) -> Option<Arc<ParsedMarkdown>> {
        Arc::ptr_eq(&self.highlight_theme, highlight_theme).then(|| self.parsed.clone())
    }

    fn schedule_parse(&mut self, debounce: Duration, cx: &mut Context<Self>) {
        let source = self.source.clone();
        let highlight_theme = cx.theme().highlight_theme.clone();
        let previous = self.reusable_parse(&highlight_theme);
        self.requested_highlight_theme = highlight_theme.clone();
        self.pending_parse = Some(cx.spawn(async move |this, cx| {
            if !debounce.is_zero() {
                cx.background_executor().timer(debounce).await;
            }
            let parse_theme = highlight_theme.clone();
            let parsed = cx
                .background_spawn(async move {
                    ParsedMarkdown::parse(source, &parse_theme, previous.as_deref())
                })
                .await;
            this.update(cx, |this, cx| {
                this.apply(Arc::new(parsed), highlight_theme, false, cx)
            })
        }));
    }

    fn apply(
        &mut self,
        parsed: Arc<ParsedMarkdown>,
        highlight_theme: Arc<HighlightTheme>,
        reset_scroll: bool,
        cx: &mut Context<Self>,
    ) {
        if reset_scroll {
            self.list_state.reset(parsed.blocks.len());
        } else {
            let old_keys = self.parsed.blocks.iter().map(|block| block.key);
            let new_keys = parsed.blocks.iter().map(|block| block.key);
            let prefix = old_keys
                .clone()
                .zip(new_keys.clone())
                .take_while(|(old, new)| old == new)
                .count();
            let suffix = old_keys
                .rev()
                .zip(new_keys.rev())
                .take_while(|(old, new)| old == new)
                .count()
                .min(self.parsed.blocks.len() - prefix)
                .min(parsed.blocks.len() - prefix);
            self.list_state.splice(
                prefix..self.parsed.blocks.len() - suffix,
                parsed.blocks.len() - suffix - prefix,
            );
        }
        if Arc::ptr_eq(&self.highlight_theme, &highlight_theme) {
            let live: HashSet<u64> = parsed.blocks.iter().map(|block| block.key).collect();
            self.rendered.retain(|key, _| live.contains(key));
        } else {
            self.rendered.clear();
        }
        self.sync_mermaid(&parsed, cx);
        self.parsed = parsed;
        self.highlight_theme = highlight_theme;
        cx.notify();
    }

    fn sync_mermaid(&mut self, parsed: &ParsedMarkdown, cx: &mut Context<Self>) {
        let wanted: Vec<(MermaidKey, SharedString)> = parsed
            .blocks
            .iter()
            .flat_map(|block| {
                parsed.mermaid_sources[block.mermaid.clone()]
                    .iter()
                    .enumerate()
                    .map(|(index, source)| {
                        let key = MermaidKey {
                            block_key: block.key,
                            occurrence: block.occurrence,
                            index,
                        };
                        (key, source.clone())
                    })
            })
            .collect();
        let wanted_keys: HashSet<MermaidKey> = wanted.iter().map(|(key, _)| *key).collect();
        let (mut kept, stale): (HashMap<_, _>, HashMap<_, _>) = std::mem::take(&mut self.mermaid)
            .into_iter()
            .partition(|(key, _)| wanted_keys.contains(key));
        let mut stale: Vec<MermaidSlot> = stale.into_values().collect();
        stale.sort_by_key(|slot| slot.position);
        let mut stale = stale.into_iter();
        for (position, (key, source)) in wanted.into_iter().enumerate() {
            let mut slot = match kept.remove(&key) {
                Some(slot) => slot,
                None => match stale.next() {
                    Some(slot) => {
                        slot.diagram
                            .update(cx, |diagram, cx| diagram.set_source(source, cx));
                        slot
                    }
                    None => {
                        let diagram = cx.new(|cx| MermaidDiagram::new(source, cx));
                        let _observation = cx.observe(&diagram, |this, diagram, cx| {
                            this.remeasure_diagram(diagram.entity_id(), cx)
                        });
                        MermaidSlot {
                            diagram,
                            position,
                            _observation,
                        }
                    }
                },
            };
            slot.position = position;
            self.mermaid.insert(key, slot);
        }
    }

    fn remeasure_diagram(&mut self, diagram_id: EntityId, cx: &mut Context<Self>) {
        let Some(key) = self
            .mermaid
            .iter()
            .find(|(_, slot)| slot.diagram.entity_id() == diagram_id)
            .map(|(key, _)| *key)
        else {
            return;
        };
        if let Some(item_ix) = self
            .parsed
            .blocks
            .iter()
            .position(|block| block.key == key.block_key && block.occurrence == key.occurrence)
        {
            self.list_state.remeasure_items(item_ix..item_ix + 1);
            cx.notify();
        }
    }

    fn sync_style(&mut self, cx: &mut Context<Self>) {
        let theme = cx.theme();
        let style_key = StyleKey {
            theme_name: theme.theme_name().clone(),
            mode: theme.mode,
            scale_bits: self.scale.to_bits(),
        };
        if !Arc::ptr_eq(&self.requested_highlight_theme, &theme.highlight_theme) {
            self.schedule_parse(Duration::ZERO, cx);
        }
        if self.style_key.as_ref() == Some(&style_key) {
            return;
        }
        let first_frame = self.style_key.is_none();
        self.style_key = Some(style_key);
        self.rendered.clear();
        if !first_frame {
            self.list_state.remeasure();
        }
    }

    fn render_block(
        &mut self,
        item_ix: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parsed = self.parsed.clone();
        let Some(block) = parsed.blocks.get(item_ix) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let rendered = self
            .rendered
            .entry(block.key)
            .or_insert_with(|| Rc::new(RenderedBlock::build(&parsed, block, theme)))
            .clone();
        let diagrams: Vec<Entity<MermaidDiagram>> = (0..block.mermaid.len())
            .filter_map(|index| {
                let key = MermaidKey {
                    block_key: block.key,
                    occurrence: block.occurrence,
                    index,
                };
                self.mermaid.get(&key).map(|slot| slot.diagram.clone())
            })
            .collect();
        let base_size = theme.font_size * self.scale;
        let is_last = item_ix + 1 == parsed.blocks.len();
        let args = RenderArgs {
            block_key: block.key,
            occurrence: block.occurrence,
            diagrams: &diagrams,
            on_link_click: &self.on_link_click,
            theme,
            base_size,
        };
        div()
            .px_4()
            .text_size(base_size)
            .when(item_ix == 0, |row| row.pt_4())
            .when(is_last, |row| row.pb_4())
            .when(!is_last, |row| row.pb(base_size * rendered.gap()))
            .child(rendered.render(&args))
            .into_any_element()
    }
}

impl Render for MarkdownPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_style(cx);
        list(
            self.list_state.clone(),
            cx.processor(|this, item_ix: usize, window, cx| this.render_block(item_ix, window, cx)),
        )
        .size_full()
    }
}
