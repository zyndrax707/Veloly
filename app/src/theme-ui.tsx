import { createSignal, For, onCleanup, Show } from "solid-js";
import { notify } from "./collection";
import { t } from "./i18n";
import { IconClose } from "./icons";
import { activeThemeId, cancelThemePreview, commitThemePreview, importThemeFile, installedThemes, previewTheme, removeTheme } from "./themes";

export function ThemesPanel() {
  const [previewing, setPreviewing] = createSignal(false);
  const [previewId, setPreviewId] = createSignal<string | null>(null);
  let file: HTMLInputElement | undefined;

  const beginPreview = (id: string | null) => {
    setPreviewId(id);
    setPreviewing(true);
    previewTheme(id);
  };
  const cancelPreview = () => {
    cancelThemePreview();
    setPreviewing(false);
  };
  const applyPreview = () => {
    commitThemePreview(previewId());
    setPreviewing(false);
  };
  onCleanup(() => { if (previewing()) cancelThemePreview(); });

  const onFile = async (event: Event & { currentTarget: HTMLInputElement }) => {
    const selected = event.currentTarget.files?.[0];
    event.currentTarget.value = "";
    if (!selected) return;
    try {
      const theme = await importThemeFile(selected);
      beginPreview(theme.id);
      notify(t.themeInstalled(theme.name));
    } catch (error) {
      notify(String(error).includes("too-big") ? t.themeTooBig : t.themeImportFailed, "error");
    }
  };

  return (
    <div class="themes">
      <div class="setting-text">
        <div class="setting-title">{t.themes}</div>
        <div class="setting-hint">{t.themesHint}</div>
      </div>
      <div class="theme-list" aria-label={t.themes}>
        <ThemeRow name={t.noTheme} on={activeThemeId() === null} previewOn={previewing() && previewId() === null} onPick={() => beginPreview(null)} />
        <For each={installedThemes()}>
          {(theme) => (
            <ThemeRow
              name={theme.name}
              author={theme.author}
              on={activeThemeId() === theme.id}
              previewOn={previewing() && previewId() === theme.id}
              onPick={() => beginPreview(theme.id)}
              onRemove={() => removeTheme(theme.id)}
            />
          )}
        </For>
      </div>
      <Show when={previewing()}>
        <div class="theme-preview-actions" role="status">
          <div class="theme-preview-detail">
            <span>{t.themePreviewHint}</span>
            <div class="appearance-player-preview">
              <div class="appearance-preview-art" />
              <div class="appearance-preview-track"><strong>Veloly</strong><span>{t.nowPlaying}</span><div class="appearance-preview-progress"><i /></div></div>
              <div class="appearance-preview-play" aria-hidden="true">▶</div>
            </div>
          </div>
          <div class="actions">
            <button class="ghost" onClick={cancelPreview}>{t.cancel}</button>
            <button class="primary" onClick={applyPreview}>{t.applyTheme}</button>
          </div>
        </div>
      </Show>
      <div class="actions theme-actions">
        <button class="ghost" onClick={() => file?.click()}>{t.importTheme}</button>
        <input ref={file} type="file" accept=".css,text/css" hidden onChange={onFile} />
      </div>
    </div>
  );
}

function ThemeRow(props: { name: string; author?: string; on: boolean; previewOn: boolean; onPick: () => void; onRemove?: () => void }) {
  return (
    <div classList={{ "theme-row": true, on: props.on, previewing: props.previewOn }}>
      <button class="theme-pick" aria-pressed={props.previewOn} onClick={props.onPick}>
        <span class="theme-dot" />
        <span class="theme-name">{props.name}</span>
        <Show when={props.author}><span class="theme-author">{t.byAuthor(props.author!)}</span></Show>
      </button>
      <Show when={props.onRemove}>
        <button class="icon-btn" title={t.removeTheme} aria-label={t.removeTheme} onClick={props.onRemove}>
          <IconClose />
        </button>
      </Show>
    </div>
  );
}
