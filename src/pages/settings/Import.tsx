// The import wizard: detect → browser → profile → categories → import → report.
//
// Every number on screen comes from the other browser's real files through the
// engine. The report lists what was written and, just as plainly, what could not
// be moved and why — session cookies sealed to another program are never claimed.

import { useCallback, useEffect, useState } from "react";
import { command, query } from "../../api";
import { Icon } from "../../icons";
import type { ImportCategories, ImportInstall, ImportPreview, ImportReport } from "../../types";
import { Group, type SectionProps } from "./controls";

type Step = "detect" | "profile" | "categories" | "report";

interface Run {
  install: ImportInstall;
  profile: string;
  profileName: string;
}

export function ImportData(_props: SectionProps) {
  const [installs, setInstalls] = useState<ImportInstall[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [step, setStep] = useState<Step>("detect");
  const [run, setRun] = useState<Run | null>(null);
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [categories, setCategories] = useState<ImportCategories>({ bookmarks: true, history: true });
  const [report, setReport] = useState<ImportReport | null>(null);
  const [busy, setBusy] = useState(false);

  const detect = useCallback(() => {
    setInstalls(null);
    setError(null);
    query({ type: "importSources" })
      .then((result) => {
        setInstalls(result.installs);
        setStep("detect");
      })
      .catch((reason) => setError(String((reason as Error).message ?? reason)));
  }, []);

  useEffect(detect, [detect]);

  const choose = (install: ImportInstall, profile: string, profileName: string) => {
    setRun({ install, profile, profileName });
    setPreview(null);
    setError(null);
    setStep("profile");
    query({ type: "importPreview", profile })
      .then((result) => {
        setPreview(result.preview);
        setStep("categories");
      })
      .catch((reason) => setError(String((reason as Error).message ?? reason)));
  };

  const start = () => {
    if (!run) return;
    setBusy(true);
    setError(null);
    command<ImportReport>({
      type: "runImport",
      family: run.install.family,
      profile: run.profile,
      bookmarks: categories.bookmarks,
      history: categories.history,
    })
      .then((result) => {
        setReport(result);
        setStep("report");
      })
      .catch((reason) => setError(String((reason as Error).message ?? reason)))
      .finally(() => setBusy(false));
  };

  return (
    <>
      <Group title="Where the data comes from">
        <div className="import-head">
          <p className="import-lede">
            XIRO reads a copy of the other browser's data on this computer. Passwords and cookies are never uploaded,
            never written to a log, and the other browser's files are never changed.
          </p>
          <button className="button" onClick={detect} disabled={busy}>
            <Icon name="retry" size={13} /> Detect browsers again
          </button>
        </div>

        {error && <p className="import-error">{error}</p>}
        {!installs && !error && <p className="import-muted">Looking for Chrome, Edge, Brave, Vivaldi, Chromium and Firefox…</p>}
        {installs && installs.length === 0 && (
          <p className="import-muted">
            No other browser was found for this Windows account. If one is installed for a different user, sign in as
            that user and run the import again.
          </p>
        )}

        {installs?.map((install) => (
          <div key={install.id} className="import-install">
            <div className="import-install-name">
              <strong>{install.name}</strong>
              <span>{install.profiles.length} profile(s)</span>
            </div>
            <div className="import-profiles">
              {install.profiles.map((profile) => (
                <button
                  key={profile.id}
                  className={`import-profile${run?.profile === profile.dir ? " on" : ""}`}
                  onClick={() => choose(install, profile.dir, profile.name)}
                >
                  <Icon name="user" size={13} />
                  <span>{profile.name}</span>
                  {profile.isDefault && <em>default</em>}
                </button>
              ))}
            </div>
          </div>
        ))}
      </Group>

      {run && step !== "detect" && (
        <Group title={`${run.install.name} — ${run.profileName}`}>
          {!preview && !error && <p className="import-muted">Reading the profile…</p>}
          {preview && (
            <>
              <div className="import-counts">
                <Count label="Bookmarks" value={preview.bookmarks} detail={`${preview.bookmarkFolders} folder(s)`} />
                <Count label="History" value={preview.history} />
                <Count label="Passwords" value={preview.passwords} />
                <Count label="Cookies" value={preview.cookiesImportable} detail={preview.cookiesAppBound ? `${preview.cookiesAppBound} app-bound` : undefined} />
                <Count label="Autofill" value={preview.autofill} />
                <Count label="Addresses" value={preview.addresses} />
              </div>
              {preview.searchEngine && (
                <p className="import-muted">Its default search engine was {preview.searchEngine}; XIRO keeps its own.</p>
              )}
              {preview.notes.length > 0 && (
                <ul className="import-notes">
                  {preview.notes.map((note) => (
                    <li key={note}>
                      <Icon name="info" size={12} /> {note}
                    </li>
                  ))}
                </ul>
              )}

              <div className="import-choose">
                <label className="import-check">
                  <input
                    type="checkbox"
                    checked={categories.bookmarks}
                    onChange={(event) => setCategories({ ...categories, bookmarks: event.target.checked })}
                  />
                  <span>
                    <strong>Bookmarks and folders</strong>
                    <em>Copied into a new folder so you can delete them in one go.</em>
                  </span>
                </label>
                <label className="import-check">
                  <input
                    type="checkbox"
                    checked={categories.history}
                    onChange={(event) => setCategories({ ...categories, history: event.target.checked })}
                  />
                  <span>
                    <strong>History</strong>
                    <em>Visit times are kept as they were.</em>
                  </span>
                </label>
                <label className="import-check disabled">
                  <input type="checkbox" disabled />
                  <span>
                    <strong>Passwords and cookies</strong>
                    <em>
                      Read and decrypted on this computer, but not applied by this build: XIRO writes nothing it cannot
                      verify. Sign in again on the affected sites, or export passwords from the other browser and keep
                      them somewhere safe.
                    </em>
                  </span>
                </label>
              </div>

              <div className="import-actions">
                <button
                  className="button primary"
                  onClick={start}
                  disabled={busy || (!categories.bookmarks && !categories.history)}
                >
                  {busy ? "Importing…" : "Import now"}
                </button>
                <button className="button" onClick={() => { setRun(null); setPreview(null); setStep("detect"); }}>
                  Choose another profile
                </button>
              </div>
            </>
          )}
        </Group>
      )}

      {report && (
        <Group title="What was imported">
          <div className="import-counts">
            <Count label="Bookmarks copied" value={report.bookmarks} detail={`${report.bookmarkFolders} folder(s)`} />
            <Count label="History copied" value={report.history} />
            <Count label="Cookies applied" value={report.cookiesStored} />
            <Count label="Cookies left behind" value={report.cookiesAppBound} />
          </div>
          <ul className="import-notes">
            {report.lines.map((line) => (
              <li key={line}>
                <Icon name="check" size={12} /> {line}
              </li>
            ))}
          </ul>
        </Group>
      )}
    </>
  );
}

function Count({ label, value, detail }: { label: string; value: number; detail?: string }) {
  return (
    <div className="import-count">
      <strong>{value.toLocaleString()}</strong>
      <span>{label}</span>
      {detail && <em>{detail}</em>}
    </div>
  );
}
