import { useEffect, useId, useState, type FormEvent, type HTMLAttributes, type ReactNode } from "react";
import type { Provider, SignInStep_Serialize } from "../../shared/bindings";
import { en } from "../../shared/i18n/en";
import { Avatar, NoAvatar } from "../../shared/ui/Avatar";
import { Arrow, Check, Discord, Eye, GitHub, Google } from "../../shared/ui/icons";
import { useFlow } from "../../app/store";

const PROVIDERS: { id: Provider; name: string; icon: ReactNode }[] = [
  { id: "google", name: "Google", icon: <Google /> },
  { id: "discord", name: "Discord", icon: <Discord /> },
  { id: "github", name: "GitHub", icon: <GitHub /> },
];

const providerName = (id: Provider) => PROVIDERS.find((p) => p.id === id)?.name ?? id;

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

type View =
  | { name: "sign_in" }
  | { name: "create" }
  | { name: "verify"; email: string }
  | { name: "two_factor"; backup: boolean }
  | { name: "terms" };

type Problem = { text: string; browser?: boolean };

type CardProps = {
  picture?: ReactNode;
  title: string;
  sub?: string;
  hint?: string;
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
        {hint && (
          <p className="hint" role={status ? "status" : undefined}>
            {hint}
          </p>
        )}
        {children}
      </section>
    </main>
  );
}

type FieldProps = {
  label: string;
  value: string;
  onChange: (value: string) => void;
  type?: string;
  autoComplete?: string;
  autoFocus?: boolean;
  maxLength?: number;
  inputMode?: HTMLAttributes<HTMLInputElement>["inputMode"];
  className?: string;
};

function Field({ label, onChange, className, ...input }: FieldProps) {
  return (
    <label className={className ? `field ${className}` : "field"}>
      <span>{label}</span>
      <input {...input} spellCheck={false} autoCapitalize="none" onChange={(e) => onChange(e.target.value)} />
    </label>
  );
}

function PasswordField(props: Omit<FieldProps, "type" | "className">) {
  const [shown, setShown] = useState(false);
  return (
    <div className="field-wrap">
      <Field {...props} type={shown ? "text" : "password"} className="secret" />
      <button
        type="button"
        className="eye"
        aria-label={shown ? en.signin.hidePassword : en.signin.showPassword}
        aria-pressed={shown}
        onClick={() => setShown(!shown)}
      >
        <Eye off={shown} />
      </button>
    </div>
  );
}

/**
 * B55: sign in or create an account in the app itself, with email and
 * password or straight through Google, Discord or GitHub in the browser.
 * The password goes to Rust and on to Central only; Rust keeps it while
 * Central asks for the emailed code or the terms.
 */
