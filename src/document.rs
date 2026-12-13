//! 把 Markdown 收成一块一块的文字。
//!
//! 阅读器只需要标题、段落、列表、代码、引用、分隔线和图片。
//! 表格每行一个块，制表符分隔单元格，便于复制到电子表格。

use pulldown_cmark::{Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// 一块在窗口里单独排版的内容。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind
{
    Paragraph,
    Heading(u8),
    Code,
    List,
    Rule,
    Image,
    Table { header: bool, last: bool },
}

/// 一段连续的同一样式。偏移是 UTF-16，和 DirectWrite 的文本范围一致。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run
{
    pub start: u32,
    pub length: u32,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell
{
    pub start: u32,
    pub end: u32,
    pub align: Alignment,
}

/// 常驻 UTF-8 正文和 UTF-16 长度，排版可见块时再转换编码。
#[derive(Debug, Clone, PartialEq)]
pub struct Block
{
    pub kind: Kind,
    pub quoted: bool,
    pub alert: Option<BlockQuoteKind>,
    pub indent: u8,
    pub lang: String,
    pub text: String,
    pub utf16_len: u32,
    pub runs: Vec<Run>,
    pub cells: Box<[Cell]>,
    /// 图片目标。本地路径、网络地址都先原样留下，打开文件时再解析。
    pub image_dest: Option<String>,
}

impl Block
{
    pub fn utf16(&self) -> Vec<u16>
    {
        let mut units = Vec::with_capacity(self.utf16_len as usize);
        units.extend(self.text.encode_utf16());
        units
    }
}

/// 解析整篇 Markdown。
pub fn parse(markdown: &str) -> Vec<Block>
{
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_GFM);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);

    let mut builder = Builder::default();
    for event in Parser::new_ext(markdown, options)
    {
        builder.push(event);
    }
    builder.finish()
}

#[derive(Default)]
struct Builder
{
    blocks: Vec<Block>,
    lists: Vec<ListFrame>,
    quotes: Vec<Option<BlockQuoteKind>>,
    in_cell: bool,
    in_image: bool,
    alignment: Vec<Alignment>,
    image_dest: String,
    image_alt: String,
    row: Vec<Cell>,
    cell_start: u32,
    code_lang: String,
    text: String,
    utf16_len: u32,
    run_start: u32,
    run_len: u32,
    runs: Vec<Run>,
    bold: u32,
    italic: u32,
    strike: u32,
    code: bool,
    link: Option<String>,
    /// 当前块是列表项的第一块，需要带上圆点或序号。
    block_is_list: bool,
}

struct ListFrame
{
    ordered: bool,
    next_index: u64,
    in_item: bool,
    need_marker: bool,
    marker: String,
}

impl Default for ListFrame
{
    fn default() -> Self
    {
        Self
        {
            ordered: false,
            next_index: 1,
            in_item: false,
            need_marker: false,
            marker: String::new(),
        }
    }
}

