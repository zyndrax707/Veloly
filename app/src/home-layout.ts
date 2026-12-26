import { createSignal } from "solid-js";

export const HOME_SECTIONS = ["recent", "liked", "mix", "because", "albums", "artists", "rediscover", "charts"] as const;
export type HomeSectionId = typeof HOME_SECTIONS[number];
export type HomeLayout = { order: HomeSectionId[]; visible: HomeSectionId[] };
const KEY = "veloly.home-layout.v1";
const defaults: HomeLayout = { order: [...HOME_SECTIONS], visible: [...HOME_SECTIONS] };

function read(): HomeLayout {
  try {
    const value = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (!value) return defaults;
    const valid = (list: unknown) => Array.isArray(list) ? HOME_SECTIONS.filter((id) => list.includes(id)) : [...HOME_SECTIONS];
    const ordered = valid(value.order);
    return { order: [...ordered, ...HOME_SECTIONS.filter((id) => !ordered.includes(id))], visible: valid(value.visible) };
  } catch { return defaults; }
}

const [layout, setLayout] = createSignal<HomeLayout>(read());
export const homeLayout = layout;
export function updateHomeLayout(next: HomeLayout) {
  const safe = { order: [...HOME_SECTIONS.filter((id) => next.order.includes(id)), ...HOME_SECTIONS.filter((id) => !next.order.includes(id))], visible: HOME_SECTIONS.filter((id) => next.visible.includes(id)) };
  setLayout(safe);
  try { localStorage.setItem(KEY, JSON.stringify(safe)); } catch { /* keep this session's layout */ }
}
