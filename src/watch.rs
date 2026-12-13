use std::path::{Component, Path, Prefix};
use std::time::SystemTime;

type Stamp = (SystemTime, u64);

pub fn stamp(path: &Path) -> Option<Stamp>
{
    if let Some(Component::Prefix(prefix)) = path.components().next()
    {
        if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)) { return None; }
    }
    let meta = path.metadata().ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[derive(Default)]
pub struct Watch
{
    loaded: Option<Stamp>,
    pending: Option<Stamp>,
}

impl Watch
{
    pub fn new(loaded: Option<Stamp>) -> Self { Self { loaded, pending: None } }

    // 连续两次采样一致再读取，允许编辑器先删除后替换文件。
    pub fn ready(&mut self, stamp: Option<Stamp>) -> bool
    {
        let previous = self.pending;
        self.pending = stamp;
        stamp.is_some() && stamp != self.loaded && stamp == previous
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn waits_for_stable_replacement_and_retries_failed_reads()
    {
        let a = Some((SystemTime::UNIX_EPOCH, 10));
        let b = Some((SystemTime::UNIX_EPOCH, 20));
        let mut watch = Watch::new(a);
        for stamp in [a, a, b, None, b, a, b] { assert!(!watch.ready(stamp)); }
        assert!(watch.ready(b));
        assert!(watch.ready(b));
        watch = Watch::new(b);
        assert!(!watch.ready(b));
        assert!(!watch.ready(b));
    }
}
