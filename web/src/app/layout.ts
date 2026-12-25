export type Tree<L> = { leaf: L } | { axis: "row" | "column"; ratio: number; a: Tree<L>; b: Tree<L> };

export const leaves = <L>(t: Tree<L>): L[] => ("leaf" in t ? [t.leaf] : [...leaves(t.a), ...leaves(t.b)]);
export function insert<L>(t: Tree<L>, fresh: L, beside: L, axis: "row" | "column"): Tree<L> {
  if ("leaf" in t) return t.leaf === beside ? { axis, ratio: 0.5, a: t, b: { leaf: fresh } } : t;
  return { ...t, a: insert(t.a, fresh, beside, axis), b: insert(t.b, fresh, beside, axis) };
}
export function remove<L>(t: Tree<L>, leaf: L): Tree<L> | null {
  if ("leaf" in t) return t.leaf === leaf ? null : t;
  const [a, b] = [remove(t.a, leaf), remove(t.b, leaf)];
  return a && b ? { ...t, a, b } : (a ?? b);
}
export function map<L, M>(t: Tree<L>, f: (l: L) => M): Tree<M> {
  return "leaf" in t ? { leaf: f(t.leaf) } : { ...t, a: map(t.a, f), b: map(t.b, f) };
}
/** Splits are addressed by the way to them, `a` or `b` at each step. */
export function setRatio<L>(t: Tree<L>, way: string, ratio: number): Tree<L> {
  if ("leaf" in t) return t;
  if (!way) return { ...t, ratio: Math.min(0.92, Math.max(0.08, ratio)) };
  return way[0] === "a" ? { ...t, a: setRatio(t.a, way.slice(1), ratio) } : { ...t, b: setRatio(t.b, way.slice(1), ratio) };
}

export interface Box { x: number; y: number; w: number; h: number }
export function boxes<L>(t: Tree<L>, box: Box = { x: 0, y: 0, w: 1, h: 1 }, way = ""): { panes: { leaf: L; box: Box }[]; bars: { way: string; axis: "row" | "column"; box: Box; at: number }[] } {
  if ("leaf" in t) return { panes: [{ leaf: t.leaf, box }], bars: [] };
  const row = t.axis === "row";
  const first = row ? { ...box, w: box.w * t.ratio } : { ...box, h: box.h * t.ratio };
  const second = row ? { ...box, x: box.x + first.w, w: box.w - first.w } : { ...box, y: box.y + first.h, h: box.h - first.h };
  const [a, b] = [boxes(t.a, first, way + "a"), boxes(t.b, second, way + "b")];
  return { panes: [...a.panes, ...b.panes], bars: [{ way, axis: t.axis, box, at: t.ratio }, ...a.bars, ...b.bars] };
}
export function neighbour<L>(t: Tree<L>, from: L, dir: "left" | "right" | "up" | "down"): L | undefined {
  const { panes } = boxes(t);
  const me = panes.find((p) => p.leaf === from)?.box;
  if (!me) return;
  const [cx, cy] = [me.x + me.w / 2, me.y + me.h / 2];
  const ok = (b: Box) => {
    const e = 1e-6;
    if (dir === "left") return b.x + b.w <= me.x + e;
    if (dir === "right") return b.x >= me.x + me.w - e;
    if (dir === "up") return b.y + b.h <= me.y + e;
    return b.y >= me.y + me.h - e;
  };
  const far = (b: Box) => Math.hypot(b.x + b.w / 2 - cx, b.y + b.h / 2 - cy);
  return panes.filter((p) => ok(p.box)).sort((p, q) => far(p.box) - far(q.box))[0]?.leaf;
}

// Saved workspaces are shared with the native apps, which number the panes.
type Node = { pane: number } | { axis: "horizontal" | "vertical"; ratio: number; parts: [Node, Node] };
export function writeLayout(t: Tree<number>): string {
  const node = (t: Tree<number>): Node => ("leaf" in t ? { pane: t.leaf } : { axis: t.axis === "row" ? "horizontal" : "vertical", ratio: t.ratio, parts: [node(t.a), node(t.b)] });
  return JSON.stringify(node(t));
}
export function readLayout(text: string, count: number): Tree<number> {
  const tree = (n: Node): Tree<number> => ("pane" in n ? { leaf: n.pane } : { axis: n.axis === "horizontal" ? "row" : "column", ratio: n.ratio, a: tree(n.parts[0]), b: tree(n.parts[1]) });
  try {
    const t = tree(JSON.parse(text));
    const all = leaves(t);
    if (all.length === count && new Set(all).size === count && all.every((i) => i >= 0 && i < count)) return t;
  } catch {}
  return grid(Array.from({ length: count }, (_, i) => i));
}
export function grid<L>(list: L[]): Tree<L> {
  const line = (parts: Tree<L>[], axis: "row" | "column"): Tree<L> => (parts.length === 1 ? parts[0] : { axis, ratio: 1 / parts.length, a: parts[0], b: line(parts.slice(1), axis) });
  const columns = Math.ceil(Math.sqrt(list.length));
  const rows: Tree<L>[] = [];
  for (let i = 0; i < list.length; i += columns) rows.push(line(list.slice(i, i + columns).map((leaf) => ({ leaf })), "row"));
  return line(rows, "column");
}
