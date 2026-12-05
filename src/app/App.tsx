import { useEffect } from "react";
import { en } from "../shared/i18n/en";
import { useAppStore } from "./store";

export function App() {
  const appInfo = useAppStore((state) => state.appInfo);
  const loadAppInfo = useAppStore((state) => state.loadAppInfo);

  useEffect(() => {
    void loadAppInfo();
  }, [loadAppInfo]);

  return (
    <main className="stage">
      <h1 className="stage__name">{appInfo.status === "ready" ? appInfo.info.name : en.app.name}</h1>
      <p className="stage__version" role={appInfo.status === "error" ? "alert" : undefined}>
        {appInfo.status === "ready"
          ? en.app.version(appInfo.info.version)
          : appInfo.status === "error"
            ? en.app.versionError
            : en.app.version(en.common.unknown)}
      </p>
    </main>
  );
}
