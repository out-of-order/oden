use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use comrak::arena_tree::Node;
use comrak::nodes::{Ast, ListType, NodeValue, Sourcepos};
use comrak::{Arena, Options, parse_document};
use gpui::{HighlightStyle, SharedString};
use gpui_component::Rope;
use gpui_component::highlighter::{HighlightTheme, SyntaxHighlighter};

use crate::mermaid::is_mermaid_info;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tag {
    Paragraph,
    Heading(u8),
    BlockQuote,
    List,
    Item {
        ordered: bool,
        number: usize,
        padding: usize,
    },
    TaskItem {
        checked: bool,
    },
    Strong,
    Emphasis,
    Link(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    Start(Tag),
    End,
    Text(Range<usize>),
    Code(Range<usize>),
    SoftBreak,
    LineBreak,
    CodeBlock(usize),
    Mermaid(usize),
}

pub(crate) type Highlights = Arc<[(Range<usize>, HighlightStyle)]>;

pub(crate) struct CodeBlock {
    language: SharedString,
    pub(crate) text: SharedString,
    pub(crate) highlights: Highlights,
}

pub(crate) struct Block {
    pub(crate) events: Range<usize>,
    pub(crate) key: u64,
    pub(crate) occurrence: usize,
    pub(crate) mermaid: Range<usize>,
}

#[derive(Default)]
pub(crate) struct ParsedMarkdown {
    pub(crate) text: String,
    pub(crate) events: Vec<Event>,
    pub(crate) blocks: Vec<Block>,
    pub(crate) code_blocks: Vec<CodeBlock>,
    pub(crate) mermaid_sources: Vec<SharedString>,
    pub(crate) links: Vec<SharedString>,
}

fn options() -> Options<'static> {
    let mut options = Options::default();
    options.extension.tasklist = true;
    options
}

struct Highlighter<'a> {
    theme: &'a HighlightTheme,
    previous: HashMap<(&'a str, &'a str), &'a Highlights>,
}

impl Highlighter<'_> {
    fn highlight(&self, code: &str, language: &str) -> Highlights {
        if let Some(highlights) = self.previous.get(&(language, code)) {
            return Arc::clone(highlights);
        }
        let mut highlighter = SyntaxHighlighter::new(language);
        let text = Rope::from_str(code);
        highlighter.update(None, &text, None);
        highlighter.styles(&(0..code.len()), self.theme).into()
    }
}

