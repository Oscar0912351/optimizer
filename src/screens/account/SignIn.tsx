import { en } from "../../shared/i18n/en";
import { Arrow } from "../../shared/ui/icons";
import { Under } from "../../shared/ui/parts";
import { useFlow } from "../../app/store";

/**
 * Plan 11 §1 (B44): sign in, create an account or go on as guest. Both
 * buttons open OSSI Central in the user's own browser; the app never sees a
 * password (08 §2). The dial shows where the sign-in stands.
 */
export function SignIn() {
  const account = useFlow((s) => s.account);
  const signIn = useFlow((s) => s.signIn);
  const cancelSignIn = useFlow((s) => s.cancelSignIn);
  const copySignInLink = useFlow((s) => s.copySignInLink);
  const signOut = useFlow((s) => s.signOut);
  const close = useFlow((s) => s.closeAccount);
  const t = en.signin;

  switch (account.state) {
    case "guest":
      return (
        <Under main>
          <p className="hint wide">{t.hint}</p>
          <div className="acts">
            <button className="cta" onClick={() => void signIn(false)}>
              {t.signIn} <Arrow />
            </button>
            <button className="btn glass lg" onClick={() => void signIn(true)}>
              {t.create}
            </button>
          </div>
          <button className="link below" onClick={close}>
            {t.guest}
          </button>
        </Under>
      );
    case "signing_in":
      return (
        <Under main>
          <p className="hint wide" role="status">
            {account.browser_opened ? t.opened : t.notOpened}
          </p>
          <div className="acts">
            <button className="btn glass lg" onClick={() => void copySignInLink()}>
              {en.account.copyLink}
            </button>
            <button className="btn glass lg" onClick={() => void cancelSignIn()}>
              {en.account.cancel}
            </button>
          </div>
        </Under>
      );
    case "signed_in":
      return (
        <Under main>
          <p className="hint wide" role="status">
            {t.signedInHint(account.display_name || `@${account.handle}`)}
          </p>
          <button className="cta" onClick={close}>
            {en.common.continue} <Arrow />
          </button>
          <button className="link below" onClick={() => void signOut()}>
            {en.account.signOut}
          </button>
        </Under>
      );
    case "unavailable":
      return (
        <Under main>
          <p className="hint wide">{en.account.unavailableHint}</p>
          <button className="btn glass lg" onClick={close}>
            {t.guest}
          </button>
        </Under>
      );
  }
}
