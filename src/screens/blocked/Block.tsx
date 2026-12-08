import type { ReactNode } from "react";
import { en } from "../../shared/i18n/en";
import "./Blocked.css";

type Props = {
  eyebrow?: string;
  title: string;
  body: string;
  detail?: string;
  actions: ReactNode;
  base?: ReactNode;
};

/** The layout every blocking and failure screen shares (07 §5.1). */
export function Block({ eyebrow = en.blocked.cannotContinue, title, body, detail, actions, base }: Props) {
  return (
    <main className="screen block screen-enter" role="alert">
      <p className="eyebrow">{eyebrow}</p>
      <h1 className="disp">{title}</h1>
      <p className="body">{body}</p>
      {detail && <p className="detail mono">{detail}</p>}
      <div className="act">{actions}</div>
      {base && <div className="base-line">{base}</div>}
    </main>
  );
}
