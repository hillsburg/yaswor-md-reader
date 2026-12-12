//! 窗口坐标和宽字符串的小工具。
//!
//! DirectWrite 用的是 DIP（每英寸 96 个单位），鼠标消息给的是物理像素。
//! 高分屏上这两套数不能混。

/// 以空字符结尾的 UTF-16，给 Win32 使用。
pub fn wide_null(text: &str) -> Vec<u16>
{
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 物理像素转 DIP。
pub fn px_to_dip(px: f32, dpi: f32) -> f32
{
    px * 96.0 / dpi.max(1.0)
}

/// DIP 转物理像素。
pub fn dip_to_px(dip: f32, dpi: f32) -> i32
{
    (dip * dpi.max(1.0) / 96.0).round() as i32
}

/// 百分号解码。链接和图片路径里的空格常写成 `%20`。
pub fn percent_decode(input: &str) -> String
{
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;

    while index < bytes.len()
    {
        let is_escape = bytes[index] == b'%'
            && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit();

        if is_escape
        {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("00");
            out.push(u8::from_str_radix(hex, 16).unwrap_or(0));
            index += 3;
            continue;
        }

        out.push(bytes[index]);
        index += 1;
    }

    String::from_utf8_lossy(&out).into_owned()
}

/// 标题锚点比较用的键：去掉空白和标点，只留字母数字（含汉字）。
pub fn heading_key(text: &str) -> String
{
    percent_decode(text)
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}
