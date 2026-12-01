import { useState } from "react";
import { api, errorText } from "../api";
import { formatEpoch } from "../lib/time";
import type { AppView, CalendarSource, Provider } from "../types";

/** What the user runs once, in their own Terminal, to store Google's client secret. */
const ADD_GOOGLE_SECRET = "security add-generic-password -U -s PlanMinder -a google-client-secret -w";

const NAME: Record<Provider, string> = { google: "Google", microsoft: "Microsoft 365" };

const SETUP: Record<Provider, string[]> = {
  google: [
    "In the Google Cloud console, enable the Google Calendar API for a project of yours.",
    "On the Clients page choose Create client, type Desktop app. It shows a client ID and a client secret.",
    "Paste the client ID below. Put the client secret in the keychain with the command underneath.",
  ],
  microsoft: [
    "In the Microsoft Entra admin center open App registrations and choose New registration.",
    "Add a redirect URI of type Public client/native (mobile & desktop) with the value http://localhost.",
    "Under API permissions add Microsoft Graph, Delegated, Calendars.Read.",
    "Paste the Application (client) ID and the Directory (tenant) ID below.",
  ],
};

/**
 * The Calendars part of the settings: sign in to Google and Microsoft 365 and
 * choose which calendars fill the timetable. Changes here apply at once; they
 * are not part of the dialog's Save button.
 */
