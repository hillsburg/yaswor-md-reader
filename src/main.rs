//! Windows 桌面 Markdown 阅读器。
//!
//! 窗口和字形都走系统接口，不嵌浏览器，冷启动只剩进程本身和第一帧文字。

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod document;
mod highlight;
mod history;
mod image_decode;
mod paint;
mod positions;
mod preferences;
mod style;
mod appearance;
mod util;
mod watch;

use std::path::{Path, PathBuf};

use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::Foundation::*,
    Win32::Graphics::Gdi::*,
    Win32::System::Com::CoTaskMemFree,
    Win32::System::Ole::CF_UNICODETEXT,
    Win32::System::DataExchange::*,
    Win32::System::LibraryLoader::GetModuleHandleW,
    Win32::System::Memory::*,
    Win32::System::SystemServices::MK_CONTROL,
    Win32::UI::Shell::Common::COMDLG_FILTERSPEC,
    Win32::UI::HiDpi::*,
    Win32::UI::Input::Ime::*,
    Win32::UI::Input::KeyboardAndMouse::*,
    Win32::UI::Shell::*,
    Win32::UI::WindowsAndMessaging::*,
};

use crate::paint::Painter;
use crate::util::{percent_decode, wide_null};

/// 后台解码完成，通知界面线程上传位图。
const WM_LOAD_IMAGE: u32 = WM_APP + 1;

const RELOAD_TIMER: usize = 1;
const COPY_TIMER: usize = 2;
const IDLE_TIMER: usize = 3;
const ZOOM_TIMER: usize = 4;

struct App
{
    hwnd: HWND,
    painter: Painter,
    path: Option<PathBuf>,
    watch: watch::Watch,
    recent: Vec<PathBuf>,
    history: history::History,
    fullscreen: Option<Fullscreen>,
    position_key: Option<u64>,
    hand: HCURSOR,
}

fn main()
{
    std::panic::set_hook(Box::new(|info|
    {
        alert(HWND::default(), &format!("程序出错：{info}"));
    }));

    if let Err(error) = run()
    {
        alert(HWND::default(), &format!("无法启动：{error}"));
    }
}

