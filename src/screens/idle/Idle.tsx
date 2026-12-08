import type { OsInfo, RunSummary_Serialize } from "../../shared/bindings";
import { shortDate, windowsBuild, windowsName } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { useFlow } from "../../app/store";
import "./Idle.css";

type Props = { os: OsInfo; last: RunSummary_Serialize | null };

/** 07 §5.2 */
export function Idle({ os, last }: Props) {
  const scanThisPc = useFlow((s) => s.scanThisPc);
  const openHistoryRun = useFlow((s) => s.openHistoryRun);
  const account = useFlow((s) => s.account);
  return (
    <main className="screen idle screen-enter">
      <h1 className="disp">
        {en.idle.title[0]}
        <br />
        {en.idle.title[1]}
      </h1>
      <p className="lede">{en.idle.body}</p>
      <div className="act">
        <button className="btn btn-1" onClick={() => void scanThisPc()}>
          {en.idle.cta}
        </button>
        <span className="meta">{en.idle.meta}</span>
      </div>
      <div className="base-line">
        {last ? (
          <span className="num">
            {en.idle.lastRun} <b>{last.plan === "optimized" ? en.plans.optimized : en.plans.allIn}</b> ·{" "}
            {shortDate(last.started_at)} · {en.idle.applied(last.applied)}
            {last.state === "interrupted" && ` · ${en.idle.interrupted}`}
          </span>
        ) : (
          <span className="num">
            {windowsName(os)} · {windowsBuild(os)}
          </span>
        )}
        {last ? (
          <button className="link" onClick={() => void openHistoryRun(last.id)}>
            {en.recovered.viewReport}
          </button>
        ) : (
          <span>{account.state === "signed_in" ? `@${account.handle}` : en.app.guest}</span>
        )}
      </div>
    </main>
  );
}
