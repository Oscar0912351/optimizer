import { useEffect, useRef, useState } from "react";
import { en } from "../i18n/en";
import { useFlow } from "../../app/store";

/** 07 §5.9, B44: guest by default; `Sign in` opens the sign-in screen (plan 11 §1). */
export function AccountPill() {
  const account = useFlow((s) => s.account);
  const openAccount = useFlow((s) => s.openAccount);
  const cancelSignIn = useFlow((s) => s.cancelSignIn);
  const signOut = useFlow((s) => s.signOut);
  const copySignInLink = useFlow((s) => s.copySignInLink);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const hasMenu = account.state === "signing_in" || account.state === "signed_in";

  useEffect(() => {
    if (!open) return;
    const close = (event: MouseEvent | KeyboardEvent) => {
      if (event instanceof KeyboardEvent ? event.key === "Escape" : !box.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", close);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", close);
    };
  }, [open]);

  const shown = open && hasMenu;
  const act = (run: () => Promise<void>) => () => {
    setOpen(false);
    void run();
  };

  switch (account.state) {
    case "guest":
      return (
        <div className="acct-box">
          <button className="acct" onClick={openAccount}>
            {en.account.signIn}
          </button>
        </div>
      );
    case "unavailable":
      return (
        <div className="acct-box">
          <span className="acct na" tabIndex={0} title={en.account.unavailableHint} aria-description={en.account.unavailableHint}>
            {en.account.unavailable}
          </span>
        </div>
      );
    case "signing_in":
      return (
        <div className="acct-box" ref={box}>
          <button className="acct" aria-haspopup="menu" aria-expanded={shown} onClick={() => setOpen(!open)}>
            <i className="spin" aria-hidden="true" />
            <span role="status">{en.account.signingIn}</span>
          </button>
          {shown && (
            <div className="pop glass solid" role="menu">
              <div className="pop-h">
                <b>{en.account.signingIn}</b>
                <span>{en.account.signingInBody}</span>
              </div>
              <button role="menuitem" autoFocus onClick={act(copySignInLink)}>
                {en.account.copyLink}
              </button>
              <button role="menuitem" onClick={act(cancelSignIn)}>
                {en.account.cancel}
              </button>
            </div>
          )}
        </div>
      );
    case "signed_in":
      return (
        <div className="acct-box" ref={box}>
          <button className="acct" aria-haspopup="menu" aria-expanded={shown} aria-label={en.account.menu(account.handle)} onClick={() => setOpen(!open)}>
            <span className="av" aria-hidden="true">
              {account.handle.charAt(0).toUpperCase()}
            </span>
            <span>@{account.handle}</span>
          </button>
          {shown && (
            <div className="pop glass solid" role="menu">
              <div className="pop-h">
                <b>{account.display_name || `@${account.handle}`}</b>
                <span>
                  {account.display_name ? `@${account.handle} · ` : ""}
                  {account.offline ? en.account.offline : en.account.signedInWith}
                </span>
              </div>
              <button role="menuitem" autoFocus onClick={act(signOut)}>
                {en.account.signOut}
              </button>
            </div>
          )}
        </div>
      );
  }
}
