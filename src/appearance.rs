//! 原生主题菜单和模态设置窗口。修改即时显示，取消时恢复进入前的样式。
use super::*;
use crate::style::{Style, PRESETS};
use windows::Win32::UI::Controls::{Dialogs::*, DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED};

const NAMES: [&str; 5] = ["白瓷   Porcelain", "纸张   Paper", "石墨   Graphite", "墨夜   Midnight", "跟随系统"];

pub fn apply(hwnd: HWND, style: Style)
{
    let Some(app) = app_mut(hwnd) else { return };
    if app.painter.apply_style(style).is_err() { return; }
    preferences::title_theme(hwnd, app.painter.is_dark());
    invalidate(hwnd);
}

pub unsafe fn menu(parent: HMENU, style: &Style) -> bool
{
    let Ok(sub) = CreatePopupMenu() else { return false };
    for i in [4, 0, 1, 2, 3]
    {
        let checked = i == if style.follow { 4 } else { style.theme };
        let flags = if checked { MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(sub, flags, 800 + i, PCWSTR(wide_null(NAMES[i]).as_ptr()));
    }
    let _ = AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(sub, MF_STRING, VK_F8.0 as usize, w!("切换明暗\tF8"));
    let _ = AppendMenuW(sub, MF_STRING, VK_F9.0 as usize, w!("自定义配色…"));
    if AppendMenuW(parent, MF_POPUP, sub.0 as usize, w!("阅读主题")).is_ok() { return true; }
    let _ = DestroyMenu(sub);
    false
}

pub fn show(hwnd: HWND)
{
    let Some(original) = app_mut(hwnd).map(|a| a.painter.style.clone()) else { return };
    unsafe {
        let Ok(instance) = GetModuleHandleW(None) else { return };
        let result = DialogBoxParamW(Some(instance.into()), PCWSTR(std::ptr::without_provenance(101)),
            Some(hwnd), Some(dialog), LPARAM(hwnd.0 as isize));
        if result != 1
        {
            apply(hwnd, original);
            if result == -1 { alert(hwnd, "无法打开阅读设置。"); }
        }
        else if let Some(app) = app_mut(hwnd) { preferences::save(app); }
    }
}

unsafe fn msg(h: HWND, id: i32, message: u32, value: usize, ptr: isize) -> isize
{
    SendDlgItemMessageW(h, id, message, WPARAM(value), LPARAM(ptr)).0
}

unsafe fn label(h: HWND, id: i32, text: &str)
{
    let _ = SetDlgItemTextW(h, id, PCWSTR(wide_null(text).as_ptr()));
}

unsafe fn add(h: HWND, id: i32, value: &str)
{
    msg(h, id, CB_ADDSTRING, 0, wide_null(value).as_ptr() as isize);
}

unsafe extern "system" fn family(font: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, param: LPARAM) -> i32
{
    let name = &(*font).lfFaceName;
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    if end > 0 && end < 32 && name[0] != b'@' as u16
    {
        let families = &mut *(param.0 as *mut Vec<String>);
        families.push(String::from_utf16_lossy(&name[..end]));
    }
    1
}

unsafe fn initialize(h: HWND)
{
    let _ = SetWindowTextW(h, w!("阅读外观   ·   Yaswor"));
    for (i, text) in ["阅读主题", "背景", "正文", "强调色", "", "中文字体", "西文字体",
        "代码字体", "字号 (DIP)", "行距", "栏宽 (DIP)"].iter().enumerate()
    {
        label(h, 30 + i as i32, text);
    }
    for (id, value) in [(1,"确定"), (2,"取消"), (14,"还原此配色"), (21,"全部恢复默认")]
    {
        label(h, id, value);
    }
    for name in NAMES { add(h, 10, name); }
    let mut families: Vec<String> = Vec::new();
    let dc = GetDC(Some(h));
    let face = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
    EnumFontFamiliesExW(dc, &face, Some(family), LPARAM(std::ptr::from_mut(&mut families) as isize), 0);
    ReleaseDC(Some(h), dc);
    families.sort_unstable();
    families.dedup();
    for name in families { for id in 15..=17 { add(h, id, &name); } }
    for n in 14..=24 { add(h, 18, &n.to_string()); }
    for n in 13..=22 { add(h, 19, &format!("{}.{}", n / 10, n % 10)); }
    for n in (480..=1200).step_by(20) { add(h, 20, &n.to_string()); }
}

unsafe fn sync(h: HWND, s: &Style)
{
    for (id, index) in [(10, if s.follow { 4 } else { s.theme }), (18, s.size as usize - 14),
        (19, s.line as usize - 13), (20, (s.width as usize - 480) / 20)]
    {
        msg(h, id, CB_SETCURSEL, index, 0);
    }
    for (i, name) in s.fonts.iter().enumerate()
    {
        let id = 15 + i as i32;
        let name = wide_null(name);
        let ptr = name.as_ptr() as isize;
        let mut index = msg(h, id, CB_FINDSTRINGEXACT, usize::MAX, ptr);
        if index < 0 { index = msg(h, id, CB_ADDSTRING, 0, ptr); }
        msg(h, id, CB_SETCURSEL, index as usize, 0);
    }
    for (i, color) in s.palette().iter().enumerate()
    {
        label(h, 11 + i as i32, &format!("#{color:06X}"));
    }
    let [bg, text, accent] = s.palette();
    let similar = |c: u32| {
        let brightness = |v: u32| (v >> 16) * 299 + ((v >> 8) & 255) * 587 + (v & 255) * 114;
        brightness(bg).abs_diff(brightness(c)) < 60000
    };
    label(h, 34, if similar(text) || similar(accent) { "颜色接近背景，请检查可读性" }
        else if s.follow { NAMES[s.theme] } else { "仅修改当前主题的配色" });
    invalidate(h);
}

fn swap_rb(c: u32) -> u32 { c.swap_bytes() >> 8 }

unsafe fn pick(h: HWND, color: u32) -> Option<u32>
{
    let mut colors = [COLORREF(0xffffff); 16];
    for (slot, &c) in colors.iter_mut().zip(PRESETS.iter().flatten()) { *slot = COLORREF(swap_rb(c)); }
    let mut picker = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32, hwndOwner: h,
        rgbResult: COLORREF(swap_rb(color)), lpCustColors: colors.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT, ..Default::default()
    };
    ChooseColorW(&mut picker).as_bool().then(|| swap_rb(picker.rgbResult.0))
}

