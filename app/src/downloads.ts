// État réactif des morceaux téléchargés 100 % en local pour écoute hors ligne.
import { createSignal } from "solid-js";
import { api, coverUrl, DOWNLOADED_PLAYLIST_ID, type Collection, type DownloadedEntry, type Track } from "./api";
import { dismissToast, notify, notifyRich } from "./collection";
import { userError } from "./error-message";
import { t as tr } from "./i18n";

const [downloadedMap, setDownloadedMap] = createSignal<Record<string, string>>({});
const [downloadingSet, setDownloadingSet] = createSignal<Set<string>>(new Set());
let onLibraryChanged: (() => Promise<void> | void) | null = null;
let onCollectionChanged: ((c: Collection) => void) | null = null;
let onOpenPlaylist: ((id: string) => void) | null = null;
let listenerStarted = false;

function applyEntries(entries: DownloadedEntry[]) {
  const next: Record<string, string> = {};
  for (const entry of entries) next[entry.trackId] = entry.path;
  setDownloadedMap(next);
}

export function setDownloadsLibraryHook(hook: (() => Promise<void> | void) | null) {
  onLibraryChanged = hook;
}

export function setDownloadsCollectionHook(hook: ((c: Collection) => void) | null) {
  onCollectionChanged = hook;
}

export function setDownloadsOpenPlaylistHook(hook: ((id: string) => void) | null) {
  onOpenPlaylist = hook;
}

export async function loadDownloads() {
  if (!listenerStarted) {
    listenerStarted = true;
    void api.onDownloads(applyEntries).catch(() => {});
  }
  try {
    applyEntries(await api.listDownloads());
  } catch {
    // Non-blocking: download state simply starts empty if unavailable.
  }
}

export const isLocalTrack = (track: Track | null | undefined) =>
  !!track && (track.source === "local" || track.location.kind === "file");

export const isDownloaded = (track: Track | null | undefined) =>
  !!track && (isLocalTrack(track) || track.id in downloadedMap());

export const isDownloading = (track: Track | null | undefined) =>
  !!track && downloadingSet().has(track.id);

export const canDownload = (track: Track | null | undefined) =>
  !!track && !isLocalTrack(track) && (track.source !== "jamendo" || track.downloadAllowed !== false);

function showOfflineReadyToast(localTrack: Track, originalTrack: Track) {
  notifyRich({
    kind: "info",
    title: tr.downloadReadyTitle,
    text: tr.downloadReadyDesc,
    cover: coverUrl(localTrack) ?? coverUrl(originalTrack),
    action: onOpenPlaylist
      ? {
          label: tr.openPlaylist,
          onClick: () => {
            dismissToast();
            onOpenPlaylist?.(DOWNLOADED_PLAYLIST_ID);
          },
        }
      : undefined,
  });
}

export async function downloadTrack(track: Track) {
  if (!canDownload(track) || isDownloading(track)) return;
  if (track.id in downloadedMap()) {
    notify(tr.alreadyDownloaded);
    return;
  }

  setDownloadingSet((prev) => {
    const next = new Set(prev);
    next.add(track.id);
    return next;
  });
  notify(tr.downloadingTrack(track.title));

  try {
    const result = await api.downloadTrack(track);
    setDownloadedMap((prev) => ({ ...prev, [result.entry.trackId]: result.entry.path }));
    onCollectionChanged?.(result.collection);
    await onLibraryChanged?.();
    showOfflineReadyToast(result.track, track);
  } catch (error) {
    const msg = String(error);
    if (msg.includes("already in progress")) return;
    notify(tr.downloadFailed(userError(error)), "error");
  } finally {
    setDownloadingSet((prev) => {
      const next = new Set(prev);
      next.delete(track.id);
      return next;
    });
  }
}

export async function removeDownloadedTrack(track: Track) {
  if (!track || !(track.id in downloadedMap())) return;
  try {
    const removed = await api.removeDownload(track.id);
    if (!removed) return;
    setDownloadedMap((prev) => {
      const next = { ...prev };
      delete next[track.id];
      return next;
    });
    await onLibraryChanged?.();
    notify(tr.downloadRemoved(track.title));
  } catch (error) {
    notify(userError(error), "error");
  }
}
