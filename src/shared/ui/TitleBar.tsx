import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { en } from "../i18n/en";
import { AccountPill } from "./AccountPill";
import { Mark } from "./icons";
import { useFlow, BUSY } from "../../app/store";
import type { Tab } from "../../app/store";

type Props = {
  /** The pages show only once the app may run (07 §2). */
  tabs: boolean;
  /** Null on the sign-in screen, which is no tab. */
  tab: Tab | null;
  /** The account pill is hidden on the sign-in screen itself. */
  pill: boolean;
  /** No switching while the engine scans, measures or applies (07 §2). */
  disabled: boolean;
  onTab: (tab: Tab) => void;
};

const TABS: { tab: Tab; label: string; title: string }[] = [
  { tab: "optimize", label: en.app.navOptimize, title: en.shortcuts.optimize },
  { tab: "history", label: en.app.navHistory, title: en.shortcuts.history },
  { tab: "pc", label: en.app.navPc, title: en.shortcuts.pc },
  { tab: "settings", label: en.app.navSettings, title: en.shortcuts.settings },
];

function windowCall(action: () => Promise<void>, what: string) {
  action().catch((error: unknown) => console.error(`window ${what} failed`, error));
}

/** 08 §7.2: a calm pill in the title bar while an update downloads or is
    ready. Never during a scan, measurement or apply, and never while a run
    waits — the install is refused in Rust then anyway. */
function UpdatePill() {
  const update = useFlow((s) => s.update);
  const updatePct = useFlow((s) => s.updatePct);
  const installUpdate = useFlow((s) => s.installUpdate);
  const checkUpdate = useFlow((s) => s.checkUpdate);
  const setNotesOpen = useFlow((s) => s.setUpdateNotesOpen);
  const updateBusy = useFlow((s) => s.updateBusy);
  const openTab = useFlow((s) => s.openTab);
  const screen = useFlow((s) => s.screen);

  if (!update || BUSY.includes(screen.name) || screen.name === "waiting") return null;
  const hasNotes = (update.pending?.length ?? 0) > 0;

  if (update.state === "ready") {
    return (
      <button
        className="upill is-ready"
        title={en.update.restartTitle}
        disabled={updateBusy !== null}
        onClick={() => void installUpdate()}
      >
        <i className="dot" aria-hidden="true" />
        {updateBusy === "install" ? en.update.installing : en.update.restart}
      </button>
    );
  }
  if (update.state === "downloading" || update.state === "available") {
    return (
      <button className="upill is-loading" onClick={() => (hasNotes ? setNotesOpen(true) : void openTab("settings"))}>
        <i className="spin" aria-hidden="true" />
        {updatePct !== null ? `${updatePct} %` : en.update.downloadingShort}
      </button>
    );
  }
  if (update.state === "failed") {
    return (
      <button className="upill is-failed" title={en.update.failedTitle} onClick={() => void checkUpdate()}>
        {en.update.failed}
      </button>
    );
  }
  return null;
}

/** 07b §10.1: the brand, one glass capsule for the pages, the account and the window buttons. */
export function TitleBar({ tabs, tab, pill, disabled, onTab }: Props) {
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
        <Mark />
        {en.app.shortName}
      </div>
      {tabs && (
        <nav className="nav glass" aria-label="Main">
          {TABS.map((item) => (
            <button key={item.tab} aria-current={tab === item.tab ? "page" : undefined} disabled={disabled} title={item.title} onClick={() => onTab(item.tab)}>
              {item.label}
            </button>
          ))}
        </nav>
      )}
      <div className="bar-r" data-tauri-drag-region>
        {tabs && pill && <UpdatePill />}
        {tabs && pill && <AccountPill />}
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
