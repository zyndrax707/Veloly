import { createSignal, Show } from "solid-js";
import { notify } from "./collection";
import { userError } from "./error-message";
import { t } from "./i18n";
import { createSyncGroup, createSyncInvite, joinSyncGroup, keepCloud, keepThisDevice, resetSyncGroup, syncCredentials, syncNow, unlinkSyncGroup, type SyncResult } from "./sync";

export function SyncSettingsPanel() {
  const [linked, setLinked] = createSignal(!!syncCredentials());
  const [busy, setBusy] = createSignal(false);
  const [pairingCode, setPairingCode] = createSignal("");
  const [inviteCode, setInviteCode] = createSignal("");
  const [conflict, setConflict] = createSignal<Extract<SyncResult, { state: "conflict" }> | null>(null);

  const run = async (action: () => Promise<void>) => {
    if (busy()) return;
    setBusy(true);
    try { await action(); } catch (error) { notify(userError(error), "error"); }
    finally { setBusy(false); }
  };

  const setup = () => run(async () => {
    await createSyncGroup();
    setLinked(true);
    notify(t.syncGroupReady);
  });

  const invite = () => run(async () => {
    const code = await createSyncInvite();
    setInviteCode(code);
    try { await navigator.clipboard.writeText(code); notify(t.syncCodeCopied); }
    catch { notify(t.syncCopyManual); }
  });

  const join = () => run(async () => {
    await joinSyncGroup(pairingCode());
    setPairingCode("");
    setLinked(true);
    notify(t.syncJoined);
  });

  const sync = () => run(async () => {
    const result = await syncNow();
    if (result.state === "pushed") notify(t.syncPushed);
    else if (result.state === "pulled") notify(t.syncPulled);
    else if (result.state === "current") notify(t.syncCurrent);
    else setConflict(result);
  });

  const keepLocal = () => {
    const current = conflict();
    if (!current || !window.confirm(t.syncOverwriteConfirm)) return;
    void run(async () => {
      await keepThisDevice(current.localPlaintext, current.remoteRevision);
      setConflict(null);
      notify(t.syncPushed);
    });
  };

  const restoreCloud = () => {
    const current = conflict();
    if (!current) return;
    void run(async () => {
      setConflict(null);
      await keepCloud(current.remotePlaintext, current.remoteRevision);
      notify(t.syncPulled);
    });
  };

  const unlink = () => {
    if (!window.confirm(t.syncUnlinkConfirm)) return;
    void run(async () => {
      await unlinkSyncGroup();
      setLinked(false);
      setInviteCode("");
      setConflict(null);
      notify(t.syncUnlinked);
    });
  };

  const reset = () => {
    if (!window.confirm(t.syncResetConfirm)) return;
    void run(async () => {
      await resetSyncGroup();
      setLinked(false);
      setInviteCode("");
      setConflict(null);
      notify(t.syncResetDone);
    });
  };

  return (
    <div class="device-sync-panel">
      <p class="setting-hint device-sync-hint">{t.syncHint}</p>
      <Show when={!linked()}>
        <div class="actions device-sync-actions">
          <button class="primary" disabled={busy()} onClick={setup}>{t.syncCreateGroup}</button>
        </div>
        <label class="device-sync-label" for="sync-pair-code">{t.syncJoin}</label>
        <textarea id="sync-pair-code" class="dialog-input device-sync-code" rows={2} placeholder={t.syncCodePlaceholder} value={pairingCode()} onInput={(event) => setPairingCode(event.currentTarget.value)} spellcheck={false} />
        <div class="actions device-sync-actions"><button class="ghost" disabled={busy() || !pairingCode().trim()} onClick={join}>{t.syncJoin}</button></div>
      </Show>
      <Show when={linked()}>
        <p class="device-sync-linked">{t.syncLinked}</p>
        <div class="actions device-sync-actions">
          <button class="primary" disabled={busy()} onClick={sync}>{busy() ? t.syncWorking : t.syncNow}</button>
          <button class="ghost" disabled={busy()} onClick={invite}>{t.syncInvite}</button>
          <button class="ghost" disabled={busy()} onClick={unlink}>{t.syncUnlink}</button>
          <button class="ghost danger" disabled={busy()} onClick={reset}>{t.syncReset}</button>
        </div>
        <p class="setting-hint device-sync-hint">{t.syncInviteHint}</p>
        <Show when={inviteCode()}><textarea class="dialog-input device-sync-code" rows={2} readonly value={inviteCode()} onFocus={(event) => event.currentTarget.select()} aria-label={t.syncInvite} /></Show>
        <Show when={conflict()}>
          <div class="device-sync-conflict" role="alert">
            <strong>{t.syncConflictTitle}</strong>
            <p>{t.syncConflictHint}</p>
            <div class="actions"><button class="ghost" disabled={busy()} onClick={keepLocal}>{t.syncKeepDevice}</button><button class="primary" disabled={busy()} onClick={restoreCloud}>{t.syncUseCloud}</button></div>
          </div>
        </Show>
      </Show>
    </div>
  );
}
