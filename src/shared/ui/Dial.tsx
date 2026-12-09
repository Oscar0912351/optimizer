import { Arrow, Mark, Stop } from "./icons";

/** What one segment of the ring says (07b §10.1). */
export type Seg = "ember" | "red" | "ok" | "hot" | "wait" | "dim";

export type DialCenter =
  | { kind: "empty" }
  /** A count and what it counts. `long` is a word or a duration in place of a number. */
  | { kind: "count"; label?: string; value: string; unit?: string; long?: boolean }
  /** The dial is the button (start screen). */
  | { kind: "action"; title: string; meta: string; run: () => void }
  | { kind: "message"; icon?: "stop" | "mark"; title: string; meta?: string };

export interface DialModel {
  /** In the middle, to the left of the sheet, smaller above a blocking message, or faded out (B54). */
  layout: "center" | "side" | "alert" | "off";
  tone: "ember" | "quiet" | "dark" | "red" | "ok";
  /** One closed ring, or one segment per thing counted. */
  full?: "ember" | "red" | "ok";
  segs?: Seg[];
  /** The outer marks; `lit` of them glow while a measurement counts down. */
  ticks?: { total: number; lit: number };
  center: DialCenter;
  /** Read by screen readers in place of the ring. */
  label: string;
}

const R = 176;
const point = (r: number, deg: number) => {
  const t = (deg * Math.PI) / 180;
  return [(210 + r * Math.cos(t)).toFixed(2), (210 + r * Math.sin(t)).toFixed(2)] as const;
};

function arc(from: number, to: number): string {
  const [x0, y0] = point(R, from);
  const [x1, y1] = point(R, to);
  return `M${x0} ${y0}A${R} ${R} 0 ${to - from > 180 ? 1 : 0} 1 ${x1} ${y1}`;
}

/** At most this many segments; larger counts are drawn in proportion. */
const MAX_SEGS = 72;

function fitted(segs: Seg[]): Seg[] {
  if (segs.length <= MAX_SEGS) return segs;
  return Array.from({ length: MAX_SEGS }, (_, i) => segs[Math.floor((i * segs.length) / MAX_SEGS)] ?? "dim");
}

function Ring({ model }: { model: DialModel }) {
  const ticks = model.ticks ?? { total: 120, lit: 0 };
  const segs = fitted(model.segs ?? []);
  const step = segs.length > 0 ? 360 / segs.length : 0;
  const gap = Math.min(segs.length > 8 ? 5.5 : 4.5, step * 0.4);
  const arcs = segs.map((seg, i) => ({ seg, d: arc(-90 + i * step + gap / 2, -90 + (i + 1) * step - gap / 2) }));
  return (
    <svg className="ring" viewBox="0 0 420 420" aria-hidden="true">
      {Array.from({ length: ticks.total }, (_, i) => {
        const a = -90 + (i * 360) / ticks.total;
        const [x0, y0] = point(197, a);
        const [x1, y1] = point(206, a);
        return <line key={i} className={i < ticks.lit ? "tick lit" : "tick"} x1={x0} y1={y0} x2={x1} y2={y1} />;
      })}
      <g className="glow">
        {model.full && <circle className={`full c-${model.full}`} cx="210" cy="210" r={R} />}
        {arcs.map(({ seg, d }, i) => (seg === "dim" || seg === "wait" ? null : <path key={i} className={`arc c-${seg}`} d={d} />))}
      </g>
      {model.full && <circle className={`full c-${model.full}`} cx="210" cy="210" r={R} />}
      {arcs.map(({ seg, d }, i) => (
        <path key={i} className={`arc c-${seg}`} d={d} />
      ))}
    </svg>
  );
}

function Center({ center }: { center: DialCenter }) {
  switch (center.kind) {
    case "empty":
      return <div className="dc" />;
    case "count":
      return (
        <div className="dc">
          {center.label && <div className="k">{center.label}</div>}
          <div className={center.long ? "n long" : "n"}>{center.value}</div>
          {center.unit && <div className="u">{center.unit}</div>}
        </div>
      );
    case "action":
      return (
        <button className="dc" onClick={center.run}>
          <span className="ic">
            <Mark size={30} />
          </span>
          <span className="go">
            {center.title} <Arrow />
          </span>
          <span className="meta">{center.meta}</span>
        </button>
      );
    case "message":
      return (
        <div className="dc">
          {center.icon && (
            <span className="ic">
              {center.icon === "stop" ? <Stop /> : <Mark size={30} />}
            </span>
          )}
          <div className="go">{center.title}</div>
          {center.meta && <div className="meta">{center.meta}</div>}
        </div>
      );
  }
}

/**
 * The one instrument of the app (07b §10.1). It is rendered once and stays
 * mounted, so it glides between the middle and the left when the layout changes,
 * and fades out on the pages that stand without it.
 */
export function Dial({ model }: { model: DialModel }) {
  const off = model.layout === "off";
  return (
    <div className="dial" role={off ? undefined : "group"} aria-label={off ? undefined : model.label} aria-hidden={off || undefined} inert={off}>
      <Ring model={model} />
      <div className="disc" />
      <Center center={model.center} />
    </div>
  );
}