impl ParsedMarkdown {
    pub(crate) fn parse(
        source: SharedString,
        highlight_theme: &HighlightTheme,
        previous: Option<&ParsedMarkdown>,
    ) -> Self {
        let highlighter = Highlighter {
            theme: highlight_theme,
            previous: previous
                .map(|previous| {
                    previous
                        .code_blocks
                        .iter()
                        .map(|block| {
                            (
                                (block.language.as_ref(), block.text.as_ref()),
                                &block.highlights,
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        };
        let arena = Arena::new();
        let root = parse_document(&arena, &source, &options());
        let line_starts: Vec<usize> = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(index, _)| index + 1))
            .collect();
        let mut parsed = ParsedMarkdown::default();
        let mut occurrences: HashMap<u64, usize> = HashMap::new();
        for child in root.children() {
            let first_event = parsed.events.len();
            let first_link = parsed.links.len();
            let first_mermaid = parsed.mermaid_sources.len();
            parsed.push_node(child, &highlighter);
            if parsed.events.len() == first_event {
                continue;
            }
            let sourcepos = child.data().sourcepos;
            let key = block_key(
                &source,
                &line_starts,
                sourcepos,
                &parsed.links[first_link..],
            );
            let occurrence = occurrences.entry(key).or_default();
            parsed.blocks.push(Block {
                events: first_event..parsed.events.len(),
                key,
                occurrence: *occurrence,
                mermaid: first_mermaid..parsed.mermaid_sources.len(),
            });
            *occurrence += 1;
        }
        parsed
    }

    fn push_text(&mut self, text: &str) -> Range<usize> {
        let start = self.text.len();
        self.text.push_str(text);
        start..self.text.len()
    }

    fn push_children<'a>(
        &mut self,
        tag: Tag,
        node: &'a Node<'a, RefCell<Ast>>,
        highlighter: &Highlighter,
    ) {
        self.events.push(Event::Start(tag));
        for child in node.children() {
            self.push_node(child, highlighter);
        }
        self.events.push(Event::End);
    }

    fn push_node<'a>(&mut self, node: &'a Node<'a, RefCell<Ast>>, highlighter: &Highlighter) {
        match &node.data().value {
            NodeValue::Paragraph => self.push_children(Tag::Paragraph, node, highlighter),
            NodeValue::Heading(heading) => {
                self.push_children(Tag::Heading(heading.level), node, highlighter)
            }
            NodeValue::BlockQuote => self.push_children(Tag::BlockQuote, node, highlighter),
            NodeValue::List(_) => self.push_children(Tag::List, node, highlighter),
            NodeValue::Item(list) => self.push_children(
                Tag::Item {
                    ordered: list.list_type == ListType::Ordered,
                    number: list.start,
                    padding: list.padding,
                },
                node,
                highlighter,
            ),
            NodeValue::TaskItem(task) => self.push_children(
                Tag::TaskItem {
                    checked: task.symbol.is_some(),
                },
                node,
                highlighter,
            ),
            NodeValue::Strong => self.push_children(Tag::Strong, node, highlighter),
            NodeValue::Emph => self.push_children(Tag::Emphasis, node, highlighter),
            NodeValue::Link(link) => {
                self.links.push(SharedString::from(link.url.clone()));
                self.push_children(Tag::Link(self.links.len() - 1), node, highlighter)
            }
            NodeValue::Text(text) => {
                let range = self.push_text(text);
                self.events.push(Event::Text(range));
            }
            NodeValue::Code(code) => {
                let range = self.push_text(&code.literal);
                self.events.push(Event::Code(range));
            }
            NodeValue::SoftBreak => self.events.push(Event::SoftBreak),
            NodeValue::LineBreak => self.events.push(Event::LineBreak),
            NodeValue::CodeBlock(code_block) if is_mermaid_info(&code_block.info) => {
                self.mermaid_sources.push(SharedString::from(
                    code_block.literal.trim_end().to_string(),
                ));
                self.events
                    .push(Event::Mermaid(self.mermaid_sources.len() - 1));
            }
            NodeValue::CodeBlock(code_block) => {
                let literal = code_block
                    .literal
                    .strip_suffix('\n')
                    .unwrap_or(&code_block.literal);
                let language = code_block.info.split_whitespace().next().unwrap_or("");
                self.code_blocks.push(CodeBlock {
                    language: SharedString::from(language.to_string()),
                    text: SharedString::from(literal.to_string()),
                    highlights: highlighter.highlight(literal, language),
                });
                self.events
                    .push(Event::CodeBlock(self.code_blocks.len() - 1));
            }
            _ => {}
        }
    }
}

fn block_key(
    source: &str,
    line_starts: &[usize],
    sourcepos: Sourcepos,
    links: &[SharedString],
) -> u64 {
    let start = line_starts
        .get(sourcepos.start.line.saturating_sub(1))
        .copied()
        .unwrap_or(source.len());
    let end = line_starts
        .get(sourcepos.end.line)
        .copied()
        .unwrap_or(source.len())
        .max(start);
    let mut hasher = DefaultHasher::new();
    source[start..end]
        .trim_end_matches(['\n', '\r'])
        .hash(&mut hasher);
    links.hash(&mut hasher);
    hasher.finish()
}

pub fn parse_links(document: &str) -> Vec<String> {
    let arena = Arena::new();
    let root = parse_document(&arena, document, &options());
    root.descendants()
        .filter_map(|node| match &node.data().value {
            NodeValue::Link(link) => Some(link.url.clone()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> ParsedMarkdown {
        ParsedMarkdown::parse(
            SharedString::from(source.to_string()),
            &HighlightTheme::default_light(),
            None,
        )
    }

    #[test]
    fn inline_events_reference_the_shared_text_buffer() {
        let parsed = parse("a **b** `c` [d](oden://item/1)");
        let texts: Vec<&str> = parsed
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Text(range) | Event::Code(range) => Some(&parsed.text[range.clone()]),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["a ", "b", " ", "c", " ", "d"]);
        assert_eq!(parsed.links, ["oden://item/1"]);
    }

    #[test]
    fn unchanged_code_blocks_reuse_their_highlights() {
        let theme = HighlightTheme::default_light();
        let code = "```rust\nfn main() {}\n```";
        let previous = parse(&format!("a\n\n{code}"));
        let edited = ParsedMarkdown::parse(
            SharedString::from(format!("ab\n\n{code}")),
            &theme,
            Some(&previous),
        );
        assert!(!edited.code_blocks[0].highlights.is_empty());
        assert!(Arc::ptr_eq(
            &previous.code_blocks[0].highlights,
            &edited.code_blocks[0].highlights
        ));
        assert_ne!(previous.blocks[0].key, edited.blocks[0].key);
        assert_eq!(previous.blocks[1].key, edited.blocks[1].key);
    }

    #[test]
    fn nested_links_are_collected() {
        let links = parse_links("- [a](x)\n  > [b](y)\n\n# [c](z)");
        assert_eq!(links, ["x", "y", "z"]);
    }

    #[test]
    fn duplicate_blocks_share_a_key_and_differ_by_occurrence() {
        let parsed = parse("same\n\nother\n\nsame");
        let keys: Vec<(u64, usize)> = parsed
            .blocks
            .iter()
            .map(|block| (block.key, block.occurrence))
            .collect();
        assert_eq!(keys[0].0, keys[2].0);
        assert_eq!((keys[0].1, keys[2].1), (0, 1));
    }

    #[test]
    fn editing_a_reference_definition_changes_the_key_of_its_users() {
        let before = parse("[link][r]\n\n[r]: https://a");
        let after = parse("[link][r]\n\n[r]: https://b");
        assert_ne!(before.blocks[0].key, after.blocks[0].key);
    }
}
