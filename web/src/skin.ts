// The skin (ui-settings.md section 3, Appearance; brand.md): the colours and the type of
// the whole window. `si` (System Interface) is the default; `kagent` is the look before
// v0.0.3. The choice is kept in this browser and applied as `data-skin` on the page. It is
// separate from the theme (`data-theme`, auto, dark, light), which still chooses the light
// or the dark form of either skin.
export type Skin = "si" | "kagent";

export const SKIN_KEY = "kagent.skin";
export const DEFAULT_SKIN: Skin = "si";

export const isSkin = (v: unknown): v is Skin => v === "si" || v === "kagent";

/** The stored choice; `si` when there is none or storage cannot be read. */
export function readSkin(): Skin {
  try {
    const v = localStorage.getItem(SKIN_KEY);
    return isSkin(v) ? v : DEFAULT_SKIN;
  } catch {
    return DEFAULT_SKIN;
  }
}

export function storeSkin(skin: Skin) {
  try {
    localStorage.setItem(SKIN_KEY, skin);
  } catch {
    // A private window: the choice lasts for this page only.
  }
}

/** The skin App applied (`data-skin` on the page), for a control that is not App: the Appearance page. */
export function readAppliedSkin(): Skin {
  const v = document.documentElement.dataset.skin;
  return isSkin(v) ? v : DEFAULT_SKIN;
}

export function subscribeAppliedSkin(notify: () => void) {
  const observer = new MutationObserver(() => notify());
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-skin"] });
  return () => {
    observer.disconnect();
  };
}

/** Ask App for another skin; App owns the page (`data-skin`) and the stored choice. */
export const requestSkin = (skin: Skin) => window.dispatchEvent(new CustomEvent("kagent-skin", { detail: skin }));
