import type { ReactNode } from "react";
import { en } from "../../shared/i18n/en";
import { Avatar, NoAvatar } from "../../shared/ui/Avatar";
import { Arrow, Check } from "../../shared/ui/icons";
import { useFlow } from "../../app/store";

type CardProps = {
  picture: ReactNode;
  title: string;
  sub?: string;
  hint: string;
  /** The hint is announced when it changes. */
  status?: boolean;
  children: ReactNode;
};

function Card({ picture, title, sub, hint, status, children }: CardProps) {
  return (
    <main className="auth">
      <section className="auth-card glass" aria-labelledby="auth-title">
        {picture}
        <h1 id="auth-title">{title}</h1>
        {sub && <p className="auth-sub">{sub}</p>}
        <p className="hint" role={status ? "status" : undefined}>
          {hint}
        </p>
        {children}
      </section>
    </main>
  );
}

/**
 * Plan 11 §1 (B44, B54): sign in, create an account or go on as guest, on a
 * card without the dial. Both buttons open OSSI Central in the user's own
 * browser; the app never sees a password (08 §2).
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
        <Card picture={<NoAvatar size="lg" lit />} title={t.title} hint={t.hint}>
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
        </Card>
      );
    case "signing_in":
      return (
        <Card picture={<NoAvatar size="lg" busy />} title={en.account.signingIn} hint={account.browser_opened ? t.opened : t.notOpened} status>
          <div className="acts">
            <button className="btn glass lg" onClick={() => void copySignInLink()}>
              {en.account.copyLink}
            </button>
            <button className="btn glass lg" onClick={() => void cancelSignIn()}>
              {en.account.cancel}
            </button>
          </div>
        </Card>
      );
    case "signed_in": {
      const how = account.offline ? en.account.offline : en.account.signedInWith;
      const picture = (
        <span className="auth-pic">
          <Avatar account={account} size="lg" />
          <span className="auth-ok">
            <Check size={13} />
          </span>
        </span>
      );
      return (
        <Card
          picture={picture}
          title={account.display_name || `@${account.handle}`}
          sub={account.display_name ? `@${account.handle} · ${how}` : how}
          hint={t.signedInHint}
          status
        >
          <div className="acts">
            <button className="cta" onClick={close}>
              {en.common.continue} <Arrow />
            </button>
          </div>
          <button className="link below" onClick={() => void signOut()}>
            {en.account.signOut}
          </button>
        </Card>
      );
    }
    case "unavailable":
      return (
        <Card picture={<NoAvatar size="lg" />} title={en.account.unavailable} hint={en.account.unavailableHint}>
          <div className="acts">
            <button className="btn glass lg" onClick={close}>
              {t.guest}
            </button>
          </div>
        </Card>
      );
  }
}
