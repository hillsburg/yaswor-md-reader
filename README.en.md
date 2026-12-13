# <img src="assets/yaswor.png" width="40" alt=""> Yaswor MD Reader

[简体中文](README.md) · **English**

[![Windows x64](https://img.shields.io/badge/Windows-x64-087e80)](https://github.com/hillsburg/yaswor-md-reader/releases)
![Version](https://img.shields.io/badge/version-0.0.2-153944)
![Size](https://img.shields.io/badge/GNU-1029_KiB-087e80)
[![License](https://img.shields.io/badge/license-MIT-153944)](LICENSE)

A native Markdown reader for Windows. Drag a file into the window, press `Space` to turn the page, or use `Ctrl + F` to search. It's handy for reading project READMEs, manuals, and local notes.

The reader runs from a single EXE with no installation required. The current x64 GNU release build is about **1029 KiB**. File size varies with the toolchain and build settings.

**[Download for Windows x64](https://github.com/hillsburg/yaswor-md-reader/releases)** · Once a release is available, choose the file ending in `-windows-x64.exe` under Assets. You can also [build from source](#build-from-source).

![Document outline, Markdown table, and highlighted Rust code](assets/preview.png)

[View the dark mode screenshot](assets/preview-dark.png)

[Open the feature sample](SAMPLE.md) · Keep the `assets` and `samples` folders alongside it to try images, links and text encodings.

[Keyboard and mouse shortcuts](#reading-controls) · [Image shortcuts](#image-preview)

## Open a document

Double-click `yaswor-md-reader.exe` and press `Ctrl + O` to choose a `.md`, `.markdown`, or `.txt` file. You can also drag a file into the window or pass its path from PowerShell.

```powershell
.\yaswor-md-reader.exe ".\My Notes.md"
```

The reader is read-only. When you save a local file in another editor, the reader reloads it automatically and tries to keep your place. It waits until you close the image preview or finish dragging a selection. For UNC paths, press `Ctrl + R` to reload manually.

## Reading controls

| Action | Keyboard or mouse |
| --- | --- |
| Open a file | `Ctrl + O`, drop a file or click the button on the start screen |
| Reload the current file | `Ctrl + R` |
| Go back | `Alt + ←`, the back mouse button or the browser Back key |
| Go forward | `Alt + →`, the forward mouse button or the browser Forward key |
| Open the context menu | Right-click, press the Menu key or use `Shift + F10` for Back, Forward and recent files |
| Next / previous page | `Space` / `Shift + Space` or `Page Down` / `Page Up` |
| Scroll up / down | `↑` / `↓` or the mouse wheel |
| Move through the document | Drag the right scrollbar or click above or below the thumb to page |
| Pan wide tables and long code lines | `Shift + mouse wheel`, horizontal trackpad scrolling or drag the bottom bar |
| Jump to the beginning / end | `Home` / `End` |
| Find text | Press `Ctrl + F`, type or paste a search term, then press `Enter` |
| Edit the search term | `Ctrl + V` to paste, `Backspace` to remove a character, `Space` to insert a space |
| Find the next match | Press `Enter` or `Ctrl + F` again. The search bar shows the current match number and total. |
| Find the previous match | `Shift + Enter` |
| Close the search bar | `Esc` |
| Zoom (85%–180%) | Hold `Ctrl` and scroll, or use `Ctrl + Plus` / `Ctrl + Minus` |
| Reset zoom | `Ctrl + 0` |
| Toggle the document outline | `F6` or `Esc` to close |
| Toggle spacious layout | `F7` narrows the text column, increases line spacing and switches the default Segoe UI body font to Georgia |
| Toggle full screen | `F11` restores the previous window and outline when you exit |
| Toggle light and dark | `F8` switches between Porcelain and Graphite or Paper and Midnight |
| Cycle themes | `Shift + F8` cycles through Porcelain, Paper, Graphite and Midnight |
| Customize appearance | `F9` opens settings, `Enter` confirms and `Esc` cancels |
| Select text | Drag to select, double-click a word, or press `Ctrl + A` to select all |
| Copy selected text | `Ctrl + C` |
| Copy an entire code block | Click **复制** at the top right of the block |
| Close the active view | `Esc` closes one layer at a time, starting with image preview, then search, outline and full screen |
| Close the window | `Alt + F4` |

Zoom also works with the numeric keypad plus and minus keys. Reset document zoom with `Ctrl + 0` on the main keyboard. See [image preview shortcuts](#image-preview).

## Reading preferences

The reader initially follows the Windows app theme, using Porcelain in light mode and Graphite in dark mode. Pressing `F8` or `Shift + F8` switches to manual selection. Right-click and choose **阅读主题 → 跟随系统** to follow Windows again.

Press `F9` to customize appearance. Move the dialog aside to preview the document. Choose **确定** to save or **取消** to undo this session’s edits.

- Click a swatch to change the background, text or accent color using the Windows color picker. Each theme has its own colors. Table borders, quotes and code backgrounds adapt automatically. **还原此配色** resets only the current palette.
- Pick installed fonts for Chinese, Latin and code. All themes share fonts, base size (14–24 DIP), line spacing (1.3–2.2) and maximum column width (480–1200 DIP). Spacious mode further narrows the column and increases line spacing. Document zoom is independent of base size.
- **全部恢复默认** resets palettes and typography and restores automatic theme switching. Existing light and dark preferences migrate to Porcelain and Graphite respectively.

The settings window and context menu adapt to light and dark reading backgrounds. Heading and paragraph spacing scales with font size. A small visual gap separates Chinese characters from adjacent Latin letters and digits. Search and copy use the original text.

![Appearance settings](assets/appearance.png)

Closing the window saves the theme, document zoom, spacious layout, window position, size and maximized state in `%LOCALAPPDATA%\YasworMdReader\preferences.bin`. Closing in full screen saves the previous window state. To reset these preferences, close all windows and delete the file.

Press `Enter` to highlight the current match in the selection color and other matches in yellow. Hover over a link to see its destination at the bottom of the window. Right-click to copy the link as written in Markdown. A thin line shows reading progress. Drag the vertical scrollbar to see the current section and percentage.

## Navigation and reading position

After opening another document or following a heading link or outline entry, use `Alt + ←` to return to your previous paragraph and `Alt + →` to go forward. Scrolling, searching and reloading do not add entries. A new jump after going back clears the forward history. Each window keeps up to 64 positions in memory until it closes. Links handled by external applications stay outside this history.

In full screen, scrollbars, the reading progress line and code copy buttons hide after about 1.8 seconds of inactivity. Move the pointer, scroll or press a key to show them again. They stay visible while you drag a selection or scrollbar.

Right-click the document to open or reload a file, copy text, search, zoom, or switch themes. Press `F6` to show the outline, then click a heading to jump to it. Scroll over the outline to browse headings independently. In narrow windows the outline closes after you choose a heading.

When you switch files or close the reader normally, it remembers the current block and your position within it. Reopening the same path restores that position. Major edits to the document may affect where you land.

Right-click the document and choose **最近打开** to switch between the last eight files opened in this window. The list stays in memory and clears when you close the window.

The reader keeps up to 64 reading positions in `%LOCALAPPDATA%\YasworMdReader\positions.bin`. Each entry contains a path hash and a reading position. File names and document text are omitted. To clear the history, close all reader windows and delete this file.

## Formats and images

The reader parses the full document when you open it and lays out only the text on and near the screen. The scrollbar may adjust slightly as you scroll and measured paragraph heights replace estimates. Search and heading links can take you directly to sections you haven't visited yet.

- The reader supports headings, blockquotes, lists, task lists, bold, italics, strikethrough, inline code, and code blocks. Click **复制** in the top right of a code block to copy the entire snippet with indentation intact.
- GitHub-style alerts support `NOTE`, `TIP`, `IMPORTANT`, `WARNING` and `CAUTION`.
- Tables size columns using the header and first few rows. They support alternating row shading, column alignment, and wrapping within cells. Copying preserves tabs between columns for pasting into spreadsheets. Wide tables keep their grid and column alignment.
- Code blocks preserve line breaks. Hover over a long code line or wide table and use `Shift + mouse wheel` or scroll horizontally on a touchpad. You can also drag the bar below the content. Search scrolls matching text into view.
- A single newline within a paragraph becomes a space. Use two trailing spaces or `<br>` for a hard line break.
- Add a language name such as `rust`, `python`, `js`, `json`, or `powershell` after the opening code fence for basic syntax highlighting. Unlabeled or unrecognized languages display as plain text.
- It reads UTF-8 and UTF-16 LE with a byte order mark (BOM). For files without a BOM, it tries GBK if UTF-8 decoding fails.
- Click a link to a heading to jump to that section. Relative links and image paths resolve from the folder containing the current document.
- Local images load on demand in the background, with visible images first. Each preview uses up to 8 MiB of pixel data, and the bitmap cache has a 64 MiB budget. References to the same local path share a bitmap within a document. When all references move far enough off screen, the reader releases the bitmap and keeps its dimensions. Press `Ctrl + R` to retry after restoring a missing image.
- The reader skips images hosted on the web or referenced by UNC network paths. Web, email, and local PDF links open in the corresponding default apps.

## Image preview

Click a local image to view it inside the reader. Scroll to zoom smoothly around the pointer. Turning off Windows animation effects makes wheel zoom instant. Press `+` or `-` to zoom immediately around the center. Drag to pan after zooming in. The percentage is relative to the initial fitted size.

| Action | Keyboard or mouse |
| --- | --- |
| Zoom the image | Mouse wheel, `+` or `-`, including the numeric keypad |
| Pan a zoomed image | Hold the left mouse button and drag |
| Fit to window | Press `0`, double-click the image, or click the zoom percentage |
| Open the original in your default viewer | `Enter` |
| Return to the document | Press `Esc`, click outside the image, or click × at the bottom right |

Both the main keyboard and keypad `0` restore the fitted size. `F8` and `Ctrl + O` still work. Close the preview before navigating back or forward.

The preview reuses the cached bitmap. Large images may be downsampled. Press `Enter` to inspect the original detail.

## Build from source

Install stable Rust and the matching C/C++ build tools on Windows. For MSVC, install the **Desktop development with C++** workload in Visual Studio and the Windows SDK. For GNU, make sure MinGW-w64's `dlltool.exe` and `as.exe` are on your `PATH`.

The build embeds `assets/yaswor.ico` in the EXE. Make sure the resource tools are on your `PATH`. For MSVC, use the Windows SDK's `rc.exe` or `llvm-rc`. For GNU, use MinGW-w64's `windres` or pair `llvm-rc` with either `llvm-cvtres` or `cvtres.exe`.

Run these commands from the project root. The last command opens this English README in the newly built reader.

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\yaswor-md-reader.exe .\README.en.md
```

Yaswor MD Reader uses [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) to parse Markdown, Win32 for the window, DirectWrite for text layout, Direct2D for rendering, and Windows Imaging Component for image decoding. It runs without a browser engine or WebView.

## Stability tests

Run the following command on Windows for the full stability suite. The release packaging script also runs these checks.

```powershell
cargo test --release --locked stability -- --include-ignored --test-threads=1
```

Regular tests cover malformed Markdown, truncated UTF-16 LE and layout memory after switching to a smaller document. The stress tests generate a 32 MiB document in memory, jump to 100 positions, check the cache with 256 image references in a hidden window and switch documents during decoding for 50 cycles. They use a repository image and intentionally missing local paths.

Opening an incomplete or invalid UTF-16 LE file with a BOM reports an error. Automatic reload keeps the current text until the file is valid again.

## Performance checks

After a release build, run `.\scripts\benchmark.ps1` from the repository root. It generates 10 MiB of English Markdown with headings, lists, bold text and links under `target\benchmark`. The script launches the empty reader and the sample five times each. Use `-Exe` to compare another build and `-Runs` to change the run count.

- `OpenMs` measures process launch through input idle and one synchronous paint message. The window is hidden and file caches may be warm. This does not measure cold startup to the first visible frame.
- `PrivateMiB` measures private committed memory. `WorkingMiB` includes shared resident pages. Both are sampled 200 ms after the startup measurement.
- `PageMs` averages 30 page-down and paint message pairs. A hidden window can skip presentation, so this value cannot predict display frame rates.

The reader uses Direct2D software rendering. Check CPU usage and responsiveness in a visible window when testing high-resolution images, repeated zooming or fast scrolling.

## License

Licensed under the [MIT License](LICENSE). Copyright © 2026 hillsburg.
