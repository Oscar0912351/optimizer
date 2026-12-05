export const en = {
  common: {
    unknown: "—",
  },
  app: {
    name: "OSSI Optimizer",
    version: (version: string) => `Version ${version}`,
    versionError: "Couldn't read the app version.",
  },
} as const;
