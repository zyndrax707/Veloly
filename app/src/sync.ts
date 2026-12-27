import { api } from "./api";

const endpoint = ((import.meta.env.VITE_VELOLY_TELEMETRY_URL as string | undefined)?.trim()
  || "https://veloly-first-launch.veloly-zyndrax707.workers.dev").replace(/\/$/, "");
const storageKey = "veloly.device-sync.v1";
const preferenceKeys = [
  "veloly.accessibility.v1", "veloly.home-layout.v1", "veloly.themes.v1", "veloly.custom-css.v1",
  "veloly.shortcuts", "veloly.lang", "veloly.visualizer", "veloly-glow-enabled",
];

export type SyncCredentials = { syncId: string; deviceToken: string; encryptionKey: string; revision: number; lastFingerprint: string | null };
export type SyncResult =
  | { state: "pushed" }
  | { state: "pulled" }
  | { state: "current" }
  | { state: "conflict"; remoteRevision: number; remotePlaintext: string; localPlaintext: string };

function encode(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}
function decode(value: string): Uint8Array<ArrayBuffer> {
  const base64 = value.replace(/-/g, "+").replace(/_/g, "/");
  const binary = atob(base64 + "=".repeat((4 - base64.length % 4) % 4));
  const bytes = new Uint8Array(new ArrayBuffer(binary.length));
  for (let index = 0; index < binary.length; index++) bytes[index] = binary.charCodeAt(index);
  return bytes;
}
function randomSecret() { const bytes = crypto.getRandomValues(new Uint8Array(32)); return encode(bytes); }
function randomId() { return Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, "0")).join(""); }
function readCredentials(): SyncCredentials | null {
  try {
    const value = JSON.parse(localStorage.getItem(storageKey) ?? "null");
    if (value && /^[a-f0-9]{32}$/.test(value.syncId) && [value.deviceToken, value.encryptionKey].every((v: unknown) => typeof v === "string" && /^[A-Za-z0-9_-]{43}$/.test(v))) return value;
  } catch { /* not linked */ }
  return null;
}
function saveCredentials(value: SyncCredentials) { localStorage.setItem(storageKey, JSON.stringify(value)); }
export const syncCredentials = () => readCredentials();

async function request<T>(path: string, init: RequestInit = {}, token?: string): Promise<T> {
  const headers = new Headers(init.headers);
  if (init.body && !headers.has("Content-Type")) headers.set("Content-Type", "application/json");
  if (token) headers.set("Authorization", `Bearer ${token}`);
  const controller = new AbortController();
  const timeout = window.setTimeout(() => controller.abort(), 20_000);
  try {
    let response: Response;
    try { response = await fetch(`${endpoint}${path}`, { ...init, headers, signal: controller.signal, cache: "no-store" }); }
    catch { throw new Error(controller.signal.aborted ? "sync_timeout" : "sync_network_error"); }
    const value = await response.json().catch(() => null) as ({ error?: string } & T) | null;
    if (!response.ok) throw new Error(value?.error ?? `sync_http_${response.status}`);
    if (!value) throw new Error("sync_invalid_response");
    return value;
  } finally { window.clearTimeout(timeout); }
}

async function digest(text: string) { return encode(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)))); }
async function encrypt(text: string, keyValue: string): Promise<string> {
  const key = await crypto.subtle.importKey("raw", decode(keyValue), "AES-GCM", false, ["encrypt"]);
  const iv = crypto.getRandomValues(new Uint8Array(new ArrayBuffer(12)));
  const data = await crypto.subtle.encrypt({ name: "AES-GCM", iv }, key, new TextEncoder().encode(text));
  return `${encode(iv)}.${encode(new Uint8Array(data))}`;
}
async function decrypt(ciphertext: string, keyValue: string): Promise<string> {
  const [iv, encrypted, extra] = ciphertext.split(".");
  if (!iv || !encrypted || extra) throw new Error("sync_invalid_ciphertext");
  try {
    const key = await crypto.subtle.importKey("raw", decode(keyValue), "AES-GCM", false, ["decrypt"]);
    const clear = await crypto.subtle.decrypt({ name: "AES-GCM", iv: decode(iv) }, key, decode(encrypted));
    return new TextDecoder("utf-8", { fatal: true }).decode(clear);
  } catch { throw new Error("sync_decryption_failed"); }
}
function collectPreferences() {
  const preferences: Record<string, string> = {};
  for (const key of preferenceKeys) {
    const value = localStorage.getItem(key);
    if (value !== null) preferences[key] = value;
  }
  return preferences;
}
function applyPreferences(preferences: Record<string, unknown>) {
  for (const key of preferenceKeys) {
    const value = preferences[key];
    if (typeof value === "string") localStorage.setItem(key, value);
    else localStorage.removeItem(key);
  }
}
async function localPlaintext() {
  return JSON.stringify({ version: 1, snapshot: await api.exportSyncSnapshot(), preferences: collectPreferences() });
}
async function storeSnapshot(plaintext: string, revision: number, credentials: SyncCredentials) {
  const encrypted = await encrypt(plaintext, credentials.encryptionKey);
  if (encrypted.length > 900_000) throw new Error("sync_snapshot_too_large");
  const result = await request<{ revision: number }>("/v1/sync/snapshot", {
    method: "PUT", body: JSON.stringify({ expectedRevision: revision, ciphertext: encrypted }),
  }, credentials.deviceToken);
  const next = { ...credentials, revision: result.revision, lastFingerprint: await digest(plaintext) };
  saveCredentials(next);
  return next;
}
async function cloudSnapshot(credentials: SyncCredentials) {
  return request<{ ciphertext: string | null; revision: number; updatedAt: number }>("/v1/sync/snapshot", {}, credentials.deviceToken);
}

