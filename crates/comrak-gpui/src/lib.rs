#![recursion_limit = "256"]

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::slice;

use gpui::{
    AnyElement, App, ElementId, Entity, Font, FontFeatures, FontStyle, FontWeight, Hsla,
    InteractiveText, IntoElement, ParentElement, Pixels, SharedString, Styled, StyledText, TextRun,
    Window, div, px,
};
use gpui_component::Theme;
use gpui_component::checkbox::Checkbox;

mod inline_text;
mod mermaid;
mod parser;
mod preview;

use inline_text::CodeChipText;
use mermaid::MermaidDiagram;
pub use parser::parse_links;
use parser::{Block, Event, Highlights, ParsedMarkdown, Tag};
pub use preview::MarkdownPreview;

type LinkClick = Rc<dyn Fn(&str, &mut App, &mut Window)>;

#[derive(Clone, Default)]
struct TextStyle {
    weight: FontWeight,
    style: FontStyle,
    color: Option<Hsla>,
}

#[derive(Clone)]
pub(crate) struct LinkSpan {
    range: Range<usize>,
    href: SharedString,
}

pub(crate) struct InlineContent {
    text: SharedString,
    runs: Vec<TextRun>,
    links: Rc<[LinkSpan]>,
    code_spans: Vec<Range<usize>>,
    index: usize,
}

enum BlockNode {
    Paragraph(Rc<InlineContent>),
    Heading {
        level: u8,
        content: Rc<InlineContent>,
    },
    BlockQuote(Vec<BlockNode>),
    List(Vec<BlockNode>),
    Item {
        ordered: bool,
        number: usize,
        padding: usize,
        list_depth: usize,
        children: Vec<BlockNode>,
    },
    TaskItem {
        checked: bool,
        children: Vec<BlockNode>,
    },
    CodeBlock {
        text: SharedString,
        highlights: Highlights,
    },
    Mermaid(usize),
}

pub(crate) struct RenderedBlock {
    nodes: Vec<BlockNode>,
}

pub(crate) struct RenderArgs<'a> {
    block_key: u64,
    occurrence: usize,
    diagrams: &'a [Entity<MermaidDiagram>],
    on_link_click: &'a LinkClick,
    theme: &'a Theme,
    base_size: Pixels,
}

#[derive(Clone, Copy, Default)]
struct BuildContext {
    in_blockquote: bool,
    list_depth: usize,
}

struct BlockBuilder<'a> {
    parsed: &'a ParsedMarkdown,
    theme: &'a Theme,
    events: slice::Iter<'a, Event>,
    inline_count: usize,
    mermaid_count: usize,
}

#[derive(Default)]
struct InlineCollector {
    text: String,
    runs: Vec<TextRun>,
    links: Vec<LinkSpan>,
    code_spans: Vec<Range<usize>>,
}

impl InlineCollector {
    fn push(&mut self, text: &str, family: &SharedString, style: &TextStyle, color: Hsla) {
        self.text.push_str(text);
        self.runs.push(TextRun {
            len: text.len(),
            font: Font {
                family: family.clone(),
                features: FontFeatures::default(),
                fallbacks: None,
                weight: style.weight,
                style: style.style,
            },
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
}

impl BlockBuilder<'_> {
    fn children(&mut self, context: BuildContext) -> Vec<BlockNode> {
        let mut nodes = Vec::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::End => break,
                Event::Start(tag) => {
                    if let Some(node) = self.container(*tag, context) {
                        nodes.push(node);
                    }
                }
                Event::CodeBlock(index) => {
                    if let Some(code_block) = self.parsed.code_blocks.get(*index) {
                        nodes.push(BlockNode::CodeBlock {
                            text: code_block.text.clone(),
                            highlights: code_block.highlights.clone(),
                        });
                    }
                }
                Event::Mermaid(_) => {
                    nodes.push(BlockNode::Mermaid(self.mermaid_count));
                    self.mermaid_count += 1;
                }
                Event::Text(_) | Event::Code(_) | Event::SoftBreak | Event::LineBreak => {}
            }
        }
        nodes
    }

    fn container(&mut self, tag: Tag, context: BuildContext) -> Option<BlockNode> {
        let theme = self.theme;
        match tag {
            Tag::Paragraph => {
                let style = TextStyle {
                    color: context.in_blockquote.then_some(theme.muted_foreground),
                    ..TextStyle::default()
                };
                Some(BlockNode::Paragraph(self.inline(&style)))
            }
            Tag::Heading(level) => {
                let color = match level {
                    1 => Some(theme.primary),
                    2 => Some(theme.secondary_foreground),
                    3 => Some(theme.accent_foreground),
                    _ => None,
                };
                let style = TextStyle {
                    weight: if color.is_some() {
                        FontWeight::BOLD
                    } else {
                        FontWeight::default()
                    },
                    color,
                    ..TextStyle::default()
                };
                Some(BlockNode::Heading {
                    level,
                    content: self.inline(&style),
                })
            }
            Tag::BlockQuote => Some(BlockNode::BlockQuote(self.children(BuildContext {
                in_blockquote: true,
                ..context
            }))),
            Tag::List => Some(BlockNode::List(self.children(BuildContext {
                list_depth: context.list_depth + 1,
                ..context
            }))),
            Tag::Item {
                ordered,
                number,
                padding,
            } => Some(BlockNode::Item {
                ordered,
                number,
                padding,
                list_depth: context.list_depth,
                children: self.children(context),
            }),
            Tag::TaskItem { checked } => Some(BlockNode::TaskItem {
                checked,
                children: self.children(context),
            }),
            Tag::Strong | Tag::Emphasis | Tag::Link(_) => {
                self.children(context);
                None
            }
        }
    }

