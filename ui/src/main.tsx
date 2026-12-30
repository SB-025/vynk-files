import "@fontsource-variable/outfit";
import { applyMotion, applyTheme, savedMotion, savedTheme } from "./theme";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { api } from "./api";
import App from "./App";
import "./styles.css";

applyTheme(savedTheme());
applyMotion(savedMotion());
// another window than the first is given its tabs
void api.handed().catch(() => null).then((given) =>
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <App given={given} />
    </StrictMode>,
  ),
);
