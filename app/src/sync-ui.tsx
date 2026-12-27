import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import QRCode from "qrcode";
import { isTauri } from "@tauri-apps/api/core";
import { IconClose } from "./icons";
import { notify } from "./collection";
import { userError } from "./error-message";
import { t } from "./i18n";
import {
  approvePairRequest, createPairingCode, createSyncGroup, denyPairRequest, keepCloud, keepThisDevice,
  holdSyncConflict, pairingStatus, pendingPairRequests, requestPairing, resetSyncGroup, syncCredentials, syncNow,
  onAutoSyncConflict, unlinkSyncGroup, type JoinRequest, type PairRequest, type PairingCode, type SyncResult,
} from "./sync";

export function SyncSettingsPanel() {
  const [linked, setLinked] = createSignal(!!syncCredentials());
  const [busy, setBusy] = createSignal(false);
  const [pairingCode, setPairingCode] = createSignal("");
  const [pair, setPair] = createSignal<PairingCode | null>(null);
  const [qr, setQr] = createSignal("");
  const [seconds, setSeconds] = createSignal(15);
  const [requests, setRequests] = createSignal<PairRequest[]>([]);
  const [joinRequest, setJoinRequest] = createSignal<JoinRequest | null>(null);
  const [joinStatus, setJoinStatus] = createSignal("");
  const canScan = /Android|iPhone|iPad/i.test(navigator.userAgent);
  const [conflict, setConflict] = createSignal<Extract<SyncResult, { state: "conflict" }> | null>(null);
  let rotateTimer: number | undefined;
  let countdownTimer: number | undefined;
  let requestTimer: number | undefined;
  let joinTimer: number | undefined;

  const stopConflictListener = onAutoSyncConflict(setConflict);
  onCleanup(stopConflictListener);

  createEffect(() => {
    const active = pair();
    if (!active) { setQr(""); return; }
    void QRCode.toDataURL(`VELOLY-PAIR-1.${active.code}`, { width: 220, margin: 1, errorCorrectionLevel: "M", color: { dark: "#17111f", light: "#ffffff" } })
      .then(setQr).catch(() => setQr(""));
  });

  const stopPairing = () => {
    if (rotateTimer !== undefined) window.clearInterval(rotateTimer);
    if (countdownTimer !== undefined) window.clearInterval(countdownTimer);
    if (requestTimer !== undefined) window.clearInterval(requestTimer);
    rotateTimer = countdownTimer = requestTimer = undefined;
    setPair(null);
    setRequests([]);
  };
  const stopJoining = () => {
    if (joinTimer !== undefined) window.clearInterval(joinTimer);
    joinTimer = undefined;
    setJoinRequest(null);
  };
  onCleanup(() => { stopPairing(); stopJoining(); });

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

  const beginPairing = () => run(async () => {
    stopPairing();
    const rotate = async () => { setPair(await createPairingCode()); setSeconds(15); };
    await rotate();
    rotateTimer = window.setInterval(() => { void rotate().catch((error) => notify(userError(error), "error")); }, 15_000);
    countdownTimer = window.setInterval(() => setSeconds((value) => Math.max(0, value - 1)), 1_000);
    requestTimer = window.setInterval(() => {
      void pendingPairRequests().then(setRequests).catch((error) => notify(userError(error), "error"));
    }, 1_800);
  });

  const join = () => run(async () => {
    const request = await requestPairing(pairingCode());
    setJoinRequest(request);
    setJoinStatus(t.syncWaitingApproval);
    setPairingCode("");
    joinTimer = window.setInterval(() => {
      void pairingStatus(request).then((status) => {
        if (status.state === "approved") {
          stopJoining(); setLinked(true); setJoinStatus(""); notify(t.syncJoined);
        } else if (status.state === "denied") {
          stopJoining(); setJoinStatus(t.syncPairDenied);
        }
      }).catch((error) => { stopJoining(); setJoinStatus(userError(error)); });
    }, 1_500);
  });

  const scanQr = async () => {
    try {
      const { scan, Format } = await import("@tauri-apps/plugin-barcode-scanner");
      const result = await scan({ formats: [Format.QRCode] });
      const found = /^VELOLY-PAIR-1\.(\d{4})$/.exec(result.content.trim());
      if (!found) { notify(t.syncQrInvalid, "error"); return; }
      setPairingCode(found[1]);
      await requestPairing(found[1]).then((request) => {
        setJoinRequest(request); setJoinStatus(t.syncWaitingApproval);
        joinTimer = window.setInterval(() => {
          void pairingStatus(request).then((status) => {
            if (status.state === "approved") { stopJoining(); setLinked(true); setJoinStatus(""); notify(t.syncJoined); }
            else if (status.state === "denied") { stopJoining(); setJoinStatus(t.syncPairDenied); }
          }).catch((error) => { stopJoining(); setJoinStatus(userError(error)); });
        }, 1_500);
      });
      setPairingCode("");
    } catch (error) {
      notify(isTauri() ? userError(error) : t.syncQrMobileOnly, "error");
    }
  };

  const approve = (request: PairRequest) => run(async () => {
    await approvePairRequest(request);
    setRequests((current) => current.filter((value) => value.requestId !== request.requestId));
    notify(t.syncPairApproved);
  });
  const deny = (request: PairRequest) => run(async () => {
    await denyPairRequest(request.requestId);
    setRequests((current) => current.filter((value) => value.requestId !== request.requestId));
  });

  const sync = () => run(async () => {
    const result = await syncNow();
    if (result.state === "pushed") notify(t.syncPushed);
    else if (result.state === "pulled") notify(t.syncPulled);
    else if (result.state === "current") notify(t.syncCurrent);
    else { holdSyncConflict(result); setConflict(result); }
  });
  const keepLocal = () => {
    const current = conflict();
    if (!current || !window.confirm(t.syncOverwriteConfirm)) return;
    void run(async () => { await keepThisDevice(current.localPlaintext, current.remoteRevision); setConflict(null); notify(t.syncPushed); });
  };
  const restoreCloud = () => {
    const current = conflict();
    if (!current) return;
    void run(async () => { setConflict(null); await keepCloud(current.remotePlaintext, current.remoteRevision); notify(t.syncPulled); });
  };
  const unlink = () => {
    if (!window.confirm(t.syncUnlinkConfirm)) return;
    void run(async () => { stopPairing(); await unlinkSyncGroup(); setLinked(false); setConflict(null); notify(t.syncUnlinked); });
  };
  const reset = () => {
    if (!window.confirm(t.syncResetConfirm)) return;
    void run(async () => { stopPairing(); await resetSyncGroup(); setLinked(false); setConflict(null); notify(t.syncResetDone); });
  };

  return (
    <div class="device-sync-panel">
      <p class="setting-hint device-sync-hint">{t.syncHint}</p>
      <Show when={!linked()}>
        <div class="actions device-sync-actions"><button class="primary" disabled={busy()} onClick={setup}>{t.syncCreateGroup}</button></div>
        <label class="device-sync-label" for="sync-pair-code">{t.syncJoin}</label>
        <div class="device-sync-entry">
          <input id="sync-pair-code" class="dialog-input device-sync-pin-input" inputmode="numeric" autocomplete="one-time-code" maxlength="4" placeholder={t.syncCodePlaceholder} value={pairingCode()} onInput={(event) => setPairingCode(event.currentTarget.value.replace(/\D/g, "").slice(0, 4))} />
          <Show when={canScan}><button class="ghost" disabled={busy()} onClick={scanQr}>{t.syncScanQr}</button></Show>
        </div>
        <div class="actions device-sync-actions"><button class="ghost" disabled={busy() || pairingCode().length !== 4} onClick={join}>{t.syncJoin}</button></div>
        <Show when={joinRequest()}><p class="device-sync-waiting" role="status">{joinStatus()}</p></Show>
        <Show when={!joinRequest() && joinStatus()}><p class="device-sync-waiting" role="status">{joinStatus()}</p></Show>
      </Show>
      <Show when={linked()}>
        <p class="device-sync-linked">{t.syncLinked}</p>
        <p class="setting-hint device-sync-hint">{t.syncAutoHint}</p>
        <div class="actions device-sync-actions">
          <button class="primary" disabled={busy()} onClick={sync}>{busy() ? t.syncWorking : t.syncNow}</button>
          <button class="ghost" disabled={busy()} onClick={pair() ? stopPairing : beginPairing}>{pair() ? t.syncHideQr : t.syncInvite}</button>
          <button class="ghost" disabled={busy()} onClick={unlink}>{t.syncUnlink}</button>
          <button class="ghost danger" disabled={busy()} onClick={reset}>{t.syncReset}</button>
        </div>
        <Show when={pair()}>
          <div class="dialog-layer sync-pair-layer" onMouseDown={(event) => event.target === event.currentTarget && stopPairing()}>
            <section class="dialog sync-pair-dialog" role="dialog" aria-modal="true" aria-labelledby="sync-pair-title" onKeyDown={(event) => event.key === "Escape" && stopPairing()}>
              <div class="dialog-head"><h2 id="sync-pair-title">{t.syncPairTitle}</h2><button class="icon-btn" title={t.closeLabel} aria-label={t.closeLabel} onClick={stopPairing}><IconClose /></button></div>
              <p class="setting-hint">{t.syncInviteHint}</p>
              <Show when={qr()}><img class="device-sync-qr" src={qr()} alt={t.syncQrAlt} /></Show>
              <strong class="device-sync-pin">{pair()?.code}</strong>
              <div class="device-sync-progress" role="progressbar" aria-label={t.syncCodeTimer} aria-valuemin="0" aria-valuemax="15" aria-valuenow={seconds()}>
                <span style={{ width: `${(seconds() / 15) * 100}%` }} />
              </div>
              <span class="device-sync-countdown">{seconds()} {t.syncSeconds}</span>
              <Show when={requests().length > 0}>
                <div class="device-sync-requests">
                  <strong>{t.syncPairRequests}</strong>
                  <For each={requests()}>{(request) => <div class="device-sync-request"><span>{t.syncPairDeviceCode} {request.code}</span><div class="actions"><button class="primary" disabled={busy()} onClick={() => approve(request)}>{t.syncApprove}</button><button class="ghost danger" disabled={busy()} onClick={() => deny(request)}>{t.syncDeny}</button></div></div>}</For>
                </div>
              </Show>
            </section>
          </div>
        </Show>
        <Show when={conflict()}>
          <div class="device-sync-conflict" role="alert"><strong>{t.syncConflictTitle}</strong><p>{t.syncConflictHint}</p><div class="actions"><button class="ghost" disabled={busy()} onClick={keepLocal}>{t.syncKeepDevice}</button><button class="primary" disabled={busy()} onClick={restoreCloud}>{t.syncUseCloud}</button></div></div>
        </Show>
      </Show>
    </div>
  );
}
