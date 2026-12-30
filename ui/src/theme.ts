import { getCurrentWindow } from "@tauri-apps/api/window";

export type Theme = "system" | "light" | "dark";

export const savedTheme = (): Theme => {
  const t = localStorage.getItem("theme");
  return t === "light" || t === "dark" ? t : "system";
};

export function applyTheme(theme: Theme) {
  localStorage.setItem("theme", theme);
  // the rules are in styles.css: the build rewrites light-dark() and would not notice a style set from here
  document.documentElement.dataset.theme = theme;
  // the title bar too
  getCurrentWindow().setTheme(theme === "system" ? null : theme).catch(() => {});
}
