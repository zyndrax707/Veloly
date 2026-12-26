# Playback recovery and device checks

Veloly retries some interrupted stream reads from the point where they stopped. When playback has to resume after a connection loss, the player shows **Reconnecting…** and the saved time. If it cannot recover, it stays on the same song and shows **Playback interrupted** with a **Retry** button.

## Check playback recovery

Use a streamed track that has enough time remaining, then:

1. Start playback and note the elapsed time.
2. Turn off Wi‑Fi and mobile data, and wait long enough for the stream to stall.
3. Turn the connection back on. Check whether Veloly resumes the same track near the saved time.
4. If the player reports an interruption, press **Retry**. It should retry the current track from its saved position instead of advancing the queue.
5. Start a different track, then quickly start another one. The last selected track should remain active.

## Check the iPhone audio controls

These checks require an installed iPhone build and a real iPhone. They cannot be confirmed by a Windows desktop build or a browser preview.

1. Start a track and confirm the Lock Screen, Dynamic Island and Control Center show its current title, cover and elapsed time, with previous/next controls.
2. Connect AirPods, start playback, remove them, then reconnect. Confirm playback pauses on removal and can resume through the headphones.
3. While listening through AirPods, answer a phone call or invoke Siri. Afterward press Play and confirm sound returns through the intended output.
4. Move playback to another Apple device if available, then return to the iPhone and confirm Play restores audio.

## Check mobile file import and backups

1. In **Library**, tap **Add audio files** and choose one or more files from the system picker. On iPhone, try **On My iPhone** and **iCloud Drive**; on Android, try the Files picker.
2. Confirm Veloly reports files added and any duplicates skipped. Import one of the same files again to verify duplicate detection.
3. Turn on **Offline mode**, disconnect the network, and play an imported track from **Your music**.
4. In **Settings → Collection backup**, export a JSON backup. Make a small collection change, restore the file and confirm playlists, liked songs, favorite artists/albums and listening history return. Audio files are separate and are not part of this backup.

## What can be verified locally

Desktop compilation checks can confirm the UI and Rust code compile. They cannot simulate iPhone calls, AirPods routing, Dynamic Island, or the real iOS file picker; use the device checklist above for those behaviors.
