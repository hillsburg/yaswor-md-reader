//! 小型本地阅读记录。每条 16 字节，不写入路径或正文。

use std::{fs, hash::{DefaultHasher, Hash, Hasher}, path::{Path, PathBuf}};

const LIMIT: usize = 64;
const SIZE: usize = 16;
pub type Position = (usize, f32, bool);

fn location() -> Option<PathBuf>
{
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    dir.is_absolute().then(|| dir.join("YasworMdReader").join("positions.bin"))
}

pub fn key(path: &Path) -> u64
{
    let mut hash = DefaultHasher::new();
    path.canonicalize().as_deref().unwrap_or(path).hash(&mut hash);
    hash.finish()
}

fn read(file: &Path) -> Vec<u8>
{
    if fs::metadata(file).is_ok_and(|m| m.len() <= (SIZE * LIMIT) as u64)
    {
        return fs::read(file).unwrap_or_default();
    }
    Vec::new()
}

fn lookup(data: &[u8], key: u64) -> Option<Position>
{
    let row = data.as_chunks::<SIZE>().0.iter().find(|r| r[..8] == key.to_le_bytes())?;
    let index = u32::from_le_bytes(row[8..12].try_into().ok()?) as usize;
    let fraction = f32::from_le_bytes(row[12..].try_into().ok()?);
    if fraction == -1.0 { return Some((index, 0.0, true)); }
    (0.0..=1.0).contains(&fraction).then_some((index, fraction, false))
}

fn update(data: &[u8], key: u64, (index, fraction, bottom): Position) -> Vec<u8>
{
    let mut result = Vec::new();
    if bottom || index != 0 || fraction > 0.0
    {
        result.extend(key.to_le_bytes());
        result.extend((index as u32).to_le_bytes());
        result.extend(if bottom { -1.0 } else { fraction }.to_le_bytes());
    }
    for row in data.as_chunks::<SIZE>().0
    {
        if result.len() >= SIZE * LIMIT { break; }
        if row[..8] != key.to_le_bytes() { result.extend_from_slice(row); }
    }
    result
}

pub fn load(key: u64) -> Option<Position>
{
    lookup(&read(&location()?), key)
}

pub fn save(key: u64, pos: Position) -> std::io::Result<()>
{
    let Some(file) = location() else { return Ok(()) };
    let data = read(&file);
    let next = update(&data, key, pos);
    if next == data { return Ok(()); }
    if let Some(dir) = file.parent() { fs::create_dir_all(dir)?; }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, next)?;
    fs::rename(tmp, file)
}

#[test]
fn bounded_history_updates_removes_and_rejects_invalid_records()
{
    let mut data = Vec::new();
    for i in 0..70 { data = update(&data, i, (42, 0.25, false)); }
    assert_eq!(data.len(), LIMIT * SIZE);
    assert_eq!(lookup(&data, 0), None);
    assert_eq!(lookup(&data, 6), Some((42, 0.25, false)));
    data = update(&data, 6, (45, 0.0, true));
    assert_eq!(lookup(&data, 6), Some((45, 0.0, true)));
    assert_eq!(lookup(&data[..15], 6), None);
    data = update(&data, 6, (0, 0.0, false));
    assert_eq!(lookup(&data, 6), None);
    assert_eq!(lookup(&update(&data, 6, (1, f32::NAN, false)), 6), None);
}
