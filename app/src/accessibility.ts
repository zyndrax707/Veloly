import { createSignal } from "solid-js";

export type AccessibilitySettings = { textScale: 1 | 1.12 | 1.25; highContrast: boolean; reducedMotion: boolean };
const KEY = "veloly.accessibility.v1";
const defaults: AccessibilitySettings = { textScale: 1, highContrast: false, reducedMotion: false };

function read(): AccessibilitySettings {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? "null");
    return {
      textScale: [1, 1.12, 1.25].includes(raw?.textScale) ? raw.textScale : 1,
      highContrast: raw?.highContrast === true,
      reducedMotion: raw?.reducedMotion === true,
    };
  } catch { return defaults; }
}

const [settings, setSettings] = createSignal<AccessibilitySettings>(read());
export const accessibility = settings;

function apply(value: AccessibilitySettings) {
  const root = document.documentElement;
  root.style.setProperty("--accessibility-text-scale", String(value.textScale));
  root.classList.toggle("high-contrast", value.highContrast);
  root.classList.toggle("reduced-motion", value.reducedMotion);
}

export function setAccessibility(patch: Partial<AccessibilitySettings>) {
  const next = { ...settings(), ...patch };
  setSettings(next);
  apply(next);
  try { localStorage.setItem(KEY, JSON.stringify(next)); } catch { /* keep this session's setting */ }
}

apply(settings());
