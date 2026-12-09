/** The few icons the design uses (07b §10). All are decoration beside text. */

const line = { fill: "none", stroke: "currentColor", strokeLinecap: "round", strokeLinejoin: "round" } as const;

export function Arrow() {
  return (
    <svg width="17" height="17" viewBox="0 0 16 16" aria-hidden="true">
      <path d="M3 8h10M9 4l4 4-4 4" {...line} strokeWidth="1.9" />
    </svg>
  );
}

export function Check({ size = 14 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" aria-hidden="true">
      <path d="M3.5 8.6l3 3 6-7" {...line} strokeWidth="1.9" />
    </svg>
  );
}

export function Clock() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">
      <circle cx="8" cy="8" r="6" {...line} strokeWidth="1.6" />
      <path d="M8 4.8V8l2.2 1.6" {...line} strokeWidth="1.6" />
    </svg>
  );
}

export function Chevron() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">
      <path d="M6 3.5L10.5 8 6 12.5" {...line} strokeWidth="1.8" />
    </svg>
  );
}

/** The OSSI Optimizer mark: a ring and its centre. */
export function Mark({ size = 18 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 20 20" aria-hidden="true">
      <circle cx="10" cy="10" r="7.6" fill="none" stroke="currentColor" strokeWidth="2.2" />
      <circle cx="10" cy="10" r="2.5" fill="currentColor" />
    </svg>
  );
}

export function Stop() {
  return (
    <svg width="30" height="30" viewBox="0 0 20 20" aria-hidden="true">
      <circle cx="10" cy="10" r="7.6" fill="none" stroke="currentColor" strokeWidth="2.2" />
      <path d="M10 6v4.6" {...line} strokeWidth="2.2" />
      <circle cx="10" cy="13.6" r="1.25" fill="currentColor" />
    </svg>
  );
}
