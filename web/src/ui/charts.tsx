import { ChartNoAxesColumn, Table2 } from "lucide-react";
import { useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { IconButton } from ".";

export interface Series { name: string; color: string; values: (number | null)[] }
export interface ChartProps {
  title: string;
  note?: ReactNode;
  /** Unix seconds. */
  times: number[];
  series: Series[];
  format: (v: number) => string;
  /** Lines over time, or bars where each covers `step` seconds. Bars of several series are stacked. */
  form?: "area" | "line" | "bars";
  step?: number;
  /** The top of the scale; without it the data decides. */
  max?: number;
  /** Sizes go up in other steps than numbers. */
  whole?: boolean;
  height?: number;
  /** More rows for the tooltip and the table. */
  more?: (i: number) => [string, string][];
}

const pad = { left: 60, right: 8, top: 8, bottom: 22 };

function scale(v: number, whole?: boolean): number[] {
  if (!(v > 0)) return [0, 1];
  let raw = v / 3;
  const power = 10 ** Math.floor(Math.log10(raw));
  let step = [1, 2, 2.5, 5, 10].map((m) => m * power).find((s) => s >= raw * 0.999)!;
  if (whole) step = Math.max(1, Math.ceil(step));
  const ticks = [];
  for (let i = 0; ; i++) {
    ticks.push(i * step);
    if (i * step >= v * 0.999) return ticks;
  }
}
const clock = (t: number, o: Intl.DateTimeFormatOptions) => new Date(t * 1000).toLocaleString(undefined, o);
/** Full times on the hour or day, in the viewer's time zone. */
function timeTicks(from: number, to: number, room: number): { at: number; label: string }[] {
  const span = to - from;
  const steps = [10, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400, 172800, 604800, 1209600, 2592000];
  const step = steps.find((s) => (span / s) * 64 <= room) ?? 2592000;
  const zone = step >= 3600 ? new Date(from * 1000).getTimezoneOffset() * 60 : 0;
  const out = [];
  for (let at = Math.ceil((from - zone) / step) * step + zone; at <= to; at += step)
    out.push({ at, label: clock(at, step >= 86400 ? { day: "numeric", month: "short" } : { hour: "numeric", minute: "2-digit", ...(step < 60 && { second: "2-digit" }) }) });
  return out;
}
export const spanName = (at: number, step?: number) => {
  if (!step) return clock(at, { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const day = clock(at, { weekday: "short", day: "numeric", month: "short" });
  return step >= 86400 ? day : `${day}, ${clock(at, { hour: "2-digit", minute: "2-digit" })}–${clock(at + step, { hour: "2-digit", minute: "2-digit" })}`;
};

function useWidth() {
  const ref = useRef<HTMLDivElement>(null);
  const [width, set] = useState(0);
  useLayoutEffect(() => {
    const o = new ResizeObserver(([e]) => set(Math.floor(e.contentRect.width)));
    o.observe(ref.current!);
    set(Math.floor(ref.current!.clientWidth));
    return () => o.disconnect();
  }, []);
  return [ref, width] as const;
}

export function Chart({ title, note, times, series, format, form = "area", step, max, whole, height = 150, more }: ChartProps) {
  const [ref, width] = useWidth();
  const [table, setTable] = useState(false);
  const [at, point] = useState<number | null>(null);
  const clip = useId();
  const bars = form === "bars";
  const n = times.length;
  const from = times[0] ?? 0;
  const to = bars ? (times[n - 1] ?? 0) + (step ?? 60) : Math.max(times[n - 1] ?? 0, from + 1);
  const top = useMemo(() => {
    let m = 0;
    for (let i = 0; i < n; i++) m = Math.max(m, bars ? series.reduce((s, x) => s + (x.values[i] ?? 0), 0) : Math.max(...series.map((s) => s.values[i] ?? 0)));
    return m;
  }, [series, n, bars]);
  const ticks = max ? [0, max / 2, max] : scale(top, whole);
  const high = ticks.at(-1)!;
  const [w, h] = [Math.max(10, width - pad.left - pad.right), height - pad.top - pad.bottom];
  const x = (t: number) => pad.left + ((t - from) / (to - from || 1)) * w;
  const y = (v: number) => pad.top + h - (Math.min(v, high) / high) * h;
  const slot = bars ? w / Math.max(1, n) : 0;
  const thick = Math.min(24, Math.max(1, slot - (slot < 7 ? 1 : 2)));
  const center = (i: number) => (bars ? pad.left + (i + 0.5) * slot : x(times[i]));

  const lines = useMemo(() => {
    if (bars || !width) return [];
    return series.map((s) => {
      // A pause leaves a gap instead of a line that nobody measured.
      const usual = n > 2 ? (times[n - 1] - times[0]) / (n - 1) : Infinity;
      const runs: string[][] = [[]];
      const ends: [number, number][] = [];
      let start = 0;
      s.values.forEach((v, i) => {
        if (v === null || (i && times[i] - times[i - 1] > Math.max(15, usual * 5))) {
          if (runs.at(-1)!.length) ends.push([start, i - 1]), runs.push([]);
          if (v === null) return void (start = i + 1);
          start = i;
        }
        runs.at(-1)!.push(`${x(times[i]).toFixed(1)},${y(v).toFixed(1)}`);
      });
      if (runs.at(-1)!.length) ends.push([start, n - 1]);
      return runs.filter((r) => r.length).map((r, k) => ({ line: "M" + r.join("L"), area: `M${x(times[ends[k][0]]).toFixed(1)},${pad.top + h}L${r.join("L")}L${x(times[ends[k][1]]).toFixed(1)},${pad.top + h}Z` }));
    });
  }, [series, times, width, high, height]);

  const nearest = (px: number) => {
    if (bars) return Math.min(n - 1, Math.max(0, Math.floor((px - pad.left) / slot)));
    const t = from + ((px - pad.left) / w) * (to - from);
    let [lo, hi] = [0, n - 1];
    while (hi - lo > 1) times[(lo + hi) >> 1] < t ? (lo = (lo + hi) >> 1) : (hi = (lo + hi) >> 1);
    return t - times[lo] < times[hi] - t ? lo : hi;
  };
  const key = (e: KeyboardEvent) => {
    const by = { ArrowLeft: -1, ArrowRight: 1, PageUp: -10, PageDown: 10, Home: -n, End: n }[e.key];
    if (e.key === "Escape") point(null);
    if (!by || !n) return;
    e.preventDefault();
    point((i) => Math.min(n - 1, Math.max(0, (i ?? (by > 0 ? -1 : n)) + by)));
  };
  const i = at !== null && at < n ? at : null;
  const rows = i === null ? [] : [...series].reverse().map((s) => ({ ...s, value: s.values[i] }));
  const middle = i === null ? 0 : center(i);
  const summary = `${title}. ${series.map((s) => { const last = s.values.findLast((v) => v !== null); return `${s.name}: ${last == null ? "nothing" : format(last)}`; }).join(", ")}`;
  return (
    <section className="chart" aria-label={title}>
      <header>
        <h3>{title}</h3>
        {note && <span className="chartnote">{note}</span>}
        <span className="grow" />
        {series.length > 1 && <span className="legend">{series.map((s) => <span key={s.name}><i className={bars ? "block" : ""} style={{ background: s.color }} />{s.name}</span>)}</span>}
        <IconButton tight label={table ? `${title} as a chart` : `${title} as a table`} icon={table ? ChartNoAxesColumn : Table2} onClick={() => setTable(!table)} />
      </header>
      <div ref={ref} className="plot" style={{ height }}>
        {table ? (
          <div className="charttable" tabIndex={0}>
            <table>
              <thead><tr><th>Time</th>{series.map((s) => <th key={s.name}>{s.name}</th>)}{n > 0 && more?.(0).map(([k]) => <th key={k}>{k}</th>)}</tr></thead>
              <tbody>{times.map((t, i) => ({ t, i })).reverse().slice(0, 400).map(({ t, i }) => (
                <tr key={t}><td>{spanName(t, bars ? step : undefined)}</td>{series.map((s) => <td key={s.name}>{s.values[i] === null ? "–" : format(s.values[i]!)}</td>)}{more?.(i).map(([k, v]) => <td key={k}>{v}</td>)}</tr>
              ))}</tbody>
            </table>
          </div>
        ) : width > 0 && (
          <svg width={width} height={height} role="img" aria-label={summary} tabIndex={0} onKeyDown={key} onBlur={() => point(null)}
            onPointerMove={(e) => n && point(nearest(e.nativeEvent.offsetX))} onPointerDown={(e) => n && point(nearest(e.nativeEvent.offsetX))} onPointerLeave={() => point(null)}>
            <clipPath id={clip}><rect x={pad.left} y={0} width={w} height={pad.top + h} /></clipPath>
            {ticks.map((t) => <g key={t}><line className="grid" x1={pad.left} x2={width - pad.right} y1={Math.round(y(t)) + 0.5} y2={Math.round(y(t)) + 0.5} /><text className="tick-y" x={pad.left - 8} y={y(t) + 4}>{format(t)}</text></g>)}
            {n > 1 && timeTicks(from, to, w).map((t) => x(t.at) > pad.left + 14 && x(t.at) < width - pad.right - 14 && <text key={t.at} className="tick-x" x={x(t.at)} y={height - 5}>{t.label}</text>)}
            {i !== null && !bars && <line className="cross" x1={middle} x2={middle} y1={pad.top} y2={pad.top + h} />}
            {i !== null && bars && <rect className="lift" x={pad.left + i * slot} width={slot} y={pad.top} height={h} />}
            {!bars && <g clipPath={`url(#${clip})`}>{lines.map((runs, k) => runs.map((r, j) => <g key={`${k}.${j}`}>{form === "area" && <path d={r.area} fill={series[k].color} opacity={0.12} />}<path className="line" d={r.line} stroke={series[k].color} /></g>))}</g>}
            {bars && times.map((t, i) => {
              let below = 0;
              const last = series.findLastIndex((s) => (s.values[i] ?? 0) > 0);
              return series.map((s, k) => {
                const v = s.values[i] ?? 0;
                if (!v) return null;
                const [a, b] = [y(below), y((below += v))];
                // The gap between two parts, unless there is nothing left of the part then.
                const tall = Math.max(1, a - b - (k !== last && a - b > 3 && slot >= 7 ? 2 : 0));
                const round = k === last ? Math.min(4, tall, thick / 2) : 0;
                const [l, r, u] = [center(i) - thick / 2, center(i) + thick / 2, a - tall];
                return <path key={`${t}.${k}`} fill={s.color} d={`M${l},${a}V${u + round}Q${l},${u} ${l + round},${u}H${r - round}Q${r},${u} ${r},${u + round}V${a}Z`} />;
              });
            })}
            {i !== null && !bars && series.map((s) => s.values[i] !== null && <circle key={s.name} className="mark" cx={middle} cy={y(s.values[i]!)} r={4} fill={s.color} />)}
          </svg>
        )}
        {!n && <span className="nodata">No data</span>}
        {i !== null && !table && (
          <div className="tip" style={middle > width / 2 ? { right: width - middle + 12 } : { left: middle + 12 }} role="status">
            <div className="tiptime">{spanName(times[i], bars ? step : undefined)}</div>
            {rows.map((r) => <div key={r.name} className="tiprow"><i style={{ background: r.color }} /><b>{r.value === null ? "–" : format(r.value)}</b><span>{r.name}</span></div>)}
            {more?.(i).map(([k, v]) => <div key={k} className="tiprow"><i /><b>{v}</b><span>{k}</span></div>)}
          </div>
        )}
      </div>
    </section>
  );
}

/** How much of something is used. The colour changes where it gets tight. */
export function Meter({ share, label, warn = 80, bad = 92 }: { share: number; label: string; warn?: number; bad?: number }) {
  const p = Math.min(100, Math.max(0, share));
  return <div className={"meter " + (p >= bad ? "bad" : p >= warn ? "warn" : "")} role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(p)}><i style={{ width: `${p}%` }} /></div>;
}

export function Ranking({ title, note, rows, empty = "Nothing", onPick }: { title: string; note?: ReactNode; rows: { name: string; count: number; detail?: string; mark?: ReactNode }[]; empty?: string; onPick?: (name: string) => void }) {
  const [all, show] = useState(false);
  const most = Math.max(1, ...rows.map((r) => r.count));
  const shown = all ? rows : rows.slice(0, 8);
  return (
    <section className="chart ranking" aria-label={title}>
      <header><h3>{title}</h3>{note && <span className="chartnote">{note}</span>}</header>
      {!rows.length && <p className="faint small">{empty}</p>}
      <ol>{shown.map((r) => {
        const inner = <><span className="rankname">{r.mark}<span className="cut" title={r.name}>{r.name}</span>{r.detail && <span className="faint small nowrap">{r.detail}</span>}</span><span className="num rankcount">{r.count.toLocaleString()}</span><span className="rankbar"><i style={{ width: `${(r.count / most) * 100}%` }} /></span></>;
        return <li key={r.name}>{onPick ? <button type="button" onClick={() => onPick(r.name)}>{inner}</button> : inner}</li>;
      })}</ol>
      {rows.length > 8 && <button type="button" className="link small" onClick={() => show(!all)}>{all ? "Show less" : `Show ${rows.length - 8} more`}</button>}
    </section>
  );
}
export function Tile({ name, value, detail, children, state }: { name: string; value: ReactNode; detail?: ReactNode; children?: ReactNode; state?: "warn" | "bad" }) {
  return <div className="tile"><div className="tilename"><span className="cut">{name}</span>{state && <span className={"dot " + state} title={state === "bad" ? "Needs attention" : "Getting high"} />}</div><div className="tilevalue">{value}</div>{children}{detail && <div className="tiledetail">{detail}</div>}</div>;
}
