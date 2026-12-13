//! 复用文档中的位图。预览时暂停缓存淘汰，关闭后继续原来的阅读进度。
use super::*;
use std::time::Instant;

const BAR: f32 = 46.0;

pub(super) struct Preview
{
    index: usize,
    zoom: f32,
    pan: Vector2,
    drag: Option<Vector2>,
    motion: Option<Zoom>,
}

struct Zoom
{
    started: Instant,
    from: f32,
    to: f32,
    cursor: Vector2,
}

struct Frame
{
    width: f32,
    height: f32,
    fit: Vector2,
}

impl Frame
{
    fn new(width: f32, height: f32, pixels: (u32, u32), dpi: f32) -> Self
    {
        let height = (height - BAR).max(1.0);
        let (w, h) = (pixels.0 as f32, pixels.1 as f32);
        let scale = ((width - 32.0).max(1.0) / w)
            .min((height - 32.0).max(1.0) / h).min(96.0 / dpi);
        Self { width, height, fit: point(w * scale, h * scale) }
    }

    fn center(&self) -> Vector2 { point(self.width * 0.5, self.height * 0.5) }

    fn limit(&self, zoom: f32, pan: Vector2) -> Vector2
    {
        let x = ((self.fit.X * zoom - self.width) * 0.5).max(0.0);
        let y = ((self.fit.Y * zoom - self.height) * 0.5).max(0.0);
        point(pan.X.clamp(-x, x), pan.Y.clamp(-y, y))
    }

    fn bounds(&self, image: &Preview) -> D2D_RECT_F
    {
        let center = self.center() + self.limit(image.zoom, image.pan);
        let half = self.fit * (image.zoom * 0.5);
        rect(center.X - half.X, center.Y - half.Y, center.X + half.X, center.Y + half.Y)
    }
}

impl Preview
{
    pub(super) fn new(index: usize) -> Self
    {
        Self { index, zoom: 1.0, pan: point(0.0, 0.0), drag: None, motion: None }
    }

    fn zoom_at(&mut self, frame: &Frame, cursor: Vector2, steps: f32)
    {
        self.motion = None;
        self.set_zoom(frame, cursor, (self.zoom * 1.25_f32.powf(steps)).clamp(1.0, 32.0));
    }

    fn advance(&mut self, frame: &Frame, now: Instant)
    {
        let Some(motion) = &self.motion else { return };
        let t = (now.duration_since(motion.started).as_secs_f32() / 0.12).min(1.0);
        let zoom = motion.to + (motion.from - motion.to) * (1.0 - t).powi(3);
        self.set_zoom(frame, motion.cursor, zoom);
        if t >= 1.0 { self.motion = None; }
    }

    fn wheel(&mut self, frame: &Frame, cursor: Vector2, steps: f32, now: Instant)
    {
        self.advance(frame, now);
        let target = self.motion.as_ref().filter(|m| (m.to - self.zoom) * steps > 0.0)
            .map_or(self.zoom, |m| m.to);
        let to = (target * 1.25_f32.powf(steps)).clamp(1.0, 32.0);
        self.motion = (to != self.zoom).then_some(Zoom { started: now, from: self.zoom, to, cursor });
    }

    fn set_zoom(&mut self, frame: &Frame, cursor: Vector2, zoom: f32)
    {
        let anchor = cursor - frame.center();
        let offset = frame.limit(self.zoom, self.pan);
        self.pan = frame.limit(zoom, anchor + (offset - anchor) * (zoom / self.zoom));
        self.zoom = zoom;
    }
}

impl Painter
{
    pub fn preview_open(&self) -> bool { self.preview.is_some() }

    pub fn preview_path(&self) -> Option<&Path>
    {
        Some(&self.jobs.get(self.preview.as_ref()?.index)?.as_ref()?.path)
    }

    pub fn close_preview(&mut self)
    {
        self.preview = None;
        self.hover_link = false;
    }

    fn frame(&self) -> Option<Frame>
    {
        let size = self.image_px(self.preview.as_ref()?.index)?;
        Some(Frame::new(px_to_dip(self.px_w as f32, self.dpi),
            px_to_dip(self.px_h as f32, self.dpi), size, self.dpi))
    }

    pub fn zoom_pending(&self) -> bool
    {
        self.preview.as_ref().is_some_and(|p| p.motion.is_some())
    }

