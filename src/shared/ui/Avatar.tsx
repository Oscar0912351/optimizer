import { useState } from "react";
import type { AccountStatus_Serialize } from "../bindings";
import { Mark } from "./icons";

type SignedIn = Extract<AccountStatus_Serialize, { state: "signed_in" }>;
type Size = "sm" | "md" | "lg";

/** FNV-1a over the handle as a hue, so the colour is the one OSSI Central shows (`src/redesign/lib/avatar.ts`). */
function hue(seed: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < seed.length; i += 1) {
    hash ^= seed.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return Math.abs(hash) % 360;
}

/** Central's picture for an account without one: up to two initials of the handle on its colour. */
export function initialsPicture(handle: string): string {
  const seed = handle.trim();
  const h = hue(seed);
  const letters = seed.replace(/[^a-zA-Z0-9]+/g, "").slice(0, 2).toUpperCase() || "?";
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">` +
    `<rect width="64" height="64" rx="32" fill="hsl(${h} 42% 22%)"/>` +
    `<text x="32" y="33" fill="hsl(${h} 70% 78%)" font-family="system-ui,sans-serif" ` +
    `font-size="26" font-weight="600" text-anchor="middle" dominant-baseline="central">${letters}</text>` +
    `</svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

/** The account's picture (B53): the one OSSI Central has, or Central's initials. */
export function Avatar({ account, size }: { account: SignedIn; size: Size }) {
  const [broken, setBroken] = useState<string | null>(null);
  const picture = account.avatar?.startsWith("data:image/") && account.avatar !== broken ? account.avatar : null;
  return (
    <img
      className={`av ${size}`}
      src={picture ?? initialsPicture(account.handle)}
      alt=""
      draggable={false}
      onError={() => picture && setBroken(picture)}
    />
  );
}

/** Where the picture stands while there is no account: guest, waiting or unavailable. */
export function NoAvatar({ size, busy, lit }: { size: Exclude<Size, "sm">; busy?: boolean; lit?: boolean }) {
  return (
    <span className={lit ? `av ${size} ph lit` : `av ${size} ph`} aria-hidden="true">
      {busy ? <i className={size === "lg" ? "spin big" : "spin"} /> : <Mark size={size === "lg" ? 30 : 18} />}
    </span>
  );
}
