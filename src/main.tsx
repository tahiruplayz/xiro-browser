import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { webviewLabel } from "./api";
import App from "./chrome/App";
import Popup from "./popup/Popup";
import "./theme.css";
import "./motion.css";

// One bundle serves a window's UI and its popup WebView.
const popup = webviewLabel.endsWith("-overlay");

// Animations stop while the window is hidden; the attribute is set before React
// mounts so the first paint in a background window is already still.
const markHidden = () => {
  document.documentElement.dataset.hidden = document.hidden ? "true" : "false";
};
document.addEventListener("visibilitychange", markHidden);
markHidden();
document.documentElement.classList.add(popup ? "popup-view" : "chrome-view");

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(<StrictMode>{popup ? <Popup /> : <App />}</StrictMode>);
}
