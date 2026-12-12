# <img src="assets/yaswor.png" width="40" alt=""> Yaswor MD Reader

[简体中文](README.md) · **English**

[![Windows x64](https://img.shields.io/badge/Windows-x64-087e80)](https://github.com/hillsburg/yaswor-md-reader/releases)
![Version](https://img.shields.io/badge/version-0.1.0-153944)
![Size](https://img.shields.io/badge/GNU-927_KiB-087e80)
[![License](https://img.shields.io/badge/license-MIT-153944)](LICENSE)

A native Markdown reader for Windows. Drag a file into the window, press `Space` to turn the page, or use `Ctrl + F` to search. It's handy for reading project READMEs, manuals, and local notes.

The reader runs from a single EXE with no installation required. The current x64 GNU release build is about **927 KiB**. File size varies with the toolchain and build settings.

**[Download for Windows x64](https://github.com/hillsburg/yaswor-md-reader/releases)** · Once a release is available, choose the file ending in `-windows-x64.exe` under Assets. You can also [build from source](#build-from-source).

![Yaswor MD Reader showing bilingual shortcuts and a PowerShell example](assets/preview.png)

## Open a document

Double-click `yaswor-md-reader.exe` and press `Ctrl + O` to choose a `.md`, `.markdown`, or `.txt` file. You can also drag a file into the window or pass its path from PowerShell.

```powershell
.\yaswor-md-reader.exe ".\My Notes.md"
```

The reader is read-only. After saving changes in your editor, press `Ctrl + R` to reload the document.

## Reading controls

| Action | Keyboard or mouse |
| --- | --- |
| Next / previous page | `Space` / `Shift + Space` or `Page Down` / `Page Up` |
| Scroll up / down | `↑` / `↓` or the mouse wheel |
| Jump to the beginning / end | `Home` / `End` |
| Find text | Press `Ctrl + F`, type or paste a search term, then press `Enter` |
| Find the next match | Press `Enter` or `Ctrl + F` again |
| Close the search bar | `Esc` |
| Zoom (85%–180%) | Hold `Ctrl` and scroll, or use `Ctrl + Plus` / `Ctrl + Minus` |
| Reset zoom | `Ctrl + 0` |
| Select text | Drag to select, double-click a word, or press `Ctrl + A` to select all |
| Copy selected text | `Ctrl + C` |

## Formats and images

The reader parses the full document when you open it and lays out only the text on and near the screen. The scrollbar may adjust slightly as you scroll and measured paragraph heights replace estimates. Search and heading links can take you directly to sections you haven't visited yet.

- The reader supports headings, blockquotes, lists, task lists, bold, italics, strikethrough, inline code, and code blocks. Tables appear as rows of plain text.
- It reads UTF-8 and UTF-16 LE with a byte order mark (BOM). For files without a BOM, it tries GBK if UTF-8 decoding fails.
- Click a link to a heading to jump to that section. Relative links and image paths resolve from the folder containing the current document.
- Local images load on demand in the background, with visible images first. Each preview uses up to 8 MiB of pixel data, and the bitmap cache has a 64 MiB budget. Click a preview to open the original in your default image viewer.
- The reader skips images hosted on the web or referenced by UNC network paths. Web, email, and local PDF links open in the corresponding default apps.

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

## License

Licensed under the [MIT License](LICENSE). Copyright © 2026 hillsburg.