    fn inline(&mut self, style: &TextStyle) -> Rc<InlineContent> {
        let mut collector = InlineCollector::default();
        self.collect(style, &mut collector);
        let index = self.inline_count;
        self.inline_count += 1;
        Rc::new(InlineContent {
            text: SharedString::from(collector.text),
            runs: collector.runs,
            links: collector.links.into(),
            code_spans: collector.code_spans,
            index,
        })
    }

    fn collect(&mut self, style: &TextStyle, collector: &mut InlineCollector) {
        let theme = self.theme;
        let color = style.color.unwrap_or(theme.foreground);
        while let Some(event) = self.events.next() {
            match event {
                Event::End => return,
                Event::Text(range) => {
                    collector.push(
                        &self.parsed.text[range.clone()],
                        &theme.font_family,
                        style,
                        color,
                    );
                }
                Event::SoftBreak => collector.push(" ", &theme.font_family, style, color),
                Event::LineBreak => collector.push("\n", &theme.font_family, style, color),
                Event::Code(range) => {
                    let start = collector.text.len();
                    collector.push(
                        &self.parsed.text[range.clone()],
                        &theme.mono_font_family,
                        style,
                        theme.primary,
                    );
                    collector.code_spans.push(start..collector.text.len());
                }
                Event::Start(Tag::Strong) => {
                    let child_style = TextStyle {
                        color: Some(theme.red),
                        weight: FontWeight::BOLD,
                        ..style.clone()
                    };
                    self.collect(&child_style, collector);
                }
                Event::Start(Tag::Emphasis) => {
                    let child_style = TextStyle {
                        color: Some(theme.green),
                        style: FontStyle::Italic,
                        ..style.clone()
                    };
                    self.collect(&child_style, collector);
                }
                Event::Start(Tag::Link(index)) => {
                    let child_style = TextStyle {
                        color: Some(theme.link),
                        ..style.clone()
                    };
                    let start = collector.text.len();
                    self.collect(&child_style, collector);
                    let end = collector.text.len();
                    if let Some(href) = self.parsed.links.get(*index)
                        && end > start
                    {
                        collector.links.push(LinkSpan {
                            range: start..end,
                            href: href.clone(),
                        });
                    }
                }
                Event::Start(_) => self.collect(style, collector),
                Event::CodeBlock(_) | Event::Mermaid(_) => {}
            }
        }
    }
}

impl RenderedBlock {
    pub(crate) fn build(parsed: &ParsedMarkdown, block: &Block, theme: &Theme) -> Self {
        let mut builder = BlockBuilder {
            parsed,
            theme,
            events: parsed.events[block.events.clone()].iter(),
            inline_count: 0,
            mermaid_count: 0,
        };
        RenderedBlock {
            nodes: builder.children(BuildContext::default()),
        }
    }

    pub(crate) fn gap(&self) -> f32 {
        match self.nodes.first() {
            Some(BlockNode::Paragraph(_)) => 0.8,
            Some(BlockNode::Heading { .. }) => 0.4,
            Some(
                BlockNode::CodeBlock { .. }
                | BlockNode::Mermaid(_)
                | BlockNode::List(_)
                | BlockNode::BlockQuote(_),
            ) => 1.0,
            _ => 0.6,
        }
    }

    pub(crate) fn render(&self, args: &RenderArgs) -> AnyElement {
        div()
            .children(self.nodes.iter().map(|node| node.render(args)))
            .into_any_element()
    }
}

impl RenderArgs<'_> {
    fn inline_id(&self, index: usize) -> ElementId {
        let mut hasher = DefaultHasher::new();
        (self.block_key, self.occurrence, index).hash(&mut hasher);
        ElementId::NamedInteger("md-inline".into(), hasher.finish())
    }

    fn render_inline(&self, content: &Rc<InlineContent>) -> AnyElement {
        let id = self.inline_id(content.index);
        let theme = self.theme;
        if !content.code_spans.is_empty() {
            return CodeChipText::new(
                id,
                content.clone(),
                theme.secondary,
                theme.border,
                theme.radius,
                self.on_link_click.clone(),
            )
            .into_any_element();
        }
        let ranges: Vec<Range<usize>> = content
            .links
            .iter()
            .map(|link| link.range.clone())
            .collect();
        let links = content.links.clone();
        let on_link_click = self.on_link_click.clone();
        InteractiveText::new(
            id,
            StyledText::new(content.text.clone()).with_runs(content.runs.clone()),
        )
        .on_click(ranges, move |index, window, cx| {
            if let Some(link) = links.get(index) {
                on_link_click(&link.href, cx, window);
            }
        })
        .into_any_element()
    }
}

