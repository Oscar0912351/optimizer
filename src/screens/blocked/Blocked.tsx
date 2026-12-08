import { getCurrentWindow } from "@tauri-apps/api/window";
import type { StoreError, UnknownReason } from "../../shared/bindings";
import { windowsBuild, windowsName } from "../../shared/format";
import { en } from "../../shared/i18n/en";
import { useFlow, type Blocking } from "../../app/store";
import { Block } from "./Block";

function close() {
  getCurrentWindow()
    .close()
    .catch((error: unknown) => console.error("closing the window failed", error));
}

function storeDetail(error: StoreError): string {
  switch (error.error) {
    case "not_trusted":
      return `${error.path} · ${error.why}`;
    case "io":
      return `${error.path} · ${error.message}`;
    case "corrupt":
      return `${error.path} · ${error.message}`;
    default:
      return "";
  }
}

/** Why a value is unknown, as the engine says it (for support). */
function reasonText(reason: UnknownReason): string {
  return typeof reason === "string" ? reason.replace(/_/g, " ") : reason.failed;
}

/** 07 §5.1: one calm screen and one concrete action per blocking state. */
export function Blocked({ startup }: { startup: Blocking }) {
  const boot = useFlow((s) => s.boot);
  const closeButton = (
    <button className="btn btn-1" autoFocus onClick={close}>
      {en.common.close}
    </button>
  );
  const retryButton = (
    <button className="btn btn-1" autoFocus onClick={() => void boot()}>
      {en.common.retry}
    </button>
  );
  switch (startup.state) {
    case "version_unknown":
      return <Block title={en.blocked.versionUnknown} body={en.blocked.versionUnknownBody} detail={reasonText(startup.reason)} actions={closeButton} />;
    case "unsupported":
      return (
        <Block
          title={en.blocked.unsupported}
          body={en.blocked.unsupportedBody}
          detail={`${en.blocked.found}: ${windowsName(startup.os)} · ${windowsBuild(startup.os)} · ${startup.os.arch} · ${startup.os.product_type}`}
          actions={closeButton}
        />
      );
    case "not_elevated":
      return (
        <Block
          title={en.blocked.notElevated}
          body={en.blocked.notElevatedBody}
          actions={closeButton}
          base={
            <span className="num">
              {windowsName(startup.os)} · {windowsBuild(startup.os)}
            </span>
          }
        />
      );
    case "data_folder":
      return <Block title={en.blocked.dataFolder} body={en.blocked.dataFolderBody} detail={storeDetail(startup.error) || undefined} actions={<>{retryButton}<button className="link" onClick={close}>{en.common.close}</button></>} />;
    case "busy":
      return <Block title={en.blocked.busy} body={en.blocked.busyBody} actions={retryButton} />;
    case "recovery_failed":
      return <Block title={en.blocked.recoveryFailed} body={en.blocked.recoveryFailedBody} detail={startup.message} actions={<>{retryButton}<button className="link" onClick={close}>{en.common.close}</button></>} />;
  }
}
