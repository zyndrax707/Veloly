// Téléphone : écran étroit (même seuil que `@media (max-width: 760px)` dans styles.css). Sur
// ordinateur, la fenêtre ne descend jamais aussi bas (880 px minimum) : rien n'y change.
import { createSignal } from "solid-js";

const query = window.matchMedia("(max-width: 760px)");
const [mobile, setMobile] = createSignal(query.matches);
query.addEventListener("change", (e) => setMobile(e.matches));
export const isMobile = mobile;

/** Android (bouton retour, réglages sans objet comme Discord). */
export const isAndroid = /Android/i.test(navigator.userAgent);

/**
 * iPhone et iPad (l'iPad se présente comme un Mac, mais tactile). Pas de mises à jour intégrées
 * (SideStore réinstalle le .ipa) ni de Discord.
 */
export const isIOS =
  /iPhone|iPad|iPod/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);

/**
 * Bouton « retour » d'Android : la WebView revient en arrière dans son historique, sinon ferme
 * l'appli. On garde donc toujours une entrée d'historique « tampon » : un retour la consomme
 * (`popstate`), on demande à l'appli de reculer d'un cran (fermer un menu, la vue « En lecture »,
 * revenir à la page précédente…), puis on remet le tampon. Quand il n'y a plus rien à fermer,
 * on laisse le retour sortir de l'appli.
 */
export function handleBackButton(back: () => boolean) {
  if (!isAndroid) return () => {};
  history.pushState({ buffer: true }, "");
  const onPop = () => {
    if (back()) history.pushState({ buffer: true }, "");
    else history.back();
  };
  window.addEventListener("popstate", onPop);
  return () => window.removeEventListener("popstate", onPop);
}

/**
 * Marges des barres système d'Android (barre d'état en haut, navigation en bas), données par
 * l'activité (MainActivity.kt) : elles remplacent `env(safe-area-inset-*)` dans le CSS.
 */
type Insets = { top(): number; bottom(): number };
const native = (window as unknown as { AndroidInsets?: Insets }).AndroidInsets;
function applyInsets() {
  if (!native) return;
  const root = document.documentElement.style;
  root.setProperty("--sat", `${native.top()}px`);
  root.setProperty("--sab", `${native.bottom()}px`);
}
if (native) {
  applyInsets();
  // Les marges arrivent parfois juste après le chargement, et changent avec la rotation.
  for (const ms of [100, 400, 1200]) setTimeout(applyInsets, ms);
  window.addEventListener("resize", applyInsets);
}

/**
 * Clavier ouvert : onglets et mini-lecteur se cachent pour laisser de la place aux résultats.
 * Sur mobile, le clavier redimensionne souvent `visualViewport` sans déclencher `window.resize`.
 * On exige aussi le focus d'un champ éditable afin que les barres du navigateur ne soient pas
 * confondues avec le clavier. Classe `kb-open` sur <html>.
 */
let viewportBaseline = window.visualViewport?.height ?? window.innerHeight;
let keyboardCheckTimer: number | undefined;

function editableFieldFocused() {
  const active = document.activeElement;
  if (active instanceof HTMLTextAreaElement) return !active.disabled && !active.readOnly;
  if (active instanceof HTMLInputElement) {
    return !active.disabled && !active.readOnly && !["button", "checkbox", "color", "file", "hidden", "radio", "range", "reset", "submit"].includes(active.type);
  }
  return active instanceof HTMLElement && active.isContentEditable;
}

function watchKeyboard() {
  const visualHeight = window.visualViewport?.height ?? window.innerHeight;
  const shrunkenBy = viewportBaseline - visualHeight;
  const open = isMobile() && editableFieldFocused() && shrunkenBy > Math.max(120, viewportBaseline * 0.2);

  document.documentElement.classList.toggle("kb-open", open);
  if (!open) viewportBaseline = Math.max(viewportBaseline, visualHeight);
}

function scheduleKeyboardCheck() {
  window.clearTimeout(keyboardCheckTimer);
  keyboardCheckTimer = window.setTimeout(watchKeyboard, 100);
}

window.addEventListener("resize", scheduleKeyboardCheck);
window.visualViewport?.addEventListener("resize", scheduleKeyboardCheck);
window.visualViewport?.addEventListener("scroll", scheduleKeyboardCheck);
document.addEventListener("focusin", scheduleKeyboardCheck);
document.addEventListener("focusout", scheduleKeyboardCheck);
window.addEventListener("pageshow", scheduleKeyboardCheck);

// Rotation : la hauteur de référence change. On recalcule après la transition du système.
screen.orientation?.addEventListener("change", () => {
  window.setTimeout(() => {
    viewportBaseline = window.visualViewport?.height ?? window.innerHeight;
    watchKeyboard();
  }, 350);
});
