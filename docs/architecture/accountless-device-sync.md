# Accountless device sync — implementation design

## Goal

Let one person link Veloly installs without usernames, passwords, email, or a public profile. The first release is an explicit, user-triggered sync. It must never silently replace a device's collection.

## Data and privacy boundary

- Sync the collection: playlists, liked tracks, favorite artists/albums, listening history, and viewed pages.
- Sync listening statistics from the separate `listens.jsonl` journal; this is required because the Stats page is not derived only from collection history.
- Sync portable preferences, but never a selected audio device, active playback session, cached media, or machine-specific folder paths.
- Never upload audio files, absolute paths, credentials, or service tokens.
- Keep each local library and its file permissions local. A playlist entry for a local file can be copied only as metadata; the receiving device must mark it unavailable until the user adds or relinks that file. This must be explicit in the UI.
- Encrypt the serialized snapshot in the client with AES-GCM before sending it. Cloudflare stores ciphertext and a revision only; the encryption key is never sent to the Worker.

## Link and authentication flow

1. A device creates a random sync-group ID, a random device token, and a random encryption key. It sends only the group ID and device token to the Worker; the Worker stores a hash of the token.
2. A linked device can create a short-lived, single-use invitation. The app copies a pairing string containing the group ID, invitation secret, and encryption key. The user transfers it to their other device without creating an account.
3. The second device pastes the invitation, creates its own device token, and claims the invitation. The Worker stores only hashes of secrets and marks the invitation used.
4. Both apps retain their own device token and the shared encryption key locally. A linked device can revoke the group; unlinking one install clears its local credentials.

Use a high-entropy pairing string, not a short numeric PIN: there is no account password or email recovery, and a low-entropy PIN would be guessable. Invitations expire quickly and are rate-limited. Pairing is deliberately manual in v1; QR scanning can follow after the mobile camera permission and deep-link flow are designed.

## Snapshot and conflict rules

- Snapshot uploads use a monotonically increasing server revision and compare-and-swap. A stale client cannot overwrite a newer revision.
- Save a local backup before applying a remote snapshot.
- If only the local copy changed since the last sync, upload it. If only the cloud copy changed, download it. If both changed, stop and ask whether to keep this device's data or restore the cloud copy. Do not silently use last-write-wins.
- A future merge action needs per-playlist deletion and edit metadata (tombstones/revisions). The current collection model has no deletion history, so a safe automatic merge cannot infer whether a missing playlist was deleted or was simply absent on another device.
- Sync is manual in v1. Background sync should wait until conflict handling and retry behavior have been exercised.

## Service shape

Cloudflare Worker + D1 can hold pairing invitations, hashed device credentials, and the encrypted snapshot. The Worker must authenticate every sync read/write, enforce size limits and rate limits, and use conditional revision updates. Public playlist sharing remains a separate endpoint and data path.

## Remaining product decisions before enabling sync

- Confirm whether local-file playlist entries should appear on another device as unavailable metadata (recommended) or be omitted.
- Choose the maximum snapshot size and what to do when a large listening journal exceeds it; do not silently truncate history.
- Define the confirmation wording for restoring cloud data and revoking a sync group.
- Decide later whether sync includes themes, shortcuts, and accessibility settings; audio output and local folder selection stay device-specific.

## Rollout order

1. Worker migration and authenticated encrypted snapshot endpoints.
2. Local credential storage, pairing UI, and manual sync with explicit conflict choices.
3. Sync integration for collection, listening journal, and portable preferences.
4. Local-file relinking guidance and mobile/desktop walkthrough.
5. Only after manual checks on Windows, Android, and iOS, consider automatic sync.