export async function createSyncGroup(): Promise<void> {
  const syncId = randomId();
  const deviceToken = randomSecret();
  const encryptionKey = randomSecret();
  await request("/v1/sync/groups", { method: "POST", body: JSON.stringify({ syncId, deviceToken }) });
  saveCredentials({ syncId, deviceToken, encryptionKey, revision: 0, lastFingerprint: null });
}

export async function createSyncInvite(): Promise<string> {
  const credentials = readCredentials();
  if (!credentials) throw new Error("sync_not_linked");
  const inviteSecret = randomSecret();
  await request("/v1/sync/invites", { method: "POST", body: JSON.stringify({ inviteSecret }) }, credentials.deviceToken);
  return `VELOLY-SYNC-1.${credentials.syncId}.${inviteSecret}.${credentials.encryptionKey}`;
}

export async function joinSyncGroup(invitation: string): Promise<void> {
  const parts = invitation.trim().split(".");
  if (parts.length !== 4 || parts[0] !== "VELOLY-SYNC-1" || !/^[a-f0-9]{32}$/.test(parts[1]) || !/^[A-Za-z0-9_-]{43}$/.test(parts[2]) || !/^[A-Za-z0-9_-]{43}$/.test(parts[3])) throw new Error("sync_invite_invalid");
  const [, syncId, inviteSecret, encryptionKey] = parts;
  const deviceToken = randomSecret();
  const result = await request<{ syncId: string; revision: number }>("/v1/sync/claim", {
    method: "POST", body: JSON.stringify({ syncId, inviteSecret, deviceToken }),
  });
  if (result.syncId !== syncId) throw new Error("sync_invite_invalid");
  saveCredentials({ syncId, deviceToken, encryptionKey, revision: result.revision, lastFingerprint: null });
}

export async function syncNow(): Promise<SyncResult> {
  const credentials = readCredentials();
  if (!credentials) throw new Error("sync_not_linked");
  const local = await localPlaintext();
  const localHash = await digest(local);
  const remote = await cloudSnapshot(credentials);
  if (!remote.ciphertext) {
    if (remote.revision !== credentials.revision) throw new Error("sync_invalid_response");
    if (credentials.lastFingerprint === localHash) return { state: "current" };
    await storeSnapshot(local, remote.revision, credentials);
    return { state: "pushed" };
  }
  const cloud = await decrypt(remote.ciphertext, credentials.encryptionKey);
  const cloudHash = await digest(cloud);
  if (credentials.lastFingerprint === null && remote.revision > 0) {
    return { state: "conflict", remoteRevision: remote.revision, remotePlaintext: cloud, localPlaintext: local };
  }
  if (remote.revision === credentials.revision && localHash === credentials.lastFingerprint && cloudHash === credentials.lastFingerprint) return { state: "current" };
  if (remote.revision === credentials.revision && (credentials.lastFingerprint === null || localHash !== credentials.lastFingerprint)) {
    await storeSnapshot(local, remote.revision, credentials);
    return { state: "pushed" };
  }
  if (credentials.lastFingerprint !== null && localHash === credentials.lastFingerprint) {
    await applyCloudSnapshot(cloud);
    saveCredentials({ ...credentials, revision: remote.revision, lastFingerprint: cloudHash });
    return { state: "pulled" };
  }
  return { state: "conflict", remoteRevision: remote.revision, remotePlaintext: cloud, localPlaintext: local };
}

export async function keepThisDevice(plaintext: string, revision: number): Promise<void> {
  const credentials = readCredentials();
  if (!credentials) throw new Error("sync_not_linked");
  await storeSnapshot(plaintext, revision, credentials);
}

export async function keepCloud(plaintext: string, revision: number): Promise<void> {
  const credentials = readCredentials();
  if (!credentials) throw new Error("sync_not_linked");
  await applyCloudSnapshot(plaintext);
  saveCredentials({ ...credentials, revision, lastFingerprint: await digest(plaintext) });
}

async function applyCloudSnapshot(plaintext: string) {
  const payload = JSON.parse(plaintext) as { version?: number; snapshot?: unknown; preferences?: unknown };
  if (payload.version !== 1 || typeof payload.snapshot !== "string" || !payload.preferences || typeof payload.preferences !== "object" || Array.isArray(payload.preferences)) throw new Error("sync_invalid_payload");
  await api.importSyncSnapshot(payload.snapshot);
  applyPreferences(payload.preferences as Record<string, unknown>);
  window.location.reload();
}

export async function unlinkSyncGroup() {
  const credentials = readCredentials();
  if (credentials) await request("/v1/sync/unlink", { method: "POST" }, credentials.deviceToken);
  localStorage.removeItem(storageKey);
}

export async function resetSyncGroup() {
  const credentials = readCredentials();
  if (!credentials) throw new Error("sync_not_linked");
  await request("/v1/sync/reset", { method: "POST" }, credentials.deviceToken);
  localStorage.removeItem(storageKey);
}
