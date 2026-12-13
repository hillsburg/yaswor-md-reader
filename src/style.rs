//! 阅读主题。颜色以 0xRRGGBB 保存，字体仅记录系统字体族名。
pub const PRESETS: [[u32; 3]; 4] = [
    [0xffffff, 0x24292f, 0x0969da],
    [0xf8f6f1, 0x38352f, 0x90633c],
    [0x222326, 0xd4d4d6, 0x82aaff],
    [0x111318, 0xc9d1d9, 0x79c0ff],
];

#[derive(Clone, Debug, PartialEq)]
pub struct Style
{
    pub theme: usize,
    pub follow: bool,
    pub colors: [[u32; 3]; 4],
    pub fonts: [String; 3],
    pub size: u8,
    pub line: u8,
    pub width: u16,
}

impl Default for Style
{
    fn default() -> Self
    {
        Self {
            theme: 0, follow: true, colors: PRESETS,
            fonts: ["Microsoft YaHei UI", "Segoe UI", "Cascadia Mono"].map(String::from),
            size: 17, line: 17, width: 780,
        }
    }
}

impl Style
{
    pub fn choose(&mut self, index: usize)
    {
        self.follow = index == 4;
        self.theme = if self.follow { usize::from(crate::preferences::system_dark()) * 2 } else { index };
    }

    pub fn palette(&self) -> [u32; 3] { self.colors[self.theme] }

    pub fn dark(&self) -> bool
    {
        let c = self.palette()[0];
        (c >> 16) * 299 + ((c >> 8) & 255) * 587 + (c & 255) * 114 < 128000
    }

    pub fn encode(&self, out: &mut Vec<u8>)
    {
        out.extend([if self.follow { 4 } else { self.theme as u8 }, self.size, self.line]);
        out.extend(self.width.to_le_bytes());
        for c in self.colors.iter().flatten() { out.extend(c.to_le_bytes()); }
        for family in &self.fonts
        {
            out.push(family.len() as u8);
            out.extend(family.as_bytes());
        }
    }

    pub fn decode(mut data: &[u8]) -> Option<Self>
    {
        let &[mode @ 0..=4, size @ 14..=24, line @ 13..=22, lo, hi, ref tail @ ..] = data else { return None };
        let width = u16::from_le_bytes([lo, hi]);
        if !(480..=1200).contains(&width) || width % 20 != 0 { return None; }
        let mut s = Self { size, line, width, ..Self::default() };
        data = tail;
        for c in s.colors.iter_mut().flatten()
        {
            let (bytes, rest) = data.split_first_chunk::<4>()?;
            *c = u32::from_le_bytes(*bytes);
            if *c > 0xffffff { return None; }
            data = rest;
        }
        for family in &mut s.fonts
        {
            let (&len, rest) = data.split_first()?;
            let (bytes, rest) = rest.split_at_checked(len as usize)?;
            let name = std::str::from_utf8(bytes).ok()?;
            if name.is_empty() || name.contains('\0') || name.encode_utf16().count() > 31 { return None; }
            *family = name.into();
            data = rest;
        }
        s.choose(mode as usize);
        data.is_empty().then_some(s)
    }
}

pub fn mix(a: u32, b: u32, percent: u32) -> u32
{
    let channel = |shift: u32| (((a >> shift) & 255) * (100 - percent) + ((b >> shift) & 255) * percent) / 100;
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

#[test]
fn round_trip_and_reject_truncation()
{
    let mut s = Style::default();
    s.choose(3);
    s.colors[3][1] = 0xabcdef;
    s.fonts[0] = "宋体".into();
    let mut data = Vec::new();
    s.encode(&mut data);
    assert_eq!(Style::decode(&data), Some(s));
    for n in 0..data.len() { assert!(Style::decode(&data[..n]).is_none()); }
}
