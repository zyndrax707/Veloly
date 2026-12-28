# Veloly 0.5.2

Veloly 0.5.2 improves playback transitions, adds quick discovery controls, and introduces a desktop mini-player.

## New features

- **Mood and energy picks:** choose Chill, Focus, Sport or Night in Discover to find and play a Deezer-based mix.
- **Infinite autoplay radio:** Veloly can queue similar tracks from Deezer Artist Radio when the current queue ends. This setting is enabled by default and can be disabled in Settings. It does not fetch radio tracks in offline mode.
- **Lyrics translation:** translate available lyrics into English or French, then return to the original text.

## Improvements

- **Gapless playback:** Veloly prepares the next track on a standby player before the current one ends. Consecutive tracks from the same album prefer gapless playback, preserving continuous album transitions.
- **Crossfade:** the configured fade is applied with smoother, more frequent level updates.
- **Mobile gestures:** swipe a track right to put it next; swipe left to like it.

## Bug fixes

- Cancelling a pending track transition no longer lets it replace a track selected afterward.
- The expanded mini-player keeps its volume slider visible at narrow window widths.

## Interface changes

- **Desktop mini-player:** open a compact, frameless, always-on-top player from the player bar. Expand it for the timeline and volume control; close the mini-player to restore the main window's previous size and position.
- **Lyrics fullscreen:** press F11 while lyrics are open. Press Escape to return.

## Technical changes

- Add native Tauri window controls for mini-player placement, resizing and fullscreen lyrics.
- Add backend endpoints for lyric excerpt search and local audio tag writing. Neither endpoint has a new user-facing screen in this release.
- Align iOS short version and build metadata with 0.5.2. Android derives version name `0.5.2` and version code `502` from the Cargo version.

## Build status

- **Windows:** optimized x64 NSIS installer generated locally as `Veloly_0.5.2_x64-setup.exe`. Tauri did not generate the signed updater artifact because the local updater private key was unavailable.
- **Android:** not built locally; this Windows environment has no Java/Android SDK or installed Android Rust target.
- **iOS:** not built locally; an iOS build requires macOS and Xcode. The iOS version metadata is prepared for the release workflow.
- **Automated checks:** `npm run build` passed; `cargo test --workspace` passed (65 passed, 3 ignored); `npm audit` found 0 vulnerabilities. No JavaScript test script is defined in `app/package.json`.
