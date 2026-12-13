//! Event-walk state machine turning `pulldown-cmark` events into `markdown_ir::Block`s.

use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Tag, TagEnd};

use super::{Block, InlineRun, ListItem, TableAlignment, is_fence_closed};
use crate::syntax::{Lang, detect_lang};

#[derive(Clone, Copy, Default)]
struct StyleStack {
    bold: bool,
    italic: bool,
    strikethrough: bool,
}

enum Container {
    Root(Vec<Block>),
    BlockQuote(Vec<Block>),
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    Item(Vec<Block>),
}

pub(crate) struct ParseState<'a> {
    source: &'a str,
    stack: Vec<Container>,
    runs: Vec<InlineRun>,
    style_stack: StyleStack,
    in_heading: Option<u8>,
    blockquote_depth: usize,
    in_code_block: bool,
    code_language: Option<String>,
    code_lang: Option<Lang>,
    code_range: Option<Range<usize>>,
    code_buf: String,
    in_link: bool,
    link_url: String,
    link_emitted: bool,
    in_table: bool,
    table_alignments: Vec<TableAlignment>,
    table_header: Vec<String>,
    table_rows: Vec<Vec<String>>,
    table_row: Vec<String>,
    current_cell: String,
}

impl<'a> ParseState<'a> {
    pub(crate) fn new(source: &'a str) -> Self {
        Self {
            source,
            stack: vec![Container::Root(Vec::new())],
            runs: Vec::new(),
            style_stack: StyleStack::default(),
            in_heading: None,
            blockquote_depth: 0,
            in_code_block: false,
            code_language: None,
            code_lang: None,
            code_range: None,
            code_buf: String::new(),
            in_link: false,
            link_url: String::new(),
            link_emitted: false,
            in_table: false,
            table_alignments: Vec::new(),
            table_header: Vec::new(),
            table_rows: Vec::new(),
            table_row: Vec::new(),
            current_cell: String::new(),
        }
    }

    fn active_link(&self) -> Option<String> {
        self.in_link.then(|| self.link_url.clone())
    }

    fn push_block(&mut self, block: Block) {
        match self.stack.last_mut() {
            Some(Container::Root(blocks))
            | Some(Container::BlockQuote(blocks))
            | Some(Container::Item(blocks)) => blocks.push(block),
            Some(Container::List { items, .. }) => items.push(ListItem {
                blocks: vec![block],
            }),
            None => {}
        }
    }

    fn push_item(&mut self, item: ListItem) {
        match self.stack.last_mut() {
            Some(Container::List { items, .. }) => items.push(item),
            Some(Container::Root(blocks))
            | Some(Container::BlockQuote(blocks))
            | Some(Container::Item(blocks)) => blocks.extend(item.blocks),
            None => {}
        }
    }

    fn flush_inline(&mut self) {
        if let Some(level) = self.in_heading.take() {
            let runs = std::mem::take(&mut self.runs);
            self.push_block(Block::Heading { level, runs });
            return;
        }
        if self.runs.is_empty() {
            return;
        }
        let runs = std::mem::take(&mut self.runs);
        self.push_block(Block::Paragraph(runs));
    }

    pub(crate) fn handle_event(&mut self, event: Event<'_>, range: Range<usize>) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                self.flush_inline();
                self.in_heading = Some(heading_level_u8(level));
            }
            Event::End(TagEnd::Heading(_)) => {
                let level = self.in_heading.take().unwrap_or(1);
                let runs = std::mem::take(&mut self.runs);
                self.push_block(Block::Heading { level, runs });
            }

            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => self.flush_inline(),

            Event::Start(Tag::List(first)) => {
                self.flush_inline();
                self.stack.push(Container::List {
                    ordered: first.is_some(),
                    start: first.unwrap_or(1),
                    items: Vec::new(),
                });
            }
            Event::End(TagEnd::List(_)) => {
                self.flush_inline();
                if let Some(Container::List {
                    ordered,
                    start,
                    items,
                }) = self.stack.pop()
                    && !items.is_empty()
                {
                    self.push_block(Block::List {
                        ordered,
                        start,
                        items,
                    });
                }
            }

            Event::Start(Tag::Item) => {
                self.flush_inline();
                self.stack.push(Container::Item(Vec::new()));
            }
            Event::End(TagEnd::Item) => {
                self.flush_inline();
                if let Some(Container::Item(blocks)) = self.stack.pop() {
                    self.push_item(ListItem { blocks });
                }
            }

            Event::Start(Tag::BlockQuote(_)) => {
                self.flush_inline();
                self.blockquote_depth += 1;
                self.stack.push(Container::BlockQuote(Vec::new()));
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                self.flush_inline();
                self.blockquote_depth = self.blockquote_depth.saturating_sub(1);
                if let Some(Container::BlockQuote(blocks)) = self.stack.pop()
                    && !blocks.is_empty()
                {
                    self.push_block(Block::BlockQuote(blocks));
                }
            }

            Event::Start(Tag::CodeBlock(kind)) => {
                self.flush_inline();
                match kind {
                    CodeBlockKind::Fenced(info) => {
                        let trimmed = info.trim();
                        self.code_language = (!trimmed.is_empty()).then(|| trimmed.to_string());
                        self.code_lang = detect_lang(&info);
                        self.code_range = Some(range);
                    }
                    CodeBlockKind::Indented => {
                        self.code_language = None;
                        self.code_lang = None;
                        self.code_range = None;
                    }
                }
                self.in_code_block = true;
                self.code_buf.clear();
            }
            Event::End(TagEnd::CodeBlock) => {
                self.in_code_block = false;
                let closed = match self.code_range.take() {
                    Some(r) => is_fence_closed(self.source, r, self.blockquote_depth),
                    None => true,
                };
                let text = std::mem::take(&mut self.code_buf);
                let language = self.code_language.take();
                let lang = self.code_lang.take();
                self.push_block(Block::Code {
                    language,
                    lang,
                    text,
                    closed,
                });
            }