fn run() -> windows::core::Result<()>
{
    unsafe
    {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let class_name = w!("YasworMdReader");
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        let hand = LoadCursorW(None, IDC_HAND)?;
        // 资源编号与 assets/yaswor.rc 一致。分别加载标题栏和任务栏尺寸。
        let icon = |width, height| -> windows::core::Result<HICON> {
            let handle = LoadImageW(
                Some(instance.into()), PCWSTR(std::ptr::without_provenance(1)), IMAGE_ICON,
                GetSystemMetrics(width), GetSystemMetrics(height), LR_SHARED,
            )?;
            Ok(HICON(handle.0))
        };
        let klass = WNDCLASSEXW
        {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: cursor,
            hIcon: icon(SM_CXICON, SM_CYICON)?,
            hIconSm: icon(SM_CXSMICON, SM_CYSMICON)?,
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassExW(&klass) == 0
        {
            return Err(windows::core::Error::from_win32());
        }

        let prefs = preferences::Preferences::load();
        let mut painter = Painter::new()?;
        painter.restore_style(prefs.style.clone(), prefs.spacious, prefs.zoom);
        let app = Box::new(App
        {
            hwnd: HWND::default(),
            painter,
            path: None,
            watch: watch::Watch::default(),
            recent: Vec::new(),
            history: history::History::default(),
            fullscreen: None,
            position_key: None,
            hand,
        });
        // 所有权交给窗口。WM_NCCREATE 把指针存进 hwnd。
        let ptr = Box::into_raw(app);
        let hwnd = CreateWindowExW(
            WS_EX_ACCEPTFILES,
            class_name,
            w!("yaswor md reader"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1080,
            760,
            None,
            None,
            Some(instance.into()),
            Some(ptr as *const _),
        )?;

        if let Some(path) = std::env::args_os().nth(1)
        {
            if let Some(live) = app_mut(hwnd)
            {
                live.open_path(Path::new(&path));
            }
        }
        preferences::title_theme(hwnd, prefs.style.dark());
        prefs.show(hwnd);
        let mut message = MSG::default();
        loop
        {
            let code = GetMessageW(&mut message, None, 0, 0);
            if code.0 <= 0
            {
                break;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        Ok(())
    }
}

extern "system" fn wndproc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT
{
    unsafe
    {
        if matches!(message, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEWHEEL |
            WM_MOUSEHWHEEL | WM_KEYDOWN | WM_CAPTURECHANGED | 0x02A3)
        {
            show_controls(hwnd);
        }
        match message
        {
            WM_NCCREATE =>
            {
                let create = &*(lparam.0 as *const CREATESTRUCTW);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
                if let Some(app) = app_mut(hwnd)
                {
                    app.hwnd = hwnd;
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            // 自绘菜单由窗口处理“最近打开”的数字助记键。
            WM_MENUCHAR if (49..=56).contains(&(wparam.0 & 0xffff)) =>
            {
                let index = (wparam.0 & 0xffff) - 49;
                if GetMenuItemID(HMENU(lparam.0 as _), index as i32) == (RECENT_ID + index) as u32
                {
                    return LRESULT(((MNC_EXECUTE << 16) as usize | index) as isize);
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_DRAWITEM | WM_MEASUREITEM if wparam.0 == 0 && lparam.0 != 0 =>
            {
                if appearance::menu_message(hwnd, message, lparam) { LRESULT(1) }
                else { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
            WM_SETTINGCHANGE =>
            {
                if let Some(app) = app_mut(hwnd)
                {
                    if app.painter.style.follow
                    {
                        let mut style = app.painter.style.clone();
                        style.choose(4);
                        appearance::apply(hwnd, style);
                    }
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_DPICHANGED =>
            {
                // 使用新屏幕建议的物理像素边界。WM_SIZE 同步更新 Direct2D 的 DPI。
                if let Some(bounds) = (lparam.0 as *const RECT).as_ref().copied()
                {
                    let _ = SetWindowPos(hwnd, None, bounds.left, bounds.top,
                        bounds.right - bounds.left, bounds.bottom - bounds.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                LRESULT(0)
            }
            WM_SIZE =>
            {
                if wparam.0 as u32 != SIZE_MINIMIZED
                {
                    if let Some(app) = app_mut(hwnd)
                    {
                        let mut bounds = RECT::default();
                        let _ = GetClientRect(hwnd, &mut bounds);
                        let width = (bounds.right - bounds.left).max(1) as u32;
                        let height = (bounds.bottom - bounds.top).max(1) as u32;
                        app.painter.resize(hwnd, width, height);
                    }
                }
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT =>
            {
                let mut paint = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut paint);
                if let Some(app) = app_mut(hwnd)
                {
                    app.painter.paint(hwnd);
                }
                let _ = EndPaint(hwnd, &paint);
                LRESULT(0)
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL =>
            {
                if let Some(app) = app_mut(hwnd)
                {
                    let delta = ((wparam.0 >> 16) & 0xffff) as i16 as f32 / 120.0;
                    let ctrl = (wparam.0 & 0xffff) as u32 & MK_CONTROL.0 != 0;
                    let mut cursor = POINT { x: loword(lparam), y: hiword(lparam) };
                    let _ = ScreenToClient(hwnd, &mut cursor);
                    if message == WM_MOUSEHWHEEL
                    {
                        app.painter.pan_horizontal(cursor.x, cursor.y, delta);
                    }
                    else if app.painter.preview_open()
                    {
                        let mut enabled = 0i32;
                        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0,
                            Some(std::ptr::from_mut(&mut enabled).cast()), Default::default());
                        let smooth = enabled != 0 && (app.painter.zoom_pending()
                            || SetTimer(Some(hwnd), ZOOM_TIMER, 15, None) != 0);
                        app.painter.preview_wheel(delta, (cursor.x, cursor.y), smooth);
                    }
                    else if ctrl { app.painter.zoom(delta.signum()); }
                    else if !shift_down() || !app.painter.pan_horizontal(cursor.x, cursor.y, -delta)
                    {
                        app.painter.wheel(cursor.x, delta);
                    }
                    invalidate(hwnd);
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == IDLE_TIMER =>
            {
                let _ = KillTimer(Some(hwnd), IDLE_TIMER);
                if let Some(app) = app_mut(hwnd)
                {
                    if app.fullscreen.is_some() && app.painter.hide_controls() { invalidate(hwnd); }
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == ZOOM_TIMER =>
            {
                let pending = app_mut(hwnd).is_some_and(|app| {
                    if !app.painter.zoom_pending() { return false; }
                    app.painter.advance_zoom();
                    invalidate(hwnd);
                    app.painter.zoom_pending()
                });
                if !pending { let _ = KillTimer(Some(hwnd), ZOOM_TIMER); }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == RELOAD_TIMER =>
            {
                if let Some(app) = app_mut(hwnd) { app.refresh(); }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == COPY_TIMER =>
            {
                let _ = KillTimer(Some(hwnd), COPY_TIMER);
                if let Some(app) = app_mut(hwnd) { app.painter.mark_copied(None); }
                invalidate(hwnd);
                LRESULT(0)
            }
            WM_LBUTTONDOWN =>
            {
                let _ = SetFocus(Some(hwnd));
                if let Some(app) = app_mut(hwnd)
                {
                    let effect = app.painter.pointer_down(loword(lparam) as f32, hiword(lparam) as f32);
                    if let Some(pos) = effect.departure { app.record_jump(pos); }
                    if effect.capture
                    {
                        let _ = SetCapture(hwnd);
                    }
                    if effect.redraw
                    {
                        invalidate(hwnd);
                    }
                }
                LRESULT(0)
            }
            0x02A3 => // WM_MOUSELEAVE
            {
                if let Some(app) = app_mut(hwnd) { app.painter.pointer_leave(); }
                invalidate(hwnd);
                LRESULT(0)
            }
            WM_MOUSEMOVE =>
            {
                let mut track = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE, hwndTrack: hwnd, ..Default::default() };
                let _ = TrackMouseEvent(&mut track);
                if let Some(app) = app_mut(hwnd)
                {
                    if app.painter.pointer_move(loword(lparam) as f32, hiword(lparam) as f32)
                    {
                        invalidate(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP =>
            {
                let open = app_mut(hwnd).is_some_and(|app| {
                    app.painter.release_open(loword(lparam) as f32, hiword(lparam) as f32)
                });
                let copy = app_mut(hwnd).and_then(|app| {
                    app.painter.release_code(loword(lparam) as f32, hiword(lparam) as f32)
                });
                if let Some(effect) = app_mut(hwnd).map(|app| app.painter.pointer_up())
                {
                    // ReleaseCapture 会同步发送 WM_CAPTURECHANGED，不能跨调用持有 App 借用。
                    let _ = ReleaseCapture();
                    if effect.redraw
                    {
                        invalidate(hwnd);
                    }
                    if open { on_key(hwnd, b'O' as u16, true); }
                    if let Some((index, text)) = copy
                    {
                        if copy_text(hwnd, &text).is_err()
                        {
                            alert(hwnd, "无法复制，请稍后重试。");
                        }
                        else
                        {
                            if let Some(app) = app_mut(hwnd) { app.painter.mark_copied(Some(index)); }
                            SetTimer(Some(hwnd), COPY_TIMER, 1300, None);
                            invalidate(hwnd);
                        }
                    }
                    if let Some(link) = effect.link
                    {
                        if let Some(app) = app_mut(hwnd) { app.open_href(&link); }
                    }
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED =>
            {
                if let Some(app) = app_mut(hwnd) { app.painter.cancel_drag(); }
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK =>
            {
                if let Some(app) = app_mut(hwnd)
                {
                    if app.painter.preview_open()
                    {
                        app.painter.preview_double_click(loword(lparam), hiword(lparam));
                    }
                    else { app.painter.select_word_at(loword(lparam) as f32, hiword(lparam) as f32); }
                    invalidate(hwnd);
                }
                LRESULT(0)
            }
            WM_SETCURSOR =>
            {
                let in_client = (lparam.0 & 0xffff) as u16 == HTCLIENT as u16;
                if in_client
                {
                    if let Some(app) = app_mut(hwnd)
                    {
                        if app.painter.hovering_link()
                        {
                            SetCursor(Some(app.hand));
                            return LRESULT(1);
                        }
                    }
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_CONTEXTMENU =>
            {
                let mut pt = POINT { x: loword(lparam), y: hiword(lparam) };
                if lparam.0 == -1
                {
                    pt = POINT { x: 32, y: 32 };
                    let _ = ClientToScreen(hwnd, &mut pt);
                }
                else
                {
                    let mut local = pt;
                    let mut bounds = RECT::default();
                    let _ = ScreenToClient(hwnd, &mut local);
                    let _ = GetClientRect(hwnd, &mut bounds);
                    if local.x < 0 || local.y < 0 || local.x >= bounds.right || local.y >= bounds.bottom
                    {
                        return DefWindowProcW(hwnd, message, wparam, lparam);
                    }
                }
                show_menu(hwnd, pt, lparam.0 != -1);
                LRESULT(0)
            }
            WM_SYSKEYDOWN if lparam.0 & (1 << 29) != 0
                && [VK_LEFT.0, VK_RIGHT.0].contains(&(wparam.0 as u16)) =>
            {
                if lparam.0 & (1 << 30) == 0
                {
                    on_key(hwnd, if wparam.0 == VK_LEFT.0 as usize { VK_BROWSER_BACK.0 }
                        else { VK_BROWSER_FORWARD.0 }, false);
                }
                LRESULT(0)
            }
            WM_XBUTTONDOWN | WM_XBUTTONDBLCLK => LRESULT(1),
            WM_XBUTTONUP =>
            {
                match wparam.0 >> 16
                {
                    1 => on_key(hwnd, VK_BROWSER_BACK.0, false),
                    2 => on_key(hwnd, VK_BROWSER_FORWARD.0, false),
                    _ => {}
                }
                LRESULT(1)
            }
            WM_KEYDOWN =>
            {
                // 切换阅读模式时忽略长按重复消息。
                if ![VK_F6.0, VK_F7.0, VK_F8.0, VK_F9.0, VK_F11.0, VK_BROWSER_BACK.0, VK_BROWSER_FORWARD.0].contains(&(wparam.0 as u16)) || lparam.0 & (1 << 30) == 0
                {
                    on_key(hwnd, wparam.0 as u16, control_down());
                }
                LRESULT(0)
            }
            WM_CHAR =>
            {
                if control_down()
                {
                    return LRESULT(0);
                }
                if let Some(ch) = char::from_u32(wparam.0 as u32)
                {
                    if !ch.is_control()
                    {
                        if let Some(app) = app_mut(hwnd)
                        {
                            if !app.painter.preview_open() && app.painter.find_is_open()
                            {
                                app.painter.find_push(ch);
                                invalidate(hwnd);
                            }
                        }
                    }
                }
                LRESULT(0)
            }
            WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION =>
            {
                place_ime(hwnd);
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_DROPFILES =>
            {
                let drop = HDROP(wparam.0 as _);
                if let Some(path) = dropped_path(drop)
                {
                    if let Some(app) = app_mut(hwnd)
                    {
                        app.open_path(&path);
                    }
                }
                DragFinish(drop);
                LRESULT(0)
            }
            WM_LOAD_IMAGE =>
            {
                if let Some(app) = app_mut(hwnd)
                {
                    app.painter.finish_image();
                    invalidate(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY =>
            {
                let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
                if !raw.is_null()
                {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let app = Box::from_raw(raw);
                    app.save_position();
                    preferences::save(&app);
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

struct Fullscreen
{
    placement: WINDOWPLACEMENT,
    style: isize,
    outline: bool,
}

fn show_controls(hwnd: HWND)
{
    let Some(app) = app_mut(hwnd) else { return };
    if app.fullscreen.is_none() { return; }
    if std::mem::take(&mut app.painter.controls_hidden) { invalidate(hwnd); }
    unsafe { SetTimer(Some(hwnd), IDLE_TIMER, 1800, None); }
}

fn toggle_fullscreen(hwnd: HWND)
{
    let Some(app) = app_mut(hwnd) else { return };
    // 改变窗口边框和尺寸会同步触发 WM_SIZE，不跨调用持有 App 借用。
    unsafe
    {
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        if let Some(saved) = app.fullscreen.take()
        {
            let _ = KillTimer(Some(hwnd), IDLE_TIMER);
            app.painter.controls_hidden = false;
            if saved.outline != app.painter.outline_open() { app.painter.toggle_outline(); }
            SetWindowLongPtrW(hwnd, GWL_STYLE, saved.style);
            let _ = SetWindowPlacement(hwnd, &saved.placement);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE);
        }
        else
        {
            let mut placement = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default()
            };
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default()
            };
            if GetWindowPlacement(hwnd, &mut placement).is_err() ||
                !GetMonitorInfoW(monitor, &mut info).as_bool() { return; }
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let outline = app.painter.outline_open();
            if outline { app.painter.toggle_outline(); }
            app.fullscreen = Some(Fullscreen { placement, style, outline });
            show_controls(hwnd);
            let r = info.rcMonitor;
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as isize));
            if SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags).is_err()
            {
                toggle_fullscreen(hwnd);
            }
        }
    }
    invalidate(hwnd);
}

const RECENT_ID: usize = 1000;

fn remember(recent: &mut Vec<PathBuf>, path: &Path)
{
    recent.retain(|item| item != path);
    recent.insert(0, path.to_owned());
    recent.truncate(8);
}

fn append_recent(menu: HMENU, recent: &[PathBuf])
{
    unsafe
    {
        let Ok(sub) = CreatePopupMenu() else { return };
        for (i, path) in recent.iter().enumerate()
        {
            let label = path.display().to_string().replace('&', "&&");
            let label = wide_null(&format!("&{}  {label}", i + 1));
            let _ = AppendMenuW(sub, MF_STRING, RECENT_ID + i, PCWSTR(label.as_ptr()));
        }
        if AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("最近打开")).is_err()
        {
            let _ = DestroyMenu(sub);
        }
    }
}

fn show_menu(hwnd: HWND, pt: POINT, mouse: bool)
{
    let Some(app) = app_mut(hwnd) else { return };
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    const COPY_LINK: usize = 900;
    let mut local = pt;
    let link = if mouse && unsafe { ScreenToClient(hwnd, &mut local) }.as_bool()
    {
        app.painter.link_at(local.x, local.y).map(str::to_owned)
    }
    else { None };
    let loaded = app.path.is_some();
    let items: &[(u16, &str, bool, bool)] = if app.painter.preview_open()
    {
        &[
            (VK_RETURN.0, "打开原图\tEnter", true, false),
            (VK_OEM_PLUS.0, "放大图片\t+", true, false),
            (VK_OEM_MINUS.0, "缩小图片\t-", true, false),
            (b'0' as u16, "适应窗口\t0", true, false),
            (VK_ESCAPE.0, "返回正文\tEsc", true, false),
        ]
    }
    else { &[
        (VK_BROWSER_BACK.0, "后退\tAlt+←", app.history.can_go(false), false),
        (VK_BROWSER_FORWARD.0, "前进\tAlt+→", app.history.can_go(true), false),
        (0, "", true, false),
        (b'O' as u16, "打开文件…\tCtrl+O", true, false),
        (b'R' as u16, "重新加载\tCtrl+R", loaded, false),
        (0, "", true, false),
        (b'C' as u16, "复制\tCtrl+C", app.painter.has_selection(), false),
        (b'A' as u16, "全选\tCtrl+A", loaded, false),
        (b'F' as u16, "查找\tCtrl+F", loaded, false),
        (0, "", true, false),
        (VK_F6.0, "文档目录\tF6", loaded || app.painter.outline_open(), app.painter.outline_open()),
        (VK_F7.0, "舒展排版\tF7", true, app.painter.spacious()),
        (VK_F11.0, "全屏阅读\tF11", true, app.fullscreen.is_some()),
        (VK_F8.0, "阅读主题", true, false),
        (VK_F9.0, "字体与配色…\tF9", true, false),
        (0, "", true, false),
        (VK_OEM_PLUS.0, "放大\tCtrl++", true, false),
        (VK_OEM_MINUS.0, "缩小\tCtrl+-", true, false),
        (b'0' as u16, "恢复原始大小\tCtrl+0", true, false),
    ] };
    let recent = app.recent.clone();
    // 菜单会运行嵌套消息循环，先结束对 App 的借用。
    let command = unsafe {
        for &(id, label, enabled, checked) in items
        {
            if id == VK_F8.0 && appearance::menu(menu, &app.painter.style) { continue; }
            if id == b'R' as u16 && !recent.is_empty() { append_recent(menu, &recent); }
            if id == b'C' as u16 && link.is_some()
            {
                let _ = AppendMenuW(menu, MF_STRING, COPY_LINK, w!("复制链接地址"));
            }
            let mut flags = if id == 0 { MF_SEPARATOR } else { MF_STRING };
            if !enabled { flags |= MF_GRAYED; }
            if checked { flags |= MF_CHECKED; }
            let text = wide_null(label);
            let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(text.as_ptr()));
        }
        let brush = appearance::theme_menu(menu, &app.painter.style);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pt.x, pt.y, None, hwnd, None).0;
        let _ = DestroyMenu(menu);
        if let Some(bg) = brush { let _ = DeleteObject(bg.into()); }
        id
    };
    if (800..=804).contains(&command)
    {
        if let Some(app) = app_mut(hwnd)
        {
            let mut style = app.painter.style.clone();
            style.choose((command - 800) as usize);
            appearance::apply(hwnd, style);
        }
    }
    else if command as usize == COPY_LINK
    {
        if let Some(link) = link
        {
            if copy_text(hwnd, &link).is_err() { alert(hwnd, "无法复制，请稍后重试。"); }
        }
    }
    else if command as usize >= RECENT_ID
    {
        if let Some(path) = recent.get(command as usize - RECENT_ID)
        {
            if let Some(app) = app_mut(hwnd) { app.open_path(path); }
        }
    }
    else if command > 0 { on_key(hwnd, command as u16, true); }
}

fn on_key(hwnd: HWND, key: u16, ctrl: bool)
{
    let Some(app) = app_mut(hwnd) else
    {
        return;
    };

    if app.painter.preview_open() && key != VK_F8.0 && !(ctrl && key == b'O' as u16)
    {
        match key
        {
            k if k == VK_ESCAPE.0 =>
            {
                app.painter.close_preview();
                unsafe { let _ = ReleaseCapture(); }
            }
            k if k == VK_RETURN.0 =>
            {
                if let Some(path) = app.painter.preview_path().map(|p| p.to_string_lossy().into_owned())
                {
                    shell_open(hwnd, &path);
                }
            }
            k if k == VK_ADD.0 || k == VK_OEM_PLUS.0 => app.painter.preview_zoom(1.0),
            k if k == VK_SUBTRACT.0 || k == VK_OEM_MINUS.0 => app.painter.preview_zoom(-1.0),
            k if k == b'0' as u16 || k == VK_NUMPAD0.0 => app.painter.preview_zoom(0.0),
            _ => return,
        }
        invalidate(hwnd);
        return;
    }

    if app.painter.find_is_open()
    {
        match key
        {
            value if value == VK_ESCAPE.0 =>
            {
                app.painter.find_close();
                invalidate(hwnd);
                return;
            }
            value if value == VK_RETURN.0 =>
            {
                if shift_down() { app.painter.find_previous(); }
                else { app.painter.find_next(); }
                invalidate(hwnd);
                return;
            }
            value if value == VK_BACK.0 =>
            {
                app.painter.find_backspace();
                invalidate(hwnd);
                return;
            }
            value if value == VK_SPACE.0 =>
            {
                return;
            }
            value if ctrl && value == b'V' as u16 =>
            {
                if let Some(text) = clipboard_text()
                {
                    app.painter.find_paste(&text);
                    invalidate(hwnd);
                }
                return;
            }
            _ => {}
        }
    }

    match key
    {
        value if value == VK_BROWSER_BACK.0 || value == VK_BROWSER_FORWARD.0 =>
        {
            app.navigate(value == VK_BROWSER_FORWARD.0);
            return;
        }
        value if value == VK_F11.0 || (value == VK_ESCAPE.0 && app.fullscreen.is_some()
            && !app.painter.outline_open()) =>
        {
            toggle_fullscreen(hwnd);
            return;
        }
        value if value == VK_F7.0 =>
        {
            if app.painter.toggle_spacing().is_err() { alert(hwnd, "无法切换排版。"); }
            invalidate(hwnd);
            return;
        }
        value if value == VK_F6.0 || (value == VK_ESCAPE.0 && app.painter.outline_open()) =>
        {
            app.painter.toggle_outline();
            invalidate(hwnd);
            return;
        }
        value if value == VK_F9.0 =>
        {
            appearance::show(hwnd);
            return;
        }
        value if value == VK_F8.0 =>
        {
            preferences::title_theme(hwnd, app.painter.toggle_theme(shift_down()));
            invalidate(hwnd);
            return;
        }
        value if ctrl && value == b'O' as u16 =>
        {
            // 对话框会泵消息，先放开 App 的借用。
        }
        value if ctrl && value == b'F' as u16 =>
        {
            app.painter.find_toggle();
            invalidate(hwnd);
            return;
        }
        value if ctrl && value == b'A' as u16 =>
        {
            app.painter.select_all();
            invalidate(hwnd);
            return;
        }
        value if ctrl && value == b'C' as u16 =>
        {
            if let Some(text) = app.painter.copy_text()
            {
                if copy_text(hwnd, &text).is_err()
                {
                    alert(hwnd, "无法复制，请稍后重试。");
                }
            }
            return;
        }
        value if ctrl && value == b'R' as u16 =>
        {
            if let Some(path) = app.path.clone()
            {
                app.open_path(&path);
            }
            return;
        }
        value if ctrl && (value == VK_OEM_PLUS.0 || value == VK_ADD.0) =>
        {
            app.painter.zoom(1.0);
            invalidate(hwnd);
            return;
        }
        value if ctrl && (value == VK_OEM_MINUS.0 || value == VK_SUBTRACT.0) =>
        {
            app.painter.zoom(-1.0);
            invalidate(hwnd);
            return;
        }
        value if ctrl && value == b'0' as u16 =>
        {
            app.painter.zoom_reset();
            invalidate(hwnd);
            return;
        }
        value if value == VK_NEXT.0 || value == VK_SPACE.0 && !shift_down() =>
        {
            app.painter.page(1.0);
            invalidate(hwnd);
            return;
        }
        value if value == VK_PRIOR.0 || value == VK_SPACE.0 && shift_down() =>
        {
            app.painter.page(-1.0);
            invalidate(hwnd);
            return;
        }
        value if value == VK_DOWN.0 =>
        {
            app.painter.scroll_by(48.0);
            invalidate(hwnd);
            return;
        }
        value if value == VK_UP.0 =>
        {
            app.painter.scroll_by(-48.0);
            invalidate(hwnd);
            return;
        }
        value if value == VK_HOME.0 =>
        {
            app.painter.scroll_edge(false);
            invalidate(hwnd);
            return;
        }
        value if value == VK_END.0 =>
        {
            app.painter.scroll_edge(true);
            invalidate(hwnd);
            return;
        }
        _ => return,
    }

    // Ctrl+O。上面的匹配故意没有 return，借用已经结束。
    if ctrl && key == b'O' as u16
    {
        if let Some(path) = pick_file(hwnd)
        {
            if let Some(app) = app_mut(hwnd)
            {
                app.open_path(&path);
            }
        }
    }
}

impl App
{
    fn save_position(&self)
    {
        if let Some(key) = self.position_key
        {
            let _ = positions::save(key, self.painter.bookmark());
        }
    }

    fn refresh(&mut self)
    {
        let Some(path) = self.path.as_deref() else { return };
        if !self.painter.can_reload() { return; }
        let stamp = watch::stamp(path);
        if !self.watch.ready(stamp) { return; }
        let Ok(text) = read_text(path) else { return };
        if watch::stamp(path) != stamp { return; }
        self.watch = watch::Watch::new(stamp);
        self.painter.reload(document::parse(&text), path.parent());
        invalidate(self.hwnd);
    }

    fn record_jump(&mut self, pos: positions::Position)
    {
        if let Some(path) = &self.path
        {
            if pos != self.painter.bookmark() { self.history.record(path, pos); }
        }
    }

    fn navigate(&mut self, forward: bool)
    {
        let Some(target) = self.history.target(forward).cloned() else { return };
        let Some(current) = self.path.clone() else { return };
        let pos = self.painter.bookmark();
        if target.path != current && !self.load_path(&target.path) { return; }
        self.history.arrive(forward, current, pos);
        self.painter.resume(target.pos);
        invalidate(self.hwnd);
    }

    fn open_path(&mut self, path: &Path) -> bool
    {
        let previous = self.path.clone();
        let key = self.position_key;
        let pos = self.painter.bookmark();
        if !self.load_path(path) { return false; }
        if let Some(previous) = previous
        {
            if key != self.position_key { self.history.record(&previous, pos); }
        }
        true
    }

    fn load_path(&mut self, path: &Path) -> bool
    {
        let stamp = watch::stamp(path);
        match read_text(path)
        {
            Ok(text) =>
            {
                let blocks = document::parse(&text);
                drop(text);
                let key = positions::key(path);
                if Some(key) == self.position_key
                {
                    self.painter.reload(blocks, path.parent());
                }
                else
                {
                    self.save_position();
                    self.painter.set_document(blocks, path.parent());
                    if let Some(pos) = positions::load(key) { self.painter.resume(pos); }
                }
                self.position_key = Some(key);
                self.watch = watch::Watch::new(stamp);
                unsafe
                {
                    let _ = KillTimer(Some(self.hwnd), RELOAD_TIMER);
                    if stamp.is_some() { SetTimer(Some(self.hwnd), RELOAD_TIMER, 750, None); }
                }
                remember(&mut self.recent, path);
                self.path = Some(path.to_path_buf());
                self.set_title();
                invalidate(self.hwnd);
                true
            }
            Err(error) =>
            {
                alert(self.hwnd, &error);
                false
            }
        }
    }

    fn open_href(&mut self, href: &str)
    {
        let href = href.trim();
        if let Some(anchor) = href.strip_prefix('#')
        {
            let pos = self.painter.bookmark();
            if self.painter.scroll_to_anchor(anchor) { self.record_jump(pos); }
            invalidate(self.hwnd);
            return;
        }
        if is_external(href)
        {
            shell_open(self.hwnd, href);
            return;
        }

        let (path_part, anchor) = split_fragment(href);
        let Some(path) = local_path(self.path.as_deref().and_then(Path::parent), path_part) else
        {
            alert(self.hwnd, "仅支持本地文档、图片、PDF 和网页或邮件链接。");
            return;
        };
        let ext = extension(&path);
        if matches!(ext.as_str(), "md" | "markdown" | "txt" | "mdx")
        {
            let key = self.position_key;
            let pos = self.painter.bookmark();
            if self.open_path(&path)
            {
                if let Some(anchor) = anchor
                {
                    if self.painter.scroll_to_anchor(anchor) && key == self.position_key
                    {
                        self.record_jump(pos);
                    }
                    invalidate(self.hwnd);
                }
            }
        }
        else if (is_image(&path) || ext == "pdf") && path.is_file()
        {
            shell_open(self.hwnd, &path.to_string_lossy());
        }
        else
        {
            alert(self.hwnd, "文件不存在或不支持打开此类型的文件。");
        }
    }

    fn set_title(&self)
    {
        let title = self
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| format!("{} — yaswor", name.to_string_lossy()))
            .unwrap_or_else(|| "yaswor md reader".to_string());
        let wide = wide_null(&title);
        unsafe
        {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(wide.as_ptr()));
        }
    }
}

fn read_text(path: &Path) -> Result<String, String>
{
    let bytes = std::fs::read(path).map_err(|error| format!("打不开文件：{error}"))?;
    decode_text(bytes)
}

fn decode_text(bytes: Vec<u8>) -> Result<String, String>
{
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF])
    {
        let mut text = String::from_utf8(bytes).map_err(|_| "UTF-8 内容无法解码".to_string())?;
        text.drain(..3);
        return Ok(text);
    }
    if bytes.starts_with(&[0xFF, 0xFE])
    {
        if !bytes.len().is_multiple_of(2) { return Err("UTF-16 LE 文件不完整".into()); }
        let units = bytes[2..]
            .as_chunks::<2>().0.iter()
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        return String::from_utf16(&units).map_err(|_| "UTF-16 LE 内容无法解码".to_string());
    }
    match String::from_utf8(bytes)
    {
        Ok(text) => Ok(text),
        Err(error) =>
        {
            let (decoded, _, _) = encoding_rs::GBK.decode(error.as_bytes());
            Ok(decoded.into_owned())
        }
    }
}

fn is_external(href: &str) -> bool
{
    let lower = href.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
}

fn split_fragment(href: &str) -> (&str, Option<&str>)
{
    match href.split_once('#')
    {
        Some((path, anchor)) => (path, Some(anchor)),
        None => (href, None),
    }
}

fn extension(path: &Path) -> String
{
    path.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn is_image(path: &Path) -> bool
{
    matches!(extension(path).as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "ico")
}

// 先解码再检查，任何文件系统调用之前拒绝 UNC、设备路径、协议和备用数据流。
fn local_path(base: Option<&Path>, href: &str) -> Option<PathBuf>
{
    let decoded = percent_decode(href);
    let name = decoded.strip_prefix("file:///").or_else(|| decoded.strip_prefix("file://localhost/"))
        .unwrap_or(&decoded);
    if name.is_empty() || name.chars().any(char::is_control) || name.contains('"')
    {
        return None;
    }
    if name.replace('/', "\\").starts_with("\\\\") { return None; }
    let raw = Path::new(name);
    let path = base.unwrap_or(Path::new("")).join(raw);
    let text = path.to_str()?;
    let bytes = text.as_bytes();
    let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    let rest = if drive { &text[2..] } else { text };
    if rest.contains(':') || rest.replace('/', "\\").starts_with("\\\\")
    {
        return None;
    }
    Some(path)
}

fn pick_file(hwnd: HWND) -> Option<PathBuf>
{
    unsafe
    {
        let dialog: IFileOpenDialog = windows::Win32::System::Com::CoCreateInstance(
            &FileOpenDialog,
            None,
            windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
        )
        .ok()?;
        let filters = [
            COMDLG_FILTERSPEC
            {
                pszName: w!("Markdown"),
                pszSpec: w!("*.md;*.markdown;*.txt"),
            },
            COMDLG_FILTERSPEC
            {
                pszName: w!("所有文件"),
                pszSpec: w!("*.*"),
            },
        ];
        dialog.SetFileTypes(&filters).ok()?;
        dialog.SetTitle(w!("打开 Markdown")).ok()?;
        dialog.Show(Some(hwnd)).ok()?;
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = string_from_pwstr(name);
        CoTaskMemFree(Some(name.0 as *const _));
        Some(PathBuf::from(path))
    }
}

fn dropped_path(drop: HDROP) -> Option<PathBuf>
{
    unsafe
    {
        let length = DragQueryFileW(drop, 0, None);
        if length == 0
        {
            return None;
        }
        let mut buffer = vec![0u16; length as usize + 1];
        DragQueryFileW(drop, 0, Some(&mut buffer));
        let end = buffer.iter().position(|unit| *unit == 0).unwrap_or(buffer.len());
        Some(PathBuf::from(String::from_utf16_lossy(&buffer[..end])))
    }
}

fn shell_open(hwnd: HWND, target: &str)
{
    let wide = wide_null(target);
    unsafe
    {
        let code = ShellExecuteW(
            Some(hwnd),
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
        if (code.0 as usize) <= 32
        {
            alert(hwnd, "系统没有打开这个链接");
        }
    }
}

struct Clipboard;

impl Drop for Clipboard
{
    fn drop(&mut self)
    {
        unsafe { let _ = CloseClipboard(); }
    }
}

fn copy_text(hwnd: HWND, text: &str) -> windows::core::Result<()>
{
    let wide = wide_null(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
    let bytes = wide.len() * 2;
    unsafe
    {
        OpenClipboard(Some(hwnd))?;
        let _clipboard = Clipboard;
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes)?;
        let result = (|| -> windows::core::Result<()> {
            let locked = GlobalLock(memory);
            if locked.is_null()
            {
                return Err(windows::core::Error::from_win32());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), locked as *mut u16, wide.len());
            let _ = GlobalUnlock(memory);
            EmptyClipboard()?;
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0 as _)))?;
            Ok(())
        })();
        if result.is_err()
        {
            let _ = GlobalFree(Some(memory));
        }
        result
    }
}

fn clipboard_text() -> Option<String>
{
    unsafe
    {
        OpenClipboard(None).ok()?;
        let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok();
        let text = handle.and_then(|handle|
        {
            let locked = GlobalLock(HGLOBAL(handle.0 as _));
            if locked.is_null()
            {
                return None;
            }
            let count = GlobalSize(HGLOBAL(handle.0 as _)) / 2;
            let units = std::slice::from_raw_parts(locked.cast::<u16>(), count);
            let length = units.iter().position(|&u| u == 0).unwrap_or(count);
            let text = String::from_utf16_lossy(&units[..length]);
            let _ = GlobalUnlock(HGLOBAL(handle.0 as _));
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

fn place_ime(hwnd: HWND)
{
    let Some(app) = app_mut(hwnd) else
    {
        return;
    };
    let (x, y) = app.painter.ime_point();
    unsafe
    {
        let context = ImmGetContext(hwnd);
        if context.0.is_null()
        {
            return;
        }
        let form = COMPOSITIONFORM
        {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x, y },
            rcArea: RECT::default(),
        };
        let _ = ImmSetCompositionWindow(context, &form);
        let _ = ImmReleaseContext(hwnd, context);
    }
}

fn string_from_pwstr(text: PWSTR) -> String
{
    if text.0.is_null()
    {
        return String::new();
    }
    unsafe
    {
        let mut length = 0usize;
        while *text.0.add(length) != 0
        {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(text.0, length))
    }
}

/// App 活在窗口的整个生命周期里，而且只在界面线程碰它。
fn app_mut(hwnd: HWND) -> Option<&'static mut App>
{
    unsafe
    {
        let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
        if raw.is_null()
        {
            None
        }
        else
        {
            Some(&mut *raw)
        }
    }
}

fn control_down() -> bool
{
    unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 }
}

fn shift_down() -> bool
{
    unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 }
}

fn loword(value: LPARAM) -> i32
{
    (value.0 & 0xffff) as i16 as i32
}

fn hiword(value: LPARAM) -> i32
{
    ((value.0 >> 16) & 0xffff) as i16 as i32
}

fn invalidate(hwnd: HWND)
{
    unsafe
    {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub(crate) fn alert(hwnd: HWND, text: &str)
{
    let wide = wide_null(text);
    let owner = if hwnd.0.is_null() { None } else { Some(hwnd) };
    unsafe
    {
        MessageBoxW(owner, PCWSTR(wide.as_ptr()), w!("yaswor md reader"), MB_OK | MB_ICONWARNING);
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn stability_incomplete_utf16_save_is_not_gbk()
    {
        assert!(decode_text(vec![0xff, 0xfe, 0x41]).is_err());
        assert!(decode_text(vec![0xff, 0xfe, 0x00, 0xd8]).is_err());
        assert_eq!(decode_text(vec![0xff, 0xfe, 0x41, 0]).unwrap(), "A");
    }

    #[test]
    fn sample_files_decode_and_search_consistently()
    {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        for name in ["gbk.txt", "utf16le.txt", "utf8-bom.txt"]
        {
            let text = read_text(&root.join("samples").join(name)).unwrap();
            assert!(text.starts_with("# ") && text.contains("港口平安"));
        }
        let sample = read_text(&root.join("SAMPLE.md")).unwrap();
        let blocks = document::parse(&sample);
        assert_eq!(blocks.iter().map(|b| b.text.matches("灯塔").count()).sum::<usize>(), 4);
    }

    #[test]
    fn recent_files_are_unique_and_bounded()
    {
        let mut recent = Vec::new();
        for i in 0..10 { remember(&mut recent, Path::new(&format!("{i}.md"))); }
        remember(&mut recent, Path::new("5.md"));
        assert_eq!(recent.len(), 8);
        assert_eq!(recent[0], Path::new("5.md"));
        assert_eq!(recent[1], Path::new("9.md"));
        assert_eq!(recent[7], Path::new("2.md"));
    }

    #[test]
    fn local_links_decode_once_and_resolve_against_document()
    {
        let base = Some(Path::new(r"C:\docs"));
        assert_eq!(local_path(base, "图%20片.png").unwrap(), Path::new(r"C:\docs\图 片.png"));
        assert_eq!(local_path(base, "file:///D:/read.md").unwrap(), Path::new(r"D:\read.md"));
        assert_eq!(local_path(base, "../a%2520b.md").unwrap(), Path::new(r"C:\docs\..\a%20b.md"));
    }

    #[test]
    fn reject_nonlocal_and_ambiguous_paths()
    {
        for href in [r"\\server\share\a.png", "//host/a.jpg", "%5c%5chost/share/a.png",
            r"\\?\C:\img.png", "file://host/share/a.png", "data:image/png", "https://host/a.png",
            "other:app", "a.exe%00.png", "file.txt:stream.png", "C:relative.png"]
        {
            assert!(local_path(Some(Path::new(r"C:\docs")), href).is_none(), "{href}");
        }
        assert!(local_path(Some(Path::new(r"\\host\docs")), "pic.png").is_none());
        assert!(!is_image(Path::new("photo.png.exe")));
    }
}
