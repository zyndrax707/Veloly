import { t } from "./i18n";

/** Remplace les erreurs techniques les plus fréquentes par une explication et une action utile. */
export function userError(error: unknown): string {
  const detail = error instanceof Error ? error.message : String(error ?? "");
  const normalized = detail.toLowerCase();

  if (/yt-dlp|youtube.*unavailable/.test(normalized)) return t.errorYoutube;
  if (/network error|timed? out|dns|connection|connect|request failed|internet/.test(normalized)) return t.errorNetwork;
  if (/audio output|no output|device unavailable/.test(normalized)) return t.errorAudio;
  if (/file error|no such file|permission denied|cannot find the path/.test(normalized)) return t.errorFile;
  if (/shared_playlist_not_found|invalid_shared_playlist_link/.test(normalized)) return t.shareLinkInvalid;
  if (/invalid_shared_playlist/.test(normalized)) return t.shareInvalidData;
  if (/sync.*rate_limited|rate_limited.*sync/.test(normalized)) return t.syncErrorRateLimit;
  if (/rate_limited/.test(normalized)) return t.shareRateLimited;
  if (/request_too_large/.test(normalized)) return t.shareTooLarge;
  if (/origin_not_allowed/.test(normalized)) return t.shareOriginBlocked;
  if (/share_request_timeout/.test(normalized)) return t.shareTimedOut;
  if (/share_network_error|failed to fetch|networkerror/.test(normalized)) return t.shareNetworkError;
  if (/share_invalid_response|share_http_error_|service_unavailable/.test(normalized)) return t.shareServiceError;
  if (/sync_network_error/.test(normalized)) return t.syncErrorNetwork;
  if (/sync_timeout/.test(normalized)) return t.syncErrorTimeout;
  if (/sync_invite_invalid|sync_pair_code_expired|sync_pair_code_busy|sync_pair_request_expired|sync_pair_request_missing|sync_pair_key_expired|sync_pair_code_invalid/.test(normalized)) return t.syncErrorInvite;
  if (/sync_conflict/.test(normalized)) return t.syncErrorConflict;
  if (/sync_snapshot_too_large|request_too_large/.test(normalized)) return t.syncErrorTooLarge;
  if (/sync_decryption_failed|sync_invalid_ciphertext/.test(normalized)) return t.syncErrorDecrypt;
  if (/sync_not_linked|sync_unauthorized/.test(normalized)) return t.syncErrorLinked;
  if (/sync_service_error|sync_group_missing/.test(normalized)) return t.syncErrorUnavailable;
  if (/sync_invalid_payload|sync_invalid_response|sync_http_/.test(normalized)) return t.syncErrorGeneric;
  if (/sync_/.test(normalized)) return t.syncErrorGeneric;
  if (/track not found|song not found|playlist not found|private playlist|unavailable/.test(normalized)) return t.errorUnavailable;
  return detail ? t.errorGeneric(detail) : t.errorTryAgain;
}
