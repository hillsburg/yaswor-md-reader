//! 仅保存阅读样式和正常窗口位置，不保存路径或全屏状态。
use super::*;
use windows::Win32::System::Registry::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};

pub struct Preferences
{
    pub style: style::Style,
    pub spacious: bool,
    pub zoom: u8,
    window: Option<(RECT, bool)>,
}

fn file() -> Option<PathBuf>
{
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    root.is_absolute().then(|| root.join("YasworMdReader").join("preferences.bin"))
}

pub fn system_dark() -> bool
{
    let mut light = 1u32;
    let mut len = 4;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None,
            Some(std::ptr::from_mut(&mut light).cast()), Some(&mut len)).is_ok() && light == 0
    }
}

pub fn title_theme(hwnd: HWND, dark: bool)
{
    let dark = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&dark).cast(), std::mem::size_of_val(&dark) as u32);
    }
}

impl Preferences
{
    fn decode(bytes: &[u8]) -> Option<Self>
    {
        let (header, extra) = bytes.split_at_checked(21)?;
        let [version @ 1..=2, dark @ 0..=1, spacious @ 0..=1, zoom @ 85..=180, max @ 0..=1, rest @ ..] = header
            else { return None };
        let rect: &[u8; 16] = rest.try_into().ok()?;
        let read = |i: usize| i32::from_le_bytes([rect[i], rect[i + 1], rect[i + 2], rect[i + 3]]);
        let (left, top, right, bottom) = (read(0), read(4), read(8), read(12));
        let window = ((240..=32768).contains(&right.saturating_sub(left)) &&
            (160..=32768).contains(&bottom.saturating_sub(top)))
            .then_some((RECT { left, top, right, bottom }, *max != 0));
        let style = match version {
            1 if extra.is_empty() => style::Style { theme: *dark as usize * 2, follow: false, ..Default::default() },
            2 => style::Style::decode(extra)?,
            _ => return None,
        };
        Some(Self { style, spacious: *spacious != 0, zoom: *zoom, window })
    }

    pub fn load() -> Self
    {
        file().and_then(|f| {
            if f.metadata().ok()?.len() > 512 { return None; }
            Self::decode(&std::fs::read(f).ok()?)
        }).unwrap_or_else(|| Self { style: style::Style { theme: usize::from(system_dark()) * 2, ..Default::default() }, spacious: false, zoom: 100, window: None })
    }

    pub fn show(&self, hwnd: HWND)
    {
        unsafe {
            if let Some((rect, max)) = self.window
            {
                let placement = WINDOWPLACEMENT {
                    length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                    rcNormalPosition: rect, showCmd: if max { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL }.0 as u32,
                    ..Default::default()
                };
                if SetWindowPlacement(hwnd, &placement).is_ok() { return; }
            }
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }
}

pub fn save(app: &App)
{
    let Some(path) = file() else { return };
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default()
    };
    if let Some(full) = &app.fullscreen { placement = full.placement; }
    else if unsafe { GetWindowPlacement(app.hwnd, &mut placement) }.is_err() { return; }
    let r = placement.rcNormalPosition;
    let mut data = vec![2, app.painter.is_dark() as u8, app.painter.spacious() as u8,
        app.painter.zoom_percent(), (placement.showCmd == SW_SHOWMAXIMIZED.0 as u32) as u8];
    for n in [r.left, r.top, r.right, r.bottom] { data.extend(n.to_le_bytes()); }
    app.painter.style.encode(&mut data);
    if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&tmp, data).is_ok() { let _ = std::fs::rename(tmp, path); }
}

#[test]
fn validates_preferences()
{
    let mut data = vec![1, 1, 0, 110, 1];
    for n in [-800i32, 40, 0, 640] { data.extend(n.to_le_bytes()); }
    let p = Preferences::decode(&data).unwrap();
    assert!(p.style.dark() && !p.spacious && p.window.unwrap().1);
    assert!(Preferences::decode(&data[..20]).is_none());
    data[0] = 2;
    let mut style = style::Style::default();
    style.choose(1);
    style.size = 20;
    style.colors[1][0] = 0xfafafa;
    style.encode(&mut data);
    assert_eq!(Preferences::decode(&data).unwrap().style, style);
    data[3] = 255;
    assert!(Preferences::decode(&data).is_none());
}
