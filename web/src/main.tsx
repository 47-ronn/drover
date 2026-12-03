import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./styles/tokens.css";
import "./app.css";
import App from "./App";

// The installable shell (stage 0.5): register the passthrough service
// worker so the browser may offer the console as an app. It caches
// NOTHING — the console is live (one fetch primes, /ws keeps it true) and
// a cache would lie about the fleet. Failure is quiet: install is a
// convenience, never load-bearing.
if ("serviceWorker" in navigator) {
  navigator.serviceWorker.register("/sw.js").catch(() => {});
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