export function CalendarSettings(props: { view: AppView; onRefresh: () => Promise<void> }) {
  const { view } = props;
  const { runtime, settings } = view;
  const [ids, setIds] = useState({
    google: settings.googleClientId,
    microsoft: settings.microsoftClientId,
    tenant: settings.microsoftTenant,
  });
  const [open, setOpen] = useState<Provider | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const act = async (action: () => Promise<unknown>) => {
    setProblem(null);
    try {
      await action();
    } catch (error) {
      setProblem(errorText(error));
    }
    await props.onRefresh();
  };

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(ADD_GOOGLE_SECRET);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      setProblem("Could not copy. Select the command and copy it by hand.");
    }
  };

  const saveCalendar = (calendar: CalendarSource, patch: Partial<CalendarSource>) => {
    const next = { ...calendar, ...patch };
    void act(() => api.saveCalendar(next.key, next.enabled, next.ring));
  };

  return (
    <>
      <p className="help">
        Sign in to fill your meetings into the timetable. They ring like any other block. PlanMinder only reads your
        calendars, every {settings.syncEveryMin} minutes, for today and the next {settings.fillDays} days. You sign in
        on the provider's own page in your browser; PlanMinder never sees a password, and keeps the sign-in in the
        macOS keychain.
      </p>
      {(["google", "microsoft"] as Provider[]).map((provider) => {
        const account = view.accounts.find((a) => a.provider === provider);
        const calendars = view.calendars.filter((c) => c.provider === provider);
        const waiting = runtime.signingIn === provider;
        const failed = runtime.signInError?.[0] === provider ? runtime.signInError[1] : null;
        const clientId = provider === "google" ? ids.google : ids.microsoft;
        const showSetup = !account && (open === provider || !clientId);
        return (
          <div key={provider} className="permission">
            <div className="row center">
              <strong>
                {NAME[provider]}
                {account && `: connected${account.email ? ` as ${account.email}` : ""}`}
              </strong>
              {account ? (
                <span className="foot-right">
                  <button type="button" className="ghost-button" disabled={runtime.syncing} onClick={() => void act(() => api.syncCalendars())}>
                    {runtime.syncing ? "Syncing…" : "Sync now"}
                  </button>
                  <button type="button" className="ghost-button" onClick={() => void act(() => api.disconnectAccount(provider))}>
                    Disconnect
                  </button>
                </span>
              ) : (
                !showSetup && (
                  <button type="button" className="link-button" onClick={() => setOpen(provider)}>
                    Show the setup steps
                  </button>
                )
              )}
            </div>

            {account ? (
              <>
                <p className="help">
                  {account.lastSyncAt ? `Last read at ${formatEpoch(account.lastSyncAt)}.` : "Not read yet."}
                  {account.lastError && <span className="problem"> {account.lastError}</span>}
                </p>
                {calendars.length === 0 ? (
                  <p className="help">No calendars listed yet.</p>
                ) : (
                  <ul className="calendar-list">
                    {calendars.map((calendar) => (
                      <li key={calendar.key}>
                        <label className="check">
                          <input
                            type="checkbox"
                            checked={calendar.enabled}
                            onChange={(e) => saveCalendar(calendar, { enabled: e.target.checked })}
                          />
                          <span>
                            <span className="calendar-dot" style={{ background: calendar.color }} aria-hidden="true" />
                            {calendar.name}
                          </span>
                        </label>
                        {view.holidayCalendars.includes(calendar.key) ? (
                          <span className="calendar-options help">
                            {calendar.enabled
                              ? "Holidays: meetings on these days are pointed out. They never become blocks."
                              : "Holidays: switch on to have meetings on these days pointed out."}
                          </span>
                        ) : (
                          calendar.enabled && (
                            <span className="calendar-options">
                              <label className="check">
                                <input type="checkbox" checked={calendar.ring} onChange={(e) => saveCalendar(calendar, { ring: e.target.checked })} />
                                <span>Ring</span>
                              </label>
                            </span>
                          )
                        )}
                      </li>
                    ))}
                  </ul>
                )}
                <p className="help">
                  Disconnect forgets the sign-in here. To withdraw the permission itself, remove the app's access in
                  your {NAME[provider]} account.
                </p>
              </>
            ) : (
              <>
                {showSetup && (
                  <ol className="steps">
                    {SETUP[provider].map((step) => (
                      <li key={step}>{step}</li>
                    ))}
                  </ol>
                )}
                <div className="row">
                  <label className="field grow">
                    <span className="label">{provider === "google" ? "Client ID" : "Application (client) ID"}</span>
                    <input
                      value={clientId}
                      spellCheck={false}
                      onChange={(e) => setIds({ ...ids, [provider]: e.target.value })}
                    />
                  </label>
                  {provider === "microsoft" && (
                    <label className="field">
                      <span className="label">Directory (tenant) ID</span>
                      <input value={ids.tenant} spellCheck={false} onChange={(e) => setIds({ ...ids, tenant: e.target.value })} />
                      <span className="help">Or “common” for any account.</span>
                    </label>
                  )}
                </div>
                {provider === "google" && (
                  <>
                    <p className="help">
                      <strong>
                        {runtime.googleSecret
                          ? "The client secret is in the keychain."
                          : "The client secret is not in the keychain yet."}
                      </strong>{" "}
                      Run this in Terminal and paste the secret when it asks. PlanMinder never shows or stores it
                      anywhere else.
                    </p>
                    <div className="command">
                      <code>{ADD_GOOGLE_SECRET}</code>
                      <button type="button" className="ghost-button" onClick={() => void copy()}>
                        {copied ? "Copied" : "Copy"}
                      </button>
                    </div>
                  </>
                )}
                <div className="actions">
                  <button
                    type="button"
                    className="primary-button"
                    disabled={runtime.signingIn !== null || !clientId.trim()}
                    onClick={() =>
                      void act(() => api.connectAccount(provider, clientId, provider === "microsoft" ? ids.tenant : undefined))
                    }
                  >
                    {waiting ? "Waiting for you in the browser…" : `Connect ${NAME[provider]}`}
                  </button>
                </div>
                {waiting && <p className="help">Finish signing in on the page that opened in your browser, then come back here.</p>}
                {failed && <p className="problem">{failed}</p>}
              </>
            )}
          </div>
        );
      })}
      {problem && <p className="problem">{problem}</p>}
    </>
  );
}