// list_depth is 1-based: the outermost list has depth 1.
fn bullet_color(list_depth: usize, theme: &Theme) -> Hsla {
    let palette = [
        theme.blue,
        theme.green,
        theme.yellow,
        theme.red,
        theme.magenta,
        theme.cyan,
    ];
    palette[list_depth.saturating_sub(1) % palette.len()]
}

fn render_bullet(list_depth: usize, base_size: Pixels, theme: &Theme) -> impl IntoElement {
    let color = bullet_color(list_depth, theme);
    // even depths are rings, so levels stay distinguishable without relying on color alone.
    let circle = if list_depth.is_multiple_of(2) {
        div()
            .size(px(6.))
            .rounded_full()
            .border_1()
            .border_color(color)
    } else {
        div().size(px(6.)).rounded_full().bg(color)
    };
    // the container is as tall as a text line, so the circle centers on the first line
    // instead of sticking to the top of the row. flex_shrink_0 keeps it round when the text wraps.
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .h(base_size * 1.5)
        .child(circle)
}

impl BlockNode {
    fn render_children(children: &[BlockNode], args: &RenderArgs) -> Vec<AnyElement> {
        children.iter().map(|child| child.render(args)).collect()
    }

    fn render(&self, args: &RenderArgs) -> AnyElement {
        let theme = args.theme;
        match self {
            BlockNode::Paragraph(content) => args.render_inline(content),
            BlockNode::Heading { level, content } => {
                let heading = div().child(args.render_inline(content));
                let scale = match level {
                    1 => 1.5,
                    2 => 1.25,
                    3 => 1.125,
                    _ => return heading.into_any_element(),
                };
                heading
                    .text_size(args.base_size * scale)
                    .border_b(px(1.))
                    .border_color(theme.border)
                    .into_any_element()
            }
            BlockNode::BlockQuote(children) => div()
                .flex()
                .flex_col()
                .p_2()
                .border_l(px(4.))
                .border_color(theme.border)
                .bg(theme.muted)
                .children(Self::render_children(children, args))
                .into_any_element(),
            BlockNode::List(children) => div()
                .flex()
                .flex_col()
                .children(Self::render_children(children, args))
                .into_any_element(),
            BlockNode::Item {
                ordered,
                number,
                padding,
                list_depth,
                children,
            } => {
                let symbol = if *ordered {
                    div()
                        .child(SharedString::from(format!("{number}.")))
                        .into_any_element()
                } else {
                    render_bullet(*list_depth, args.base_size, theme).into_any_element()
                };
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .pl(px(*padding as f32))
                    .child(symbol)
                    .child(
                        // text wrappers should have flex_1, so text wraps to available width.
                        div()
                            .flex_1()
                            .w_full()
                            .min_w_0()
                            .children(Self::render_children(children, args)),
                    )
                    .into_any_element()
            }
            BlockNode::TaskItem { checked, children } => div()
                .flex()
                .flex_row()
                .items_start()
                .gap_2()
                .w_full()
                .child(Checkbox::new("list-item-checkbox").checked(*checked))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .mt(-px(5.))
                        .children(Self::render_children(children, args)),
                )
                .into_any_element(),
            BlockNode::CodeBlock { text, highlights } => div()
                .border(px(0.5))
                .border_color(theme.colors.border)
                .rounded_lg()
                .bg(theme.secondary)
                .p_2()
                .mt_2()
                .mb_2()
                .flex()
                .flex_col()
                .justify_center()
                .child(
                    div()
                        .child(
                            StyledText::new(text.clone())
                                .with_highlights(highlights.iter().cloned()),
                        )
                        .font_family(theme.mono_font_family.clone())
                        .text_size(args.base_size * 0.875)
                        .text_color(theme.secondary_foreground),
                )
                .into_any_element(),
            BlockNode::Mermaid(index) => match args.diagrams.get(*index) {
                Some(diagram) => diagram.clone().into_any_element(),
                None => div().into_any_element(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bullet_color_changes_per_level_and_wraps() {
        let theme = Theme {
            colors: gpui_component::ThemeColor {
                blue: gpui::hsla(0.6, 1., 0.5, 1.),
                green: gpui::hsla(0.3, 1., 0.5, 1.),
                ..Default::default()
            },
            ..Default::default()
        };
        let palette_len = 6;
        assert_ne!(bullet_color(1, &theme), bullet_color(2, &theme));
        assert_eq!(
            bullet_color(1, &theme),
            bullet_color(1 + palette_len, &theme)
        );
    }
}
