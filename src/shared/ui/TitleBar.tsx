import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { en } from "../i18n/en";
import { AccountPill } from "./AccountPill";
import type { Tab } from "../../app/store";
import "./TitleBar.css";

type Props = {
  /** Tabs show only once the app may run (07 §2). */
  tabs: boolean;
  tab: Tab;
  /** No switching while the engine scans, measures or applies (07 §2). */
  disabled: boolean;
  onTab: (tab: Tab) => void;
};

function windowCall(action: () => Promise<void>, what: string) {
  action().catch((error: unknown) => console.error(`window ${what} failed`, error));
}

export function TitleBar({ tabs, tab, disabled, onTab }: Props) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWindow();
    let stop: (() => void) | undefined;
    const sync = () => {
      win.isMaximized().then(setMaximized, (error: unknown) => console.error("window state failed", error));
    };
    sync();
    win.onResized(sync).then(
      (unlisten) => {
        stop = unlisten;
      },
      (error: unknown) => console.error("window resize listener failed", error),
    );
    return () => stop?.();
  }, []);

  const win = getCurrentWindow();
  return (
    <header className="bar" data-tauri-drag-region>
      <div className="brand" data-tauri-drag-region>
        <span className="mark" aria-hidden="true" />
        {en.app.name}
      </div>
      {tabs && (
        <nav className="tabs" aria-label="Main">
          <button className="tab" aria-current={tab === "optimize" ? "page" : undefined} disabled={disabled} title={en.shortcuts.optimize} onClick={() => onTab("optimize")}>
            {en.app.navOptimize}
          </button>
          <button className="tab" aria-current={tab === "history" ? "page" : undefined} disabled={disabled} title={en.shortcuts.history} onClick={() => onTab("history")}>
            {en.app.navHistory}
          </button>
        </nav>
      )}
      <div className="bar-r" data-tauri-drag-region>
        {tabs && <AccountPill />}
        <div className="wcs">
          <button className="wc" aria-label={en.app.minimize} onClick={() => windowCall(() => win.minimize(), "minimize")}>
            <svg viewBox="0 0 10 10" aria-hidden="true">
              <path d="M0 5.5h10" />
            </svg>
          </button>
          <button
            className="wc"
            aria-label={maximized ? en.app.restore : en.app.maximize}
            onClick={() => windowCall(() => win.toggleMaximize(), "maximize")}
          >
            <svg viewBox="0 0 10 10" aria-hidden="true">
              {maximized ? (
                <>
                  <rect x=".5" y="2.5" width="7" height="7" />
                  <path d="M2.5 2.5V.5h7v7h-2" />
                </>
              ) : (
                <rect x=".5" y=".5" width="9" height="9" />
              )}
            </svg>
          </button>
          <button className="wc x" aria-label={en.app.closeWindow} onClick={() => windowCall(() => win.close(), "close")}>
            <svg viewBox="0 0 10 10" aria-hidden="true">
              <path d="M0 0l10 10M10 0L0 10" />
            </svg>
          </button>
        </div>
      </div>
    </header>
  );
}
