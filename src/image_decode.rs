//! 用系统自带的 WIC 把本地图片解码成像素。
//!
//! 不引入图片库，可执行文件就不会为了解码 PNG 胀上一大截。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use windows::{
    core::PCWSTR,
    Win32::Foundation::GENERIC_READ,
    Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppPBGRA,
        IWICBitmapSource, IWICImagingFactory,
        WICBitmapInterpolationModeLinear, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    },
    Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
};

use crate::util::wide_null;

/// 解码后的 32 位预乘 BGRA 图。
pub struct CpuImage
{
    pub original: (u32, u32),
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub pixels: Vec<u8>,
}

/// 解码失败时返回 None。调用方改画说明文字，不打断阅读。
pub fn decode_image(path: &Path) -> Option<CpuImage>
{
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 40 * 1024 * 1024
    {
        return None;
    }

    let wide = wide_null(&path.to_string_lossy());
    unsafe { decode_wic(&wide) }
}

unsafe fn decode_wic(path: &[u16]) -> Option<CpuImage>
{
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
    let decoder = factory
        .CreateDecoderFromFilename(
            PCWSTR(path.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )
        .ok()?;
    let frame = decoder.GetFrame(0).ok()?;
    let mut width = 0u32;
    let mut height = 0u32;
    frame.GetSize(&mut width, &mut height).ok()?;
    if width == 0 || height == 0 || width > 16000 || height > 16000
    {
        return None;
    }
    let pixels_count = (width as u64).checked_mul(height as u64)?;
    if pixels_count > 24_000_000
    {
        return None;
    }

    let original = (width, height);
    (width, height) = preview_size(width, height);
    let stride = width.checked_mul(4)?;
    let mut pixels = vec![0u8; (stride as usize).checked_mul(height as usize)?];
    // 不透明的 BGR 照片先缩小再补 alpha，避免转换原始大图的每个像素。
    // 透明图仍先预乘再缩放，防止边缘出现杂色。
    let convert = |source: &IWICBitmapSource| {
        let converter = factory.CreateFormatConverter().ok()?;
        converter.Initialize(source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone,
            None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        Some(converter)
    };
    if original == (width, height)
    {
        convert(&frame)?.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
    }
    else
    {
        let scaler = factory.CreateBitmapScaler().ok()?;
        if frame.GetPixelFormat().ok() == Some(GUID_WICPixelFormat24bppBGR)
        {
            scaler.Initialize(&frame, width, height, WICBitmapInterpolationModeLinear).ok()?;
            convert(&scaler)?.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
        }
        else
        {
            let converter = convert(&frame)?;
            scaler.Initialize(&converter, width, height, WICBitmapInterpolationModeLinear).ok()?;
            scaler.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
        }
    }

    Some(CpuImage
    {
        original,
        width,
        height,
        stride,
        pixels,
    })
}

pub const MAX_BYTES: usize = 8 * 1024 * 1024;

// 保留原始排版尺寸，预览像素最多占用 8 MiB。
fn preview_size(width: u32, height: u32) -> (u32, u32)
{
    let scale = ((MAX_BYTES / 4) as f64 / (width as f64 * height as f64)).sqrt()
        .min(4096.0 / width.max(height) as f64).min(1.0);
    (((width as f64 * scale) as u32).max(1), ((height as f64 * scale) as u32).max(1))
}

// 只有一个在途请求。消息仅负责唤醒窗口，像素所有权通过通道传递。
pub struct Decoder
{
    pub requests: Sender<PathBuf>,
    pub results: Receiver<Option<CpuImage>>,
}

impl Decoder
{
    pub fn start(hwnd: HWND) -> Option<Self>
    {
        let window = hwnd.0 as usize;
        let (requests, paths) = channel::<PathBuf>();
        let (output, results) = channel();
        std::thread::Builder::new().name("wic".into()).spawn(move || unsafe {
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            for path in paths
            {
                let image = if initialized { decode_image(&path) } else { None };
                if output.send(image).is_err() { break; }
                let _ = PostMessageW(Some(HWND(window as _)), crate::WM_LOAD_IMAGE, WPARAM(0), LPARAM(0));
            }
            if initialized { CoUninitialize(); }
        }).ok()?;
        Some(Self { requests, results })
    }
}

#[cfg(test)]
#[test]
fn previews_preserve_small_images_and_limit_large_ones()
{
    assert_eq!(preview_size(320, 200), (320, 200));
    for (w, h) in [(6000, 4000), (1, 16000), (3840, 2160), (4000, 6000)]
    {
        let (x, y) = preview_size(w, h);
        assert!(x > 0 && y > 0 && x.max(y) <= 4096 && x * y <= 2_097_152);
    }
}

#[cfg(test)]
#[test]
fn worker_scales_bitmap_and_survives_missing_file()
{
    use std::time::Duration;
    // 单行 24 位 BMP，宽度超过预览限制。
    let mut bmp = vec![0u8; 54 + 8192 * 3];
    let size = bmp.len() as u32;
    bmp[..2].copy_from_slice(b"BM");
    for (offset, value) in [(2, size), (10, 54), (14, 40), (18, 8192), (22, 1)]
    {
        bmp[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bmp[26] = 1;
    bmp[28] = 24;
    bmp[54..].as_chunks_mut::<3>().0.fill([13, 59, 217]);
    let path = std::env::temp_dir().join(format!("yaswor-wic-{}.bmp", std::process::id()));
    std::fs::write(&path, bmp).unwrap();
    let decoder = Decoder::start(HWND::default()).unwrap();
    decoder.requests.send(path.clone()).unwrap();
    let result = decoder.results.recv_timeout(Duration::from_secs(5));
    std::fs::remove_file(&path).unwrap();
    let image = result.unwrap().unwrap();
    assert_eq!(image.original, (8192, 1));
    assert_eq!(image.pixels.len(), 4096 * 4);
    assert!(image.pixels.as_chunks::<4>().0.iter().all(|p| *p == [13, 59, 217, 255]));
    decoder.requests.send(path).unwrap();
    assert!(decoder.results.recv_timeout(Duration::from_secs(5)).unwrap().is_none());
}
