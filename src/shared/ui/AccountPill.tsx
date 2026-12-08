import { useEffect, useRef, useState } from "react";
import { en } from "../i18n/en";
import { useFlow } from "../../app/store";

/** 07 §5.9, B35: guest by default; signing in only adds a name. */
export function AccountPill() {
  const account = useFlow((s) => s.account);
  const signIn = useFlow((s) => s.signIn);
  const cancelSignIn = useFlow((s) => s.cancelSignIn);
  const signOut = useFlow((s) => s.signOut);
  const copySignInLink = useFlow((s) => s.copySignInLink);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);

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

  switch (account.state) {
    case "guest":
      return (
        <button className="acct" onClick={() => void signIn()}>
          {en.account.signIn}
        </button>
      );
    case "signing_in":
      return (
        <div className="acct-wait" role="status">
          <span className="acct off">{en.account.signingIn}</span>
          {!account.browser_opened && (
            <button className="link" onClick={() => void copySignInLink()}>
              {en.account.copyLink}
            </button>
          )}
          <button className="link" onClick={() => void cancelSignIn()}>
            {en.account.cancel}
          </button>
        </div>
      );
    case "unavailable":
      return (
        <span className="acct off" tabIndex={0} title={en.account.unavailableHint} aria-description={en.account.unavailableHint}>
          {en.account.unavailable}
        </span>
      );
    case "signed_in":
      return (
        <div className="acct-box" ref={box}>
          <button className="acct" aria-haspopup="menu" aria-expanded={open} aria-label={en.account.menu(account.handle)} onClick={() => setOpen(!open)}>
            <span className="av" aria-hidden="true">
              {account.handle.charAt(0).toUpperCase()}
            </span>
            @{account.handle}
          </button>
          {open && (
            <div className="pop" role="menu">
              <div className="who">{account.display_name || `@${account.handle}`}</div>
              <div className="mute pop-sub">{account.offline ? en.account.offline : en.account.signedInWith}</div>
              <div className="row">
                <button
                  className="link"
                  role="menuitem"
                  autoFocus
                  onClick={() => {
                    setOpen(false);
                    void signOut();
                  }}
                >
                  {en.account.signOut}
                </button>
              </div>
            </div>
          )}
        </div>
      );
  }
}
