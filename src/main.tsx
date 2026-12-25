import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { webviewLabel } from "./api";
import App from "./chrome/App";
import Popup from "./popup/Popup";
import "./theme.css";
import "./motion.css";

// One bundle serves a window's UI and its popup WebView.
const popup = webviewLabel.endsWith("-overlay");
document.documentElement.classList.add(popup ? "popup-view" : "chrome-view");

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(<StrictMode>{popup ? <Popup /> : <App />}</StrictMode>);
}
