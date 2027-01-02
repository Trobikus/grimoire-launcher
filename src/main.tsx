import "@fontsource-variable/manrope";
import "@fontsource-variable/cinzel";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { AuthGate } from "./auth";
import { TitleBar } from "./components/TitleBar";

// Das Rechtsklick-Menü des eingebetteten Browsers („Neu laden“, „Drucken“ …) hat im Launcher nichts verloren.
// In Textfeldern bleibt es, damit Kopieren und Einfügen mit der Maus weiter gehen.
document.addEventListener("contextmenu", (event) => {
  const target = event.target instanceof Element ? event.target : null;
  if (!target?.closest('input, textarea, [contenteditable="true"]')) event.preventDefault();
});

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <div className="shell">
      <TitleBar />
      <div className="shell__body">
        <AuthGate>
          <App />
        </AuthGate>
      </div>
    </div>
  </React.StrictMode>,
);
