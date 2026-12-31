//! The lines of a list: rows of items, with a heading above each group. Knows them by arithmetic, however many there are.
#[derive(Clone)]
struct Part {
    start: usize,
    end: usize,
    first: usize,
    name: Option<String>,
}
#[derive(Clone, Default)]
pub struct Lines {
    pub count: usize,
    pub across: usize,
    parts: Vec<Part>,
}
#[derive(Debug, PartialEq)]
pub enum Line {
    Heading(String),
    Items(std::ops::Range<usize>),
}
impl Lines {
    pub fn new(total: usize, across: usize, groups: &[(usize, String)]) -> Self {
        let across = across.max(1);
        // groups that belong to an older list are cut to what is there
        let mut list: Vec<(usize, Option<String>)> = groups.iter().filter(|g| g.0 < total).map(|g| (g.0, Some(g.1.clone()))).collect();
        if list.first().is_none_or(|g| g.0 != 0) {
            list = vec![(0, None)];
        }
        let (mut parts, mut first) = (Vec::with_capacity(list.len()), 0);
        for i in 0..list.len() {
            let (start, end) = (list[i].0, list.get(i + 1).map_or(total, |n| n.0));
            let name = list[i].1.take();
            let head = usize::from(name.is_some());
            parts.push(Part { start, end, first, name });
            first += head + (end - start).div_ceil(across);
        }
        Self { count: first, across, parts }
    }
    pub fn at(&self, line: usize) -> Line {
        let Some(p) = self.parts[..self.parts.partition_point(|p| p.first <= line)].last() else { return Line::Items(0..0) };
        let n = line - p.first;
        match &p.name {
            Some(name) if n == 0 => Line::Heading(name.clone()),
            name => {
                let from = p.start + (n - usize::from(name.is_some())) * self.across;
                Line::Items(from.min(p.end)..(from + self.across).min(p.end))
            }
        }
    }
    pub fn line_of(&self, item: usize) -> usize {
        self.parts[..self.parts.partition_point(|p| p.start <= item)].last().map_or(0, |p| p.first + usize::from(p.name.is_some()) + (item - p.start) / self.across)
    }
    /// The item below or above.
    pub fn beside(&self, item: usize, down: bool) -> usize {
        let line = self.line_of(item);
        let Line::Items(here) = self.at(line) else { return item };
        let mut l = line;
        loop {
            if down { l += 1 } else if l > 0 { l -= 1 } else { return item }
            if l >= self.count {
                return item;
            }
            if let Line::Items(next) = self.at(l) {
                return (next.start + item - here.start).min(next.end - 1);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_lines() {
        let plain = Lines::new(5, 1, &[]);
        assert_eq!((plain.count, plain.at(3), plain.line_of(4), plain.beside(4, true)), (5, Line::Items(3..4), 4, 4));
        let g = Lines::new(7, 3, &[(0, "a".into()), (4, "b".into()), (9, "old".into())]);
        assert_eq!(g.count, 1 + 2 + 1 + 1);
        assert_eq!([g.at(0), g.at(2), g.at(3), g.at(4)], [Line::Heading("a".into()), Line::Items(3..4), Line::Heading("b".into()), Line::Items(4..7)]);
        assert_eq!((g.line_of(3), g.line_of(6), g.beside(3, true), g.beside(5, false), g.beside(1, true)), (2, 4, 4, 3, 3));
        assert_eq!(Lines::new(0, 1, &[]).count, 0);
    }
}