    pub fn advance_zoom(&mut self)
    {
        if let (Some(frame), Some(image)) = (self.frame(), self.preview.as_mut())
        {
            image.advance(&frame, Instant::now());
        }
    }

    pub fn preview_wheel(&mut self, steps: f32, (x, y): (i32, i32), smooth: bool)
    {
        let Some(frame) = self.frame() else { return };
        let Some(image) = self.preview.as_mut() else { return };
        let pos = point(px_to_dip(x as f32, self.dpi), px_to_dip(y as f32, self.dpi));
        let cursor = if pos.Y < frame.height { pos } else { frame.center() };
        if smooth && image.drag.is_none() { image.wheel(&frame, cursor, steps, Instant::now()); }
        else { image.zoom_at(&frame, cursor, steps); }
    }

    pub fn preview_zoom(&mut self, steps: f32)
    {
        let Some(frame) = self.frame() else { return };
        let Some(image) = self.preview.as_mut() else { return };
        if steps == 0.0 { *image = Preview::new(image.index); }
        else { image.zoom_at(&frame, frame.center(), steps); }
    }

    pub fn preview_double_click(&mut self, x: i32, y: i32)
    {
        let y = px_to_dip(y as f32, self.dpi);
        if self.frame().is_some_and(|frame| y >= frame.height)
        {
            self.preview_press(px_to_dip(x as f32, self.dpi), y);
        }
        else { self.preview_zoom(0.0); }
    }

    pub(super) fn preview_press(&mut self, x: f32, y: f32) -> bool
    {
        let Some(frame) = self.frame() else { return false };
        let Some(image) = self.preview.as_mut() else { return false };
        if y >= frame.height
        {
            let right = frame.width - x;
            if right < 52.0 { self.close_preview(); }
            else if right < 96.0 { self.preview_zoom(1.0); }
            else if right < 168.0 { self.preview_zoom(0.0); }
            else if right < 212.0 { self.preview_zoom(-1.0); }
            return false;
        }
        let r = frame.bounds(image);
        if x < r.left || x > r.right || y < r.top || y > r.bottom
        {
            self.close_preview();
            return false;
        }
        image.motion = None;
        image.drag = Some(point(x, y));
        true
    }

    pub(super) fn preview_move(&mut self, x: f32, y: f32) -> bool
    {
        let Some(frame) = self.frame() else { return false };
        let Some(image) = self.preview.as_mut() else { return false };
        self.hover_link = y >= frame.height && x > frame.width - 212.0;
        if let Some(previous) = image.drag
        {
            let current = point(x, y);
            image.pan = frame.limit(image.zoom, frame.limit(image.zoom, image.pan) + current - previous);
            image.drag = Some(current);
            return true;
        }
        false
    }

    pub fn stop_preview_drag(&mut self)
    {
        if let Some(image) = &mut self.preview { image.drag = None; }
    }

