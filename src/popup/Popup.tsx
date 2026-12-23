// The UI of a window's popup WebView: it shows what the window UI asks for,
// reports its size to the engine and sends the user's choice back.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { listen, query, run } from "../api";
import type { OverlayContent } from "../types";
import { setTheme } from "../util";
import { BookmarkEditor } from "./BookmarkEditor";
import { DownloadsPopup } from "./DownloadsPopup";
import { GroupEditor } from "./GroupEditor";
import { Menu } from "./Menu";
import { SiteInfoPopup } from "./SiteInfoPopup";
import { Suggestions } from "./Suggestions";
import "./popup.css";

interface Shown {
  seq: number;
  content: OverlayContent | null;
}

export default function Popup() {
  const [shown, setShown] = useState<Shown>({ seq: 0, content: null });
  const inner = useRef<HTMLDivElement>(null);
  const { content, seq } = shown;

  useEffect(() => {
    let disposed = false;
    const accept = (next: Shown | null) => {
      if (!disposed && next) setShown((current) => (next.seq >= current.seq ? next : current));
    };
    const off = listen<Shown>("browser://overlay", accept);
    off.then(() => query({ type: "overlayContent" }).then(accept)).catch((e) => console.error(e));
    return () => {
      disposed = true;
      off.then((f) => f());
    };
  }, []);

  useLayoutEffect(() => {
    document.documentElement.classList.toggle("private", !!content?.private);
    setTheme(content?.theme ?? "system");
  }, [content?.private, content?.theme]);

  // Ask to be placed whenever new content is drawn, and when it grows.
  useLayoutEffect(() => {
    const element = inner.current;
    if (!element || !content) return;
    let width = 0;
    let height = 0;
    const report = (force: boolean) => {
      const rect = element.getBoundingClientRect();
      // Still loading: show the popup once, at its real size.
      if (rect.width < 1 || rect.height < 1) return;
      const w = Math.ceil(rect.width) + 2;
      const h = Math.ceil(rect.height) + 2;
      if (!force && w === width && h === height) return;
      width = w;
      height = h;
      run({ type: "overlaySize", width: w, height: h });
    };
    report(true);
    const resized = new ResizeObserver(() => report(false));
    resized.observe(element);
    // ResizeObserver does not fire while the popup is still hidden.
    const changed = new MutationObserver(() => report(false));
    changed.observe(element, { childList: true, subtree: true, characterData: true, attributes: true });
    return () => {
      resized.disconnect();
      changed.disconnect();
    };
  }, [seq]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        run({ type: "hideOverlay" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="popup" onContextMenu={(e) => e.preventDefault()}>
      <div className="popup-inner" ref={inner}>
        {content && <Body key={content.kind} content={content} />}
      </div>
    </div>
  );
}

function Body({ content }: { content: OverlayContent }) {
  switch (content.kind) {
    case "menu":
      return <Menu items={content.items} width={content.width} />;
    case "suggestions":
      return <Suggestions items={content.items} selected={content.selected} width={content.width} tab={content.tab} />;
    case "bookmarkEditor":
      return <BookmarkEditor key={content.id} {...content} />;
    case "downloads":
      return <DownloadsPopup version={content.version} more={content.more} />;
    case "siteInfo":
      return <SiteInfoPopup tab={content.tab} version={content.version} more={content.more} />;
    case "group":
      return <GroupEditor key={content.group.id} group={content.group} />;
    case "toast":
      return (
        <div className="toast-text" role="status">
          {content.text}
        </div>
      );
  }
}
