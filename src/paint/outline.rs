use super::*;

const TOP: f32 = 58.0;
const ROW: f32 = 34.0;

#[derive(Default)]
pub(super) struct Outline
{
    pub open: bool,
    pub headings: Vec<usize>,
    pub scroll: f32,
    pub hover: Option<usize>,
}

impl View
{
    pub(super) fn overlay(&self) -> bool
    {
        self.panel > 0.0 && self.width < 720.0
    }
}

impl Painter
{
    pub fn outline_open(&self) -> bool { self.outline.open }
    pub fn has_headings(&self) -> bool { !self.outline.headings.is_empty() }
    pub fn is_dark(&self) -> bool { self.style.dark() }
    pub fn has_selection(&self) -> bool { self.ordered_carets().is_some_and(|(a,b)| a != b) }

    pub(super) fn active_heading(&self) -> Option<usize>
    {
        let top = self.scroll_y + DOC_TOP + 2.0;
        self.outline.headings.partition_point(|&i| self.laid.get(i).is_some_and(|l| l.y <= top))
            .checked_sub(1)
    }

    fn outline_limit(&self) -> f32
    {
        (self.outline.headings.len() as f32 * ROW + TOP + 10.0 - self.view().view_h).max(0.0)
    }

    pub fn toggle_outline(&mut self)
    {
        self.outline.open = !self.outline.open;
        self.outline.hover = None;
        self.hover_link = false;
        if (self.view().col - self.laid_col).abs() > 0.5 { let _ = self.rebuild(); }
        if self.outline.open
        {
            self.outline.scroll = (self.active_heading().unwrap_or(0) as f32 * ROW - 2.0 * ROW)
                .clamp(0.0, self.outline_limit());
        }
    }

    pub fn wheel(&mut self, x_px: i32, delta: f32)
    {
        if self.outline.open && px_to_dip(x_px as f32, self.dpi) < self.view().panel
        {
            self.outline.scroll = (self.outline.scroll - delta * ROW * 3.0).clamp(0.0, self.outline_limit());
            self.outline.hover = None;
        }
        else { self.scroll_by(-delta * 72.0); }
    }

    pub(super) fn outline_hit(&self, x: f32, y: f32, view: &View) -> Option<usize>
    {
        if x < 0.0 || x >= view.panel || y < TOP || y >= view.view_h { return None; }
        let row = ((y - TOP + self.outline.scroll.min(self.outline_limit())) / ROW) as usize;
        (row < self.outline.headings.len()).then_some(row)
    }

    pub(super) fn outline_press(&mut self, x: f32, y: f32, view: &View) -> bool
    {
        if !self.outline.open || y >= view.view_h { return false; }
        if x >= view.panel
        {
            if !view.overlay() { return false; }
            self.toggle_outline();
        }
        else if y < TOP && x > view.panel - 48.0
        {
            self.toggle_outline();
        }
        else if let Some(row) = self.outline_hit(x, y, view)
        {
            let index = self.outline.headings[row];
            if view.overlay() { self.toggle_outline(); }
            self.jump_to(index, None);
        }
        true
    }

    pub(super) fn draw_outline(&self, rt: &ID2D1HwndRenderTarget, b: &Brushes, view: &View) -> WinResult<()>
    {
        let Some(fonts) = &self.fonts else { return Ok(()) };
        let width = view.panel;
        let bg = as_brush(&b.find_bg)?;
        let rule = as_brush(&b.rule)?;
        let ink = as_brush(&b.text)?;
        let muted = as_brush(&b.muted)?;
        let link = as_brush(&b.link)?;
        let active_bg = as_brush(&b.quote_bg)?;
        let hover_bg = as_brush(&b.inline_bg)?;
        let active = self.active_heading();
        let sign = unsafe { self.dwrite.CreateEllipsisTrimmingSign(&fonts.hint)? };
        let label = |text: &[u16], x: f32, y: f32, w: f32, brush: &ID2D1Brush, bold: bool| -> WinResult<()> {
            if w < 2.0 { return Ok(()); }
            unsafe
            {
                let layout = self.dwrite.CreateTextLayout(text, &fonts.hint, w, ROW)?;
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                layout.SetTrimming(&DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default()
                }, &sign)?;
                if bold && !text.is_empty()
                {
                    layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 })?;
                }
                rt.DrawTextLayout(point(x, y), &layout, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
            Ok(())
        };
        unsafe
        {
            rt.FillRectangle(&rect(0.0, 0.0, width, view.view_h), &bg);
            rt.DrawLine(point(width, 0.0), point(width, view.view_h), &rule, 1.0, None);
        }
        label(&"文档目录".encode_utf16().collect::<Vec<_>>(), 20.0, 12.0, width - 70.0, &ink, true)?;
        label(&[0xd7], width - 32.0, 12.0, 24.0, &muted, true)?;
        if view.view_h <= TOP { return Ok(()); }
        if !self.has_headings()
        {
            return label(&"暂无标题".encode_utf16().collect::<Vec<_>>(), 20.0, TOP, width - 40.0, &muted, false);
        }
        let scroll = self.outline.scroll.min(self.outline_limit());
        let first = (scroll / ROW) as usize;
        unsafe { rt.PushAxisAlignedClip(&rect(0.0, TOP, width, view.view_h), D2D1_ANTIALIAS_MODE_ALIASED); }
        let result = (|| {
            for (row, &i) in self.outline.headings.iter().enumerate().skip(first)
            {
                let y = TOP + row as f32 * ROW - scroll;
                if y >= view.view_h { break; }
                let Kind::Heading(level) = self.blocks[i].kind else { continue };
                let x = 20.0 + 13.0 * (level - 1) as f32;
                let current = Some(row) == active;
                if current || Some(row) == self.outline.hover
                {
                    fill_round(rt, if current { &active_bg } else { &hover_bg },
                        rect(9.0, y + 1.0, width - 9.0, y + ROW - 1.0), 6.0);
                }
                let brush = if current { &link } else if level == 1 { &ink } else { &muted };
                label(&self.blocks[i].utf16(), x, y, width - x - 18.0, brush, current || level == 1)?;
            }
            Ok(())
        })();
        unsafe { rt.PopAxisAlignedClip(); }
        result
    }
}