    pub(super) fn draw_preview(&self, rt: &ID2D1HwndRenderTarget, b: &Brushes) -> WinResult<()>
    {
        let (Some(frame), Some(image), Some(fonts)) = (self.frame(), &self.preview, &self.fonts)
            else { return Ok(()) };
        let Some(bitmap) = self.jobs[image.index].as_ref().and_then(|job| job.bitmap.as_ref())
            else { return Ok(()) };
        let w = frame.width;
        let h = frame.height;
        let bg = as_brush(&b.find_bg)?;
        let ink = as_brush(&b.text)?;
        let muted = as_brush(&b.muted)?;
        let rule = as_brush(&b.rule)?;
        unsafe
        {
            rt.DrawBitmap(bitmap, Some(&frame.bounds(image)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            rt.FillRectangle(&rect(0.0, h, w, h + BAR), &bg);
            rt.DrawLine(point(0.0, h), point(w, h), &rule, 1.0, None);
        }
        let label = |text: &str, left: f32, width: f32, center: bool| -> WinResult<()> {
            let units: Vec<_> = text.encode_utf16().collect();
            unsafe
            {
                let layout = self.dwrite.CreateTextLayout(&units, &fonts.hint, width, BAR)?;
                layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                if center { layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?; }
                rt.DrawTextLayout(point(left, h), &layout, if center { &ink } else { &muted }, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
            Ok(())
        };
        if w >= 620.0 { label("滚轮缩放   ·   拖动平移   ·   Enter 打开原图   ·   Esc 返回", 18.0, w - 234.0, false)?; }
        else if w >= 338.0 { label("Esc 返回正文", 16.0, 108.0, false)?; }
        label("−", w - 212.0, 44.0, true)?;
        let percent = format!("{:.0}%", image.zoom * 100.0);
        label(if image.zoom == 1.0 { "适应窗口" } else { &percent }, w - 168.0, 72.0, true)?;
        label("+", w - 96.0, 44.0, true)?;
        label("×", w - 52.0, 52.0, true)
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn preview_input_does_not_scroll_or_zoom_the_document() -> WinResult<()>
    {
        let mut p = Painter::new()?;
        p.px_w = 640;
        p.px_h = 480;
        p.fonts = Some(p.make_fonts()?);
        p.set_document(crate::document::parse("![photo](photo.png)"), None);
        p.jobs[0].as_mut().unwrap().original = Some((1600, 2400));
        p.rebuild()?;
        p.scroll_by(120.0);
        let before = (p.scroll_y, p.scale);
        p.preview = Some(Preview::new(0));
        p.preview_wheel(1.0, (320, 210), false);
        assert!(!p.zoom_pending());
        assert_eq!(p.preview.as_ref().unwrap().zoom, 1.25);
        p.preview_zoom(4.0);
        p.preview_wheel(1.0, (320, 210), true);
        assert!(p.zoom_pending());
        let offset = p.preview.as_ref().unwrap().pan;
        assert!(p.pointer_down(320.0, 210.0).capture);
        assert!(!p.zoom_pending());
        p.pointer_move(380.0, 260.0);
        p.pointer_up();
        assert_eq!(p.preview.as_ref().unwrap().pan, offset + point(60.0, 50.0));
        p.preview_double_click(320, 210);
        assert_eq!(p.preview.as_ref().unwrap().zoom, 1.0);
        p.pointer_down(2.0, 20.0);
        assert!(!p.preview_open());
        assert_eq!((p.scroll_y, p.scale), before);
        p.preview = Some(Preview::new(0));
        p.set_document(crate::document::parse("next"), None);
        assert!(!p.preview_open());
        Ok(())
    }

    #[test]
    fn wheel_accumulates_steps_and_finishes_at_the_pointer()
    {
        use std::time::Duration;
        let frame = Frame::new(832.0, 678.0, (1600, 1200), 96.0);
        let mut image = Preview::new(0);
        let cursor = point(300.0, 200.0);
        let start = Instant::now();
        let before = frame.bounds(&image);
        image.wheel(&frame, cursor, 1.0, start);
        image.wheel(&frame, cursor, 1.0, start);
        image.advance(&frame, start + Duration::from_millis(40));
        assert!(image.zoom > 1.0 && image.zoom < 1.5625);
        image.advance(&frame, start + Duration::from_millis(140));
        assert_eq!(image.zoom, 1.5625);
        assert!(image.motion.is_none());
        let after = frame.bounds(&image);
        assert!(((cursor.X - after.left) / image.zoom - (cursor.X - before.left)).abs() < 0.01);
        assert!(((cursor.Y - after.top) / image.zoom - (cursor.Y - before.top)).abs() < 0.01);
    }

    #[test]
    fn zoom_keeps_the_pointer_on_the_same_pixel_and_limits_panning()
    {
        let frame = Frame::new(832.0, 678.0, (1600, 1200), 96.0);
        let mut image = Preview::new(0);
        let before = frame.bounds(&image);
        let cursor = point(300.0, 200.0);
        image.zoom_at(&frame, cursor, 4.0);
        let after = frame.bounds(&image);
        assert!(((cursor.X - after.left) / image.zoom - (cursor.X - before.left)).abs() < 0.01);
        assert!(((cursor.Y - after.top) / image.zoom - (cursor.Y - before.top)).abs() < 0.01);
        image.pan = point(-99999.0, 99999.0);
        let r = frame.bounds(&image);
        assert_eq!(r.right, frame.width);
        assert_eq!(r.top, 0.0);
        image.zoom_at(&frame, cursor, -100.0);
        assert_eq!(image.zoom, 1.0);
        assert_eq!(image.pan, point(0.0, 0.0));
    }
}
