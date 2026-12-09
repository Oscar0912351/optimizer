import type { PlanKind } from "../../shared/bindings";
import { en, tweakTitle } from "../../shared/i18n/en";
import { Avatar, NoAvatar } from "../../shared/ui/Avatar";
import { ErrorFlag, Group, Loading, Segmented, Sheet, Switch } from "../../shared/ui/parts";
import { useFlow } from "../../app/store";

const t = en.settings;

const PLANS: { value: PlanKind; label: string }[] = [
  { value: "optimized", label: en.plans.optimized },
  { value: "all_in", label: en.plans.allIn },
];

/** A deselection is a tweak, or one startup app as `<tweak>/<entry>` (B27). */
function excludedTitle(id: string): string {
  const [tweak = id, ...entry] = id.split("/");
  return entry.length > 0 ? `${tweakTitle(tweak)} · ${entry.join("/")}` : tweakTitle(tweak);
}

function AccountRows() {
  const account = useFlow((s) => s.account);
  const openAccount = useFlow((s) => s.openAccount);
  const cancelSignIn = useFlow((s) => s.cancelSignIn);
  const signOut = useFlow((s) => s.signOut);
  const openExternal = useFlow((s) => s.openExternal);

  switch (account.state) {
    case "guest":
      return (
        <div className="row me">
          <NoAvatar size="md" />
          <span className="t">{t.guest}</span>
          <span className="b">{t.guestBody}</span>
          <button className="mini end" onClick={openAccount}>
            {en.account.signIn}
          </button>
        </div>
      );
    case "signing_in":
      return (
        <div className="row me">
          <NoAvatar size="md" busy />
          <span className="t" role="status">
            {en.account.signingIn}
          </span>
          <span className="b">{en.account.signingInBody}</span>
          <button className="mini end" onClick={() => void cancelSignIn()}>
            {en.account.cancel}
          </button>
        </div>
      );
    case "signed_in":
      return (
        <>
          <div className="row me">
            <Avatar account={account} size="md" />
            <span className="t">{account.display_name || `@${account.handle}`}</span>
            <span className="b">
              {account.display_name ? `@${account.handle} · ` : ""}
              {account.offline ? en.account.offline : en.account.signedInWith}
            </span>
            <button className="mini end" onClick={() => void signOut()}>
              {en.account.signOut}
            </button>
          </div>
          <div className="row">
            <span className="t">{t.manage}</span>
            <span className="b">{t.manageBody}</span>
            <button className="mini end" onClick={() => void openExternal({ target: "account" })}>
              {t.open}
            </button>
          </div>
        </>
      );
    case "unavailable":
      return (
        <div className="row me q">
          <NoAvatar size="md" />
          <span className="t">{en.account.unavailable}</span>
          <span className="b">{en.account.unavailableHint}</span>
        </div>
      );
  }
}

function Deselected() {
  const excluded = useFlow((s) => s.excluded);
  const loadExcluded = useFlow((s) => s.loadExcluded);
  const includeAgain = useFlow((s) => s.includeAgain);
  const ids = excluded.ids;

  return (
    <>
      <Group title={t.deselected} note={ids && ids.length > 0 ? ids.length : undefined} />
      {excluded.error && (
        <ErrorFlag
          error={excluded.error}
          action={
            <button className="link" onClick={() => void loadExcluded()}>
              {en.common.retry}
            </button>
          }
        />
      )}
      {!ids && !excluded.error && <Loading label={t.loading} />}
      {ids?.length === 0 && (
        <div className="row one q">
          <span className="t">{t.deselectedEmpty}</span>
        </div>
      )}
      {ids?.map((id) => (
        <div className="row one" key={id}>
          <span className="t">{excludedTitle(id)}</span>
          <button className="mini end" disabled={excluded.saving} onClick={() => void includeAgain([id])}>
            {t.include}
          </button>
        </div>
      ))}
      {ids && ids.length > 1 && (
        <div className="row one all">
          <button className="link end" disabled={excluded.saving} onClick={() => void includeAgain(ids)}>
            {t.includeAll}
          </button>
        </div>
      )}
    </>
  );
}

/**
 * Plan 11 §3 (B48, B54): the few choices the app remembers, on one sheet
 * without the dial. Only what works today is here; every row acts at once and
 * is saved on this PC.
 */
export function Settings() {
  const prefs = useFlow((s) => s.prefs);
  const setPrefs = useFlow((s) => s.setPrefs);
  const version = useFlow((s) => s.version);
  const changes = useFlow((s) => Object.keys(s.catalog).length);
  const openExternal = useFlow((s) => s.openExternal);

  return (
    <Sheet title={t.title} sub={t.sub}>
      <div className="list plain">
        <Group title={t.account} />
        <AccountRows />

        <Group title={t.scan} />
        <div className="row">
          <span className="t" id="set-measure">
            {t.measure}
          </span>
          <span className="b">{t.measureBody}</span>
          <Switch on={prefs.measure} labelledBy="set-measure" onChange={(measure) => void setPrefs({ measure })} />
        </div>
        <div className="row">
          <span className="t">{t.firstPlan}</span>
          <span className="b">{t.firstPlanBody}</span>
          <div className="end">
            <Segmented small label={t.firstPlan} value={prefs.first_plan} options={PLANS} onChange={(first_plan) => void setPrefs({ first_plan })} />
          </div>
        </div>

        <Deselected />

        <Group title={t.about} />
        <div className="row one">
          <span className="t">{t.version}</span>
          <span className="tag num end">{version ?? en.common.dash}</span>
        </div>
        <div className="row one">
          <span className="t">{t.catalogue}</span>
          <span className="tag num end">{changes > 0 ? t.changes(changes) : en.common.dash}</span>
        </div>
        <div className="row">
          <span className="t">{t.source}</span>
          <span className="b">{t.sourceBody}</span>
          <button className="mini end" onClick={() => void openExternal({ target: "repository" })}>
            {t.open}
          </button>
        </div>
        <div className="row one">
          <span className="t">{t.terms}</span>
          <button className="mini end" onClick={() => void openExternal({ target: "terms" })}>
            {t.open}
          </button>
        </div>
        <div className="row one">
          <span className="t">{t.privacy}</span>
          <button className="mini end" onClick={() => void openExternal({ target: "privacy" })}>
            {t.open}
          </button>
        </div>
      </div>
    </Sheet>
  );
}
