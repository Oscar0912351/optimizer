import tseslint from "typescript-eslint";
import reactHooks from "eslint-plugin-react-hooks";

export default tseslint.config(
  {
    ignores: ["dist", "target", "src-tauri/target", "src-tauri/gen", "src/shared/bindings.ts", "plan", "design"],
  },
  {
    files: ["**/*.{ts,tsx}"],
    extends: [tseslint.configs.recommended],
    plugins: { "react-hooks": reactHooks },
    rules: {
      ...reactHooks.configs.recommended.rules,
      "no-restricted-globals": [
        "error",
        { name: "fetch", message: "The UI never calls the network. All traffic goes through Rust (plan 01 §7)." },
        { name: "localStorage", message: "System state lives in the engine, never in the UI (plan 01 §7, 07 §8)." },
        { name: "sessionStorage", message: "System state lives in the engine, never in the UI (plan 01 §7, 07 §8)." },
      ],
    },
  },
);
