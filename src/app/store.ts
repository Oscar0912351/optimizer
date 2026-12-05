import { create } from "zustand";
import { commands, type AppInfo } from "../shared/bindings";

type AppInfoState =
  | { status: "loading" }
  | { status: "ready"; info: AppInfo }
  | { status: "error"; message: string };

interface AppStore {
  appInfo: AppInfoState;
  loadAppInfo: () => Promise<void>;
}

export const useAppStore = create<AppStore>((set) => ({
  appInfo: { status: "loading" },
  loadAppInfo: async () => {
    try {
      set({ appInfo: { status: "ready", info: await commands.appInfo() } });
    } catch (error) {
      console.error("app_info failed", error);
      set({ appInfo: { status: "error", message: String(error) } });
    }
  },
}));
