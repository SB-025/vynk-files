import { getCurrentWindow } from "@tauri-apps/api/window";

export type Theme = "system" | "light" | "dark";

export const savedTheme = (): Theme => {
  const t = localStorage.getItem("look");
  return t === "light" || t === "system" ? t : "dark";
};

export function applyTheme(theme: Theme) {
  localStorage.setItem("look", theme);
  // the rules are in styles.css: the build rewrites light-dark() and would not notice a style set from here
  document.documentElement.dataset.theme = theme;
  // the title bar too
  getCurrentWindow().setTheme(theme === "system" ? null : theme).catch(() => {});
}

export const savedMotion = () => localStorage.getItem("motion") !== "off";

export function applyMotion(on: boolean) {
  localStorage.setItem("motion", on ? "on" : "off");
  document.documentElement.dataset.motion = on ? "on" : "off";
}

/** Whether text may move: the user's choice here, and the one in Windows. */
export const moves = () => savedMotion() && !matchMedia("(prefers-reduced-motion: reduce)").matches;
