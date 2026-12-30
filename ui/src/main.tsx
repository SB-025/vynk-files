import "@fontsource-variable/outfit";
import { applyMotion, applyTheme, savedMotion, savedTheme } from "./theme";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { loadLanguage } from "./i18n";
import "./styles.css";

applyTheme(savedTheme());
applyMotion(savedMotion());
// another window than the first is given its tabs
await loadLanguage();
const [{ api }, { default: App }] = await Promise.all([import("./api"), import("./App")]);
void api.handed().catch(() => null).then((given) =>
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <App given={given} />
    </StrictMode>,
  ),
);
