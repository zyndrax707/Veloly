import { For } from "solid-js";
import { accessibility, setAccessibility } from "./accessibility";
import { HOME_SECTIONS, homeLayout, updateHomeLayout, type HomeSectionId } from "./home-layout";
import { t } from "./i18n";

const labelFor = (id: HomeSectionId): string => ({
  recent: t.homeRecentlyPlayed, liked: t.homeFavorites, mix: t.homeMix, because: t.homeRecommendations,
  albums: t.homeAlbums, artists: t.homeArtists, rediscover: t.homeRediscover, charts: t.homeTrending,
})[id];

export function AccessibilitySettingsPanel() {
  const a = accessibility;
  return (
    <>
      <div class="setting">
        <div class="setting-text"><div class="setting-title">{t.textSize}</div><div class="setting-hint">{t.accessibilityHint}</div></div>
        <div class="setting-control">
          <div class="segmented" role="radiogroup" aria-label={t.textSize}>
            <For each={[[1, t.textStandard], [1.12, t.textLarge], [1.25, t.textLargest]] as const}>
              {([scale, label]) => <button role="radio" aria-checked={a().textScale === scale} classList={{ on: a().textScale === scale }} onClick={() => setAccessibility({ textScale: scale })}>{label}</button>}
            </For>
          </div>
        </div>
      </div>
      <SettingToggle title={t.highContrast} hint={t.highContrastHint} checked={a().highContrast} onChange={(highContrast) => setAccessibility({ highContrast })} />
      <SettingToggle title={t.reducedMotion} hint={t.reducedMotionHint} checked={a().reducedMotion} onChange={(reducedMotion) => setAccessibility({ reducedMotion })} />
    </>
  );
}

function SettingToggle(props: { title: string; hint: string; checked: boolean; onChange: (checked: boolean) => void }) {
  return <div class="setting"><div class="setting-text"><div class="setting-title">{props.title}</div><div class="setting-hint">{props.hint}</div></div><div class="setting-control"><button class={`switch ${props.checked ? "on" : ""}`} role="switch" aria-checked={props.checked} aria-label={props.title} onClick={() => props.onChange(!props.checked)}><span class="switch-thumb" /></button></div></div>;
}

export function HomeLayoutSettings() {
  let dragged: HomeSectionId | null = null;
  const move = (id: HomeSectionId, delta: number) => {
    const current = homeLayout();
    const from = current.order.indexOf(id);
    const to = Math.max(0, Math.min(current.order.length - 1, from + delta));
    if (from === to) return;
    const order = [...current.order];
    order.splice(from, 1);
    order.splice(to, 0, id);
    updateHomeLayout({ ...current, order });
  };
  const dropOn = (target: HomeSectionId) => {
    if (!dragged || dragged === target) return;
    const current = homeLayout();
    const order = [...current.order];
    order.splice(order.indexOf(dragged), 1);
    order.splice(order.indexOf(target), 0, dragged);
    updateHomeLayout({ ...current, order });
    dragged = null;
  };
  return <div class="home-layout-list" aria-label={t.homeLayout}>
    <For each={homeLayout().order}>{(id, index) => {
      const enabled = () => homeLayout().visible.includes(id);
      return <div class="home-layout-row" draggable={true} onDragStart={(e) => { dragged = id; e.dataTransfer?.setData("text/plain", id); if (e.dataTransfer) e.dataTransfer.effectAllowed = "move"; }} onDragEnd={() => { dragged = null; }} onDragOver={(e) => e.preventDefault()} onDrop={(e) => { e.preventDefault(); dropOn(id); }}>
        <span class="home-layout-grip" aria-hidden="true">⠿</span>
        <span class="home-layout-label">{labelFor(id)}</span>
        <button class="icon-btn home-layout-move" aria-label={t.moveSectionUp} title={t.moveSectionUp} disabled={index() === 0} onClick={() => move(id, -1)}>↑</button>
        <button class="icon-btn home-layout-move" aria-label={t.moveSectionDown} title={t.moveSectionDown} disabled={index() === HOME_SECTIONS.length - 1} onClick={() => move(id, 1)}>↓</button>
        <button class={`switch ${enabled() ? "on" : ""}`} role="switch" aria-checked={enabled()} aria-label={labelFor(id)} onClick={() => {
          const current = homeLayout();
          const visible = enabled() ? current.visible.filter((item) => item !== id) : [...current.visible, id];
          updateHomeLayout({ ...current, visible });
        }}><span class="switch-thumb" /></button>
      </div>;
    }}</For>
  </div>;
}
