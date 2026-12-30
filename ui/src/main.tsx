import "@fontsource-variable/outfit";
import { applyMotion, applyTheme, savedMotion, savedTheme } from "./theme";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles.css";

applyTheme(savedTheme());
applyMotion(savedMotion());
createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