            Event::Start(Tag::Table(alignments)) => {
                self.flush_inline();
                self.in_table = true;
                self.table_alignments = alignments.into_iter().map(map_alignment).collect();
                self.table_header.clear();
                self.table_rows.clear();
            }
            Event::End(TagEnd::Table) => {
                self.in_table = false;
                if !self.table_header.is_empty() || !self.table_rows.is_empty() {
                    let alignments = std::mem::take(&mut self.table_alignments);
                    let header = std::mem::take(&mut self.table_header);
                    let rows = std::mem::take(&mut self.table_rows);
                    self.push_block(Block::Table {
                        alignments,
                        header,
                        rows,
                    });
                }
            }
            Event::Start(Tag::TableHead) | Event::Start(Tag::TableRow) => {
                self.table_row.clear();
            }
            Event::End(TagEnd::TableHead) => {
                if !self.table_row.is_empty() {
                    self.table_header = std::mem::take(&mut self.table_row);
                }
            }
            Event::End(TagEnd::TableRow) => {
                if !self.table_row.is_empty() {
                    self.table_rows.push(std::mem::take(&mut self.table_row));
                }
            }
            Event::Start(Tag::TableCell) => {
                self.current_cell.clear();
            }
            Event::End(TagEnd::TableCell) => {
                self.table_row.push(self.current_cell.trim().to_string());
                self.current_cell.clear();
            }

            Event::Start(Tag::Emphasis) => self.style_stack.italic = true,
            Event::End(TagEnd::Emphasis) => self.style_stack.italic = false,
            Event::Start(Tag::Strong) => self.style_stack.bold = true,
            Event::End(TagEnd::Strong) => self.style_stack.bold = false,
            Event::Start(Tag::Strikethrough) => self.style_stack.strikethrough = true,
            Event::End(TagEnd::Strikethrough) => self.style_stack.strikethrough = false,

            Event::Start(Tag::Link { dest_url, .. }) => {
                self.in_link = true;
                self.link_url = dest_url.to_string();
                self.link_emitted = false;
            }
            Event::End(TagEnd::Link) => {
                if !self.in_table && !self.link_emitted && !self.link_url.is_empty() {
                    self.runs.push(InlineRun {
                        text: String::new(),
                        bold: self.style_stack.bold,
                        italic: self.style_stack.italic,
                        strikethrough: self.style_stack.strikethrough,
                        code: false,
                        link: Some(self.link_url.clone()),
                    });
                }
                self.in_link = false;
                self.link_url.clear();
                self.link_emitted = false;
            }

            Event::Text(t) => {
                if self.in_code_block {
                    self.code_buf.push_str(&t);
                } else if self.in_table {
                    self.current_cell.push_str(&t);
                } else {
                    let link = self.active_link();
                    if link.is_some() {
                        self.link_emitted = true;
                    }
                    self.runs.push(InlineRun {
                        text: t.to_string(),
                        bold: self.style_stack.bold,
                        italic: self.style_stack.italic,
                        strikethrough: self.style_stack.strikethrough,
                        code: false,
                        link,
                    });
                }
            }

            Event::Code(t) => {
                if self.in_table {
                    self.current_cell.push_str(&t);
                } else {
                    let link = self.active_link();
                    if link.is_some() {
                        self.link_emitted = true;
                    }
                    self.runs.push(InlineRun {
                        text: t.to_string(),
                        bold: self.style_stack.bold,
                        italic: self.style_stack.italic,
                        strikethrough: self.style_stack.strikethrough,
                        code: true,
                        link,
                    });
                }
            }

            Event::Rule => {
                self.flush_inline();
                self.push_block(Block::ThematicBreak);
            }

            Event::SoftBreak | Event::HardBreak => {
                if self.in_table {
                    self.current_cell.push(' ');
                } else {
                    self.runs.push(InlineRun {
                        text: " ".to_string(),
                        bold: false,
                        italic: false,
                        strikethrough: false,
                        code: false,
                        link: self.active_link(),
                    });
                }
            }

            _ => {}
        }
    }

    pub(crate) fn finish(mut self) -> Vec<Block> {
        self.flush_inline();
        while self.stack.len() > 1 {
            match self.stack.pop() {
                Some(Container::BlockQuote(blocks)) => {
                    if !blocks.is_empty() {
                        self.push_block(Block::BlockQuote(blocks));
                    }
                }
                Some(Container::List {
                    ordered,
                    start,
                    items,
                }) => {
                    if !items.is_empty() {
                        self.push_block(Block::List {
                            ordered,
                            start,
                            items,
                        });
                    }
                }
                Some(Container::Item(blocks)) => {
                    self.push_item(ListItem { blocks });
                }
                Some(Container::Root(blocks)) => return blocks,
                None => break,
            }
        }
        match self.stack.pop() {
            Some(Container::Root(blocks)) => blocks,
            Some(Container::BlockQuote(_))
            | Some(Container::List { .. })
            | Some(Container::Item(_))
            | None => Vec::new(),
        }
    }
}

fn heading_level_u8(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn map_alignment(alignment: Alignment) -> TableAlignment {
    match alignment {
        Alignment::None => TableAlignment::None,
        Alignment::Left => TableAlignment::Left,
        Alignment::Center => TableAlignment::Center,
        Alignment::Right => TableAlignment::Right,
    }
}
