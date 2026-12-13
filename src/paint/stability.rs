//! Windows 阅读器稳定性回归。大型用例单独运行，避免占用普通测试的内存。
use super::*;
use crate::document::parse;

#[test]
fn switching_to_small_document_releases_large_layout() -> WinResult<()>
{
    let mut p = Painter::new()?;
    p.px_w = 840;
    p.px_h = 580;
    p.fonts = Some(p.make_fonts()?);
    p.set_document(parse(&"line\n\n".repeat(20_000)), None);
    p.set_document(parse("# Small"), None);
    assert!(p.laid.capacity() < 1024, "{} retained slots", p.laid.capacity());
    Ok(())
}

#[test]
fn broken_markup_preserves_utf16_boundaries()
{
    let parts = ["**中", "😀", "~~~rust\n", "![", "](missing.png)", "~~",
        "\\", "\0", "\r\n", "> ", "|a|b|\n|-|-|\n", "👩‍💻", "[](", "[^a]", "\x60", "\n\n",
        "- [x] ", "<br>", "# ", "[]", "|\t|", "[a](b)", "&amp;", "👨🏽‍🚀"];
    let mut seed = 73_u32;
    for _ in 0..512
    {
        let mut input = String::new();
        for _ in 0..48
        {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            input.push_str(parts[(seed >> 16) as usize % parts.len()]);
        }
        for b in parse(&input)
        {
            let units = b.utf16();
            assert_eq!(units.len(), b.utf16_len as usize, "{input:?}");
            for (start, end) in b.runs.iter().map(|r| (r.start, r.start + r.length))
                .chain(b.cells.iter().map(|c| (c.start, c.end)))
            {
                assert!(String::from_utf16(&units[start as usize..end as usize]).is_ok(), "{input:?}");
            }
        }
    }
}

#[test]
#[ignore = "32 MiB document and repeated viewport changes"]
fn large_document_scrolling_and_reopen() -> WinResult<()>
{
    let mut p = Painter::new()?;
    p.px_w = 1080;
    p.px_h = 760;
    p.fonts = Some(p.make_fonts()?);
    let chunk = format!("## Section\n\n{} **bold** [link](readme.md)\n\n", "中文 abc😀 ".repeat(20));
    let source = chunk.repeat((32_usize * 1024 * 1024).div_ceil(chunk.len()));
    p.set_document(parse(&source), None);
    println!("{} bytes, {} blocks", source.len(), p.blocks.len());
    drop(source);
    for i in 0..100
    {
        let index = (i * 7919) % p.blocks.len();
        p.resume((index, 0.25, false));
        p.prepare_view()?;
        assert!(p.layout_range.contains(&index));
        assert!(p.layout_range.len() < 256);
        assert!((0.0..=p.max_scroll()).contains(&p.scroll_y));
    }
    p.scroll_edge(true);
    p.prepare_view()?;
    assert!(p.laid.last().unwrap().layout.is_some());
    p.set_document(parse("small"), None);
    assert_eq!(p.scroll_y, 0.0);
    assert!(p.laid.capacity() < 1024);
    Ok(())
}

