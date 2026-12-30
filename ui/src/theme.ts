import { getCurrentWindow } from "@tauri-apps/api/window";

export type Theme = "system" | "light" | "dark";

export const savedTheme = (): Theme => {
  const t = localStorage.getItem("theme");
  return t === "light" || t === "dark" ? t : "system";
};

export function applyTheme(theme: Theme) {
  localStorage.setItem("theme", theme);
  document.documentElement.style.colorScheme = theme === "system" ? "light dark" : theme;
  // the title bar too
  getCurrentWindow().setTheme(theme === "system" ? null : theme).catch(() => {});
}
