//! 原生主题菜单和模态设置窗口。修改即时显示，取消时恢复进入前的样式。
use super::*;
use crate::style::{mix, Style, PRESETS};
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

// 保留原菜单的命令、快捷键、子菜单和文字，只接管深色菜单的绘制。
pub unsafe fn theme_menu(menu: HMENU, style: &Style) -> Option<HBRUSH>
{
    if !style.dark() { return None; }
    let brush = CreateSolidBrush(rgb(surface(style)[0]));
    if brush.is_invalid() { return None; }
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS,
        hbrBack: brush, ..Default::default()
    };
    if SetMenuInfo(menu, &info).is_ok() { prepare_items(menu); }
    Some(brush)
}

unsafe fn prepare_items(menu: HMENU)
{
    for i in 0..GetMenuItemCount(Some(menu))
    {
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE | MIIM_SUBMENU,
            ..Default::default()
        };
        if GetMenuItemInfoW(menu, i as u32, true, &mut info).is_err() { continue; }
        if !info.hSubMenu.is_invalid() { prepare_items(info.hSubMenu); }
        // 记录菜单内的位置，以便绘制没有命令 ID 的子菜单标题。
        info.dwItemData = i as usize;
        if info.fType.contains(MFT_SEPARATOR) { info.dwItemData |= 0x100; }
        info.fMask = MIIM_FTYPE | MIIM_DATA;
        info.fType |= MFT_OWNERDRAW;
        let _ = SetMenuItemInfoW(menu, i as u32, true, &info);
    }
}

pub unsafe fn menu_message(hwnd: HWND, message: u32, l: LPARAM) -> bool
{
    use windows::Win32::UI::Controls::{MEASUREITEMSTRUCT, ODT_MENU, ODS_CHECKED, ODS_DISABLED, ODS_GRAYED};
    let dpi = GetDpiForWindow(hwnd);
    let px = |n: u32| ((n * dpi + 48) / 96) as i32;
    if message == WM_MEASUREITEM
    {
        let item = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
        if item.CtlType != ODT_MENU { return false; }
        item.itemHeight = px(if item.itemData & 0x100 != 0 { 9 } else { 29 }) as u32;
        item.itemWidth = px(if (RECENT_ID..RECENT_ID + 8).contains(&(item.itemID as usize)) { 420 } else { 208 }) as u32;
        return true;
    }
    let item = &*(l.0 as *const DRAWITEMSTRUCT);
    if item.CtlType != ODT_MENU { return false; }
    let Some([bg, ink, accent]) = app_mut(hwnd).map(|a| surface(&a.painter.style)) else { return false };
    let dc = item.hDC;
    let saved = SaveDC(dc);
    let mut r = item.rcItem;
    let selected = item.itemState.0 & ODS_SELECTED.0 != 0;
    let disabled = item.itemState.0 & (ODS_DISABLED.0 | ODS_GRAYED.0) != 0;
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    SetDCBrushColor(dc, rgb(if selected && !disabled { mix(bg, accent, 23) } else { bg }));
    FillRect(dc, &r, brush);
    r.left += px(9);
    r.right -= px(18);
    if item.itemData & 0x100 != 0
    {
        r.top = (r.top + r.bottom) / 2;
        r.bottom = r.top + 1;
        SetDCBrushColor(dc, rgb(mix(bg, ink, 23)));
        FillRect(dc, &r, brush);
    }
    else
    {
        let mut buf = [0u16; 512];
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_STRING | MIIM_SUBMENU,
            dwTypeData: PWSTR(buf.as_mut_ptr()), cch: buf.len() as u32, ..Default::default()
        };
        let _ = GetMenuItemInfoW(HMENU(item.hwndItem.0), item.itemData as u32, true, &mut info);
        // Windows 最后绘制黑色子菜单箭头，给它留出浅色底。
        if !info.hSubMenu.is_invalid()
        {
            let x = item.rcItem.right - px(9);
            let y = (r.top + r.bottom) / 2;
            let radius = px(7);
            SelectObject(dc, brush.into());
            SelectObject(dc, GetStockObject(NULL_PEN));
            SetDCBrushColor(dc, rgb(mix(bg, ink, 68)));
            let _ = Ellipse(dc, x - radius, y - radius, x + radius, y + radius);
        }
        let flags = DT_SINGLELINE | DT_VCENTER;
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, rgb(accent));
        if item.itemState.0 & ODS_CHECKED.0 != 0 { DrawTextW(dc, &mut [0x2713], &mut r, flags); }
        r.left += px(19);
        let mut parts = buf[..info.cch.min(512) as usize].split_mut(|v| *v == 9);
        SetTextColor(dc, rgb(if disabled { mix(bg, ink, 48) } else { ink }));
        if let Some(label) = parts.next() { DrawTextW(dc, label, &mut r, flags | DT_PATH_ELLIPSIS); }
        if let Some(key) = parts.next()
        {
            SetTextColor(dc, rgb(mix(bg, ink, if disabled { 48 } else { 78 })));
            DrawTextW(dc, key, &mut r, flags | DT_RIGHT);
        }
    }
    let _ = RestoreDC(dc, saved);
    true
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
    preferences::title_theme(h, s.dark());
    for id in [10, 15, 16, 17, 18, 19, 20]
    {
        if let Ok(child) = GetDlgItem(Some(h), id)
        {
            let _ = SetWindowSubclass(child, Some(combo_frame), 1, surface_index(s));
        }
    }
    let _ = RedrawWindow(Some(h), None, None, RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN);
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