#[test]
#[ignore = "hidden Windows render target and WIC worker"]
fn dense_images_and_rapid_switches() -> WinResult<()>
{
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::Win32::Foundation::HWND;
    use std::time::{Duration, Instant};

    struct Window(HWND);
    impl Drop for Window
    {
        fn drop(&mut self) { unsafe { let _ = DestroyWindow(self.0); } }
    }
    let window = Window(unsafe {
        CreateWindowExW(Default::default(), w!("STATIC"), w!("test"), WS_POPUP,
            0, 0, 840, 580, None, None, None, None)?
    });
    let mut p = Painter::new()?;
    p.px_w = 840;
    p.px_h = 580;
    p.ensure_target(window.0)?;
    p.set_document(parse("[target](a.md) target\n\n> [!TIP]\n> target\n\n|a|b|\n|-|-|\n|target|target|"), None);
    p.find_toggle();
    p.find_paste("target");
    assert!(p.find_next());
    assert_eq!(p.search.as_ref().unwrap().status().trim(), "1 / 5");
    let x = (p.view().origin_x + 8.0) as i32;
    let y = (p.laid[0].y + p.laid[0].text_y - p.scroll_y + 12.0) as i32;
    assert_eq!(p.link_at(x, y), Some("a.md"));
    p.pointer_move(x as f32, y as f32);
    p.paint_inner()?;
    p.pointer_leave();
    p.find_close();
    let root = Some(Path::new(env!("CARGO_MANIFEST_DIR")));
    let gallery = parse(&"![ok](assets/yaswor.png)\n\n![bad](samples/harbor.png)\n\n".repeat(128));
    let deadline = Instant::now() + Duration::from_secs(30);
    let drain = |p: &mut Painter| {
        while p.loading.is_some()
        {
            assert!(Instant::now() < deadline, "decoder stalled");
            p.finish_image();
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    for _ in 0..50
    {
        p.set_document(gallery.clone(), root);
        p.schedule_image(window.0);
        assert!(p.loading.is_some());
        p.set_document(parse("new document"), root);
        drain(&mut p);
        assert!(p.cached.is_empty() && p.jobs.get(0).is_none());
        p.paint_inner()?;
    }
    // 解码期间从首张跳到末张。即使原块已离屏，末张也应直接使用这次结果。
    let repeated = format!("![first](assets/yaswor.png)\n\n{}![last](assets/yaswor.png)", "body\n\n".repeat(160));
    p.set_document(parse(&repeated), root);
    p.schedule_image(window.0);
    assert!(p.loading.is_some());
    p.scroll_edge(true);
    p.prepare_view()?;
    assert!(!p.image_window().contains(&0));
    drain(&mut p);
    let last = p.laid.len() - 1;
    assert_eq!(p.cached.len(), 1);
    assert!(p.laid[last].image_h > 0.0);
    assert_eq!(p.laid[last].image_h, p.laid[0].image_h);
    assert_eq!(p.scroll_y, p.max_scroll());
    p.schedule_image(window.0);
    assert!(p.loading.is_none());
    let view = p.view();
    let y = p.laid[last].y + p.laid[last].image_y + p.laid[last].image_h - p.scroll_y - 2.0;
    assert_eq!(p.image_of(view.origin_x + 2.0, y, &view), Some(last));
    p.scroll_edge(false);
    p.schedule_image(window.0);
    assert!(p.loading.is_none());
    assert_eq!(p.cached.len(), 1);
    p.resume((80, 0.0, false));
    p.schedule_image(window.0);
    assert!(p.cached.is_empty());
    assert!(p.image_px(last).is_some());

    p.set_document(gallery, root);
    assert_eq!(p.jobs.sources.len(), 2);
    let mut requests = 0;
    for i in (0..256).step_by(8)
    {
        p.resume((i, 0.0, false));
        for _ in 0..64
        {
            p.prepare_view()?;
            p.schedule_image(window.0);
            if p.loading.is_none() { break; }
            requests += 1;
            drain(&mut p);
        }
        assert!(p.loading.is_none());
        assert!(!p.cached.is_empty());
        let bytes: usize = p.cached.iter().map(|&j| p.jobs.sources[j].bytes).sum();
        assert!(bytes <= 64 * 1024 * 1024);
        assert!(p.cached.iter().all(|j| p.jobs.by_block[p.image_window()].contains(j)));
        p.paint_inner()?;
    }
    assert_eq!(requests, 2, "one successful and one failed decode");
    // 用同一测试位图模拟不同来源，各按 8 MiB 计费，无需实际分配 80 MiB。
    let bitmap = p.jobs.get(0).unwrap().bitmap.clone().unwrap();
    let many: String = (0..10).map(|i| format!("![]({i}.png)\n\n![]({i}.png)\n\n")).collect();
    p.set_document(parse(&many), root);
    assert_eq!(p.jobs.sources.len(), 10);
    assert_eq!(p.image_window().len(), 20);
    for (id, job) in p.jobs.sources.iter_mut().enumerate()
    {
        job.bitmap = Some(bitmap.clone());
        job.bytes = crate::image_decode::MAX_BYTES;
        p.cached.push(id);
    }
    p.schedule_image(window.0);
    assert_eq!(p.cached, (0..8).collect::<Vec<_>>());
    assert!(p.jobs.sources[8..].iter().all(|job| job.bitmap.is_none()));
    p.schedule_image(window.0);
    assert!(p.loading.is_none());
    p.set_document(Vec::new(), None);
    assert!(p.jobs.sources.is_empty() && p.cached.is_empty());
    Ok(())
}