function Credentials() {
  const t = en.signin;
  const signIn = useFlow((s) => s.signIn);
  const close = useFlow((s) => s.closeAccount);
  const openExternal = useFlow((s) => s.openExternal);
  const passwordSignIn = useFlow((s) => s.passwordSignIn);
  const createAccount = useFlow((s) => s.createAccount);
  const verifyEmail = useFlow((s) => s.verifyEmail);
  const resendCode = useFlow((s) => s.resendCode);
  const acceptTerms = useFlow((s) => s.acceptTerms);
  const twoFactor = useFlow((s) => s.twoFactor);
  const cancel = useFlow((s) => s.cancelPasswordSignIn);
  const agreeId = useId();

  const [view, setView] = useState<View>({ name: "sign_in" });
  const [username, setUsername] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [agreed, setAgreed] = useState(false);
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  // A sign-in that waits for a code, the terms or 2FA ends with the screen.
  useEffect(() => cancel, [cancel]);

  const go = (next: View) => {
    setView(next);
    setProblem(null);
    setNotice(null);
    setCode("");
  };

  const back = () => {
    cancel();
    go({ name: "sign_in" });
  };

  const take = (step: SignInStep_Serialize) => {
    switch (step.step) {
      case "done":
        setPassword("");
        return;
      case "verify_email":
        go({ name: "verify", email: step.email });
        return;
      case "two_factor":
        setPassword("");
        go({ name: "two_factor", backup: false });
        return;
      case "accept_terms":
        go({ name: "terms" });
        return;
      case "failed": {
        if (step.reason === "expired") go({ name: "sign_in" });
        if (step.reason === "wrong_code") setCode("");
        const own = step.reason === "invalid" || step.reason === "too_many_attempts";
        setProblem({ text: own && step.message ? step.message : t.errors[step.reason], browser: step.reason === "finish_in_browser" });
      }
    }
  };

  const run = async (call: () => Promise<SignInStep_Serialize>) => {
    if (busy) return;
    setBusy(true);
    setProblem(null);
    setNotice(null);
    take(await call());
    setBusy(false);
  };

  /** The first rule that fails is shown, and nothing is sent. */
  const valid = (...rules: [boolean, string][]) => {
    const broken = rules.find(([ok]) => !ok);
    if (broken) setProblem({ text: broken[1] });
    return !broken;
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    switch (view.name) {
      case "sign_in":
        if (valid([EMAIL.test(email.trim()), t.invalidEmail])) void run(() => passwordSignIn(email, password));
        return;
      case "create":
        if (valid([username.trim().length >= 3, t.shortUsername], [EMAIL.test(email.trim()), t.invalidEmail], [password.length >= 8, t.shortPassword])) {
          void run(() => createAccount(username, email, password, agreed));
        }
        return;
      case "verify":
        void run(() => verifyEmail(code));
        return;
      case "two_factor":
        void run(() => twoFactor(code, view.backup));
        return;
      case "terms":
        void run(acceptTerms);
    }
  };

  /** Six digits send themselves; a backup code is sent with the button. */
  const typeCode = (value: string) => {
    const backup = view.name === "two_factor" && view.backup;
    const next = backup ? value.trim().slice(0, 16) : value.replace(/\D/g, "").slice(0, 6);
    setCode(next);
    if (!backup && next.length === 6) void run(() => (view.name === "verify" ? verifyEmail(next) : twoFactor(next, false)));
  };

  const resend = async () => {
    setProblem(null);
    setNotice(null);
    if (await resendCode()) setNotice(t.resent);
    else setProblem({ text: t.resendFailed });
  };

  const providers = (create: boolean) => (
    <>
      <div className="providers">
        {PROVIDERS.map((p) => (
          <button key={p.id} type="button" className="provider" aria-label={t.with(p.name)} title={t.with(p.name)} disabled={busy} onClick={() => void signIn(create, p.id)}>
            {p.icon}
            <span>{p.name}</span>
          </button>
        ))}
      </div>
      <p className="or">{t.or}</p>
    </>
  );

  const feedback = (
    <>
      {problem && (
        <p className="auth-error" role="alert">
          {problem.text}
          {problem.browser && (
            <>
              {" "}
              <button type="button" className="link" onClick={() => void signIn(false)}>
                {t.inBrowser}
              </button>
            </>
          )}
        </p>
      )}
      {notice && (
        <p className="auth-note" role="status">
          {notice}
        </p>
      )}
    </>
  );

  const cta = (label: string, working: string, disabled = false) => (
    <button className="cta" type="submit" disabled={busy || disabled}>
      {busy ? (
        <>
          <i className="spin" /> {working}
        </>
      ) : (
        <>
          {label} <Arrow />
        </>
      )}
    </button>
  );

  const legal = (
    <>
      <button type="button" className="link" onClick={() => void openExternal({ target: "terms" })}>
        {t.terms}
      </button>{" "}
      {t.and}{" "}
      <button type="button" className="link" onClick={() => void openExternal({ target: "privacy" })}>
        {t.privacy}
      </button>
    </>
  );

  switch (view.name) {
    case "sign_in":
      return (
        <Card key="sign_in" title={t.title} hint={t.hint}>
          {providers(false)}
          <form className="auth-form" onSubmit={submit} noValidate>
            <Field label={t.email} type="email" value={email} onChange={setEmail} autoComplete="username" autoFocus maxLength={128} />
            <PasswordField label={t.password} value={password} onChange={setPassword} autoComplete="current-password" maxLength={256} />
            <button type="button" className="link forgot" onClick={() => void openExternal({ target: "forgot_password" })}>
              {t.forgot}
            </button>
            {feedback}
            {cta(t.signIn, t.signingIn, !email || !password)}
          </form>
          <p className="auth-switch">
            {t.noAccount}{" "}
            <button className="link" disabled={busy} onClick={() => go({ name: "create" })}>
              {t.create}
            </button>
          </p>
          <button className="link below" onClick={close}>
            {t.guest}
          </button>
        </Card>
      );
    case "create":
      return (
        <Card key="create" title={t.createTitle}>
          {providers(true)}
          <form className="auth-form" onSubmit={submit} noValidate>
            <Field label={t.username} value={username} onChange={setUsername} autoComplete="username" autoFocus maxLength={32} />
            <Field label={t.email} type="email" value={email} onChange={setEmail} autoComplete="email" maxLength={128} />
            <PasswordField label={t.password} value={password} onChange={setPassword} autoComplete="new-password" maxLength={256} />
            <div className="agree">
              <input id={agreeId} type="checkbox" checked={agreed} onChange={(e) => setAgreed(e.target.checked)} aria-label={`${t.agree} ${t.terms} ${t.and} ${t.privacy}`} />
              <span>
                <label htmlFor={agreeId}>{t.agree}</label> {legal}
              </span>
            </div>
            {feedback}
            {cta(t.create, t.creating, !username || !email || !password || !agreed)}
          </form>
          <p className="auth-switch">
            {t.haveAccount}{" "}
            <button className="link" disabled={busy} onClick={() => go({ name: "sign_in" })}>
              {t.signIn}
            </button>
          </p>
          <button className="link below" onClick={close}>
            {t.guest}
          </button>
        </Card>
      );
    case "verify":
      return (
        <Card key="verify" title={t.verifyTitle} hint={t.verifyBody(view.email)}>
          <form className="auth-form" onSubmit={submit} noValidate>
            <Field className="code" label={t.code} value={code} onChange={typeCode} inputMode="numeric" autoComplete="one-time-code" autoFocus maxLength={6} />
            {feedback}
            {cta(t.confirm, t.confirming, code.length < 6)}
          </form>
          <div className="auth-links">
            <button className="link" disabled={busy} onClick={() => void resend()}>
              {t.resend}
            </button>
            <button className="link" disabled={busy} onClick={back}>
              {t.back}
            </button>
          </div>
        </Card>
      );
    case "two_factor":
      return (
        <Card key={view.backup ? "backup" : "two_factor"} title={t.twoFactorTitle} hint={view.backup ? t.backupBody : t.twoFactorBody}>
          <form className="auth-form" onSubmit={submit} noValidate>
            <Field
              className={view.backup ? "code backup" : "code"}
              label={view.backup ? t.backupCode : t.code}
              value={code}
              onChange={typeCode}
              inputMode={view.backup ? "text" : "numeric"}
              autoComplete="one-time-code"
              autoFocus
              maxLength={view.backup ? 16 : 6}
            />
            {feedback}
            {cta(t.verify, t.confirming, code.length < 6)}
          </form>
          <div className="auth-links">
            <button className="link" disabled={busy} onClick={() => go({ name: "two_factor", backup: !view.backup })}>
              {view.backup ? t.useApp : t.useBackup}
            </button>
            <button className="link" disabled={busy} onClick={back}>
              {t.back}
            </button>
          </div>
        </Card>
      );
    case "terms":
      return (
        <Card key="terms" title={t.termsTitle} hint={t.termsBody}>
          <p className="auth-legal">{legal}</p>
          <form className="auth-form" onSubmit={submit} noValidate>
            {feedback}
            {cta(t.accept, t.signingIn)}
          </form>
          <button className="link below" disabled={busy} onClick={back}>
            {t.back}
          </button>
        </Card>
      );
  }
}

/**
 * Plan 11 §1 (B44, B54, B55): sign in, create an account or go on as guest,
 * on a card without the dial.
 */
export function SignIn() {
  const account = useFlow((s) => s.account);
  const cancelSignIn = useFlow((s) => s.cancelSignIn);
  const copySignInLink = useFlow((s) => s.copySignInLink);
  const signOut = useFlow((s) => s.signOut);
  const close = useFlow((s) => s.closeAccount);
  const t = en.signin;

  switch (account.state) {
    case "guest":
      return <Credentials />;
    case "signing_in": {
      const hint = !account.browser_opened ? t.notOpened : account.provider ? t.openedWith(providerName(account.provider)) : t.opened;
      return (
        <Card picture={<NoAvatar size="lg" busy />} title={en.account.signingIn} hint={hint} status>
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
    }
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
