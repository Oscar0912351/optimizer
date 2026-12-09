import type { ReactNode } from "react";
import { Under } from "../../shared/ui/parts";

type Props = {
  title: string;
  body?: string;
  /** The engine's own words, a path or a code, shown in full. */
  detail?: string;
  actions: ReactNode;
  base?: ReactNode;
};

/** What every blocking and failure screen puts under the dial (07 §5.1, 07b §10.2). */
export function Block({ title, body, detail, actions, base }: Props) {
  return (
    <Under main alert>
      <h1 className="ttl">{title}</h1>
      {body && <p className="hint wide">{body}</p>}
      {detail && <p className="mono">{detail}</p>}
      <div className="acts">{actions}</div>
      {base && <p className="last num">{base}</p>}
    </Under>
  );
}
