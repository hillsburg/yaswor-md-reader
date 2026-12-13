//! 把文档画到窗口上。
//!
//! 字形走 DirectWrite，合成走 Direct2D。这两套都是系统组件，
//! 进程起来就能画，不用再加载浏览器或者显卡抽象层。

mod outline;
mod preview;
mod search;
#[cfg(test)]
mod stability;

use std::path::{Path, PathBuf};

use windows::{
    core::{w, IUnknown, Interface, Result as WinResult, BOOL, PCWSTR},
    Win32::Foundation::D2DERR_RECREATE_TARGET,
    Win32::Graphics::Direct2D::{
        Common::*,
        *,
    },
    Win32::Graphics::DirectWrite::*,
    Win32::Graphics::Dxgi::Common::*,
};
use windows_numerics::Vector2;

use crate::document::{Block, Kind};
use crate::image_decode::{Decoder, CpuImage};
use crate::util::{dip_to_px, heading_key, px_to_dip};

const DOC_TOP: f32 = 30.0;
const DOC_BOTTOM: f32 = 48.0;
use crate::style::{Style, mix};
const CODE_PAD: f32 = 16.0;
const QUOTE_PAD: f32 = 18.0;
const BODY_SIZE: f32 = 17.0;
const CODE_SIZE: f32 = 14.5;
const HEADINGS: [f32; 6] = [31.0, 24.0, 20.5, 18.5, 17.0, 16.0];
const GUTTER: f32 = 14.0;
const FIND_H: f32 = 42.0;

/// 指针事件处理完后，窗口过程要做的事。
pub struct PointerEffect
{
    pub capture: bool,
    pub redraw: bool,
    pub link: Option<String>,
    pub departure: Option<crate::positions::Position>,
}

struct Fonts
{
    chinese: Vec<u16>,
    mono: Vec<u16>,
    code_size: f32,
    body: IDWriteTextFormat,
    heading: Vec<IDWriteTextFormat>,
    code: IDWriteTextFormat,
    caption: IDWriteTextFormat,
    hint: IDWriteTextFormat,
}

