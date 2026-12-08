import { useEffect, useState } from "react";
import type { History_Serialize, RunSummary_Serialize } from "../../shared/bindings";
import { longDate, planName } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { useFlow } from "../../app/store";
import { errorText } from "../blocked/Failed";
import { Report } from "../report/Report";
import "./History.css";

/** 07 §6: skeleton lines only when an answer takes longer than 250 ms. */
function Loading({ label }: { label: string }) {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setShown(true), 250);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <div className="loading" aria-busy="true" aria-label={label}>
      {shown && (
        <>
          <div className="skel w70" />
          <div className="skel" />
          <div className="skel w45" />
        </>
      )}
    </div>
  );
}

function stateText(run: RunSummary_Serialize, history: History_Serialize): string {
  const owned = history.owned[run.id];
  if (run.undone > 0 && !owned) return en.history.states.undone;
  return en.history.states[run.state];
}

/** 07 §5.8: every run, newest first, and undo of everything. */
export function History() {
  const history = useFlow((s) => s.history);
  const loadHistory = useFlow((s) => s.loadHistory);
  const openHistoryRun = useFlow((s) => s.openHistoryRun);
  const closeHistoryRun = useFlow((s) => s.closeHistoryRun);
  const askUndo = useFlow((s) => s.askUndo);
  const openTab = useFlow((s) => s.openTab);
  const open = history.open;

  if (open) {
    if (open.report) return <Report report={open.report} view={open.view} context="history" />;
    return (
      <main className="screen hist screen-enter">
        {open.error ? (
          <div className="err-panel hist-err" role="alert">
            <b>{en.errors.title}</b>
            <p className="mono">{errorText(open.error)}</p>
            <button className="btn btn-2 btn-s" onClick={closeHistoryRun}>
              {en.report.backToHistory}
            </button>
          </div>
        ) : (
          <Loading label={en.report.loading} />
        )}
      </main>
    );
  }

  const data = history.data;
  const owned = data ? Object.values(data.owned).filter((o) => o !== undefined) : [];
  const undoable = owned.reduce((n, o) => n + o.undoable.length, 0);
  const irreversible = owned.reduce((n, o) => n + o.irreversible.length, 0);
  return (
    <main className="screen hist screen-enter">
      <div className="hist-h">
        <h1 className="disp">{en.history.title}</h1>
        <button className="btn btn-2 btn-s num" disabled={undoable === 0} onClick={() => void askUndo(null)}>
          {undoable > 0 ? en.history.undoAllCount(undoable) : en.history.undoAll}
        </button>
      </div>
      {history.error ? (
        <div className="err-panel hist-err" role="alert">
          <b>{en.errors.title}</b>
          <p className="mono">{errorText(history.error)}</p>
          <button className="btn btn-2 btn-s" onClick={() => void loadHistory()}>
            {en.common.retry}
          </button>
        </div>
      ) : !data ? (
        <Loading label={en.history.loading} />
      ) : data.runs.length === 0 ? (
        <div className="empty">
          <h2>{en.history.emptyTitle}</h2>
          <p>{en.history.emptyBody}</p>
          <div>
            <button className="btn btn-1" onClick={() => void openTab("optimize")}>
              {en.history.goToOptimize}
            </button>
          </div>
        </div>
      ) : (
        <>
          <ul className="runs scroll">
            {data.runs.map((run) => (
              <li key={run.id}>
                <button aria-label={en.history.open(planName(run.plan), longDate(run.started_at))} onClick={() => void openHistoryRun(run.id)}>
                  <span className="p">{planName(run.plan)}</span>
                  <span className="s num">{longDate(run.started_at)}</span>
                  <span className="s num">{en.history.applied(run.applied, run.reverted)}</span>
                  <span className="s">{stateText(run, data)}</span>
                  <span className="caret" aria-hidden="true" />
                </button>
              </li>
            ))}
          </ul>
          {undoable + irreversible > 0 && <p className="hist-note num">{en.history.note(undoable, irreversible)}</p>}
        </>
      )}
    </main>
  );
}
