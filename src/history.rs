//! 窗口内的位置历史。目标加载成功后才移动记录。
use crate::positions::Position;
use std::path::{Path, PathBuf};

const LIMIT: usize = 64;

#[derive(Clone)]
pub struct Entry
{
    pub path: PathBuf,
    pub pos: Position,
}

#[derive(Default)]
pub struct History
{
    back: Vec<Entry>,
    forward: Vec<Entry>,
}

impl History
{
    pub fn record(&mut self, path: &Path, pos: Position)
    {
        self.forward.clear();
        if self.back.len() == LIMIT { self.back.remove(0); }
        self.back.push(Entry { path: path.to_owned(), pos });
    }

    pub fn target(&self, forward: bool) -> Option<&Entry>
    {
        if forward { self.forward.last() } else { self.back.last() }
    }

    pub fn can_go(&self, forward: bool) -> bool { self.target(forward).is_some() }

    pub fn arrive(&mut self, forward: bool, path: PathBuf, pos: Position)
    {
        let (from, to) = if forward { (&mut self.forward, &mut self.back) }
            else { (&mut self.back, &mut self.forward) };
        if from.pop().is_some() { to.push(Entry { path, pos }); }
    }
}

#[test]
fn positions_follow_each_visit_and_branch_only_on_new_jumps()
{
    let mut h = History::default();
    let a = Path::new("a.md");
    let b = Path::new("b.md");
    h.record(a, (8, 0.5, false));
    h.record(b, (12, 0.2, false));
    assert_eq!(h.target(false).unwrap().path, b);
    assert_eq!(h.target(false).unwrap().pos, (12, 0.2, false));
    h.arrive(false, b.into(), (42, 0.0, true));
    assert_eq!(h.target(false).unwrap().path, a);
    h.arrive(false, b.into(), (17, 0.1, false));
    assert!(!h.can_go(false));
    assert_eq!(h.target(true).unwrap().pos, (17, 0.1, false));
    h.arrive(true, a.into(), (9, 0.3, false));
    assert_eq!(h.target(true).unwrap().pos, (42, 0.0, true));
    h.record(b, (20, 0.0, false));
    assert!(!h.can_go(true));
    for i in 0..100 { h.record(a, (i, 0.0, false)); }
    assert_eq!(h.back.len(), LIMIT);
    assert_eq!(h.back[0].pos.0, 100 - LIMIT);
}
