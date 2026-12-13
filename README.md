# <img src="assets/yaswor.png" width="40" alt=""> Yaswor MD Reader

**简体中文** · [English](README.en.md)

[![Windows x64](https://img.shields.io/badge/Windows-x64-087e80)](https://github.com/hillsburg/yaswor-md-reader/releases)
![版本](https://img.shields.io/badge/版本-0.0.1-153944)
![体积](https://img.shields.io/badge/GNU-961_KiB-087e80)
[![许可证](https://img.shields.io/badge/许可-MIT-153944)](LICENSE)

一款 Windows 原生 Markdown 阅读器。把文件拖进窗口就能读，按空格翻页，按 `Ctrl + F` 查找。适合快速查看项目 README、使用手册和本地笔记。

程序是单个 EXE，无需安装。当前 x64 GNU 版 Release 构建约 **961 KiB**，实际大小随工具链和构建配置变化。

**[下载 Windows x64 版](https://github.com/hillsburg/yaswor-md-reader/releases)** · 发布后，在对应版本的 Assets 中选择以 `-windows-x64.exe` 结尾的文件。也可以直接[从源码构建](#从源码构建)。

![目录、Markdown 表格与 Rust 代码高亮](assets/preview.png)

[查看深色模式截图](assets/preview-dark.png)

[打开功能样例](SAMPLE.md) · 下载源码后保留同级的 `assets` 和 `samples` 文件夹，即可验证图片、跳转与文件编码。

## 打开文档

双击 `yaswor-md-reader.exe`，按 `Ctrl + O` 选择 `.md`、`.markdown` 或 `.txt` 文件。也可以把文件拖到窗口里，或在 PowerShell 中传入文件路径。

```powershell
.\yaswor-md-reader.exe ".\我的笔记.md"
```

阅读器只读。在其他编辑器中保存本地文件后，阅读器会自动刷新，并尽量保留当前阅读位置。预览图片或拖动选区时会暂缓刷新。使用 UNC 共享路径时，请按 `Ctrl + R` 手动刷新。

## 阅读操作

| 操作 | 快捷键或鼠标 |
| --- | --- |
| 下一页 / 上一页 | `Space` / `Shift + Space`，或 `Page Down` / `Page Up` |
| 上下滚动 | `↑` / `↓` 或鼠标滚轮 |
| 跳到开头 / 结尾 | `Home` / `End` |
| 查找 | `Ctrl + F`，输入或粘贴关键词后按 `Enter` |
| 下一处匹配 | `Enter` 或再次按 `Ctrl + F`，查找栏显示当前序号和总数 |
| 上一处匹配 | `Shift + Enter` |
| 关闭查找 | `Esc` |
| 缩放至 85%–180% | `Ctrl + 滚轮`，或 `Ctrl + 加号` / `Ctrl + 减号` |
| 恢复默认大小 | `Ctrl + 0` |
| 打开或收起文档目录 | `F6`，按 `Esc` 收起 |
| 切换舒展排版 | `F7` 缩窄正文栏、增大行距，英文正文使用 Georgia 字体 |
| 全屏阅读 | `F11` 进入或退出，退出时恢复原窗口和目录状态 |
| 切换浅色与深色模式 | `F8`，在当前窗口内生效 |
| 选择文字 | 拖动选择，双击选词，`Ctrl + A` 全选 |
| 复制选中文字 | `Ctrl + C` |

## 目录与阅读位置

在正文上右键单击，可以打开文件、重新加载、复制、查找、缩放或切换主题。按 `F6` 显示文档目录，点击标题跳转。鼠标指向目录时，滚轮只滚动目录。窄窗口中，选中章节后目录会自动收起。

切换文件或正常退出时，阅读器会记住上次阅读的段落及段内位置。下次打开相同路径的文件时自动恢复。文件内容有较大改动时，恢复位置可能有偏差。

右键点击正文，选择“最近打开”即可切换到当前窗口最近打开的 8 个文件之一。此列表仅保存在内存中，关闭窗口后清空。

阅读位置最多保留 64 条记录，存放在 `%LOCALAPPDATA%\YasworMdReader\positions.bin`。记录包含路径哈希和阅读位置，不含文件名或正文。关闭所有阅读器窗口后删除此文件，即可清空记录。

## 格式与图片

打开长文档时，阅读器先解析全文，只对当前屏幕和附近的段落进行精确排版。向下滚动时，滚动条会随段落实测高度略作调整。全文查找和标题跳转可直接进入尚未浏览的章节。

- 支持标题、引用、列表、任务列表、粗体、斜体、删除线、行内代码和代码块。点击代码块右上角的“复制”即可复制整段代码，保留缩进。
- 表格支持表头、列对齐和单元格自动换行。复制时列间用制表符分隔，可直接粘贴到电子表格。宽表格仍保留网格和列对齐。
- 长代码行保留原始换行。将指针放在代码块或宽表格上，用 `Shift + 滚轮` 或触控板横向滚动。也可以拖动底部细条。查找时会自动滚到匹配项。
- 普通段落内的单个换行按空格处理。需要强制换行时，在行尾添加两个空格或使用 `<br>`。
- 在代码围栏后标明语言（如 `rust`、`python`、`js`、`json` 或 `powershell`）可启用基础语法高亮。未标明或不识别的语言按纯文本显示。
- 支持 UTF-8 和带 BOM 的 UTF-16 LE。普通无 BOM 文本无法按 UTF-8 解码时，会尝试 GBK。
- 点击标题锚点可跳到对应章节。相对链接和图片路径以当前文档所在目录为准。
- 本地图片在后台按需解码，优先加载可见区域。单张预览最多占用 8 MiB 像素数据，位图缓存预算为 64 MiB。
- 不自动加载网页图片或 UNC 共享路径中的图片。点击网页、邮件或本地 PDF 链接时，会调用系统默认程序。

## 图片预览

单击文档中的本地图片即可在窗口内查看。滚轮以鼠标位置为中心缩放，也可以按 `+` 或 `-`。放大后按住左键拖动图片。缩放百分比以初始适应窗口的大小为基准。

| 操作 | 快捷键或鼠标 |
| --- | --- |
| 恢复适应窗口 | `0`、双击图片或单击底部缩放比例 |
| 用系统默认程序打开原图 | `Enter` |
| 返回正文 | `Esc`、单击图片外的留白或右下角 × |

预览复用缓存位图。大图可能经过缩小处理，查看原始细节请按 `Enter`。

## 从源码构建

在 Windows 上安装 Rust 稳定版及对应的 C/C++ 构建工具。MSVC 工具链需要 Visual Studio 的「使用 C++ 的桌面开发」工作负载和 Windows SDK。GNU 工具链需要确保 MinGW-w64 的 `dlltool.exe` 和 `as.exe` 在 `PATH` 中。

构建时会将 `assets/yaswor.ico` 嵌入 EXE。请确保资源编译工具在 `PATH` 中。MSVC 可用 Windows SDK 的 `rc.exe` 或 `llvm-rc`。GNU 可用 MinGW-w64 的 `windres`，也可以使用 `llvm-rc` 配合 `llvm-cvtres` 或 `cvtres.exe`。

在项目根目录运行以下命令。最后一条命令会用编译出的阅读器打开本文件。

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\yaswor-md-reader.exe .\README.md
```

项目用 [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) 解析 Markdown，通过 Win32 创建窗口，使用 DirectWrite 排版、Direct2D 绘制，图片解码交给 Windows Imaging Component。运行时无需浏览器内核或 WebView。

## 性能复测

构建 Release 版后，在仓库根目录运行 `.\scripts\benchmark.ps1`。脚本在 `target\benchmark` 生成 10 MiB 的英文 Markdown，内容包含标题、列表、粗体和链接。空窗口与样例各启动 5 次。可以用 `-Exe` 指定另一个构建，用 `-Runs` 调整次数。

- `OpenMs` 从创建进程前计到窗口空闲并处理完一次同步绘制消息。脚本使用隐藏窗口，系统文件缓存可能已预热，结果不能代表冷启动到首帧上屏的时间。
- `PrivateMiB` 是进程专用提交量，`WorkingMiB` 是包含共享页的驻留工作集。两者均在上述计时结束 200 毫秒后采样。
- `PageMs` 是连续 30 次翻页与绘制消息的平均处理时间。隐藏窗口可能省略实际呈现，不能据此计算屏幕帧率。

阅读器采用 Direct2D 软件渲染。测试高分辨率图片、连续缩放和快速滚动时，还应在可见窗口观察 CPU 占用和流畅度。

## 许可证

本项目采用 [MIT 许可证](LICENSE)。版权所有 © 2026 hillsburg。
