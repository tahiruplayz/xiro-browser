import { useState, type FormEvent } from "react";
import { command, run } from "../api";
import { SiteIcon } from "../chrome/Bars";
import { Icon, Logo } from "../icons";
import type { Snapshot, Tab } from "../types";
import { hostOf } from "../util";
import { useQuery } from "./useQuery";

interface Props {
  snapshot: Snapshot;
  tab: Tab;
  onError: (message: string) => void;
}

export function NewTab({ snapshot, tab, onError }: Props) {
  const [text, setText] = useState("");
  const [sites] = useQuery({ type: "topSites", limit: 8 }, snapshot.versions.history);
  const isPrivate = snapshot.window.private;

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!text.trim()) return;
    command({ type: "navigate", id: tab.id, input: text }).catch((e) => onError(String(e)));
  };

  return (
    <div className="newtab">
      <div className="brand">
        <Logo size={56} />
        <h1>XIRO</h1>
        <p>Browse beyond ordinary.</p>
      </div>
      <form className="hero-search" onSubmit={submit} role="search">
        <Icon name="search" size={18} />
        <input
          aria-label="Search the web"
          placeholder={`Search with ${snapshot.window.settings.searchEngineName} or enter address`}
          value={text}
          spellCheck={false}
          onChange={(e) => setText(e.target.value)}
        />
      </form>
      {isPrivate ? (
        <div className="private-note card">
          <Icon name="incognito" size={28} />
          <div>
            <h2>You're browsing privately</h2>
            <p>
              XIRO won't save your history, cookies or site data from this window, and forgets them when you close it.
              Downloaded files and bookmarks you add are kept. Websites, your employer or your internet provider can
              still see what you visit.
            </p>
          </div>
        </div>
      ) : (
        sites &&
        sites.length > 0 && (
          <div className="top-sites" aria-label="Most visited">
            {sites.map((site) => (
              <button
                key={site.url}
                className="top-site"
                title={site.url}
                onClick={(e) =>
                  e.ctrlKey
                    ? run({ type: "open", url: site.url, disposition: "backgroundTab" })
                    : run({ type: "navigate", id: tab.id, input: site.url })
                }
                onAuxClick={(e) =>
                  e.button === 1 && run({ type: "open", url: site.url, disposition: "backgroundTab" })
                }
              >
                <span className="top-site-icon">
                  <SiteIcon url={site.url} favicon={site.favicon} />
                </span>
                <span className="top-site-name">{site.title || hostOf(site.url)}</span>
              </button>
            ))}
          </div>
        )
      )}
    </div>
  );
}