unsafe fn draw_color(item: &DRAWITEMSTRUCT, value: u32)
{
    let dc = item.hDC;
    let mut rect = item.rcItem;
    let stock = HBRUSH(GetStockObject(DC_BRUSH).0);
    let saved = SaveDC(dc);
    let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
    let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
    SetDCBrushColor(dc, COLORREF(GetSysColor(if focused { COLOR_HIGHLIGHT } else { COLOR_BTNSHADOW })));
    FillRect(dc, &rect, stock);
    let inset = if focused { 2 } else { 1 };
    let _ = InflateRect(&mut rect, -inset, -inset);
    SetDCBrushColor(dc, COLORREF(GetSysColor(if pressed { COLOR_BTNFACE } else { COLOR_WINDOW })));
    FillRect(dc, &rect, stock);
    let pad = (rect.bottom - rect.top) / 5;
    let _ = InflateRect(&mut rect, -pad, -pad);
    let mut chip = rect;
    chip.right = chip.left + chip.bottom - chip.top;
    SetDCBrushColor(dc, COLORREF(swap_rb(value)));
    FillRect(dc, &chip, stock);
    FrameRect(dc, &chip, GetSysColorBrush(COLOR_BTNSHADOW));
    rect.left = chip.right + pad;
    let mut text: Vec<u16> = format!("#{value:06X}").encode_utf16().collect();
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
    let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    if font.0 != 0 { SelectObject(dc, HGDIOBJ(font.0 as _)); }
    DrawTextW(dc, &mut text, &mut rect, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    let _ = RestoreDC(dc, saved);
}

unsafe extern "system" fn dialog(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> isize
{
    if message == WM_INITDIALOG
    {
        SetWindowLongPtrW(h, GWLP_USERDATA, l.0);
        initialize(h);
    }
    else if message == WM_DRAWITEM && (11..=13).contains(&w.0)
    {
        let hwnd = HWND(GetWindowLongPtrW(h, GWLP_USERDATA) as _);
        if let Some(value) = app_mut(hwnd).map(|a| a.painter.style.palette()[w.0 - 11])
        {
            draw_color(&*(l.0 as *const DRAWITEMSTRUCT), value);
        }
        return 1;
    }
    else if message != WM_COMMAND { return 0; }
    let hwnd = HWND(GetWindowLongPtrW(h, GWLP_USERDATA) as _);
    let Some(mut s) = app_mut(hwnd).map(|a| a.painter.style.clone()) else { return 0 };
    if message == WM_INITDIALOG { sync(h, &s); return 1; }
    let id = (w.0 & 0xffff) as i32;
    match id
    {
        1 | 2 => { let _ = EndDialog(h, id as isize); return 1; }
        11..=13 =>
        {
            let slot = &mut s.colors[s.theme][(id - 11) as usize];
            let Some(c) = pick(h, *slot) else { return 1 };
            *slot = c;
        }
        14 => s.colors[s.theme] = PRESETS[s.theme],
        21 => { s = Style::default(); s.choose(4); }
        10 | 15..=20 if (w.0 >> 16) as u32 == CBN_SELCHANGE =>
        {
            let n = msg(h, id, CB_GETCURSEL, 0, 0);
            if n < 0 { return 1; }
            match id
            {
                10 => s.choose(n as usize),
                15..=17 =>
                {
                    let mut buf = [0u16; 32];
                    let len = msg(h, id, CB_GETLBTEXTLEN, n as usize, 0);
                    if !(1..32).contains(&len) { return 1; }
                    msg(h, id, CB_GETLBTEXT, n as usize, buf.as_mut_ptr() as isize);
                    s.fonts[(id - 15) as usize] = String::from_utf16_lossy(&buf[..len as usize]);
                }
                18 => s.size = n as u8 + 14,
                19 => s.line = n as u8 + 13,
                _ => s.width = n as u16 * 20 + 480,
            }
        }
        _ => return 0,
    }
    apply(hwnd, s.clone());
    sync(h, &s);
    1
}
