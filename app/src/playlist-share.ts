import type { Track } from "./api";

// Partage des playlists : ne dépend pas d'une variable de build facultative. Celle-ci reste
// surchargeable pour les builds de développement ou les déploiements dérivés.
const configuredEndpoint = (import.meta.env.VITE_VELOLY_TELEMETRY_URL as string | undefined)?.trim();
const endpoint = (configuredEndpoint || "https://veloly-first-launch.veloly-zyndrax707.workers.dev").replace(/\/$/, "");

export type SharedPlaylistTrack = {
  source: "deezer" | "youtube" | "jamendo" | "metadata";
  remoteId: string | null;
  title: string;
  artist: string;
  album: string | null;
  duration: number | null;
};
export type SharedPlaylist = { name: string; owner: string; tracks: SharedPlaylistTrack[] };

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  if (!endpoint) throw new Error("service_unavailable");
  const headers = new Headers(init.headers);
  if (init.body && !headers.has("Content-Type")) headers.set("Content-Type", "application/json");
  const controller = new AbortController();
  const timeout = window.setTimeout(() => controller.abort(), 15_000);
  try {
    let response: Response;
    try {
      response = await fetch(`${endpoint}${path}`, { ...init, headers, cache: "no-store", redirect: "error", signal: controller.signal });
    } catch (error) {
      if (controller.signal.aborted) throw new Error("share_request_timeout");
      throw new Error("share_network_error", { cause: error });
    }
    const result = await response.json().catch(() => null) as (T & { error?: string }) | null;
    if (!response.ok) {
      if (result?.error) throw new Error(result.error);
      throw new Error(`share_http_error_${response.status}`);
    }
    if (!result || typeof result !== "object") throw new Error("share_invalid_response");
    return result;
  } finally {
    window.clearTimeout(timeout);
  }
}

export async function createPlaylistShareLink(name: string, tracks: Track[]): Promise<string> {
  const shareTracks: SharedPlaylistTrack[] = tracks.map((track) => {
    const remoteId = track.location.kind === "remote" ? track.location.remoteId : null;
    const canShareRemote = (track.source === "deezer" || track.source === "youtube" || track.source === "jamendo")
      && !!remoteId && remoteId.length <= 200;
    return {
      source: canShareRemote ? track.source as SharedPlaylistTrack["source"] : "metadata",
      remoteId: canShareRemote ? remoteId : null,
      title: track.title,
      artist: track.artist,
      album: track.album,
      duration: track.duration,
    };
  });
  const result = await request<{ url?: unknown }>("/v1/shared-playlists", {
    method: "POST",
    body: JSON.stringify({ name, tracks: shareTracks }),
  });
  if (typeof result.url !== "string") throw new Error("share_invalid_response");
  let sharedUrl: URL;
  try { sharedUrl = new URL(result.url); } catch { throw new Error("share_invalid_response"); }
  if (sharedUrl.origin !== new URL(endpoint).origin || !/^\/s\/[^/]+$/i.test(sharedUrl.pathname)) {
    throw new Error("share_invalid_response");
  }
  return sharedUrl.toString();
}

export async function fetchSharedPlaylist(url: string): Promise<SharedPlaylist | null> {
  if (!endpoint) return null;
  let parsed: URL;
  try { parsed = new URL(url); } catch { return null; }
  const looksLikeSharePath = parsed.pathname === "/s" || parsed.pathname.startsWith("/s/");
  if (parsed.origin !== new URL(endpoint).origin) {
    if (looksLikeSharePath) throw new Error("invalid_shared_playlist_link");
    return null;
  }
  if (!looksLikeSharePath) return null;
  const segment = parsed.pathname.startsWith("/s/") ? parsed.pathname.slice(3) : "";
  const match = /(?:^|-)([a-f0-9]{24})$/i.exec(segment);
  if (!match) throw new Error("invalid_shared_playlist_link");
  const result = await request<Partial<SharedPlaylist>>(`/v1/shared-playlists/${match[1]}`);
  if (typeof result.name !== "string" || !Array.isArray(result.tracks)) throw new Error("share_invalid_response");
  return { name: result.name, owner: typeof result.owner === "string" ? result.owner : "Veloly", tracks: result.tracks } as SharedPlaylist;
}
