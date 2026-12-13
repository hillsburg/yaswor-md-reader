use super::*;

/// 按块累计非重叠匹配数，不为每个命中分配对象。
pub(super) struct Search
{
    needle: String,
    counts: Vec<usize>,
    current: usize,
}

impl Search
{
    fn build(blocks: &[Block], needle: String) -> Self
    {
        let mut counts = Vec::with_capacity(blocks.len() + 1);
        counts.push(0);
        for block in blocks
        {
            let count = block.text.to_lowercase().matches(&needle).count();
            counts.push(counts.last().unwrap() + count);
        }
        Self { needle, counts, current: 0 }
    }

    fn total(&self) -> usize { *self.counts.last().unwrap() }

    pub(super) fn status(&self) -> String
    {
        if self.total() == 0 { "    没有匹配".into() }
        else { format!("    {} / {}", self.current, self.total()) }
    }

    // 仅扫描正在绘制的块，按字符递增映射小写字节偏移，避免每个命中从头扫描。
    pub(super) fn ranges(&self, index: usize, text: &str) -> Vec<(u32, u32)>
    {
        if self.counts[index] == self.counts[index + 1] { return Vec::new(); }
        let lower = text.to_lowercase();
        let mut matches = lower.match_indices(&self.needle).peekable();
        let mut ranges = Vec::new();
        let (mut byte, mut units, mut first) = (0, 0, None);
        for ch in text.chars()
        {
            byte += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
            let next = units + ch.len_utf16() as u32;
            while let Some(&(start, _)) = matches.peek()
            {
                if start >= byte { break; }
                let from = *first.get_or_insert(units);
                if start + self.needle.len() > byte { break; }
                ranges.push((from, next));
                first = None;
                matches.next();
            }
            if matches.peek().is_none() { break; }
            units = next;
        }
        ranges
    }

    pub(super) fn current_in(&self, index: usize) -> Option<usize>
    {
        self.current.checked_sub(self.counts[index] + 1)
    }

    fn locate(&mut self, blocks: &[Block], origin: Caret, previous: bool) -> Option<(usize, u32, u32)>
    {
        let total = self.total();
        if total == 0 { return None; }
        let index = origin.block.min(blocks.len());
        let mut rank = self.counts[index];
        if origin.pos != 0 && index < blocks.len() && self.counts[index + 1] > rank
        {
            let text = &blocks[index].text;
            let mut units = 0;
            let mut bytes = 0;
            for ch in text.chars()
            {
                if units >= origin.pos { break; }
                units += ch.len_utf16() as u32;
                bytes += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
            }
            rank += text.to_lowercase().match_indices(&self.needle)
                .take_while(|(at, _)| if previous { at + self.needle.len() <= bytes } else { *at < bytes })
                .count();
        }
        if previous { rank = rank.checked_sub(1).unwrap_or(total - 1); }
        rank %= total;
        let block = self.counts.partition_point(|&count| count <= rank) - 1;
        let text = &blocks[block].text;
        let start = text.to_lowercase().match_indices(&self.needle).nth(rank - self.counts[block])?.0;
        let (from, to) = original_range(text, start, start + self.needle.len())?;
        self.current = rank + 1;
        Some((block, from, to))
    }
}

// 大小写转换会改变 UTF-8 长度，甚至把一个字符展开为多个字符。
fn original_range(text: &str, start: usize, end: usize) -> Option<(u32, u32)>
{
    let mut byte = 0;
    let mut units = 0;
    let mut first = None;
    for ch in text.chars()
    {
        byte += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
        if byte > start && first.is_none() { first = Some(units); }
        units += ch.len_utf16() as u32;
        if byte >= end { return Some((first?, units)); }
    }
    None
}

impl Painter
{
    pub fn find_next(&mut self) -> bool { self.find_direction(false) }
    pub fn find_previous(&mut self) -> bool { self.find_direction(true) }

    fn find_direction(&mut self, previous: bool) -> bool
    {
        let query = self.find_query.trim();
        if query.is_empty() { return false; }
        let origin = match self.ordered_carets()
        {
            Some((start, end)) => if previous { start } else { end },
            None => Caret {
                block: self.laid.partition_point(|l| l.y + l.height <= self.scroll_y),
                pos: 0,
            },
        };
        let search = self.search.get_or_insert_with(|| Search::build(&self.blocks, query.to_lowercase()));
        if let Some((block, start, end)) = search.locate(&self.blocks, origin, previous)
        {
            self.apply_found(block, start, end);
            true
        }
        else { false }
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::document::parse;

    #[test]
    fn counts_wrap_in_both_directions_and_reset_on_edit() -> WinResult<()>
    {
        let mut p = Painter::new()?;
        p.set_document(parse("Test test\n\n---\n\nTEST"), None);
        p.find_toggle();
        p.find_paste("test");
        assert!(p.find_previous());
        assert_eq!(p.copy_text().as_deref(), Some("TEST"));
        assert_eq!(p.search.as_ref().unwrap().status().trim(), "3 / 3");
        assert!(p.find_next());
        assert_eq!(p.copy_text().as_deref(), Some("Test"));
        assert_eq!(p.search.as_ref().unwrap().current, 1);
        assert!(p.find_next());
        assert_eq!(p.search.as_ref().unwrap().current, 2);
        p.find_push('x');
        assert!(!p.find_next());
        assert_eq!(p.search.as_ref().unwrap().total(), 0);
        p.find_backspace();
        p.set_document(parse("test"), None);
        assert!(p.find_next());
        assert_eq!(p.search.as_ref().unwrap().total(), 1);
        Ok(())
    }

    #[test]
    fn search_maps_lowercase_expansion_to_original_utf16()
    {
        let blocks = parse("İ中😀X İ中");
        for (query, pos, expected) in [
            ("中", 0, (0, 1, 2)), ("中", 2, (0, 7, 8)),
            ("😀x", 0, (0, 2, 5)), ("i\u{307}", 0, (0, 0, 1)),
        ]
        {
            let mut search = Search::build(&blocks, query.into());
            assert!(search.ranges(0, &blocks[0].text).contains(&(expected.1, expected.2)));
            assert_eq!(search.locate(&blocks, Caret { block: 0, pos }, false), Some(expected));
        }
    }
}