struct Brushes
{
    text: ID2D1SolidColorBrush,
    muted: ID2D1SolidColorBrush,
    heading: ID2D1SolidColorBrush,
    quote_bg: ID2D1SolidColorBrush,
    code_bg: ID2D1SolidColorBrush,
    inline_bg: ID2D1SolidColorBrush,
    quote: ID2D1SolidColorBrush,
    link: ID2D1SolidColorBrush,
    select: ID2D1SolidColorBrush,
    matched: ID2D1SolidColorBrush,
    caution: ID2D1SolidColorBrush,
    rule: ID2D1SolidColorBrush,
    thumb: ID2D1SolidColorBrush,
    find_bg: ID2D1SolidColorBrush,
    syntax: [ID2D1SolidColorBrush; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Caret
{
    block: usize,
    pos: u32,
}

struct Hit
{
    insertion: Caret,
    glyph: Option<Caret>,
}

struct CellLayout
{
    left: f32,
    right: f32,
    inset: f32,
    layout: IDWriteTextLayout,
}

#[derive(Default)]
struct Laid
{
    y: f32,
    height: f32,
    text_y: f32,
    text_h: f32,
    image_y: f32,
    image_w: f32,
    image_h: f32,
    indent: f32,
    // 同一表格的所有行共用表头的水平偏移，表头布局被回收后仍保留。
    pan_owner: usize,
    pan: f32,
    overflow: f32,
    layout: Option<IDWriteTextLayout>,
    cells: Box<[CellLayout]>,
}

// 每个块只存一个索引。同一文档中路径相同的图片共用尺寸、位图和解码状态。
#[derive(Default)]
struct Images
{
    by_block: Vec<usize>,
    sources: Vec<ImageJob>,
}

impl Images
{
    fn new(blocks: &[Block], base: Option<&Path>) -> Self
    {
        let mut paths = std::collections::BTreeMap::new();
        let mut sources: Vec<ImageJob> = Vec::new();
        let by_block = blocks.iter().enumerate().map(|(i, block)| {
            let Some(path) = image_path(base, block) else { return usize::MAX };
            let id = *paths.entry(path).or_insert_with(|| {
                sources.push(ImageJob { first: i, ..Default::default() });
                sources.len() - 1
            });
            sources[id].last = i;
            id
        }).collect();
        for (path, id) in paths { sources[id].path = path; }
        Self { by_block, sources }
    }

    fn get(&self, index: usize) -> Option<&ImageJob>
    {
        self.sources.get(*self.by_block.get(index)?)
    }

    fn get_mut(&mut self, index: usize) -> Option<&mut ImageJob>
    {
        self.sources.get_mut(*self.by_block.get(index)?)
    }
}

#[derive(Default)]
struct ImageJob
{
    first: usize,
    last: usize,
    keep: bool,
    failed: bool,
    path: PathBuf,
    original: Option<(u32, u32)>,
    bitmap: Option<ID2D1Bitmap>,
    bytes: usize,
}

struct View
{
    panel: f32,
    width: f32,
    view_h: f32,
    col: f32,
    origin_x: f32,
}

fn welcome_center(view: &View) -> (f32, f32)
{
    (view.origin_x + view.col * 0.5, view.view_h * 0.5 + 12.0)
}

struct PanBar
{
    left: f32,
    width: f32,
    start: f32,
    thumb: f32,
    y: f32,
}

/// 一篇文档的排版和绘制状态。只在界面线程使用。
pub struct Painter
{
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    brushes: Option<Brushes>,
    fonts: Option<Fonts>,
    blocks: Vec<Block>,
    jobs: Images,
    decoder: Option<Decoder>,
    loading: Option<(u64, usize)>,
    generation: u64,
    cached: Vec<usize>,
    laid: Vec<Laid>,
    layout_range: std::ops::Range<usize>,
    dpi: f32,
    px_w: u32,
    px_h: u32,
    scale: f32,
    spacious: bool,
    scroll_y: f32,
    total_h: f32,
    laid_col: f32,
    anchor: Option<Caret>,
    caret: Option<Caret>,
    selecting: bool,
    press_x: f32,
    press_y: f32,
    press_moved: bool,
    press_link: Option<String>,
    press_image: Option<usize>,
    preview: Option<preview::Preview>,
    scroll_grab: Option<f32>,
    pan_grab: Option<(usize, f32)>,
    open_pressed: bool,
    find_open: bool,
    find_query: String,
    search: Option<search::Search>,
    copied: Option<usize>,
    press_code: Option<usize>,
    hover_link: bool,
    hover_point: Option<(i32, i32)>,
    pub controls_hidden: bool,
    paint_error_shown: bool,
    pub style: Style,
    outline: outline::Outline,
    pending_position: Option<crate::positions::Position>,
}

impl Painter
{
    pub fn new() -> WinResult<Self>
    {
        unsafe
        {
            // 文件对话框使用 STA，图片解码线程单独初始化 COM。
            let _ = co_initialize();
            let options = D2D1_FACTORY_OPTIONS
            {
                debugLevel: D2D1_DEBUG_LEVEL_NONE,
            };
            let d2d: ID2D1Factory = D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&options as *const _),
            )?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Self
            {
                d2d,
                dwrite,
                rt: None,
                brushes: None,
                fonts: None,
                blocks: Vec::new(),
                jobs: Images::default(),
                decoder: None,
                loading: None,
                generation: 0,
                cached: Vec::new(),
                laid: Vec::new(),
                layout_range: 0..0,
                dpi: 96.0,
                px_w: 1,
                px_h: 1,
                scale: 1.0,
                spacious: false,
                scroll_y: 0.0,
                total_h: 0.0,
                laid_col: 0.0,
                anchor: None,
                caret: None,
                selecting: false,
                press_x: 0.0,
                press_y: 0.0,
                press_moved: false,
                press_link: None,
                press_image: None,
                preview: None,
                scroll_grab: None,
                pan_grab: None,
                open_pressed: false,
                find_open: false,
                find_query: String::new(),
                search: None,
                copied: None,
                press_code: None,
                hover_link: false,
                hover_point: None,
                controls_hidden: false,
                paint_error_shown: false,
                style: Style::default(),
                outline: outline::Outline::default(),
                pending_position: None,
            })
        }
    }

    pub fn resize(&mut self, hwnd: windows::Win32::Foundation::HWND, width: u32, height: u32)
    {
        self.px_w = width.max(1);
        self.px_h = height.max(1);
        let old_dpi = self.dpi;
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as f32 };
        if dpi > 0.0
        {
            self.dpi = dpi;
        }
        if let Err(error) = self.ensure_target(hwnd)
        {
            self.report(hwnd, &error);
            return;
        }
        let column = self.view().col;
        if (column - self.laid_col).abs() > 0.5 || self.laid.len() != self.blocks.len() || old_dpi != self.dpi
        {
            if let Err(error) = self.rebuild()
            {
                self.report(hwnd, &error);
            }
        }
        else
        {
            self.scroll_by(0.0);
        }
    }

    pub fn bookmark(&self) -> crate::positions::Position
    {
        self.pending_position.unwrap_or_else(|| self.reading_position())
    }

    pub fn resume(&mut self, pos: crate::positions::Position)
    {
        let (index, fraction, bottom) = pos;
        if self.laid.is_empty()
        {
            self.pending_position = Some(pos);
            return;
        }
        if pos == (0, 0.0, false) { self.scroll_edge(false); }
        else if bottom { self.scroll_edge(true); }
        else if index < self.laid.len() && self.prepare_at(pos).is_ok()
        {
            self.scroll_y = self.laid[index].y + fraction * self.laid[index].height;
            self.scroll_by(0.0);
        }
    }

    pub fn set_document(&mut self, blocks: Vec<Block>, base: Option<&Path>)
    {
        self.generation = self.generation.wrapping_add(1);
        self.cached.clear();
        self.close_preview();
        self.press_image = None;
        self.copied = None;
        self.cancel_drag();
        self.press_code = None;
        self.selecting = false;
        self.hover_link = false;
        self.hover_point = None;
        self.jobs = Images::new(&blocks, base);
        self.pending_position = None;
        self.outline.headings = blocks.iter().enumerate()
            .filter_map(|(i, b)| matches!(b.kind, Kind::Heading(_)).then_some(i)).collect();
        self.outline.hover = None;
        self.outline.scroll = 0.0;
        self.blocks = blocks;
        self.laid.clear();
        // 相近大小的文档复用存储，大文件切到小文件时归还多余容量。
        let count = self.blocks.len();
        if self.laid.capacity() > count.saturating_mul(4).max(1024)
        {
            self.laid = Vec::new();
        }
        self.laid.reserve_exact(count);
        self.layout_range = 0..0;
        self.total_h = 0.0;
        self.anchor = None;
        self.caret = None;
        self.scroll_y = 0.0;
        self.search = None;
        self.laid_col = 0.0;
        if self.px_w > 1
        {
            let _ = self.rebuild();
        }
    }

    fn image_window(&self) -> std::ops::Range<usize>
    {
        let top = self.scroll_y;
        let h = self.view().view_h;
        let first = self.laid.partition_point(|l| l.y + l.height < top - h * 0.5);
        let end = self.laid.partition_point(|l| l.y <= top + h * 1.5);
        first..end
    }

    // 只保留视口及上下半屏的位图。滚出缓存后仍保留尺寸，避免滚动条跳动。
    fn schedule_image(&mut self, hwnd: windows::Win32::Foundation::HWND)
    {
        if self.rt.is_none() { return; }
        let std::ops::Range { start: first, end } = self.image_window();
        let visible = self.laid.partition_point(|l| l.y + l.height < self.scroll_y);
        let mut budget = 64 * 1024 * 1024;
        let mut next = None;
        // 每张图仅按第一个可见引用计费。缓存中存的是来源编号，不是块编号。
        for &id in &self.cached { self.jobs.sources[id].keep = false; }
        for i in (visible..end).chain((first..visible).rev())
        {
            let Some(job) = self.jobs.get_mut(i) else { continue };
            if job.failed || job.keep { continue; }
            if job.bitmap.is_some()
            {
                if job.bytes > budget { continue; }
                budget -= job.bytes;
                job.keep = true;
            }
            else if self.loading.is_none() && next.is_none() && budget >= crate::image_decode::MAX_BYTES
            {
                next = Some((i, job.path.clone()));
                budget -= crate::image_decode::MAX_BYTES;
            }
        }
        self.cached.retain(|&id| {
            let job = &mut self.jobs.sources[id];
            if !job.keep { job.bitmap = None; }
            job.keep
        });
        let Some((index, path)) = next else { return };
        if self.decoder.is_none() { self.decoder = Decoder::start(hwnd); }
        let Some(decoder) = &self.decoder else { return };
        if decoder.requests.send(path).is_ok()
        {
            self.loading = Some((self.generation, index));
        }
    }

    pub fn finish_image(&mut self)
    {
        let Some(decoder) = &self.decoder else { return };
        let Ok(result) = decoder.results.try_recv() else { return };
        let Some((generation, index)) = self.loading.take() else { return };
        if generation != self.generation { return; }
        let id = self.jobs.by_block[index];
        // 原请求可能已经滚出视口，但同一张图的另一个引用仍可能在屏幕上。
        let visible = self.jobs.by_block[self.image_window()].contains(&id);
        let bitmap = result.as_ref().filter(|_| visible).and_then(|image| self.upload(image));
        let job = &mut self.jobs.sources[id];
        let prior = job.original;
        job.failed = result.is_none() || (visible && bitmap.is_none());
        job.original = if job.failed { None } else { result.as_ref().map(|image| image.original) };
        if let (Some(bitmap), Some(image)) = (bitmap, result)
        {
            job.bytes = image.pixels.len();
            job.bitmap = Some(bitmap);
            self.cached.push(id);
        }
        if prior != job.original && job.last < self.laid.len()
        {
            let range = job.first..job.last + 1;
            let anchor = self.reading_position();
            self.position_blocks(range);
            self.restore_position(anchor);
        }
    }

    pub fn paint(&mut self, hwnd: windows::Win32::Foundation::HWND)
    {
        if self.rt.is_none()
        {
            if let Err(error) = self.ensure_target(hwnd).and_then(|_| self.rebuild())
            {
                self.report(hwnd, &error);
                return;
            }
        }
        if !self.preview_open()
        {
            if let Err(error) = self.prepare_view()
            {
                self.report(hwnd, &error);
                return;
            }
            self.schedule_image(hwnd);
        }
        if let Err(error) = self.paint_inner()
        {
            self.report(hwnd, &error);
        }
        if self.rt.is_none() { crate::invalidate(hwnd); }
    }

    pub fn scroll_by(&mut self, delta_dip: f32)
    {
        self.scroll_y = (self.scroll_y + delta_dip).clamp(0.0, self.max_scroll());
    }

    pub fn page(&mut self, direction: f32)
    {
        let step = (self.view().view_h - 48.0).max(80.0);
        self.scroll_by(direction * step);
    }

    pub fn scroll_edge(&mut self, to_end: bool)
    {
        self.scroll_y = if to_end { self.max_scroll() } else { 0.0 };
    }

    // DirectWrite 样式引用画刷，原地换色即可保留已排版的内容与阅读位置。
    pub fn restore_style(&mut self, style: Style, spacious: bool, zoom: u8)
    {
        self.style = style;
        self.spacious = spacious;
        self.scale = zoom as f32 / 100.0;
    }

    pub fn zoom_percent(&self) -> u8 { (self.scale * 100.0).round() as u8 }

    pub fn apply_style(&mut self, style: Style) -> WinResult<()>
    {
        let reflow = self.style.fonts != style.fonts || self.style.size != style.size
            || self.style.width != style.width || self.style.line != style.line;
        self.style = style;
        if let Some(brushes) = &self.brushes { brushes.recolor(&self.style); }
        if reflow
        {
            self.fonts = Some(self.make_fonts()?);
            self.rebuild()?;
        }
        Ok(())
    }

    pub fn toggle_theme(&mut self, cycle: bool) -> bool
    {
        let mut style = self.style.clone();
        style.choose(if cycle { (style.theme + 1) % 4 } else { style.theme ^ 2 });
        let _ = self.apply_style(style);
        self.is_dark()
    }

    pub fn spacious(&self) -> bool { self.spacious }

    pub fn toggle_spacing(&mut self) -> WinResult<()>
    {
        self.spacious = !self.spacious;
        match self.make_fonts()
        {
            Ok(fonts) => self.fonts = Some(fonts),
            Err(error) =>
            {
                self.spacious = !self.spacious;
                return Err(error);
            }
        }
        self.rebuild()
    }

    pub fn zoom(&mut self, steps: f32)
    {
        let _ = self.set_scale(self.scale + steps * 0.1);
    }

    pub fn zoom_reset(&mut self)
    {
        let _ = self.set_scale(1.0);
    }

    pub fn scroll_to_anchor(&mut self, anchor: &str) -> bool
    {
        let key = heading_key(anchor);
        if key.is_empty()
        {
            return false;
        }
        let Some(index) = self.blocks.iter().position(|block| {
            matches!(block.kind, Kind::Heading(_)) && heading_key(&block.text) == key
        }) else
        {
            return false;
        };
        self.jump_to(index, None)
    }

    pub fn copy_text(&self) -> Option<String>
    {
        let (start, end) = self.ordered_carets()?;
        if start == end
        {
            return None;
        }
        let mut result = String::new();
        for index in start.block..=end.block
        {
            let Some((from, to)) = self.span_in(index, start, end) else { continue };
            let block = &self.blocks[index];
            let to = to.min(block.utf16_len);
            if from >= to { continue; }
            if !result.is_empty() { result.push('\n'); }
            if from == 0 && to == block.utf16_len
            {
                result.push_str(&block.text);
            }
            else
            {
                result.push_str(&String::from_utf16_lossy(&block.utf16()[from as usize..to as usize]));
            }
        }
        (!result.is_empty()).then_some(result)
    }

    pub fn select_all(&mut self)
    {
        if self.blocks.is_empty()
        {
            return;
        }
        self.anchor = Some(Caret { block: 0, pos: 0 });
        let last = self.blocks.len() - 1;
        self.caret = Some(Caret
        {
            block: last,
            pos: self.blocks[last].utf16_len,
        });
    }

    pub fn select_word_at(&mut self, x_px: f32, y_px: f32)
    {
        let view = self.view();
        let x = px_to_dip(x_px, self.dpi);
        let y = px_to_dip(y_px, self.dpi);
        if x < view.panel { return; }
        let Some(caret) = self.hit_at(x, y, &view).and_then(|hit| hit.glyph) else
        {
            return;
        };
        let block = &self.blocks[caret.block];
        let (from, to) = word_bounds(&block.utf16(), caret.pos);
        self.anchor = Some(Caret { block: caret.block, pos: from });
        self.caret = Some(Caret { block: caret.block, pos: to });
    }

    pub fn cancel_drag(&mut self)
    {
        self.stop_preview_drag();
        self.press_code = None;
        self.scroll_grab = None;
        self.pan_grab = None;
        self.open_pressed = false;
        self.selecting = false;
    }

    pub fn hide_controls(&mut self) -> bool
    {
        if !self.can_reload() || self.hover_link || self.controls_hidden { return false; }
        self.controls_hidden = true;
        true
    }

    pub fn can_reload(&self) -> bool
    {
        !self.selecting && self.scroll_grab.is_none() && self.pan_grab.is_none() && !self.preview_open() && self.press_code.is_none()
    }

    pub fn reload(&mut self, blocks: Vec<Block>, base: Option<&Path>)
    {
        let mut pos = self.bookmark();
        if !pos.2 && pos != (0, 0.0, false)
        {
            if let Some(old) = self.blocks.get(pos.0)
            {
                pos.0 = blocks.iter().enumerate()
                    .filter(|(_, b)| b.kind == old.kind && b.text == old.text)
                    .map(|(i, _)| i).min_by_key(|i| i.abs_diff(pos.0))
                    .unwrap_or_else(|| pos.0.min(blocks.len().saturating_sub(1)));
            }
        }
        self.set_document(blocks, base);
        self.resume(pos);
    }

    fn copy_left(&self, view: &View) -> f32
    {
        view.origin_x + view.col - CODE_PAD - 42.0 * self.scale
    }

    fn code_at(&self, x: f32, y: f32, view: &View) -> Option<usize>
    {
        if self.preview_open() || view.overlay() || x < view.panel || !(0.0..view.view_h).contains(&y)
        {
            return None;
        }
        let index = self.laid.partition_point(|l| l.y + l.height <= y + self.scroll_y);
        let laid = self.laid.get(index)?;
        let top = laid.y - self.scroll_y + laid.image_y;
        let left = self.copy_left(view);
        let block = &self.blocks[index];
        (block.kind == Kind::Code && !block.text.is_empty() && left >= view.origin_x + laid.indent
            && (left..left + 42.0 * self.scale).contains(&x)
            && (top..top + 24.0 * self.scale).contains(&y)).then_some(index)
    }

    pub fn release_code(&mut self, x: f32, y: f32) -> Option<(usize, String)>
    {
        let index = self.press_code.take()?;
        let hit = self.code_at(px_to_dip(x, self.dpi), px_to_dip(y, self.dpi), &self.view());
        (hit == Some(index)).then(|| (index, self.blocks[index].text.clone()))
    }

    pub fn mark_copied(&mut self, index: Option<usize>) { self.copied = index; }

    pub fn pointer_down(&mut self, x_px: f32, y_px: f32) -> PointerEffect
    {
        let view = self.view();
        let x = px_to_dip(x_px, self.dpi);
        let y = px_to_dip(y_px, self.dpi);
        self.press_x = x;
        self.press_y = y;
        self.press_moved = false;
        self.press_link = None;
        self.press_image = None;
        self.selecting = false;
        self.scroll_grab = None;
        self.pan_grab = None;
        self.open_pressed = false;
        self.press_code = self.code_at(x, y, &view);
        if self.press_code.is_some() { return effect(true, false, None); }

        if self.preview_open()
        {
            return effect(self.preview_press(x, y), true, None);
        }
        let departure = self.outline_hit(x, y, &view).map(|_| self.bookmark());
        if self.outline_press(x, y, &view)
        {
            return PointerEffect { departure, ..effect(false, true, None) };
        }
        if self.open_hit(x, y, &view)
        {
            self.open_pressed = true;
            return effect(true, true, None);
        }
        if let Some((index, bar)) = self.pan_hit(x, y, &view)
        {
            let grab = if (bar.start..=bar.start + bar.thumb).contains(&x) { x - bar.start } else { bar.thumb * 0.5 };
            self.pan_grab = Some((index, grab));
            self.drag_pan(index, x, grab, &view);
            return effect(true, true, None);
        }
        if self.on_thumb_column(x, &view) && y < view.view_h
        {
            if let Some((thumb_y, thumb_h)) = self.thumb(&view)
            {
                if y >= thumb_y && y <= thumb_y + thumb_h
                {
                    self.scroll_grab = Some(y - thumb_y);
                }
                else if y < thumb_y
                {
                    self.page(-1.0);
                }
                else
                {
                    self.page(1.0);
                }
            }
            return effect(self.scroll_grab.is_some(), true, None);
        }

        if y >= view.view_h
        {
            return effect(false, false, None);
        }

        if let Some(hit) = self.hit_at(x, y, &view)
        {
            self.anchor = Some(hit.insertion);
            self.caret = Some(hit.insertion);
            self.selecting = true;
            self.press_link = hit.glyph.and_then(|caret| self.link_of(caret)).map(str::to_string);
            self.press_image = self.image_of(x, y, &view);
            return effect(true, true, None);
        }

        self.anchor = None;
        self.caret = None;
        effect(false, true, None)
    }

    pub fn pointer_move(&mut self, x_px: f32, y_px: f32) -> bool
    {
        let view = self.view();
        let x = px_to_dip(x_px, self.dpi);
        let y = px_to_dip(y_px, self.dpi);
        if self.preview_open() { return self.preview_move(x, y); }
        if let Some((index, grab)) = self.pan_grab
        {
            self.drag_pan(index, x, grab, &view);
            return true;
        }
        if let Some(grab) = self.scroll_grab
        {
            self.drag_thumb(y, grab, &view);
            return true;
        }
        if self.selecting
        {
            let distance = (x - self.press_x).hypot(y - self.press_y);
            if distance > 3.0
            {
                self.press_moved = true;
            }
            if let Some(hit) = self.hit_at(x, y, &view)
            {
                self.caret = Some(hit.insertion);
            }
            return true;
        }
        let was = self.hover_link;
        let moved = self.hover_point.replace((x_px as i32, y_px as i32)) != Some((x_px as i32, y_px as i32));
        let previous = self.outline.hover;
        self.outline.hover = self.outline_hit(x, y, &view);
        if x < view.panel || view.overlay()
        {
            self.hover_link = self.outline.hover.is_some() || (x < view.panel && x > view.panel - 48.0 && y < 58.0);
            return previous != self.outline.hover || was != self.hover_link;
        }
        self.hover_link = self
            .hit_at(x, y, &view)
            .and_then(|hit| hit.glyph)
            .and_then(|caret| self.link_of(caret))
            .is_some() || self.image_of(x, y, &view).is_some() || self.code_at(x, y, &view).is_some()
            || self.open_hit(x, y, &view) || self.pan_hit(x, y, &view).is_some();
        previous != self.outline.hover || was != self.hover_link || (moved && self.hover_link)
    }

    pub fn pointer_up(&mut self) -> PointerEffect
    {
        let link = if self.selecting && !self.press_moved
        {
            self.press_link.clone()
        }
        else
        {
            None
        };
        self.stop_preview_drag();
        if self.selecting && !self.press_moved && link.is_none()
        {
            if let Some(index) = self.press_image.take()
            {
                if self.jobs.get(index).is_some_and(|job| job.bitmap.is_some())
                {
                    self.preview = Some(preview::Preview::new(index));
                    self.hover_link = false;
                }
            }
        }
        self.selecting = false;
        self.scroll_grab = None;
        self.pan_grab = None;
        self.open_pressed = false;
        effect(false, true, link)
    }

    pub fn pointer_leave(&mut self)
    {
        self.hover_link = false;
        self.hover_point = None;
        self.outline.hover = None;
    }

    pub fn link_at(&self, x: i32, y: i32) -> Option<&str>
    {
        let view = self.view();
        let (x, y) = (px_to_dip(x as f32, self.dpi), px_to_dip(y as f32, self.dpi));
        if self.preview_open() || view.overlay() || x < view.panel { return None; }
        self.link_of(self.hit_at(x, y, &view)?.glyph?)
    }

    pub fn hovering_link(&self) -> bool
    {
        self.hover_link
    }

    pub fn find_is_open(&self) -> bool
    {
        self.find_open
    }

    pub fn find_toggle(&mut self)
    {
        if self.find_open
        {
            let _ = self.find_next();
            return;
        }
        if self.view().overlay() { self.toggle_outline(); }
        self.find_open = true;
        self.search = None;
        if !self.find_query.is_empty()
        {
            let _ = self.find_next();
        }
    }

    pub fn find_close(&mut self)
    {
        self.find_open = false;
        self.search = None;
    }

    pub fn find_push(&mut self, ch: char)
    {
        if self.find_query.chars().count() >= 200
        {
            return;
        }
        self.find_query.push(ch);
        self.search = None;
    }

    pub fn find_backspace(&mut self)
    {
        self.find_query.pop();
        self.search = None;
    }

    pub fn find_paste(&mut self, text: &str)
    {
        let room = 200 - self.find_query.chars().count() as isize;
        if room <= 0
        {
            return;
        }
        self.find_query.extend(text.chars().take(room as usize));
        self.search = None;
    }

    pub fn ime_point(&self) -> (i32, i32)
    {
        let view = self.view();
        let x = dip_to_px(view.origin_x, self.dpi);
        let y = dip_to_px(view.view_h + 10.0, self.dpi);
        (x, y)
    }

    fn set_scale(&mut self, scale: f32) -> WinResult<()>
    {
        let scale = scale.clamp(0.85, 1.8);
        if (scale - self.scale).abs() < 0.01
        {
            return Ok(());
        }
        self.scale = scale;
        self.fonts = Some(self.make_fonts()?);
        self.rebuild()
    }

    fn paint_inner(&mut self) -> WinResult<()>
    {
        let Some(rt) = self.rt.clone() else
        {
            return Ok(());
        };
        let Some(brushes) = self.brushes.as_ref() else
        {
            return Ok(());
        };
        let view = self.view();
        unsafe
        {
            rt.BeginDraw();
            let background = color(self.style.palette()[0]);
            rt.Clear(Some(&background as *const _));
            if self.preview_open()
            {
                self.draw_preview(&rt, brushes)?;
            }
            else
            {
                let clip = rect(0.0, 0.0, view.width, view.view_h);
                rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                if self.blocks.is_empty()
                {
                    self.draw_hint(&rt, &view)?;
                }
                else
                {
                    self.draw_blocks(&rt, brushes, &view)?;
                }
                rt.PopAxisAlignedClip();
                if !self.controls_hidden
                {
                    self.draw_scrollbar(&rt, brushes, &view);
                    self.draw_status(&rt, brushes, &view)?;
                }
                if self.outline.open { self.draw_outline(&rt, brushes, &view)?; }
                if self.find_open
                {
                    self.draw_find(&rt, brushes, &view)?;
                }
            }
            if let Err(error) = rt.EndDraw(None, None)
            {
                // 设备丢失时丢掉显存资源，下一帧重新加载。
                if error.code().0 == D2DERR_RECREATE_TARGET.0
                {
                    self.close_preview();
                    self.rt = None;
                    self.brushes = None;
                    for job in &mut self.jobs.sources
                    {
                        job.bitmap = None;
                        job.keep = false;
                    }
                    self.cached.clear();
                }
                else
                {
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    fn open_hit(&self, x: f32, y: f32, view: &View) -> bool
    {
        let (cx, cy) = welcome_center(view);
        self.blocks.is_empty() && !view.overlay() && y < view.view_h
            && (x - cx).abs() <= 96.0 && (y - cy).abs() <= 22.0
    }

    pub fn release_open(&self, x: f32, y: f32) -> bool
    {
        self.open_pressed && self.open_hit(px_to_dip(x, self.dpi), px_to_dip(y, self.dpi), &self.view())
    }

    fn draw_hint(&self, rt: &ID2D1HwndRenderTarget, view: &View) -> WinResult<()>
    {
        let (Some(fonts), Some(b)) = (&self.fonts, &self.brushes) else { return Ok(()) };
        let (cx, cy) = welcome_center(view);
        let button = rect(cx - 96.0, cy - 22.0, cx + 96.0, cy + 22.0);
        let bg = if self.open_pressed { &b.select } else { &b.quote_bg };
        fill_round(rt, &as_brush(bg)?, button, 9.0);
        let edge = if self.hover_link { &b.link } else { &b.rule };
        unsafe { rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: button, radiusX: 9.0, radiusY: 9.0 },
            &as_brush(edge)?, 1.0, None); }
        for (label, font, brush, middle) in [
            ("Yaswor MD Reader", &fonts.heading[1], &b.heading, cy - 98.0),
            ("拖入 Markdown 文件开始阅读", &fonts.hint, &b.muted, cy - 57.0),
            ("打开文件     Ctrl + O", &fonts.hint, &b.link, cy),
            ("F6  目录      F8  深色模式      F11  全屏", &fonts.hint, &b.muted, cy + 66.0),
        ]
        {
            let utf16: Vec<u16> = label.encode_utf16().collect();
            unsafe
            {
                let layout = self.dwrite.CreateTextLayout(&utf16, font, view.width, 44.0)?;
                layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                rt.DrawTextLayout(point(cx - view.width * 0.5, middle - 22.0), &layout,
                    &as_brush(brush)?, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
        }
        Ok(())
    }

    fn draw_blocks(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brushes: &Brushes,
        view: &View,
    ) -> WinResult<()>
    {
        let text_brush = as_brush(&brushes.text)?;
        let heading = as_brush(&brushes.heading)?;
        let inline_bg = as_brush(&brushes.inline_bg)?;
        let quote_bg = as_brush(&brushes.quote_bg)?;
        let code_bg = as_brush(&brushes.code_bg)?;
        let quote = as_brush(&brushes.quote)?;
        let select = as_brush(&brushes.select)?;
        let matched = as_brush(&brushes.matched)?;
        let rule = as_brush(&brushes.rule)?;
        let muted = as_brush(&brushes.muted)?;
        let accent = as_brush(&brushes.link)?;

        let first = self.laid.partition_point(|l| l.y + l.height < self.scroll_y);
        for (index, laid) in self.laid.iter().enumerate().skip(first)
        {
            let top = laid.y - self.scroll_y;
            if top > view.view_h
            {
                break;
            }
            let block = &self.blocks[index];
            let x = view.origin_x + laid.indent;
            let right = view.origin_x + view.col;
            let content_top = top + laid.image_y;
            if matches!(block.kind, Kind::Code)
            {
                let panel = rect(x - CODE_PAD, content_top - 12.0, right,
                    top + laid.text_y + laid.text_h + 12.0);
                fill_round(rt, &code_bg, panel, 8.0);
                let left = self.copy_left(view);
                if !self.controls_hidden && !block.text.is_empty() && left >= x
                {
                    if self.hover_point.is_some_and(|(px, py)| {
                        self.code_at(px_to_dip(px as f32, self.dpi), px_to_dip(py as f32, self.dpi), view) == Some(index)
                    })
                    {
                        fill_round(rt, &select, rect(left - 4.0, content_top, left + 42.0 * self.scale,
                            content_top + 22.0 * self.scale), 4.0);
                    }
                    let label = if self.copied == Some(index) { "已复制" } else { "复制" };
                    self.draw_label(rt, &accent, label, left, content_top, 42.0 * self.scale)?;
                }
                if !block.lang.is_empty()
                {
                    self.draw_label(rt, &muted, &block.lang, x, content_top, left - x - 4.0)?;
                }
            }
            if block.quoted && block.cells.is_empty()
            {
                let is_code = block.kind == Kind::Code;
                let inset = if is_code { 12.0 } else { 10.0 };
                let panel = rect(x - side_padding(block), content_top - inset, right,
                    top + laid.text_y + laid.text_h + inset);
                if !is_code { fill_round(rt, &quote_bg, panel, 6.0); }
                let bar = rect(panel.left, panel.top, panel.left + 3.0, panel.bottom);
                use pulldown_cmark::BlockQuoteKind::*;
                let stripe = match block.alert {
                    Some(Note) => &accent,
                    Some(Tip) | None => &quote,
                    Some(Important) => &as_brush(&brushes.syntax[0])?,
                    Some(Warning) => &as_brush(&brushes.syntax[2])?,
                    Some(Caution) => &as_brush(&brushes.caution)?,
                };
                fill_round(rt, stripe, bar, 1.5);
            }
            if block.kind == Kind::Heading(1) && !block.quoted
            {
                let y = top + laid.text_y + laid.text_h + 8.0 * (self.scale * self.style.size as f32 / BODY_SIZE).clamp(0.75, 2.0);
                unsafe { rt.DrawLine(point(x, y), point(right, y), &rule, 1.0, None) };
                fill_round(rt, &quote, rect(x, y - 1.5, (x + 38.0).min(right), y + 1.5), 1.5);
            }
            if let Some(bitmap) = self.jobs.get(index).and_then(|job| job.bitmap.as_ref())
            {
                let dest = rect(x, top + laid.image_y, x + laid.image_w, top + laid.image_y + laid.image_h);
                unsafe
                {
                    rt.DrawBitmap(
                        bitmap,
                        Some(&dest as *const _),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
            }
            if matches!(block.kind, Kind::Rule)
            {
                let y = top + laid.height * 0.5;
                unsafe
                {
                    rt.DrawLine(
                        point(view.origin_x, y),
                        point(view.origin_x + view.col, y),
                        &rule,
                        1.0,
                        None,
                    );
                }
            }
            let y = top + laid.text_y;
            let header = matches!(block.kind, Kind::Table { header: true, .. });
            let ink = if header || matches!(block.kind, Kind::Heading(_)) { &heading } else { &text_brush };
            let ranges = self.search.as_ref().map(|s| s.ranges(index, &block.text)).unwrap_or_default();
            let current = self.search.as_ref().and_then(|s| s.current_in(index));
            let draw = |layout: &IDWriteTextLayout, left: f32, span: std::ops::Range<u32>| -> WinResult<()> {
                let origin = point(left, y);
                self.draw_inline_code(rt, &inline_bg, layout, block, origin, span.clone())?;
                let first = ranges.partition_point(|&(_, to)| to <= span.start);
                for (n, &(from, to)) in ranges[first..].iter().enumerate()
                {
                    if from >= span.end { break; }
                    let highlight = if current == Some(first + n) { &select } else { &matched };
                    let start = from.max(span.start);
                    for hit in hit_range(layout, start - span.start, to.min(span.end) - start, origin.X, origin.Y)?
                    {
                        unsafe { rt.FillRectangle(&rect(hit.left, hit.top, hit.left + hit.width, hit.top + hit.height), highlight); }
                    }
                }
                self.draw_selection(rt, &select, layout, index, origin, span)?;
                unsafe {
                    rt.DrawTextLayout(origin, layout, ink, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                }
                Ok(())
            };
            let left = x;
            let edge = right - side_padding(block);
            let pan = self.laid[laid.pan_owner].pan;
            let x = left - pan;
            if laid.overflow > 0.0
            {
                let clip = rect(left, y - 8.0, edge, y + laid.text_h + 8.0);
                unsafe { rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED); }
            }
            let result = (|| -> WinResult<()> {
                if let Some(layout) = laid.layout.as_ref()
                {
                    draw(layout, x, 0..block.utf16_len)?;
                }
                if !laid.cells.is_empty()
                {
                    let bounds = rect(x, y - 7.0, edge + laid.overflow - pan, y + laid.text_h + 7.0);
                    unsafe
                    {
                        if header { rt.FillRectangle(&bounds, &quote_bg); }
                        else if (index - laid.pan_owner).is_multiple_of(2) { rt.FillRectangle(&bounds, &code_bg); }
                        rt.DrawRectangle(&bounds, &rule, 1.0, None);
                    }
                    for (cell, area) in block.cells.iter().zip(&laid.cells)
                    {
                        if x + area.right < left || x + area.left > edge { continue; }
                        if area.left > 0.0
                        {
                            let divider = x + area.left;
                            unsafe { rt.DrawLine(point(divider, bounds.top), point(divider, bounds.bottom), &rule, 1.0, None); }
                        }
                        draw(&area.layout, x + area.left + area.inset, cell.start..cell.end)?;
                    }
                }
                Ok(())
            })();
            if laid.overflow > 0.0
            {
                unsafe { rt.PopAxisAlignedClip(); }
                if let Some(bar) = self.pan_bar(index, view).filter(|_| !self.controls_hidden)
                {
                    let active = self.pan_grab.is_some_and(|(i, _)| i == index);
                    let h = if active { 5.0 } else { 3.0 };
                    fill_round(rt, &rule, rect(left, bar.y, edge, bar.y + h), 1.5);
                    fill_round(rt, if active { &accent } else { &muted },
                        rect(bar.start, bar.y, bar.start + bar.thumb, bar.y + h), 1.5);
                }
            }
            result?;
        }
        Ok(())
    }

    fn draw_label(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1Brush,
        label: &str,
        x: f32,
        top: f32,
        width: f32,
    ) -> WinResult<()>
    {
        let Some(fonts) = self.fonts.as_ref() else { return Ok(()) };
        if width <= 0.0 { return Ok(()); }
        let utf16: Vec<u16> = label.chars().take(64).collect::<String>().encode_utf16().collect();
        unsafe
        {
            let layout = self.dwrite.CreateTextLayout(&utf16, &fonts.caption, width, 23.0 * self.scale)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            rt.DrawTextLayout(point(x, top), &layout, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    fn draw_inline_code(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1Brush,
        layout: &IDWriteTextLayout,
        block: &Block,
        origin: Vector2,
        span: std::ops::Range<u32>,
    ) -> WinResult<()>
    {
        if matches!(block.kind, Kind::Code)
        {
            return Ok(());
        }
        let first = block.runs.partition_point(|r| r.start < span.start);
        for run in block.runs[first..].iter().take_while(|r| r.start < span.end)
        {
            if !run.code || run.length == 0 { continue; }
            for hit in hit_range(layout, run.start - span.start, run.length, origin.X, origin.Y)?
            {
                let inset = 2.0 * self.scale;
                let area = rect(hit.left - 2.0, hit.top + inset, hit.left + hit.width + 2.0, hit.top + hit.height - inset);
                fill_round(rt, brush, area, 4.0);
            }
        }
        Ok(())
    }

    fn draw_selection(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1Brush,
        layout: &IDWriteTextLayout,
        index: usize,
        origin: Vector2,
        span: std::ops::Range<u32>,
    ) -> WinResult<()>
    {
        let Some((start, end)) = self.ordered_carets() else
        {
            return Ok(());
        };
        let Some((from, to)) = self.span_in(index, start, end) else
        {
            return Ok(());
        };
        let from = from.max(span.start);
        let to = to.min(span.end);
        if from >= to { return Ok(()); }
        for hit in hit_range(layout, from - span.start, to - from, origin.X, origin.Y)?
        {
            let box_rect = rect(hit.left, hit.top, hit.left + hit.width, hit.top + hit.height);
            unsafe { rt.FillRectangle(&box_rect, brush) };
        }
        Ok(())
    }

    fn draw_status(&self, rt: &ID2D1HwndRenderTarget, b: &Brushes, view: &View) -> WinResult<()>
    {
        let max = self.max_scroll();
        let progress = if max > 0.0 { (self.scroll_y / max).clamp(0.0, 1.0) } else { 0.0 };
        if progress > 0.0
        {
            let left = view.panel;
            let bar = rect(left, view.view_h - 2.0, left + (view.width - left) * progress, view.view_h);
            unsafe { rt.FillRectangle(&bar, &b.quote); }
        }
        let dragging = self.scroll_grab.is_some();
        let text = if dragging
        {
            let heading = self.active_heading().map(|row| self.blocks[self.outline.headings[row]].text.as_str())
                .unwrap_or("");
            format!("{:.0}%   {}", progress * 100.0, heading.chars().take(48).collect::<String>())
        }
        else if let Some(link) = self.hover_point.and_then(|(x, y)| self.link_at(x, y))
        {
            link.chars().take(512).collect()
        }
        else { return Ok(()); };
        let Some(fonts) = &self.fonts else { return Ok(()) };
        let width = (view.width - view.panel - 48.0).clamp(1.0, 640.0);
        let utf16: Vec<_> = text.encode_utf16().collect();
        unsafe {
            let layout = self.dwrite.CreateTextLayout(&utf16, &fonts.hint, width, 30.0)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            let sign = self.dwrite.CreateEllipsisTrimmingSign(&fonts.hint)?;
            layout.SetTrimming(&trim, &sign)?;
            let w = text_metrics(&layout)?.width.min(width) + 18.0;
            let x = if dragging { view.width - w - 22.0 } else { view.panel + 8.0 };
            let y = if dragging {
                self.thumb(view).map_or(0.0, |(y, h)| y + h * 0.5 - 15.0)
            } else { view.view_h - 40.0 };
            let y = y.clamp(0.0, (view.view_h - 32.0).max(0.0));
            fill_round(rt, &as_brush(&b.inline_bg)?, rect(x, y, x + w, y + 30.0), 5.0);
            rt.DrawTextLayout(point(x + 9.0, y), &layout, &b.heading, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    fn draw_scrollbar(&self, rt: &ID2D1HwndRenderTarget, brushes: &Brushes, view: &View)
    {
        let Some((thumb_y, thumb_h)) = self.thumb(view) else
        {
            return;
        };
        let Ok(brush) = as_brush(if self.scroll_grab.is_some() { &brushes.link } else { &brushes.thumb }) else
        {
            return;
        };
        let width = if self.scroll_grab.is_some() { 9.0 } else { 5.0 };
        let x = view.width - (GUTTER + width) * 0.5;
        let bar = rect(x, thumb_y, x + width, thumb_y + thumb_h);
        fill_round(rt, &brush, bar, width * 0.5);
    }

    fn draw_find(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brushes: &Brushes,
        view: &View,
    ) -> WinResult<()>
    {
        let Some(fonts) = self.fonts.as_ref() else
        {
            return Ok(());
        };
        let bg = as_brush(&brushes.find_bg)?;
        let text = as_brush(&brushes.text)?;
        let muted = as_brush(&brushes.muted)?;
        let rule = as_brush(&brushes.rule)?;
        let accent = as_brush(&brushes.link)?;
        let bar = rect(0.0, view.view_h, view.width, view.view_h + FIND_H);
        unsafe
        {
            rt.FillRectangle(&bar, &bg);
            rt.DrawLine(
                point(0.0, view.view_h),
                point(view.width, view.view_h),
                &rule,
                1.0,
                None,
            );
        }
        let status = self.search.as_ref().map(search::Search::status).unwrap_or_default();
        let line = format!("查找   {}{}", self.find_query, status);
        let show_hint = view.col > 570.0 * self.scale;
        let hint_width = if show_hint { 280.0 * self.scale } else { 0.0 };
        let utf16: Vec<u16> = line.encode_utf16().collect();
        let layout = unsafe
        {
            self.dwrite
                .CreateTextLayout(&utf16, &fonts.hint, (view.col - hint_width).max(1.0), FIND_H)?
        };
        unsafe
        {
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            if metrics.widthIncludingTrailingWhitespace > view.col - hint_width
            {
                layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            }
            layout.SetDrawingEffect(&accent, DWRITE_TEXT_RANGE { startPosition: 0, length: 2 })?;
            rt.DrawTextLayout(point(view.origin_x, view.view_h), &layout, &text, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        if !show_hint { return Ok(()); }
        let hint = "Enter 下一处    Shift+Enter 上一处    Esc 关闭";
        let hint16: Vec<u16> = hint.encode_utf16().collect();
        let hint_layout = unsafe
        {
            self.dwrite
                .CreateTextLayout(&hint16, &fonts.caption, hint_width, FIND_H)?
        };
        unsafe
        {
            hint_layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            hint_layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            rt.DrawTextLayout(
                point(view.origin_x + view.col - hint_width, view.view_h),
                &hint_layout,
                &muted,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    fn ensure_target(&mut self, hwnd: windows::Win32::Foundation::HWND) -> WinResult<()>
    {
        if self.rt.is_none()
        {
            let props = D2D1_RENDER_TARGET_PROPERTIES
            {
                // 以文字为主的窗口使用软件目标，减少启动时的图形设备和显存开销。
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT
                {
                    format: DXGI_FORMAT_UNKNOWN,
                    alphaMode: D2D1_ALPHA_MODE_UNKNOWN,
                },
                dpiX: 0.0,
                dpiY: 0.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES
            {
                hwnd,
                pixelSize: D2D_SIZE_U
                {
                    width: self.px_w,
                    height: self.px_h,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = unsafe { self.d2d.CreateHwndRenderTarget(&props, &hwnd_props)? };
            unsafe
            {
                rt.SetDpi(self.dpi, self.dpi);
                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
            }
            self.brushes = Some(make_brushes(&rt, &self.style)?);
            self.rt = Some(rt);
            self.fonts = None;
        }
        else if let Some(rt) = self.rt.as_ref()
        {
            unsafe
            {
                rt.Resize(&D2D_SIZE_U
                {
                    width: self.px_w,
                    height: self.px_h,
                })?;
                rt.SetDpi(self.dpi, self.dpi);
            }
        }
        if self.fonts.is_none()
        {
            self.fonts = Some(self.make_fonts()?);
        }
        Ok(())
    }

    fn make_fonts(&self) -> WinResult<Fonts>
    {
        let scale = self.scale * self.style.size as f32 / BODY_SIZE;
        let [chinese, latin, mono] = &self.style.fonts;
        let family = if self.spacious && latin == "Segoe UI" { "Georgia" } else { latin };
        let mono = if mono == "Cascadia Mono" && !has_family(&self.dwrite, mono) { "Consolas" } else { mono };
        let heading = HEADINGS.iter()
            .map(|size| text_format(&self.dwrite, family, size * scale, true, 1.36))
            .collect::<WinResult<Vec<_>>>()?;
        let body = text_format(&self.dwrite, family, BODY_SIZE * scale, false, body_line(self.spacious, self.style.line))?;
        Ok(Fonts
        {
            chinese: crate::util::wide_null(chinese),
            mono: crate::util::wide_null(mono),
            code_size: CODE_SIZE * scale,
            body,
            heading,
            code: text_format(&self.dwrite, mono, CODE_SIZE * scale, false, 1.65)?,
            caption: text_format(&self.dwrite, "Microsoft YaHei UI", 12.5 * self.scale, false, 1.65)?,
            hint: text_format(&self.dwrite, "Segoe UI", 15.0, false, 1.65)?,
        })
    }

    // 用首个可见块及块内比例定位，避免上方的估算高度变化把正文推离视口。
    fn reading_position(&self) -> (usize, f32, bool)
    {
        let index = self.laid.partition_point(|l| l.y + l.height <= self.scroll_y);
        let fraction = self.laid.get(index).map_or(0.0, |l| {
            ((self.scroll_y - l.y) / l.height.max(1.0)).max(0.0)
        });
        (index, fraction, self.scroll_y > 0.0 && self.scroll_y >= self.max_scroll())
    }

    fn restore_position(&mut self, (index, fraction, bottom): (usize, f32, bool))
    {
        if bottom
        {
            self.scroll_edge(true);
        }
        else if self.scroll_y >= DOC_TOP
        {
            if let Some(l) = self.laid.get(index)
            {
                self.scroll_y = l.y + fraction * l.height;
            }
        }
        self.scroll_by(0.0);
    }

    fn rebuild(&mut self) -> WinResult<()>
    {
        let anchor = self.reading_position();
        let col = self.view().col;
        self.layout_range = 0..0;
        self.laid.clear();
        let mut pan_owner = 0;
        for (index, block) in self.blocks.iter().enumerate()
        {
            if !matches!(block.kind, Kind::Table { header: false, .. }) { pan_owner = index; }
            let pad = side_padding(block);
            let depth = block.indent.saturating_sub(1) as f32;
            let indent = pad + (depth * 22.0).min((col - 2.0 * pad - 80.0).max(0.0));
            let text_h = estimate_height(block, col - indent - pad, self.scale, self.spacious, &self.style);
            self.laid.push(Laid { indent, text_h, pan_owner, ..Default::default() });
        }
        self.laid_col = col;
        self.position_blocks(0..self.laid.len());
        self.restore_position(anchor);
        if let Some(pos) = self.pending_position.take() { self.resume(pos); }
        self.prepare_view()
    }

    // 保留视口及上下各一屏的 DirectWrite 对象。离开缓存的段落仍保留实测高度。
    fn prepare_view(&mut self) -> WinResult<()>
    {
        self.prepare_at(self.reading_position())
    }

    fn prepare_at(&mut self, anchor: (usize, f32, bool)) -> WinResult<()>
    {
        let Some(fonts) = self.fonts.as_ref() else { return Ok(()) };
        if self.laid.is_empty() { return Ok(()); }
        let view = self.view();
        // 在文末从最后一块向上量，避免估算偏小导致最后几块没有排版。
        let last = self.laid.len() - 1;
        let pivot = if anchor.2 { last } else { anchor.0.min(last) };
        let brushes = self.brushes.as_ref();
        let mut changed = false;
        // 一次视口排版中相邻行复用列边界，无需给每个正文段落增加缓存字段。
        let mut owner = usize::MAX;
        let mut columns = Vec::new();
        let mut measure = |index: usize| -> WinResult<f32> {
            let line = &mut self.laid[index];
            let block = &self.blocks[index];
            if line.layout.is_none() && line.cells.is_empty() && (!block.text.is_empty() || !block.cells.is_empty())
            {
                let width = (view.col - line.indent - side_padding(block)).max(1.0);
                let format = format_for(fonts, block);
                let height = if block.cells.is_empty()
                {
                    let layout = layout_block(&self.dwrite, block, format, width, fonts, brushes)?;
                    let metrics = text_metrics(&layout)?;
                    if block.kind == Kind::Code
                    {
                        line.overflow = (metrics.widthIncludingTrailingWhitespace - width).max(0.0);
                    }
                    line.layout = Some(layout);
                    metrics.height
                }
                else
                {
                    if owner != line.pan_owner || columns.len() != block.cells.len()
                    {
                        owner = line.pan_owner;
                        let em = self.scale * self.style.size as f32;
                        table_columns(&self.blocks[owner..], block.cells.len(), width, em, &mut columns);
                    }
                    line.overflow = (columns[columns.len() - 1] - width).max(0.0);
                    let (cells, height) = layout_row(&self.dwrite, block, format, &columns, fonts, brushes)?;
                    line.cells = cells;
                    height
                };
                changed |= line.text_h != height;
                line.height += height - line.text_h;
                line.text_h = height;
            }
            Ok(line.height)
        };
        let height = measure(pivot)?;
        let mut start = pivot;
        let mut end = pivot + 1;
        let mut above = if anchor.2 { height } else { height * anchor.1 };
        let mut below = height * (1.0 - anchor.1);
        let margin = if anchor.2 { view.view_h * 2.0 } else { view.view_h };
        while start > 0 && above < margin
        {
            start -= 1;
            above += measure(start)?;
        }
        while end < self.blocks.len() && below < view.view_h * 2.0
        {
            below += measure(end)?;
            end += 1;
        }
        let range = start..end;
        for index in self.layout_range.clone()
        {
            if !range.contains(&index)
            {
                self.laid[index].layout = None;
                self.laid[index].cells = Box::default();
            }
        }
        self.layout_range = range.clone();
        if changed
        {
            self.position_blocks(range);
            self.restore_position(anchor);
        }
        Ok(())
    }

    // 只计算发生变化的块。后续块统一平移，不再重复计算图片和间距。
    fn position_blocks(&mut self, range: std::ops::Range<usize>)
    {
        let mut y = if range.start == 0 { DOC_TOP } else { self.laid[range.start].y };
        let end = range.end;
        for index in range
        {
            let block = &self.blocks[index];
            let previous = index.checked_sub(1).map(|i| self.blocks[i].kind);
            let scale = self.scale * self.style.size as f32 / BODY_SIZE;
            let (pad_top, pad_bottom) = spacing(block.kind, previous, scale);
            let inner = match block.kind
            {
                Kind::Code => 12.0,
                Kind::Table { .. } => 7.0,
                _ if block.quoted => 10.0,
                _ => 0.0,
            };
            let label = if block.kind == Kind::Code { 24.0 * self.scale } else { 0.0 };
            let width = self.laid_col - self.laid[index].indent - side_padding(block);
            let (image_w, image_h) = self.image_dip(index, width);
            let laid = &mut self.laid[index];
            let gap = if image_h > 0.0 && laid.text_h > 0.0 { 6.0 } else { 0.0 };
            laid.y = y;
            laid.text_y = pad_top + inner + label + image_h + gap;
            laid.height = laid.text_y + laid.text_h + inner + pad_bottom;
            laid.image_y = pad_top + inner;
            laid.image_w = image_w;
            laid.image_h = image_h;
            y += laid.height;
        }
        if let Some(next) = self.laid.get(end)
        {
            let delta = y - next.y;
            if delta != 0.0
            {
                for line in &mut self.laid[end..] { line.y += delta; }
                self.total_h += delta;
            }
        }
        else { self.total_h = y + DOC_BOTTOM; }
    }

    fn image_dip(&self, index: usize, max_width: f32) -> (f32, f32)
    {
        let Some((width, height)) = self.image_px(index) else
        {
            return (0.0, 0.0);
        };
        let natural_w = width as f32 * 96.0 / self.dpi;
        let natural_h = height as f32 * 96.0 / self.dpi;
        if natural_w <= 1.0
        {
            return (0.0, 0.0);
        }
        let draw_w = natural_w.min(max_width.max(1.0));
        (draw_w, natural_h * draw_w / natural_w)
    }

    fn image_px(&self, index: usize) -> Option<(u32, u32)>
    {
        self.jobs.get(index)?.original
    }

    fn upload(&self, image: &CpuImage) -> Option<ID2D1Bitmap>
    {
        let rt = self.rt.as_ref()?;
        unsafe
        {
            rt.CreateBitmap(
                D2D_SIZE_U
                {
                    width: image.width,
                    height: image.height,
                },
                Some(image.pixels.as_ptr() as *const _),
                image.stride,
                &D2D1_BITMAP_PROPERTIES
                {
                    pixelFormat: D2D1_PIXEL_FORMAT
                    {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                },
            )
            .ok()
        }
    }

    fn view(&self) -> View
    {
        let width = px_to_dip(self.px_w as f32, self.dpi).max(1.0);
        let height = px_to_dip(self.px_h as f32, self.dpi).max(1.0);
        let find_h = if self.find_open { FIND_H } else { 0.0 };
        let panel = if !self.outline.open { 0.0 }
            else if width < 720.0 { (width * 0.82).min(300.0) }
            else { (width * 0.25).clamp(210.0, 290.0) };
        let reserved = if width >= 720.0 { panel } else { 0.0 };
        let available = width - reserved;
        let margin = (available * 0.055).clamp(GUTTER + 2.0, 56.0);
        let col = (available - 2.0 * margin).clamp(1.0, self.style.width as f32 * if self.spacious { 0.87 } else { 1.0 });
        let origin_x = reserved + (available - col) * 0.5;
        View
        {
            panel,
            width,
            view_h: (height - find_h).max(1.0),
            col,
            origin_x,
        }
    }

    fn max_scroll(&self) -> f32
    {
        (self.total_h - self.view().view_h).max(0.0)
    }

    fn thumb(&self, view: &View) -> Option<(f32, f32)>
    {
        if self.total_h <= view.view_h + 1.0
        {
            return None;
        }
        let track = view.view_h;
        let thumb_h = (track * track / self.total_h).clamp(28.0_f32.min(track), track);
        let travel = (track - thumb_h).max(1.0);
        let thumb_y = self.scroll_y / self.max_scroll().max(1.0) * travel;
        Some((thumb_y, thumb_h))
    }

    fn on_thumb_column(&self, x: f32, view: &View) -> bool
    {
        self.thumb(view).is_some() && x >= view.width - GUTTER
    }

    fn drag_thumb(&mut self, y: f32, grab: f32, view: &View)
    {
        let Some((thumb_y, thumb_h)) = self.thumb(view) else
        {
            return;
        };
        let _ = thumb_y;
        let track = view.view_h;
        let travel = (track - thumb_h).max(1.0);
        let new_thumb = (y - grab).clamp(0.0, travel);
        self.scroll_y = new_thumb / travel * self.max_scroll();
    }

    fn pan_bar(&self, index: usize, view: &View) -> Option<PanBar>
    {
        let line = self.laid.get(index)?;
        let block = &self.blocks[index];
        if line.overflow <= 0.0 || !matches!(block.kind, Kind::Code | Kind::Table { last: true, .. })
        {
            return None;
        }
        let left = view.origin_x + line.indent;
        let width = (view.col - line.indent - side_padding(block)).max(1.0);
        let thumb = (width * width / (width + line.overflow)).clamp(24.0_f32.min(width), width);
        let start = left + (width - thumb) * self.laid[line.pan_owner].pan / line.overflow;
        let y = line.y - self.scroll_y + line.text_y + line.text_h
            + if block.kind == Kind::Code { 5.0 } else { 10.0 };
        Some(PanBar { left, width, start, thumb, y })
    }

    fn pan_hit(&self, x: f32, y: f32, view: &View) -> Option<(usize, PanBar)>
    {
        if y >= view.view_h { return None; }
        let index = self.laid.partition_point(|l| l.y + l.height <= y + self.scroll_y);
        let bar = self.pan_bar(index, view)?;
        ((bar.left..=bar.left + bar.width).contains(&x) && (bar.y - 4.0..=bar.y + 8.0).contains(&y))
            .then_some((index, bar))
    }

    fn drag_pan(&mut self, index: usize, x: f32, grab: f32, view: &View)
    {
        let Some(bar) = self.pan_bar(index, view) else { return };
        let fraction = ((x - grab - bar.left) / (bar.width - bar.thumb).max(1.0)).clamp(0.0, 1.0);
        let owner = self.laid[index].pan_owner;
        self.laid[owner].pan = fraction * self.laid[index].overflow;
    }

    pub fn pan_horizontal(&mut self, x_px: i32, y_px: i32, delta: f32) -> bool
    {
        let view = self.view();
        let x = px_to_dip(x_px as f32, self.dpi);
        let y = px_to_dip(y_px as f32, self.dpi);
        if self.preview_open() || view.overlay() || !(0.0..view.view_h).contains(&y)
            || !(view.origin_x..view.origin_x + view.col).contains(&x) { return false; }
        let index = self.laid.partition_point(|l| l.y + l.height <= y + self.scroll_y);
        let Some(line) = self.laid.get(index) else { return false };
        if line.overflow <= 0.0 || y + self.scroll_y < line.y { return false; }
        let (owner, limit) = (line.pan_owner, line.overflow);
        let pan = &mut self.laid[owner].pan;
        *pan = (*pan + delta * 90.0 * self.scale).clamp(0.0, limit);
        true
    }

    fn hit_at(&self, x: f32, y: f32, view: &View) -> Option<Hit>
    {
        let doc_y = y + self.scroll_y;
        let index = self.laid.partition_point(|l| l.y + l.height <= doc_y)
            .min(self.laid.len().checked_sub(1)?);
        let laid = &self.laid[index];
        let left = x - (view.origin_x + laid.indent);
        let width = view.col - laid.indent - side_padding(&self.blocks[index]);
        let visible = laid.overflow <= 0.0 || (0.0..width).contains(&left);
        let mut local_x = left + self.laid[laid.pan_owner].pan;
        let (layout, offset) = if let Some(layout) = &laid.layout
        {
            (layout, 0)
        }
        else if !laid.cells.is_empty()
        {
            let column = laid.cells.partition_point(|c| c.right <= local_x).min(laid.cells.len() - 1);
            let area = &laid.cells[column];
            local_x -= area.left + area.inset;
            (&area.layout, self.blocks[index].cells[column].start)
        }
        else
        {
            return Some(Hit { insertion: Caret { block: index, pos: 0 }, glyph: None });
        };
        let local_y = doc_y - laid.y - laid.text_y;
        let mut trailing = BOOL(0);
        let mut inside = BOOL(0);
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        unsafe
        {
            layout.HitTestPoint(local_x, local_y, &mut trailing, &mut inside, &mut metrics).ok()?;
        }
        let glyph = Caret { block: index, pos: offset + metrics.textPosition };
        let advance = if trailing.as_bool() { metrics.length } else { 0 };
        Some(Hit
        {
            insertion: Caret { block: index, pos: glyph.pos + advance },
            glyph: (visible && inside.as_bool() && y >= 0.0 && y < view.view_h).then_some(glyph),
        })
    }

    fn link_of(&self, caret: Caret) -> Option<&str>
    {
        let block = self.blocks.get(caret.block)?;
        let pos = caret.pos;
        block.runs.iter().find_map(|run| {
            let end = run.start + run.length;
            let hit = pos >= run.start && pos < end;
            if hit && run.link.is_some()
            {
                run.link.as_deref()
            }
            else
            {
                None
            }
        })
    }

    fn image_of(&self, x: f32, y: f32, view: &View) -> Option<usize>
    {
        let doc_y = y + self.scroll_y;
        let index = self.laid.partition_point(|l| l.y + l.height <= doc_y);
        let laid = self.laid.get(index)?;
        let local = doc_y - laid.y;
        if laid.image_h <= 0.0 || local < laid.image_y || local > laid.image_y + laid.image_h
        {
            return None;
        }
        let left = view.origin_x + laid.indent;
        if x < left || x > left + laid.image_w
        {
            return None;
        }
        let job = self.jobs.get(index)?;
        job.bitmap.as_ref().map(|_| index)
    }

    fn ordered_carets(&self) -> Option<(Caret, Caret)>
    {
        let anchor = self.anchor?;
        let caret = self.caret?;
        if (caret.block, caret.pos) < (anchor.block, anchor.pos)
        {
            Some((caret, anchor))
        }
        else
        {
            Some((anchor, caret))
        }
    }

    fn span_in(&self, index: usize, start: Caret, end: Caret) -> Option<(u32, u32)>
    {
        if index < start.block || index > end.block
        {
            return None;
        }
        let len = self.blocks.get(index)?.utf16_len;
        let from = if index == start.block { start.pos } else { 0 };
        let to = if index == end.block { end.pos } else { len };
        if from >= to
        {
            None
        }
        else
        {
            Some((from.min(len), to.min(len)))
        }
    }

    // 从目标块开始实测，再按更新后的坐标跳转。长代码块需要定位到匹配行。
    fn jump_to(&mut self, index: usize, pos: Option<u32>) -> bool
    {
        if index >= self.laid.len() || self.prepare_at((index, 0.0, false)).is_err()
        {
            return false;
        }
        let line = &self.laid[index];
        let hit = match (pos, &line.layout)
        {
            (Some(start), Some(layout)) => hit_range(layout, start, 1, 0.0, 0.0).ok(),
            (Some(start), None) => self.blocks[index].cells.iter().zip(&line.cells)
                .find(|(cell, _)| (cell.start..cell.end).contains(&start))
                .and_then(|(cell, area)| hit_range(&area.layout, start - cell.start, 1,
                    area.left + area.inset, 0.0).ok()),
            _ => None,
        };
        let hit = hit.as_ref().and_then(|hits| hits.first());
        let offset = hit.map_or(0.0, |h| h.top + line.text_y);
        self.scroll_y = (line.y + offset - 16.0).clamp(0.0, self.max_scroll());
        if let Some(hit) = hit.filter(|_| line.overflow > 0.0)
        {
            let width = self.view().col - line.indent - side_padding(&self.blocks[index]);
            let owner = line.pan_owner;
            let pan = (hit.left - width * 0.2).clamp(0.0, line.overflow);
            self.laid[owner].pan = pan;
        }
        true
    }

    fn apply_found(&mut self, block: usize, start: u32, end: u32)
    {
        self.anchor = Some(Caret { block, pos: start });
        self.caret = Some(Caret { block, pos: end });
        self.jump_to(block, Some(start));
    }

    fn report(&mut self, hwnd: windows::Win32::Foundation::HWND, error: &windows::core::Error)
    {
        if self.paint_error_shown
        {
            return;
        }
        self.paint_error_shown = true;
        crate::alert(hwnd, &format!("绘制失败：{error}"));
    }
}

fn effect(capture: bool, redraw: bool, link: Option<String>) -> PointerEffect
{
    PointerEffect
    {
        capture,
        redraw,
        link,
        departure: None,
    }
}

fn image_path(base: Option<&Path>, block: &Block) -> Option<PathBuf>
{
    if block.kind != Kind::Image { return None; }
    let path = crate::local_path(base, block.image_dest.as_deref()?.trim())?;
    if !crate::is_image(&path) { return None; }
    Some(path)
}

// 首屏以外先按平均字宽估算行数。代码块额外计入显式换行。
fn body_line(spacious: bool, line: u8) -> f32 { line as f32 / 10.0 + if spacious { 0.25 } else { 0.0 } }

fn estimate_height(block: &Block, width: f32, scale: f32, spacious: bool, style: &Style) -> f32
{
    if block.text.is_empty() { return 0.0; }
    let size = match block.kind
    {
        Kind::Heading(level) => HEADINGS[(level as usize - 1).min(5)],
        Kind::Code => CODE_SIZE,
        _ => BODY_SIZE,
    } * scale * style.size as f32 / BODY_SIZE;
    let columns = (width.max(40.0) / (size * 0.65)).max(1.0);
    let mut rows = (block.utf16_len as f32 / columns).ceil();
    if block.kind == Kind::Code
    {
        rows = block.text.lines().count().max(1) as f32;
    }
    rows * size * match block.kind
    {
        Kind::Heading(_) => 1.36,
        Kind::Code => 1.65,
        _ => body_line(spacious, style.line),
    }
}

fn side_padding(block: &Block) -> f32
{
    if block.kind == Kind::Code { CODE_PAD }
    else if block.quoted { QUOTE_PAD }
    else if block.kind == Kind::List { 6.0 }
    else { 0.0 }
}

fn spacing(kind: Kind, previous: Option<Kind>, scale: f32) -> (f32, f32)
{
    let (top, bottom) = match kind
    {
        Kind::Heading(1) => (26.0, 24.0),
        Kind::Heading(2) => (21.0, 9.0),
        Kind::Heading(3) => (16.0, 6.0),
        Kind::Heading(_) => (12.0, 4.0),
        Kind::Code => (5.0, 15.0),
        Kind::Rule => (12.0, 12.0),
        Kind::Image => (8.0, 12.0),
        Kind::Table { header, last } => (if header { 6.0 } else { 0.0 }, if last { 14.0 } else { 0.0 }),
        Kind::List => (2.0, 4.0),
        Kind::Paragraph => (2.0, 11.0),
    };
    let factor = scale.clamp(0.75, 2.0);
    let top = match previous {
        None => 0.0,
        Some(Kind::Heading(_)) if matches!(kind, Kind::Heading(_)) => 4.0,
        _ => top,
    };
    (top * factor, bottom * factor)
}

fn format_for<'a>(fonts: &'a Fonts, block: &Block) -> &'a IDWriteTextFormat
{
    match block.kind
    {
        Kind::Heading(level) =>
        {
            let index = level.saturating_sub(1) as usize;
            fonts.heading.get(index).unwrap_or(&fonts.body)
        }
        Kind::Code => &fonts.code,
        Kind::Image => &fonts.caption,
        _ => &fonts.body,
    }
}

fn text_metrics(layout: &IDWriteTextLayout) -> WinResult<DWRITE_TEXT_METRICS>
{
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics)?; }
    Ok(metrics)
}

fn has_family(factory: &IDWriteFactory, name: &str) -> bool
{
    unsafe {
        let mut collection = None;
        let mut index = 0;
        let mut exists = BOOL(0);
        let name = crate::util::wide_null(name);
        factory.GetSystemFontCollection(&mut collection, false).is_ok()
            && collection.is_some_and(|c| c.FindFamilyName(PCWSTR(name.as_ptr()), &mut index, &mut exists).is_ok())
            && exists.as_bool()
    }
}

fn apply_chinese(layout: &IDWriteTextLayout, text: &[u16], fonts: &Fonts) -> WinResult<()>
{
    let cjk = |u: &u16| matches!(*u, 0x2014 | 0x2018..=0x201d | 0x2026 | 0x3000..=0x303f | 0x3400..=0x9fff | 0xf900..=0xfaff | 0xff01..=0xff60);
    let han = |u: u16| matches!(u, 0x3400..=0x9fff | 0xf900..=0xfaff);
    let latin = |u: u16| u < 128 && (u as u8).is_ascii_alphanumeric();
    let mut spacing = None;
    let mut offset = 0;
    for part in text.chunk_by(|a, b| cjk(a) == cjk(b))
    {
        if cjk(&part[0])
        {
            let range = DWRITE_TEXT_RANGE { startPosition: offset, length: part.len() as u32 };
            unsafe { layout.SetFontFamilyName(PCWSTR(fonts.chinese.as_ptr()), range)?; }
            // 只在汉字一侧增加字距，保留源文本和 UTF-16 命中位置。
            let end = offset as usize + part.len();
            let before = offset > 0 && han(part[0]) && latin(text[offset as usize - 1]);
            let after = end < text.len() && han(text[end - 1]) && latin(text[end]);
            if before || after
            {
                let ext = spacing.get_or_insert_with(|| layout.cast::<IDWriteTextLayout1>().ok());
                if let Some(ext) = ext
                {
                    let gap = unsafe { fonts.body.GetFontSize() } * 0.125;
                    for (pos, left, right) in [
                        (offset, before, after && part.len() == 1),
                        (end as u32 - 1, false, after && part.len() > 1),
                    ]
                    {
                        if !left && !right { continue; }
                        let at = DWRITE_TEXT_RANGE { startPosition: pos, length: 1 };
                        unsafe { ext.SetCharacterSpacing(if left { gap } else { 0.0 }, if right { gap } else { 0.0 }, 0.0, at)?; }
                    }
                }
            }
        }
        offset += part.len() as u32;
    }
    Ok(())
}

// 始终从表头取样，滚动到表格中部或回收表头布局后列宽也不会跳动。
// 使用 UTF-16 单元格边界，保留单元格内部的制表符。限制取样开销和异常长值的权重。
fn table_columns(rows: &[Block], count: usize, width: f32, em: f32, edges: &mut Vec<f32>)
{
    edges.clear();
    edges.resize(count, 3.0);
    for (i, row) in rows.iter().take(24).enumerate()
    {
        if row.cells.len() != count || (i > 0 && !matches!(row.kind, Kind::Table { header: false, .. })) { break; }
        let mut units = row.text.encode_utf16().take(4096);
        for (cell, weight) in row.cells.iter().zip(edges.iter_mut())
        {
            let mut size = 0.0_f32;
            for u in units.by_ref().take((cell.end - cell.start) as usize)
            {
                size += if u < 128 || (0xd800..=0xdfff).contains(&u) { 0.56 } else { 1.0 };
            }
            *weight = weight.max(size.min(24.0));
            if units.next().is_none() { break; }
        }
        if matches!(row.kind, Kind::Table { last: true, .. }) { break; }
    }
    let full = width.max(count as f32 * em * (108.0 / BODY_SIZE));
    let base = 4.0 * em;
    let extra = (full - count as f32 * base) / edges.iter().sum::<f32>();
    let mut x = 0.0;
    for edge in edges.iter_mut()
    {
        x += base + *edge * extra;
        *edge = x;
    }
    // 避免浮点累计误差产生一条无意义的横向滚动条。
    if let Some(end) = edges.last_mut() { *end = full; }
}

fn layout_row(
    factory: &IDWriteFactory,
    block: &Block,
    format: &IDWriteTextFormat,
    columns: &[f32],
    fonts: &Fonts,
    brushes: Option<&Brushes>,
) -> WinResult<(Box<[CellLayout]>, f32)>
{
    use pulldown_cmark::Alignment;
    let utf16 = block.utf16();
    let mut cells = Vec::with_capacity(block.cells.len());
    let mut left = 0.0;
    let mut height = 0.0_f32;
    for (cell, &right) in block.cells.iter().zip(columns)
    {
        let col = right - left;
        let inset = (col * 0.08).min(12.0);
        let text = &utf16[cell.start as usize..cell.end as usize];
        let layout = unsafe {
            let layout = factory.CreateTextLayout(text, format, (col - inset * 2.0).max(1.0), 100_000.0)?;
            apply_chinese(&layout, text, fonts)?;
            layout.SetTextAlignment(match cell.align {
                Alignment::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                Alignment::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            })?;
            if matches!(block.kind, Kind::Table { header: true, .. }) && !text.is_empty()
            {
                layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_RANGE { startPosition: 0, length: cell.end - cell.start })?;
            }
            apply_runs(&layout, block, fonts, brushes.map(|b| &b.link), cell.start..cell.end)?;
            layout
        };
        height = height.max(text_metrics(&layout)?.height);
        cells.push(CellLayout { left, right, inset, layout });
        left = right;
    }
    Ok((cells.into_boxed_slice(), height))
}

fn layout_block(
    factory: &IDWriteFactory,
    block: &Block,
    format: &IDWriteTextFormat,
    width: f32,
    fonts: &Fonts,
    brushes: Option<&Brushes>,
) -> WinResult<IDWriteTextLayout>
{
    let layout = unsafe
    {
        let text = block.utf16();
        let layout = factory.CreateTextLayout(&text, format, width, 100_000.0)?;
        if block.kind != Kind::Code { apply_chinese(&layout, &text, fonts)?; }
        layout
    };
    if matches!(block.kind, Kind::Code)
    {
        unsafe
        {
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if let Some(brushes) = brushes
            {
                let [keyword, string, number, comment] = &brushes.syntax;
                let effects = [keyword.cast::<IUnknown>()?, string.cast()?, number.cast()?, comment.cast()?];
                crate::highlight::scan(&block.lang, &block.text, |kind, start, length| {
                    layout.SetDrawingEffect(&effects[kind as usize], DWRITE_TEXT_RANGE { startPosition: start, length })
                })?;
            }
        }
    }
    unsafe
    {
        apply_runs(&layout, block, fonts, brushes.map(|b| &b.link), 0..block.utf16_len)?;
    }
    Ok(layout)
}

unsafe fn apply_runs(
    layout: &IDWriteTextLayout,
    block: &Block,
    fonts: &Fonts,
    link_brush: Option<&ID2D1SolidColorBrush>,
    span: std::ops::Range<u32>,
) -> WinResult<()>
{
    let first = block.runs.partition_point(|r| r.start < span.start);
    for run in block.runs[first..].iter().take_while(|r| r.start < span.end)
    {
        if run.length == 0
        {
            continue;
        }
        let range = DWRITE_TEXT_RANGE
        {
            startPosition: run.start - span.start,
            length: run.length,
        };
        if run.bold
        {
            layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range)?;
        }
        if run.italic
        {
            layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range)?;
        }
        if run.strike
        {
            layout.SetStrikethrough(true, range)?;
        }
        if run.code && !matches!(block.kind, Kind::Code)
        {
            layout.SetFontFamilyName(PCWSTR(fonts.mono.as_ptr()), range)?;
            layout.SetFontSize(fonts.code_size, range)?;
        }
        let marker = block.kind == Kind::List && run.start == 0;
        if run.link.is_some() || marker
        {
            if marker
            {
                layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range)?;
                // 增加标记后的留白，不在复制和搜索的原文中插入空格。
                if let Ok(extended) = layout.cast::<IDWriteTextLayout1>()
                {
                    let space = DWRITE_TEXT_RANGE { startPosition: run.length - 1, length: 1 };
                    extended.SetCharacterSpacing(0.0, 6.0 * fonts.code_size / CODE_SIZE, 0.0, space)?;
                }
            }
            if run.link.is_some() { layout.SetUnderline(true, range)?; }
            if let Some(brush) = link_brush
            {
                if let Ok(effect) = brush.cast::<IUnknown>()
                {
                    layout.SetDrawingEffect(&effect, range)?;
                }
            }
        }
    }
    Ok(())
}

fn hit_range(
    layout: &IDWriteTextLayout,
    start: u32,
    length: u32,
    x: f32,
    y: f32,
) -> WinResult<Vec<HitBox>>
{
    if length == 0
    {
        return Ok(Vec::new());
    }
    let mut count = 0u32;
    unsafe
    {
        let _ = layout.HitTestTextRange(start, length, x, y, None, &mut count);
        if count == 0
        {
            return Ok(Vec::new());
        }
        let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
        layout.HitTestTextRange(start, length, x, y, Some(&mut hits), &mut count)?;
        hits.truncate(count as usize);
        Ok(hits
            .into_iter()
            .map(|hit| HitBox
            {
                left: hit.left,
                top: hit.top,
                width: hit.width,
                height: hit.height,
            })
            .collect())
    }
}

struct HitBox
{
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

fn word_bounds(text: &[u16], pos: u32) -> (u32, u32)
{
    let len = text.len() as u32;
    let mut start = pos.min(len);
    let mut end = start;
    while start > 0 && !is_word_break(text[start as usize - 1])
    {
        start -= 1;
    }
    while end < len && !is_word_break(text[end as usize])
    {
        end += 1;
    }
    if start == end && end < len
    {
        end += 1;
    }
    (start, end)
}

fn is_word_break(unit: u16) -> bool
{
    let Some(ch) = char::from_u32(unit as u32) else
    {
        return true;
    };
    ch.is_whitespace() || "，。、；：！？（）【】《》,.;:!?()[]{}\"'".contains(ch)
}

fn text_format(
    factory: &IDWriteFactory,
    family: &str,
    size: f32,
    bold: bool,
    line: f32,
) -> WinResult<IDWriteTextFormat>
{
    let name = crate::util::wide_null(family);
    unsafe
    {
        let format = factory.CreateTextFormat(
            PCWSTR(name.as_ptr()),
            None,
            if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("zh-CN"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * line, size * (line * 0.5 + 0.36))?;
        Ok(format)
    }
}

impl Brushes
{
    fn recolor(&self, style: &Style)
    {
        let [bg, text, accent] = style.palette();
        let dark = style.dark();
        let set = |brush: &ID2D1SolidColorBrush, c| unsafe { brush.SetColor(&color(c)) };
        set(&self.text, text);
        set(&self.heading, mix(text, if dark { 0xffffff } else { 0 }, 14));
        set(&self.muted, mix(bg, text, 75));
        set(&self.code_bg, mix(bg, text, 5));
        set(&self.inline_bg, mix(bg, text, 9));
        set(&self.quote_bg, mix(bg, accent, 7));
        set(&self.quote, mix(text, accent, 74));
        set(&self.link, accent);
        set(&self.caution, if dark { 0xff8491 } else { 0xc03848 });
        set(&self.matched, mix(bg, 0xf6bb31, 38));
        set(&self.select, mix(bg, accent, 32));
        set(&self.rule, mix(bg, text, 18));
        set(&self.thumb, mix(bg, text, 43));
        set(&self.find_bg, mix(bg, accent, if dark { 10 } else { 5 }));
        set(&self.syntax[0], accent);
        set(&self.syntax[1], mix(text, if dark { 0x84e1b7 } else { 0x006959 }, 75));
        set(&self.syntax[2], if dark { 0xffb487 } else { 0xa14421 });
        set(&self.syntax[3], mix(bg, text, 74));
    }
}

fn make_brushes(rt: &ID2D1HwndRenderTarget, style: &Style) -> WinResult<Brushes>
{
    let brush = || unsafe { rt.CreateSolidColorBrush(&rgb(0, 0, 0), None) };
    let brushes = Brushes
    {
        text: brush()?, heading: brush()?, muted: brush()?,
        code_bg: brush()?, inline_bg: brush()?, quote_bg: brush()?,
        quote: brush()?, link: brush()?, select: brush()?, matched: brush()?, caution: brush()?,
        rule: brush()?, thumb: brush()?, find_bg: brush()?,
        syntax: [brush()?, brush()?, brush()?, brush()?],
    };
    brushes.recolor(style);
    Ok(brushes)
}

fn as_brush(brush: &ID2D1SolidColorBrush) -> WinResult<ID2D1Brush>
{
    brush.cast()
}

fn color(c: u32) -> D2D1_COLOR_F { rgb((c >> 16) as u8, (c >> 8) as u8, c as u8) }

fn rgb(red: u8, green: u8, blue: u8) -> D2D1_COLOR_F
{
    D2D1_COLOR_F
    {
        r: red as f32 / 255.0,
        g: green as f32 / 255.0,
        b: blue as f32 / 255.0,
        a: 1.0,
    }
}

fn fill_round(rt: &ID2D1HwndRenderTarget, brush: &ID2D1Brush, rect: D2D_RECT_F, radius: f32)
{
    let area = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
    unsafe { rt.FillRoundedRectangle(&area, brush); }
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F
{
    D2D_RECT_F { left, top, right, bottom }
}

fn point(x: f32, y: f32) -> Vector2
{
    Vector2 { X: x, Y: y }
}

fn co_initialize() -> WinResult<()>
{
    unsafe
    {
        windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        )
        .ok()
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::document::parse;

    #[test]
    #[ignore = "手动比较长文档的解析与首屏排版耗时"]
    fn long_document_timings() -> WinResult<()>
    {
        let mut p = Painter::new()?;
        p.px_w = 1080;
        p.px_h = 760;
        p.fonts = Some(p.make_fonts()?);
        let source = "## 示例 Heading\n\n正文 **bold** [link](readme.md) 测试中文换行与 English text.\n\n- item one\n- item two\n\n".repeat(5000);
        for _ in 0..3
        {
            p.set_document(Vec::new(), None);
            let start = std::time::Instant::now();
            let blocks = parse(&source);
            let parse_ms = start.elapsed().as_secs_f64() * 1000.0;
            let start = std::time::Instant::now();
            p.set_document(blocks, None);
            let layout_ms = start.elapsed().as_secs_f64() * 1000.0;
            let layouts = p.laid.iter().filter(|l| l.layout.is_some()).count();
            println!("{} blocks, parse {parse_ms:.2} ms, layout {layout_ms:.2} ms, {layouts} layouts", p.blocks.len());
        }
        Ok(())
    }

    fn long_reader(source: &str) -> WinResult<Painter>
    {
        let mut p = Painter::new()?;
        p.px_w = 840;
        p.px_h = 580;
        p.fonts = Some(p.make_fonts()?);
        p.set_document(parse(source), None);
        Ok(p)
    }

    #[test]
    fn idle_controls_keep_active_interactions_visible() -> WinResult<()>
    {
        let mut p = long_reader("[Read](a.md)")?;
        p.hover_link = true;
        assert!(!p.hide_controls());
        p.pointer_leave();
        p.scroll_grab = Some(0.0);
        assert!(!p.hide_controls());
        p.cancel_drag();
        assert!(p.hide_controls());
        assert!(!p.hide_controls());
        Ok(())
    }

    #[test]
    fn heading_spacing_scales_without_stacking_two_section_gaps()
    {
        use Kind::{Heading, Paragraph};
        assert_eq!(spacing(Heading(1), None, 1.0).0, 0.0);
        let section = spacing(Heading(2), Some(Paragraph), 1.0);
        assert!(section.0 > spacing(Heading(3), Some(Paragraph), 1.0).0);
        assert!(section.0 > spacing(Heading(2), Some(Heading(1)), 1.0).0);
        assert_eq!(spacing(Paragraph, Some(Paragraph), 1.5).1, 16.5);
    }

    #[test]
    fn mixed_spacing_keeps_original_text_and_skips_punctuation() -> WinResult<()>
    {
        let source = "A中2，文 B";
        let mut p = long_reader(source)?;
        let fonts = p.fonts.as_ref().unwrap();
        let layout = layout_block(&p.dwrite, &p.blocks[0], &fonts.body, 500.0, fonts, None)?;
        let ext = layout.cast::<IDWriteTextLayout1>()?;
        for pos in 0..7
        {
            let (mut left, mut right, mut minimum) = (0.0, 0.0, 0.0);
            unsafe { ext.GetCharacterSpacing(pos, &mut left, &mut right, &mut minimum, None)?; }
            assert_eq!((left > 0.0, right > 0.0), (pos == 1, pos == 1));
        }
        p.select_all();
        assert_eq!(p.copy_text().as_deref(), Some(source));
        Ok(())
    }

    #[test]
    fn mixed_unicode_selection_and_unclosed_markup() -> WinResult<()>
    {
        let mut p = long_reader("甲😀 **中**\n\n- [x] done\n\n\x60\x60\x60rust\n🦀 let n = 1;\n")?;
        assert_eq!(p.blocks[0].runs.len(), 1);
        assert_eq!(p.blocks[0].runs[0].start, 4);
        for b in &p.blocks { assert_eq!(b.utf16_len as usize, b.utf16().len()); }
        p.anchor = Some(Caret { block: 0, pos: 1 });
        p.caret = Some(Caret { block: 2, pos: 2 });
        assert_eq!(p.copy_text().as_deref(), Some("😀 中\n[x] done\n🦀"));
        p.select_all();
        assert_eq!(p.copy_text().as_deref(), Some("甲😀 中\n[x] done\n🦀 let n = 1;"));
        Ok(())
    }

    #[test]
    fn image_sources_are_local_to_the_current_document() -> WinResult<()>
    {
        let mut p = long_reader("![a](a.png)\n\n![b](b.png)\n\n![again](a.png)\n\n![remote](https://example.org/a.png)")?;
        assert_eq!(p.jobs.sources.len(), 2);
        assert!(p.jobs.get(3).is_none());
        let a = p.jobs.get_mut(0).unwrap();
        assert_eq!((a.first, a.last), (0, 2));
        a.original = Some((120, 80));
        assert_eq!(p.image_px(2), Some((120, 80)));
        assert_eq!(p.image_px(1), None);
        p.set_document(parse("![new](a.png)"), None);
        assert_eq!(p.image_px(0), None);
        Ok(())
    }

    #[test]
    fn late_image_result_keeps_size_without_uploading_offscreen_pixels() -> WinResult<()>
    {
        use std::sync::mpsc::channel;
        let mut p = long_reader(&format!("![pic](a.png)\n\n{}", "text\n\n".repeat(200)))?;
        let (requests, _) = channel();
        let (tx, results) = channel();
        p.decoder = Some(Decoder { requests, results });
        p.loading = Some((p.generation, 0));
        p.scroll_edge(true);
        tx.send(Some(CpuImage { original: (10, 10), width: 10, height: 10,
            stride: 40, pixels: vec![0; 400] })).unwrap();
        p.finish_image();
        assert_eq!(p.image_px(0), Some((10, 10)));
        assert!(p.cached.is_empty());
        assert_eq!(p.scroll_y, p.max_scroll());
        Ok(())
    }

    #[test]
    fn copy_requires_press_and_release_on_same_code_header() -> WinResult<()>
    {
        let mut p = long_reader("\x60\x60\x60rust\n  a\nb\n\x60\x60\x60\n\n\x60\x60\x60\n你好\n\x60\x60\x60")?;
        let x = p.copy_left(&p.view()) + 5.0;
        for (i, expected) in ["  a\nb", "你好"].iter().enumerate()
        {
            let y = p.laid[i].y + p.laid[i].image_y + 4.0;
            p.pointer_down(x, y);
            assert!(p.release_code(x, y + 25.0).is_none());
            p.pointer_down(x, y);
            assert_eq!(p.release_code(x, y), Some((i, expected.to_string())));
        }
        Ok(())
    }

    #[test]
    fn reload_tracks_visible_paragraph_after_insert() -> WinResult<()>
    {
        let source = (0..100).map(|i| format!("paragraph {i}\n\n")).collect::<String>();
        let mut p = long_reader(&source)?;
        p.resume((20, 0.3, false));
        p.reload(parse(&format!("# New\n\n{source}")), None);
        assert_eq!(p.bookmark().0, 21);
        Ok(())
    }

    #[test]
    fn custom_type_and_palettes_preserve_the_reading_position() -> WinResult<()>
    {
        let mut p = long_reader(&"示例 😀 ABC\n\n".repeat(120))?;
        p.resume((30, 0.25, false));
        let mut s = p.style.clone();
        s.choose(1);
        s.colors[1][0] = 0xfffedd;
        s.fonts = ["SimSun", "Georgia", "Consolas"].map(String::from);
        s.size = 21;
        s.line = 20;
        s.width = 560;
        p.apply_style(s.clone())?;
        assert_eq!(p.bookmark().0, 30);
        assert_eq!(p.view().col, 560.0);
        assert!(p.laid[30].text_h >= 41.0);
        assert!(p.toggle_theme(false));
        assert_eq!(p.style.theme, 3);
        assert!(!p.toggle_theme(true));
        assert_eq!(p.style.theme, 0);
        p.toggle_theme(true);
        assert_eq!(p.style, s);
        assert_eq!(p.bookmark().0, 30);
        Ok(())
    }

    #[test]
    fn spacious_layout_narrows_body_and_keeps_reading_position() -> WinResult<()>
    {
        let mut p = long_reader(&"阅读示例 Sample\n\n".repeat(120))?;
        p.resume((30, 0.25, false));
        let width = p.view().col;
        let height = p.laid[30].text_h;
        p.toggle_spacing()?;
        assert!(p.view().col < width);
        assert!(p.laid[30].text_h > height);
        assert_eq!(p.bookmark().0, 30);
        p.toggle_spacing()?;
        assert_eq!(p.view().col, width);
        assert_eq!(p.bookmark().0, 30);
        Ok(())
    }

    #[test]
    fn scrolling_evicts_distant_layouts_and_keeps_the_view_filled() -> WinResult<()>
    {
        let mut p = long_reader(&"混合段落 **bold**\n\n- test\n\n".repeat(3000))?;
        for ratio in [0.0, 0.6, 1.0, 0.2, 0.0]
        {
            p.scroll_y = p.max_scroll() * ratio;
            p.prepare_view()?;
            let mut count = 0;
            for (i, l) in p.laid.iter().enumerate()
            {
                if l.y + l.height > p.scroll_y && l.y < p.scroll_y + p.view().view_h
                {
                    assert!(l.layout.is_some(), "missing layout {i}");
                }
                count += usize::from(l.layout.is_some());
            }
            assert!(count > 0 && count < 120);
            if ratio == 1.0
            {
                assert_eq!(p.scroll_y, p.max_scroll());
                assert!(p.laid[0].layout.is_none());
                assert!(p.laid.last().unwrap().layout.is_some());
            }
        }
        Ok(())
    }

    #[test]
    fn end_measures_from_last_block_even_when_lines_wrap_more_than_estimated() -> WinResult<()>
    {
        let mut p = long_reader(&"一行\n\n".repeat(500))?;
        p.px_w = 280;
        p.rebuild()?;
        // 模拟未访问区域的低估，文末应在第一次绘制前完成排版。
        for line in &mut p.laid[300..] { line.text_h = 0.1; }
        p.position_blocks(300..p.laid.len());
        p.scroll_edge(true);
        p.prepare_view()?;
        assert_eq!(p.scroll_y, p.max_scroll());
        assert!(p.laid.last().unwrap().layout.is_some());
        Ok(())
    }

    #[test]
    fn jump_zoom_resize_and_search_across_uncached_blocks() -> WinResult<()>
    {
        let body = "普通段落\n\n".repeat(1000);
        let code = "println!();\n".repeat(120);
        let mut p = long_reader(&format!("{body}## Destination\n\n{body}\x60\x60\x60\n{code}needle\n\x60\x60\x60\n\n{body}"))?;
        assert!(p.scroll_to_anchor("destination"));
        assert!((p.laid[1000].y - p.scroll_y - 16.0).abs() < 0.1);
        let old_height = p.laid[1000].text_h;
        let index = p.reading_position().0;
        p.set_scale(1.5)?;
        assert!(p.laid[1000].text_h > old_height);
        assert_eq!(index, p.reading_position().0);
        p.px_w = 460;
        p.rebuild()?;
        assert_eq!(index, p.reading_position().0);
        p.find_toggle();
        p.find_paste("needle");
        assert!(p.find_next());
        assert_eq!(p.copy_text().as_deref(), Some("needle"));
        let code_block = &p.laid[2001];
        assert!(p.scroll_y > code_block.y + p.view().view_h);
        assert!(code_block.y + code_block.height - p.scroll_y < p.view().view_h);
        Ok(())
    }

    #[test]
    fn anchor_and_outline_history_restore_the_departure_paragraph() -> WinResult<()>
    {
        let body = "正文\n\n".repeat(60);
        let mut p = long_reader(&format!("# Start\n\n{body}## Middle\n\n{body}## End\n\n{body}"))?;
        p.toggle_outline();
        p.resume((12, 0.4, false));
        let origin = p.bookmark();
        assert!(p.scroll_to_anchor("Middle"));
        let middle = p.bookmark();
        let effect = p.pointer_down(32.0, 142.0);
        assert_eq!(effect.departure, Some(middle));
        assert!(p.bookmark().0 > middle.0);
        p.resume(effect.departure.unwrap());
        assert_eq!(p.bookmark().0, middle.0);
        p.resume(origin);
        assert_eq!(p.bookmark().0, 12);
        assert!((p.bookmark().1 - 0.4).abs() < 0.001);
        assert!(p.pointer_down(20.0, 10.0).departure.is_none());
        Ok(())
    }

    #[test]
    fn outline_jumps_by_index_and_overlays_narrow_windows() -> WinResult<()>
    {
        let body = "一段文本\n\n".repeat(50);
        let mut p = long_reader(&format!("# 文档\n\n## 重名\n\n{body}## 重名\n\n{body}"))?;
        let full = p.view().col;
        p.toggle_outline();
        assert!(p.view().col < full);
        let target = p.outline.headings[2];
        p.pointer_down(32.0, 142.0);
        assert!((p.laid[target].y - p.scroll_y - 16.0).abs() < 0.1);
        assert!(p.outline_open());
        p.px_w = 400;
        p.rebuild()?;
        let narrow = p.view().col;
        p.pointer_down(32.0, 75.0);
        assert!(!p.outline_open());
        assert_eq!(narrow, p.view().col);
        assert!(p.scroll_y < DOC_TOP);
        Ok(())
    }

    #[test]
    fn outline_wheel_is_independent_and_new_document_clears_old_rows() -> WinResult<()>
    {
        let mut p = long_reader(&"# 标题\n\n".repeat(100))?;
        p.toggle_outline();
        p.wheel(50, -1.0);
        assert!(p.outline.scroll > 0.0);
        assert_eq!(p.scroll_y, 0.0);
        p.wheel(500, -1.0);
        assert!(p.scroll_y > 0.0);
        p.set_document(parse("无标题文档"), None);
        assert!(!p.has_headings());
        assert_eq!(p.outline.scroll, 0.0);
        Ok(())
    }

    #[test]
    fn positions_restore_after_initial_resize_and_survive_width_changes() -> WinResult<()>
    {
        let source = "正文正文正文正文正文正文正文正文正文正文正文正文正文正文正文正文正文正文正文正文\n\n".repeat(120);
        let mut p = long_reader(&source)?;
        p.scroll_by(1120.0);
        let saved = p.bookmark();
        let mut next = Painter::new()?;
        next.set_document(parse(&source), None);
        next.resume(saved);
        next.px_w = 320;
        next.px_h = 520;
        next.fonts = Some(next.make_fonts()?);
        next.rebuild()?;
        assert_eq!(next.bookmark().0, saved.0);
        assert!((next.bookmark().1 - saved.1).abs() < 0.001);
        next.resume((usize::MAX, 0.0, false));
        assert_eq!(next.bookmark().0, saved.0);
        next.resume((0, 0.0, true));
        assert_eq!(next.scroll_y, next.max_scroll());
        next.resume((0, 0.0, false));
        assert_eq!(next.scroll_y, 0.0);
        Ok(())
    }

    #[test]
    fn table_preserves_alignment_links_search_and_selection() -> WinResult<()>
    {
        let mut p = long_reader("|项目|链接|数值|\n|:--|:--:|--:|\n|😀|[指南](guide.md)|\x6042\x60|\n|空||3|")?;
        assert_eq!(p.blocks.len(), 3);
        assert!(matches!(p.blocks[0].kind, Kind::Table { header: true, last: false }));
        assert!(matches!(p.blocks[2].kind, Kind::Table { header: false, last: true }));
        let row = &p.laid[1];
        assert_eq!(row.cells.len(), 3);
        assert_eq!(unsafe { row.cells[1].layout.GetTextAlignment() }, DWRITE_TEXT_ALIGNMENT_CENTER);
        assert_eq!(unsafe { row.cells[2].layout.GetTextAlignment() }, DWRITE_TEXT_ALIGNMENT_TRAILING);
        let view = p.view();
        let x = view.origin_x + view.col * 0.5;
        let hit = p.hit_at(x, row.y + row.text_y + 12.0, &view).unwrap();
        assert_eq!(p.link_of(hit.glyph.unwrap()), Some("guide.md"));
        p.find_paste("指南");
        assert!(p.find_next());
        assert_eq!(p.copy_text().as_deref(), Some("指南"));
        let pos = p.scroll_y;
        assert!(p.toggle_theme(false));
        assert_eq!(p.scroll_y, pos);
        assert_eq!(p.copy_text().as_deref(), Some("指南"));
        p.select_all();
        assert_eq!(p.copy_text().as_deref(), Some("项目\t链接\t数值\n😀\t指南\t42\n空\t\t3"));
        Ok(())
    }

    #[test]
    fn welcome_and_horizontal_drag_use_physical_pixels() -> WinResult<()>
    {
        let mut p = long_reader("")?;
        p.dpi = 144.0;
        let (x, y) = welcome_center(&p.view());
        p.pointer_down(x * 1.5, y * 1.5);
        assert!(p.release_open(x * 1.5, y * 1.5));
        assert!(!p.release_open(0.0, 0.0));
        p.pointer_up();
        p.set_document(parse(&format!("\x60\x60\x60\n{}\n\x60\x60\x60", "abc".repeat(90))), None);
        let bar = p.pan_bar(0, &p.view()).unwrap();
        let y = (bar.y + 1.0) * 1.5;
        assert!(p.pointer_down((bar.start + 5.0) * 1.5, y).capture);
        assert!(!p.can_reload());
        p.pointer_move(840.0, y);
        assert_eq!(p.laid[0].pan, p.laid[0].overflow);
        p.pointer_up();
        assert!(p.can_reload());
        Ok(())
    }

    #[test]
    fn horizontal_pan_is_local_and_search_reveals_hidden_matches() -> WinResult<()>
    {
        let source = format!("\x60\x60\x60\n{}needle\n\x60\x60\x60\n\n|a|b|c|d|\n|-|-|-|-|\n|1|2|3|[link](dest)|", "x".repeat(160));
        let mut p = long_reader(&source)?;
        p.px_w = 320;
        p.rebuild()?;
        let code = &p.laid[0];
        assert!(code.overflow > 500.0 && code.text_h < 30.0);
        let y = (code.y + code.text_y) as i32 + 4;
        assert!(p.pan_horizontal(120, y, 1.0));
        assert_eq!(p.laid[0].pan, 90.0);
        assert_eq!(p.laid[1].pan, 0.0);
        p.find_paste("needle");
        assert!(p.find_next());
        assert!(p.laid[0].pan > 500.0);
        assert_eq!(p.copy_text().as_deref(), Some("needle"));
        let row = &p.laid[2];
        assert_eq!(row.cells.len(), 4);
        let y = row.y + row.text_y + 10.0;
        assert!(p.pan_horizontal(120, y as i32, 10.0));
        assert_eq!(p.laid[1].pan, p.laid[2].overflow);
        let view = p.view();
        let x = view.origin_x + view.col - 90.0;
        let hit = p.hit_at(x, y, &view).unwrap();
        assert_eq!(p.link_of(hit.glyph.unwrap()), Some("dest"));
        Ok(())
    }

    #[test]
    fn table_columns_follow_content_and_stay_aligned_after_eviction() -> WinResult<()>
    {
        let rows = "|03|短|42|\n".repeat(200);
        let mut p = long_reader(&format!("|ID|详情|值|\n|-|-|-:|\n|01|🌊海面平静，使用设备A1测得本次结果|12|\n{rows}"))?;
        let header = &p.laid[0].cells;
        let edge = header[0].right;
        assert!(header[1].right - edge > 2.0 * edge);
        assert_eq!(header[2].right, p.view().col);
        assert_eq!(p.laid[1].overflow, 0.0);
        p.scroll_edge(true);
        p.prepare_view()?;
        assert!(p.laid[0].cells.is_empty());
        assert_eq!(p.laid.last().unwrap().cells[1].left, edge);
        Ok(())
    }

    #[test]
    fn wide_table_search_pans_to_link_in_last_column() -> WinResult<()>
    {
        let mut p = long_reader("|ID|说明|日期|操作|\n|-|-|-|-|\n|01|中文备注和更多文字|05|[详情](guide.md)|")?;
        p.px_w = 310;
        p.rebuild()?;
        p.find_paste("详情");
        assert!(p.find_next());
        assert!(p.laid[0].pan > 0.0);
        assert_eq!(p.copy_text().as_deref(), Some("详情"));
        let row = &p.laid[1];
        let area = &row.cells[3];
        let view = p.view();
        let x = view.origin_x + area.left + area.inset + 5.0 - p.laid[0].pan;
        assert!(x < view.origin_x + view.col);
        let hit = p.hit_at(x, row.y + row.text_y + 12.0 - p.scroll_y, &view).unwrap();
        assert_eq!(p.link_of(hit.glyph.unwrap()), Some("guide.md"));
        Ok(())
    }

    #[test]
    fn table_wraps_long_cells_and_evicts_offscreen_rows() -> WinResult<()>
    {
        let rows = "|more|内容|\n".repeat(500);
        let mut p = long_reader(&format!("|key|value|\n|---|---|\n|one|long text with 很多中文字符 and more words|\n{rows}"))?;
        p.px_w = 300;
        p.rebuild()?;
        assert!(p.laid[1].height > p.laid[0].height);
        assert_eq!(p.laid[0].cells[1].left, p.laid[1].cells[1].left);
        p.scroll_edge(true);
        p.prepare_view()?;
        assert!(p.laid[1].cells.is_empty());
        assert_eq!(p.laid.last().unwrap().cells.len(), 2);
        Ok(())
    }

    #[test]
    fn narrow_layout_keeps_code_and_quotes_inside_the_column() -> WinResult<()>
    {
        let mut p = long_reader("> 引用内容 wrapped text\n\n\x60\x60\x60rust\nlet example = 1234567890;\n\x60\x60\x60\n\n- \x60Ctrl + O\x60 打开")?;
        for width in [280, 480, 1080, 1920]
        {
            p.px_w = width;
            p.rebuild()?;
            for scale in [0.85, 1.0, 1.8]
            {
                p.set_scale(scale)?;
                let view = p.view();
                assert!(view.col <= p.style.width as f32);
                assert!((view.origin_x * 2.0 + view.col - view.width).abs() < 0.01);
                for (line, block) in p.laid.iter().zip(&p.blocks)
                {
                    let layout = line.layout.as_ref().unwrap();
                    let right = line.indent + unsafe { layout.GetMaxWidth() };
                    assert!(right + side_padding(block) <= view.col + 0.01);
                }
                let code = &p.laid[1];
                assert!(code.text_y - code.image_y >= 23.0 * scale);
                assert!(code.text_y + code.text_h < code.height);
                assert_eq!(p.blocks[2].text, "• Ctrl + O 打开");
            }
        }
        Ok(())
    }

    #[test]
    fn selection_uses_trailing_edge_but_links_require_a_glyph() -> WinResult<()>
    {
        let mut p = Painter::new()?;
        p.px_w = 800;
        p.px_h = 600;
        p.fonts = Some(p.make_fonts()?);
        p.set_document(parse("[Hello](a.md)"), None);
        let x = p.view().origin_x;
        let y = p.laid[0].y + p.laid[0].text_y + 10.0;
        p.pointer_down(x + 1.0, y);
        assert_eq!(p.pointer_up().link.as_deref(), Some("a.md"));
        p.pointer_down(x + 400.0, y);
        assert!(p.pointer_up().link.is_none());
        p.pointer_down(x, y);
        p.pointer_move(x + 400.0, y);
        assert!(p.pointer_up().link.is_none());
        assert_eq!(p.copy_text().as_deref(), Some("Hello"));
        assert!(p.link_of(Caret { block: 0, pos: 5 }).is_none());
        Ok(())
    }
}