impl Builder
{
    fn push(&mut self, event: Event<'_>)
    {
        match event
        {
            Event::Start(tag) => self.on_start(tag),
            Event::End(tag) => self.on_end(tag),
            Event::Text(text) => self.on_text(&text),
            Event::Code(text) => self.on_inline_code(&text),
            Event::InlineMath(text) | Event::DisplayMath(text) => self.on_inline_code(&text),
            Event::SoftBreak => self.on_text(" "),
            Event::HardBreak => self.on_text("\n"),
            Event::Rule => self.emit_rule(),
            Event::TaskListMarker(checked) => self.on_task(checked),
            Event::Html(raw) | Event::InlineHtml(raw) => self.on_html(&raw),
            Event::FootnoteReference(name) =>
            {
                self.on_text(&format!("[^{name}]"));
            }
        }
    }

    fn finish(mut self) -> Vec<Block>
    {
        if !self.text.is_empty()
        {
            self.emit(Kind::Paragraph);
        }
        self.blocks
    }

    fn on_start(&mut self, tag: Tag<'_>)
    {
        match tag
        {
            Tag::Paragraph | Tag::TableHead | Tag::TableRow | Tag::HtmlBlock => {}
            Tag::Heading { .. } =>
            {
                self.flush_pending_paragraph();
            }
            Tag::BlockQuote(kind) =>
            {
                self.flush_pending_paragraph();
                self.quotes.push(kind);
                if let Some(alert) = kind
                {
                    self.set_bold(true);
                    self.append(match alert {
                        BlockQuoteKind::Note => "Note",
                        BlockQuoteKind::Tip => "Tip",
                        BlockQuoteKind::Important => "Important",
                        BlockQuoteKind::Warning => "Warning",
                        BlockQuoteKind::Caution => "Caution",
                    });
                    self.set_bold(false);
                    self.append("\n");
                }
            }
            Tag::CodeBlock(kind) =>
            {
                self.flush_pending_paragraph();
                self.code_lang = match kind
                {
                    CodeBlockKind::Fenced(lang) => lang.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
            }
            Tag::List(start) =>
            {
                self.lists.push(ListFrame
                {
                    ordered: start.is_some(),
                    next_index: start.unwrap_or(1),
                    ..ListFrame::default()
                });
            }
            Tag::Item => self.open_item(),
            Tag::Emphasis => self.set_italic(true),
            Tag::Strong => self.set_bold(true),
            Tag::Strikethrough => self.set_strike(true),
            Tag::Link { dest_url, .. } =>
            {
                self.close_run();
                self.link = Some(dest_url.to_string());
            }
            Tag::Image { .. } if self.in_cell => {}
            Tag::Image { dest_url, .. } =>
            {
                self.flush_pending_paragraph();
                self.in_image = true;
                self.image_dest = dest_url.to_string();
                self.image_alt.clear();
            }
            Tag::TableCell =>
            {
                self.in_cell = true;
                if !self.row.is_empty()
                {
                    self.append("\t");
                    self.close_run();
                }
                self.cell_start = self.utf16_len;
            }
            Tag::Table(align) =>
            {
                self.flush_pending_paragraph();
                self.alignment = align;
            }
            Tag::FootnoteDefinition(name) =>
            {
                self.flush_pending_paragraph();
                self.append(&format!("[^{name}]: "));
                self.close_run();
            }
            Tag::MetadataBlock(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::Superscript
            | Tag::Subscript => {}
        }
    }

    fn on_end(&mut self, tag: TagEnd)
    {
        match tag
        {
            TagEnd::Paragraph if self.in_cell => {}
            TagEnd::Paragraph => self.emit(Kind::Paragraph),
            TagEnd::Heading(level) => self.emit(Kind::Heading(heading_number(level))),
            TagEnd::CodeBlock => self.emit(Kind::Code),
            TagEnd::BlockQuote(_) =>
            {
                self.flush_pending_paragraph();
                self.quotes.pop();
            }
            TagEnd::List(_) =>
            {
                self.lists.pop();
            }
            TagEnd::Item =>
            {
                // 紧凑列表不会包一层段落，这里把这一项的文字收成一块。
                if !self.text.is_empty()
                {
                    self.emit(Kind::Paragraph);
                }
                if let Some(frame) = self.lists.last_mut()
                {
                    frame.in_item = false;
                    frame.need_marker = false;
                }
            }
            TagEnd::Emphasis => self.set_italic(false),
            TagEnd::Strong => self.set_bold(false),
            TagEnd::Strikethrough => self.set_strike(false),
            TagEnd::Link =>
            {
                self.close_run();
                self.link = None;
            }
            TagEnd::Image if self.in_cell => {}
            TagEnd::Image => self.emit_image(),
            TagEnd::TableCell =>
            {
                self.in_cell = false;
                self.close_run();
                self.row.push(Cell {
                    start: self.cell_start,
                    end: self.utf16_len,
                    align: self.alignment.get(self.row.len()).copied().unwrap_or(Alignment::None),
                });
            }
            TagEnd::TableRow => self.emit_row(false),
            TagEnd::TableHead => self.emit_row(true),
            TagEnd::Table =>
            {
                if let Some(Block { kind: Kind::Table { last, .. }, .. }) = self.blocks.last_mut()
                {
                    *last = true;
                }
            }
            TagEnd::FootnoteDefinition =>
            {
                if !self.text.is_empty()
                {
                    self.emit(Kind::Paragraph);
                }
            }
            TagEnd::HtmlBlock
            | TagEnd::MetadataBlock(_)
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::Superscript
            | TagEnd::Subscript => {}
        }
    }

    fn on_text(&mut self, text: &str)
    {
        if self.in_image
        {
            self.image_alt.push_str(text);
            return;
        }
        self.push_text(text);
    }

    fn on_html(&mut self, raw: &str)
    {
        let trimmed = raw.trim().to_ascii_lowercase();
        if trimmed == "<br>" || trimmed == "<br/>" || trimmed == "<br />"
        {
            self.on_text("\n");
        }
    }

    fn on_inline_code(&mut self, text: &str)
    {
        if self.in_image
        {
            self.image_alt.push_str(text);
            return;
        }
        self.close_run();
        self.code = true;
        self.push_text(text);
        self.close_run();
        self.code = false;
    }

    fn on_task(&mut self, checked: bool)
    {
        if let Some(frame) = self.lists.last_mut()
        {
            frame.marker = if checked
            {
                "[x] ".to_string()
            }
            else
            {
                "[ ] ".to_string()
            };
            frame.need_marker = true;
        }
    }

    fn open_item(&mut self)
    {
        if self.lists.is_empty()
        {
            return;
        }
        let marker = {
            let frame = self.lists.last_mut().expect("list frame");
            if frame.ordered
            {
                let number = frame.next_index;
                frame.next_index += 1;
                format!("{number}. ")
            }
            else
            {
                "• ".to_string()
            }
        };
        let frame = self.lists.last_mut().expect("list frame");
        frame.in_item = true;
        frame.need_marker = true;
        frame.marker = marker;
    }

    fn set_bold(&mut self, on: bool)
    {
        self.close_run();
        if on
        {
            self.bold += 1;
        }
        else
        {
            self.bold = self.bold.saturating_sub(1);
        }
    }

    fn set_italic(&mut self, on: bool)
    {
        self.close_run();
        if on
        {
            self.italic += 1;
        }
        else
        {
            self.italic = self.italic.saturating_sub(1);
        }
    }

    fn set_strike(&mut self, on: bool)
    {
        self.close_run();
        if on
        {
            self.strike += 1;
        }
        else
        {
            self.strike = self.strike.saturating_sub(1);
        }
    }

    fn push_text(&mut self, text: &str)
    {
        if !self.in_cell { self.insert_marker(); }
        self.append(text);
    }

    /// 列表项的第一段文字前面补上圆点、序号或复选框。
    fn insert_marker(&mut self)
    {
        let marker = {
            let Some(frame) = self.lists.iter_mut().rev().find(|frame| frame.need_marker) else
            {
                return;
            };
            frame.need_marker = false;
            std::mem::take(&mut frame.marker)
        };
        self.block_is_list = true;

        self.close_run();
        let saved = (self.bold, self.italic, self.strike, self.code, self.link.clone());
        self.bold = 0;
        self.italic = 0;
        self.strike = 0;
        self.code = false;
        self.link = None;
        self.append(&marker);
        self.close_run();
        self.bold = saved.0;
        self.italic = saved.1;
        self.strike = saved.2;
        self.code = saved.3;
        self.link = saved.4;
    }

    fn append(&mut self, text: &str)
    {
        if text.is_empty()
        {
            return;
        }
        if self.run_len == 0
        {
            self.run_start = self.utf16_len;
        }
        let units = utf16_len(text);
        self.text.push_str(text);
        self.utf16_len += units;
        self.run_len += units;
    }

    fn close_run(&mut self)
    {
        if self.run_len == 0
        {
            return;
        }
        // 默认文字继承块样式。列表开头的标记需要独立的颜色和字距。
        let marker = self.block_is_list && self.run_start == 0;
        if !marker && self.bold == 0 && self.italic == 0 && self.strike == 0
            && !self.code && self.link.is_none()
        {
            self.run_len = 0;
            return;
        }
        if self.runs.is_empty() { self.runs.reserve_exact(if marker { 1 } else { 2 }); }
        self.runs.push(Run
        {
            start: self.run_start,
            length: self.run_len,
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code: self.code,
            link: self.link.clone(),
        });
        self.run_len = 0;
    }

    fn flush_pending_paragraph(&mut self)
    {
        if !self.text.is_empty()
        {
            self.emit(Kind::Paragraph);
        }
    }

    fn emit(&mut self, mut kind: Kind)
    {
        if matches!(kind, Kind::Code)
        {
            self.trim_one_newline();
        }
        self.insert_marker();
        self.close_run();

        if self.block_is_list && !matches!(kind, Kind::Code | Kind::Heading(_))
        {
            kind = Kind::List;
        }

        let empty = self.text.trim().is_empty();
        if empty && !matches!(kind, Kind::Code | Kind::Image | Kind::Rule)
        {
            self.reset_buf();
            return;
        }

        let indent = self.lists.iter().filter(|frame| frame.in_item).count() as u8;
        let lang = if matches!(kind, Kind::Code)
        {
            std::mem::take(&mut self.code_lang)
        }
        else
        {
            String::new()
        };

        let block = self.make_block(kind, indent, lang);
        self.blocks.push(block);
        self.reset_buf();
    }

    fn emit_image(&mut self)
    {
        self.in_image = false;
        let dest = std::mem::take(&mut self.image_dest);
        let alt = std::mem::take(&mut self.image_alt);
        let indent = self.lists.iter().filter(|frame| frame.in_item).count() as u8;
        let quoted = !self.quotes.is_empty();
        self.blocks.push(Block
        {
            kind: Kind::Image,
            cells: Box::default(),
            quoted,
            alert: self.quotes.last().copied().flatten(),
            indent,
            lang: String::new(),
            utf16_len: utf16_len(&alt),
            text: alt,
            runs: Vec::new(),
            image_dest: Some(dest),
        });
    }

    fn emit_row(&mut self, header: bool)
    {
        if self.row.is_empty() { return; }
        let indent = self.lists.iter().filter(|frame| frame.in_item).count() as u8;
        let mut block = self.make_block(Kind::Table { header, last: false }, indent, String::new());
        block.cells = std::mem::take(&mut self.row).into_boxed_slice();
        self.blocks.push(block);
        self.reset_buf();
    }

    fn emit_rule(&mut self)
    {
        self.flush_pending_paragraph();
        let indent = self.lists.iter().filter(|frame| frame.in_item).count() as u8;
        self.blocks.push(Block
        {
            kind: Kind::Rule,
            quoted: !self.quotes.is_empty(),
            alert: self.quotes.last().copied().flatten(),
            indent,
            lang: String::new(),
            text: String::new(),
            utf16_len: 0,
            runs: Vec::new(),
            cells: Box::default(),
            image_dest: None,
        });
    }

    fn make_block(&mut self, kind: Kind, indent: u8, lang: String) -> Block
    {
        let text = std::mem::take(&mut self.text);
        let runs = std::mem::take(&mut self.runs);
        Block
        {
            kind,
            quoted: !self.quotes.is_empty(),
            alert: self.quotes.last().copied().flatten(),
            indent,
            lang,
            text,
            utf16_len: self.utf16_len,
            runs,
            cells: Box::default(),
            image_dest: None,
        }
    }

    fn reset_buf(&mut self)
    {
        self.text.clear();
        self.runs.clear();
        self.utf16_len = 0;
        self.run_start = 0;
        self.run_len = 0;
        self.block_is_list = false;
    }

    fn trim_one_newline(&mut self)
    {
        if self.text.ends_with('\n')
        {
            self.text.pop();
            self.unpop_unit();
        }
        if self.text.ends_with('\r')
        {
            self.text.pop();
            self.unpop_unit();
        }
    }

    fn unpop_unit(&mut self)
    {
        self.utf16_len = self.utf16_len.saturating_sub(1);
        if self.run_len > 0
        {
            self.run_len = self.run_len.saturating_sub(1);
        }
    }
}

fn utf16_len(text: &str) -> u32
{
    if text.is_ascii() { text.len() as u32 } else { text.encode_utf16().count() as u32 }
}

fn heading_number(level: HeadingLevel) -> u8
{
    match level
    {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn github_alerts_end_with_their_quote()
    {
        let blocks = parse("> [!WARNING]\n> **Check** the file.\n>\n> Second.\n\n> Plain.\n\nEnd.");
        assert_eq!(blocks[0].text, "Warning\nCheck the file.");
        assert_eq!(blocks[1].alert, Some(BlockQuoteKind::Warning));
        assert!(blocks[2].quoted && blocks[2].alert.is_none());
        assert!(!blocks[3].quoted);
    }

    #[test]
    fn heading_paragraph_and_link()
    {
        let blocks = parse("# 标题\n\n见 [文档](notes/a.md)。\n");
        assert!(matches!(blocks[0].kind, Kind::Heading(1)));
        assert_eq!(blocks[0].text, "标题");
        let link = blocks[1]
            .runs
            .iter()
            .find_map(|run| run.link.clone())
            .expect("link");
        assert_eq!(link, "notes/a.md");
        assert!(blocks[1].text.contains("文档"));
    }

    #[test]
    fn soft_breaks_flow_and_explicit_breaks_remain()
    {
        let blocks = parse("one\ntwo  \nthree<br>four\n\n    a\n    b");
        assert_eq!(blocks[0].text, "one two\nthree\nfour");
        assert_eq!(blocks[1].text, "a\nb");
    }

    #[test]
    fn list_code_and_task()
    {
        let markdown = "- 甲\n- [x] 完成\n\n```rust\nfn main() {}\n```\n";
        let blocks = parse(markdown);
        assert_eq!(blocks[0].kind, Kind::List);
        assert!(blocks[0].text.starts_with("• "));
        assert!(blocks[1].text.starts_with("[x] "), "{}", blocks[1].text);
        let code = blocks.iter().find(|block| block.kind == Kind::Code).expect("code");
        assert_eq!(code.lang, "rust");
        assert_eq!(code.text, "fn main() {}");
    }

    #[test]
    fn image_is_its_own_block()
    {
        let blocks = parse("前文\n\n![示意图](pic/a.png)\n");
        let image = blocks.iter().find(|block| block.kind == Kind::Image).expect("image");
        assert_eq!(image.text, "示意图");
        assert_eq!(image.image_dest.as_deref(), Some("pic/a.png"));
    }
}
