// Generates the ed25519 key pair that signs updates (08 §5.3).
// The private key is written to %USERPROFILE%\.ossi-optimizer\update-signing-key.pem,
// outside the repository; it must never be committed. The public key is
// printed as hex and is embedded in src-tauri/src/update/mod.rs.
//
// Run once:  node scripts/generate-update-key.mjs
// Keep a backup of the private key. If it is lost, installed copies can never
// update again; a new key would have to be embedded and every user would
// install by hand once.

import { generateKeyPairSync } from "node:crypto";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const keyDir = join(homedir(), ".ossi-optimizer");
const keyPath = join(keyDir, "update-signing-key.pem");

if (existsSync(keyPath)) {
  console.error(`The key already exists: ${keyPath}`);
  console.error("Delete it only to rotate the key; installed copies could then not update.");
  process.exit(1);
}

mkdirSync(keyDir, { recursive: true });
const { publicKey, privateKey } = generateKeyPairSync("ed25519");
writeFileSync(keyPath, privateKey.export({ type: "pkcs8", format: "pem" }), { flag: "wx" });

// Ed25519 SPKI DER is a 12-byte prefix followed by the 32 raw key bytes.
const raw = Buffer.from(publicKey.export({ type: "spki", format: "der" })).subarray(-32);

console.log(`Private key written to: ${keyPath}`);
console.log("");
console.log("Public key (hex), embed it as UPDATE_PUBLIC_KEY_HEX:");
console.log(raw.toString("hex"));