// 控件使用同明暗的预设色，保证即使用户把正文设成背景色也能恢复设置。
fn surface(s: &Style) -> [u32; 3]
{
    PRESETS[surface_index(s)]
}

fn rgb(c: u32) -> COLORREF { COLORREF(swap_rb(c)) }

unsafe fn draw_button(item: &DRAWITEMSTRUCT, [bg, ink, accent]: [u32; 3], value: Option<u32>)
{
    let dc = item.hDC;
    let mut rect = item.rcItem;
    let stock = HBRUSH(GetStockObject(DC_BRUSH).0);
    let saved = SaveDC(dc);
    let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
    let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
    SetDCBrushColor(dc, rgb(if focused || item.CtlID == 1 { accent } else { mix(bg, ink, 30) }));
    FillRect(dc, &rect, stock);
    let inset = if focused { 2 } else { 1 };
    let _ = InflateRect(&mut rect, -inset, -inset);
    SetDCBrushColor(dc, rgb(mix(bg, accent, if pressed { 25 } else if item.CtlID == 1 { 15 } else { 5 })));
    FillRect(dc, &rect, stock);
    if let Some(value) = value
    {
        let pad = (rect.bottom - rect.top) / 5;
        let _ = InflateRect(&mut rect, -pad, -pad);
        let mut chip = rect;
        chip.right = chip.left + chip.bottom - chip.top;
        SetDCBrushColor(dc, rgb(value));
        FillRect(dc, &chip, stock);
        SetDCBrushColor(dc, rgb(mix(bg, ink, 35)));
        FrameRect(dc, &chip, stock);
        rect.left = chip.right + pad;
    }
    let mut text = [0u16; 32];
    let len = GetWindowTextW(item.hwndItem, &mut text) as usize;
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, rgb(ink));
    let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    if font.0 != 0 { SelectObject(dc, HGDIOBJ(font.0 as _)); }
    DrawTextW(dc, &mut text[..len], &mut rect, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    let _ = RestoreDC(dc, saved);
}

fn surface_index(s: &Style) -> usize { usize::from(s.dark()) * 2 + s.theme % 2 }

