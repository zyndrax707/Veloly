# Sync Veloly between devices

Veloly can sync your collection between your phone and computer without an account. Sync is manual: choose **Sync now** in Settings when you want to send or receive changes.

## Link your devices

1. On the device with the collection you want to share, open **Settings → Device sync** and choose **Set up sync**.
2. Choose **Sync now** once to upload that device's data.
3. Choose **Create pairing code**, then transfer the copied code to your other device. The code contains the encryption key, works once, and expires after ten minutes. Keep it private.
4. On the other device, open **Settings → Device sync**, paste the code under **Link this device**, and choose **Link this device**.
5. Choose **Sync now**. If the device already has its own data, Veloly asks which copy to keep.

The recommended first setup is to upload from the device that already has the collection before linking the second device. That way, the second device can restore the cloud copy instead of creating a conflict.

## What sync includes

Veloly encrypts collection data and portable preferences on your device before sending them. This includes playlists, liked tracks, favorite artists and albums, listening history, listening statistics, appearance, accessibility settings, shortcuts, and home-page layout. The Worker stores the encrypted snapshot and a revision; it does not receive the encryption key.

Audio files, local folder locations, selected audio output, and the current playback session stay on each device. A playlist entry for a local file is shared as metadata. Veloly tries to reconnect it to a matching file already indexed on the receiving device; if it cannot, add or relink that file there.

## Resolve changes on both devices

Veloly automatically downloads the cloud copy when only the cloud changed, and uploads when only this device changed. If both copies changed since the last sync, choose **Keep this device's data** or **Restore cloud data here**. Restoring cloud data first saves a recovery copy in Veloly's local app data. A stale upload is rejected instead of overwriting newer cloud data.

## Unlink or delete sync data

- **Unlink this device** removes this install's access. If it is the last linked device, Veloly also deletes the cloud snapshot.
- **Delete sync group** deletes the cloud snapshot and all device links. Local data on every device remains unchanged.

There is no email or account recovery. If all linked devices are lost, the encryption key cannot be recovered. Keep pairing codes private and only transfer them to your own devices.
