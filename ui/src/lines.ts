/** The lines of a list: rows of items, with a heading above each group. Knows them by arithmetic, however many there are. */
type Part = { start: number; end: number; first: number; name: string | null };

export class Lines {
  readonly count: number;
  private parts: Part[] = [];
  constructor(total: number, private across: number, groups: [number, string][]) {
    // groups that belong to an older list are cut to what is there
    const known = groups.filter(([at], i) => at < total && (i > 0 || at === 0));
    let first = 0;
    const list: [number, string | null][] = known.length && total ? known : [[0, null]];
    list.forEach(([start, name], i) => {
      const end = list[i + 1]?.[0] ?? total;
      this.parts.push({ start, end, first, name });
      first += (name === null ? 0 : 1) + Math.ceil((end - start) / across);
    });
    this.count = first;
  }
  private part(is: (p: Part) => boolean): Part {
    let [a, b] = [0, this.parts.length - 1];
    while (a < b) {
      const m = (a + b + 1) >> 1;
      if (is(this.parts[m])) a = m;
      else b = m - 1;
    }
    return this.parts[a];
  }
  /** What is on a line: a heading, or the items from `from` up to `to`. */
  at(line: number): { name: string } | { from: number; to: number } {
    const p = this.part((x) => x.first <= line);
    const n = line - p.first - (p.name === null ? 0 : 1);
    if (n < 0) return { name: p.name! };
    const from = p.start + n * this.across;
    return { from, to: Math.min(from + this.across, p.end) };
  }
  lineOf(item: number): number {
    const p = this.part((x) => x.start <= item);
    return p.first + (p.name === null ? 0 : 1) + Math.floor((item - p.start) / this.across);
  }
  /** The item below (1) or above (-1). */
  beside(item: number, way: 1 | -1): number {
    if (this.across === 1) return item + way;
    const line = this.lineOf(item);
    const here = this.at(line) as { from: number };
    for (let l = line + way; l >= 0 && l < this.count; l += way) {
      const next = this.at(l);
      if ("from" in next) return Math.min(next.from + item - here.from, next.to - 1);
    }
    return item;
  }
}