// 原生下拉框在自绘内容外仍会画白色箭头和边框。
unsafe extern "system" fn combo_frame(h: HWND, msg: u32, w: WPARAM, l: LPARAM, id: usize, theme: usize) -> LRESULT
{
    use windows::Win32::UI::Controls::{GetComboBoxInfo, COMBOBOXINFO};
    if msg == WM_NCDESTROY { let _ = RemoveWindowSubclass(h, Some(combo_frame), id); }
    let result = DefSubclassProc(h, msg, w, l);
    if theme < 2 || !matches!(msg, WM_PAINT | WM_PRINT | WM_PRINTCLIENT) { return result; }
    let mut info = COMBOBOXINFO { cbSize: size_of::<COMBOBOXINFO>() as u32, ..Default::default() };
    let mut bounds = RECT::default();
    if GetComboBoxInfo(h, &mut info).is_err() || GetClientRect(h, &mut bounds).is_err() { return result; }
    let dc = if msg == WM_PAINT { GetDC(Some(h)) } else { HDC(w.0 as _) };
    let saved = SaveDC(dc);
    let [bg, ink, accent] = PRESETS[theme];
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    let r = info.rcButton;
    SetDCBrushColor(dc, rgb(mix(bg, accent, 14)));
    FillRect(dc, &r, brush);
    SetDCBrushColor(dc, rgb(if GetFocus() == h { accent } else { mix(bg, ink, 35) }));
    FrameRect(dc, &bounds, brush);
    let _ = InflateRect(&mut bounds, -1, -1);
    SetDCBrushColor(dc, rgb(bg));
    FrameRect(dc, &bounds, brush);
    let x = (r.left + r.right) / 2;
    let y = (r.top + r.bottom) / 2;
    let d = ((r.right - r.left) / 4).max(2);
    SelectObject(dc, brush.into());
    SelectObject(dc, GetStockObject(NULL_PEN));
    SetDCBrushColor(dc, rgb(ink));
    let _ = Polygon(dc, &[
        POINT { x: x - d, y: y - d / 2 }, POINT { x: x + d, y: y - d / 2 },
        POINT { x, y: y + d / 2 + 1 },
    ]);
    let _ = RestoreDC(dc, saved);
    if msg == WM_PAINT { ReleaseDC(Some(h), dc); }
    result
}

unsafe fn draw_choice(item: &DRAWITEMSTRUCT, [bg, ink, accent]: [u32; 3])
{
    let dc = item.hDC;
    let saved = SaveDC(dc);
    let mut r = item.rcItem;
    let selected = item.itemState.0 & ODS_SELECTED.0 != 0;
    SetDCBrushColor(dc, rgb(mix(bg, accent, if selected { 24 } else { 5 })));
    FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
    let mut buf = [0u16; 64];
    let id = Some(WPARAM(item.itemID as usize));
    let len = SendMessageW(item.hwndItem, CB_GETLBTEXTLEN, id, None).0;
    if (1..buf.len() as isize).contains(&len)
    {
        SendMessageW(item.hwndItem, CB_GETLBTEXT, id, Some(LPARAM(buf.as_mut_ptr() as isize)));
        SetTextColor(dc, rgb(ink));
        SetBkMode(dc, TRANSPARENT);
        r.left += 4;
        DrawTextW(dc, &mut buf[..len as usize], &mut r, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    }
    let _ = RestoreDC(dc, saved);
}

unsafe extern "system" fn dialog(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> isize
{
    if message == WM_MEASUREITEM && matches!(w.0, 10 | 15..=20)
    {
        let item = &mut *(l.0 as *mut windows::Win32::UI::Controls::MEASUREITEMSTRUCT);
        item.itemHeight = (19 * GetDpiForWindow(h) + 48) / 96;
        return 1;
    }
    if message == WM_INITDIALOG
    {
        SetWindowLongPtrW(h, GWLP_USERDATA, l.0);
        initialize(h);
    }
    else if matches!(message, WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_DRAWITEM)
    {
        let hwnd = HWND(GetWindowLongPtrW(h, GWLP_USERDATA) as _);
        let Some((colors, palette)) = app_mut(hwnd).map(|a| (surface(&a.painter.style), a.painter.style.palette()))
            else { return 0 };
        if message == WM_DRAWITEM
        {
            if matches!(w.0, 10 | 15..=20)
            {
                draw_choice(&*(l.0 as *const DRAWITEMSTRUCT), colors);
                return 1;
            }
            if !matches!(w.0, 1 | 2 | 11..=14 | 21) { return 0; }
            let swatch = (11..=13).contains(&w.0).then(|| palette[w.0 - 11]);
            draw_button(&*(l.0 as *const DRAWITEMSTRUCT), colors, swatch);
            return 1;
        }
        let dc = HDC(w.0 as _);
        let [bg, ink, _] = colors;
        SetTextColor(dc, rgb(ink));
        SetBkColor(dc, rgb(bg));
        SetDCBrushColor(dc, rgb(bg));
        return GetStockObject(DC_BRUSH).0 as isize;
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
