import { useState } from "react";
import {
  CheckCircle2,
  ExternalLink,
  KeyRound,
  Loader2,
  ArrowRight,
  ArrowLeft,
  Shield,
  Sparkles,
  Copy,
  Check,
} from "lucide-react";
import {
  api,
  type AppInfo,
  type AppSettings,
  type BootstrapProgress,
  type EngineStatus,
  type TrackerAccount,
} from "@/api/commands";
import { ExtensionsManager } from "@/features/extensions/ExtensionsManager";

interface SetupWizardProps {
  appInfo: AppInfo | null;
  settings: AppSettings;
  account: TrackerAccount | null;
  engine: EngineStatus | null;
  progress: BootstrapProgress | null;
  onAccountChange: (acct: TrackerAccount | null) => void;
  onUpdateSettings: (patch: Partial<AppSettings>) => Promise<void>;
  onStartEngine: () => Promise<void>;
  onBootstrapEngine: () => Promise<void>;
  onComplete: () => Promise<void>;
}

export function SetupWizard({
  appInfo,
  settings,
  account,
  engine,
  progress,
  onAccountChange,
  onUpdateSettings,
  onStartEngine,
  onBootstrapEngine,
  onComplete,
}: SetupWizardProps) {
  const [step, setStep] = useState<1 | 2 | 3>(1);
  const [clientId, setClientId] = useState(settings.anilistClientId);
  const [pastedToken, setPastedToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [importedCount, setImportedCount] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const copyText = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1800);
    } catch {
      // ignore
    }
  };

  const redirectUri =
    appInfo?.anilistRedirectUri ?? "http://127.0.0.1:45781/callback";
  const pinRedirectUri =
    appInfo?.anilistPinRedirectUri ?? "https://anilist.co/api/v2/oauth/pin";

  const importAfterLogin = async (acct: TrackerAccount) => {
    onAccountChange(acct);
    try {
      const count = await api.anilistPullLibrary();
      setImportedCount(count);
    } catch (err) {
      setError(`Signed in as ${acct.username}, but library pull failed: ${err}`);
    }
  };

  const handleBrowserOAuth = async (pinMode: boolean) => {
    setBusy(true);
    setError(null);
    try {
      const acct = await api.anilistStartOauth(clientId, pinMode);
      if (acct) {
        await importAfterLogin(acct);
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleTokenLogin = async () => {
    setBusy(true);
    setError(null);
    try {
      const acct = await api.anilistLoginWithToken(pastedToken);
      setPastedToken("");
      await importAfterLogin(acct);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="max-w-3xl mx-auto py-4 space-y-5">
      <div className="flex items-center justify-between gap-2">
        <div>
          <h1 className="text-xl font-semibold flex items-center gap-2">
            <Sparkles className="h-5 w-5 text-accent" />
            Welcome to Koosuto
          </h1>
          <p className="text-xs text-muted mt-0.5">
            Quick 3-step setup: AniList library, extension repos, and sync defaults.
          </p>
        </div>
        <button
          onClick={onComplete}
          className="text-xs text-muted hover:text-fg underline cursor-pointer"
        >
          Skip for now
        </button>
      </div>

      {/* Stepper */}
      <div className="grid grid-cols-3 gap-2">
        {[
          [1, "1. AniList Sync"],
          [2, "2. Extension Repos"],
          [3, "3. Sync & Cache"],
        ].map(([num, label]) => (
          <button
            key={num}
            onClick={() => setStep(num as 1 | 2 | 3)}
            className={`rounded-md border px-3 py-2 text-xs font-medium text-left cursor-pointer transition-colors ${
              step === num
                ? "border-accent bg-accent/15 text-fg"
                : "border-border bg-surface text-muted hover:text-fg"
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      {error && (
        <div className="rounded-md border border-danger/40 bg-danger/10 p-3 text-xs text-danger">
          {error}
        </div>
      )}

      {/* Step 1: AniList Authentication */}
      {step === 1 && (
        <div className="rounded-lg border border-border bg-surface p-5 space-y-4">
          <div className="space-y-1">
            <h2 className="text-base font-semibold">Connect AniList (optional)</h2>
            <p className="text-xs text-muted">
              Using a remote Suwayomi server? Choose “Skip for now” and connect under
              Settings → Engine &amp; Storage. Your library, categories and any existing
              AniList tracking will load from the server. A direct AniList login also
              imports your custom lists.
            </p>
          </div>

          {account ? (
            <div className="flex items-center justify-between gap-3 rounded-md border border-success/40 bg-success/10 p-3.5">
              <div className="flex items-center gap-3">
                {account.avatarUrl && (
                  <img
                    src={account.avatarUrl}
                    alt=""
                    className="h-10 w-10 rounded-full object-cover"
                  />
                )}
                <div>
                  <div className="text-sm font-semibold flex items-center gap-1.5">
                    <CheckCircle2 className="h-4 w-4 text-success" />
                    Connected as {account.username}
                  </div>
                  <div className="text-xs text-muted">
                    {importedCount !== null
                      ? `Imported ${importedCount} manga entries into local SQLite library.`
                      : "Ready to sync manga lists."}
                  </div>
                </div>
              </div>
              <button
                onClick={async () => {
                  await api.anilistLogout();
                  onAccountChange(null);
                  setImportedCount(null);
                }}
                className="text-xs text-muted hover:text-danger underline cursor-pointer"
              >
                Disconnect
              </button>
            </div>
          ) : (
            <div className="space-y-4">
              {/* Option A: Browser OAuth via localhost callback or PIN */}
              <div className="rounded-md border border-border bg-window p-3.5 space-y-3">
                <div className="text-xs font-semibold">
                  Option A — Browser OAuth2 (Recommended)
                </div>
                <div className="text-[11px] text-muted leading-relaxed space-y-2">
                  <div>
                    1. Create a free Client ID at{" "}
                    <button
                      type="button"
                      onClick={() =>
                        api.openExternalUrl(
                          "https://anilist.co/settings/developer"
                        )
                      }
                      className="inline-flex items-center gap-1 text-accent font-medium underline hover:opacity-85 cursor-pointer"
                    >
                      anilist.co/settings/developer
                      <ExternalLink className="h-3 w-3" />
                    </button>
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span>2. Set Redirect URL to</span>
                    <button
                      type="button"
                      onClick={() => copyText("localhost", redirectUri)}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-surface border border-border text-fg font-mono hover:border-accent cursor-pointer"
                      title="Click to copy localhost callback URL"
                    >
                      {redirectUri}
                      {copiedKey === "localhost" ? (
                        <Check className="h-3 w-3 text-success" />
                      ) : (
                        <Copy className="h-3 w-3 text-muted" />
                      )}
                    </button>
                    <span>(1-click sign-in) or</span>
                    <button
                      type="button"
                      onClick={() => copyText("pin", pinRedirectUri)}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-surface border border-border text-fg font-mono hover:border-accent cursor-pointer"
                      title="Click to copy official AniList PIN Redirect URL"
                    >
                      {pinRedirectUri}
                      {copiedKey === "pin" ? (
                        <Check className="h-3 w-3 text-success" />
                      ) : (
                        <Copy className="h-3 w-3 text-muted" />
                      )}
                    </button>
                    <span>(PIN page).</span>
                  </div>
                </div>

                <div className="flex flex-wrap gap-2">
                  <input
                    type="text"
                    value={clientId}
                    onChange={(e) => setClientId(e.target.value)}
                    placeholder="AniList Client ID (e.g. 12345)"
                    className="flex-1 min-w-[180px] rounded-md border border-border bg-surface px-3 py-1.5 text-sm text-fg focus:outline-none focus:border-accent"
                  />
                  <button
                    onClick={() => handleBrowserOAuth(false)}
                    disabled={busy || !clientId.trim()}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer disabled:opacity-50"
                  >
                    {busy ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <ExternalLink className="h-3.5 w-3.5" />
                    )}
                    Sign in via Localhost Callback
                  </button>
                  <button
                    onClick={() => handleBrowserOAuth(true)}
                    disabled={busy || !clientId.trim()}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-border bg-surface text-xs font-medium cursor-pointer disabled:opacity-50"
                  >
                    Open PIN Page
                  </button>
                </div>
              </div>

              {/* Option B: Paste Token from AniList PIN Flow */}
              <div className="rounded-md border border-border bg-window p-3.5 space-y-2.5">
                <div className="text-xs font-semibold flex items-center gap-1.5">
                  <KeyRound className="h-3.5 w-3.5 text-accent" />
                  Option B — Paste AniList Access Token (from PIN flow)
                </div>
                <div className="flex gap-2">
                  <input
                    type="password"
                    value={pastedToken}
                    onChange={(e) => setPastedToken(e.target.value)}
                    placeholder="Paste token copied from anilist.co/api/v2/oauth/pin..."
                    className="flex-1 rounded-md border border-border bg-surface px-3 py-1.5 text-sm text-fg focus:outline-none focus:border-accent"
                  />
                  <button
                    onClick={handleTokenLogin}
                    disabled={busy || !pastedToken.trim()}
                    className="px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer disabled:opacity-50"
                  >
                    Verify &amp; Import
                  </button>
                </div>
              </div>
            </div>
          )}

          <div className="flex justify-end pt-2">
            <button
              onClick={() => setStep(2)}
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer"
            >
              Next: Extension Repos <ArrowRight className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      )}

      {/* Step 2: Extension Repositories */}
      {step === 2 && (
        <div className="rounded-lg border border-border bg-surface p-5 space-y-4">
          <div>
            <h2 className="text-base font-semibold">
              Extension Repositories &amp; Sources
            </h2>
            <p className="text-xs text-muted mt-0.5">
              Add Mihon/Keiyoushi Protobuf (<code>index.pb</code>) or legacy{" "}
              <code>index.min.json</code> repositories and install the sources
              you read from.
            </p>
          </div>

          <ExtensionsManager
            engine={engine}
            progress={progress}
            onStartEngine={onStartEngine}
            onBootstrapEngine={onBootstrapEngine}
            compact
          />

          <div className="flex justify-between pt-2">
            <button
              onClick={() => setStep(1)}
              className="inline-flex items-center gap-1.5 px-3 py-2 rounded-md border border-border bg-window text-xs font-medium cursor-pointer"
            >
              <ArrowLeft className="h-3.5 w-3.5" /> Back
            </button>
            <button
              onClick={() => setStep(3)}
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer"
            >
              Next: Sync &amp; Storage <ArrowRight className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      )}

      {/* Step 3: Sync, Privacy & Cache Defaults */}
      {step === 3 && (
        <div className="rounded-lg border border-border bg-surface p-5 space-y-4">
          <div className="flex items-center gap-2">
            <Shield className="h-4 w-4 text-accent" />
            <h2 className="text-base font-semibold">
              Sync, Privacy &amp; Expiring Cache Defaults
            </h2>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
            <label className="rounded-md border border-border bg-window p-3 space-y-1.5">
              <div className="font-medium">Auto-Sync Chapter Trigger (%)</div>
              <input
                type="number"
                min={50}
                max={100}
                value={settings.syncTriggerPercent}
                onChange={(e) =>
                  onUpdateSettings({
                    syncTriggerPercent: Math.min(
                      100,
                      Math.max(50, Number(e.target.value) || 80)
                    ),
                  })
                }
                className="w-full rounded border border-border bg-surface px-2.5 py-1 text-sm text-fg"
              />
              <div className="text-[11px] text-muted">
                Sync progress to AniList when reaching this % of pages.
              </div>
            </label>

            <label className="rounded-md border border-border bg-window p-3 space-y-1.5">
              <div className="font-medium">Cache Retention (Days)</div>
              <input
                type="number"
                min={1}
                max={365}
                value={settings.cacheTtlDays}
                onChange={(e) =>
                  onUpdateSettings({
                    cacheTtlDays: Math.max(1, Number(e.target.value) || 14),
                  })
                }
                className="w-full rounded border border-border bg-surface px-2.5 py-1 text-sm text-fg"
              />
              <div className="text-[11px] text-muted">
                Auto-prune unpinned cached chapters after X days.
              </div>
            </label>

            <label className="rounded-md border border-border bg-window p-3 space-y-1.5">
              <div className="font-medium">Prune After Read (Days)</div>
              <input
                type="number"
                min={1}
                max={90}
                value={settings.cacheReadTtlDays}
                onChange={(e) =>
                  onUpdateSettings({
                    cacheReadTtlDays: Math.max(1, Number(e.target.value) || 3),
                  })
                }
                className="w-full rounded border border-border bg-surface px-2.5 py-1 text-sm text-fg"
              />
              <div className="text-[11px] text-muted">
                Delete unpinned read chapters faster to save space.
              </div>
            </label>

            <label className="rounded-md border border-border bg-window p-3 space-y-1.5">
              <div className="font-medium">Max Cache Size (GB)</div>
              <input
                type="number"
                step={0.5}
                min={0.5}
                max={100}
                value={settings.cacheMaxGb}
                onChange={(e) =>
                  onUpdateSettings({
                    cacheMaxGb: Math.max(0.5, Number(e.target.value) || 4),
                  })
                }
                className="w-full rounded border border-border bg-surface px-2.5 py-1 text-sm text-fg"
              />
              <div className="text-[11px] text-muted">
                Pinned downloads are always excluded from pruning.
              </div>
            </label>
          </div>

          <div className="space-y-2 text-xs">
            <label className="flex items-center gap-2.5 cursor-pointer">
              <input
                type="checkbox"
                checked={settings.autoMovePlanningToReading}
                onChange={(e) =>
                  onUpdateSettings({
                    autoMovePlanningToReading: e.target.checked,
                  })
                }
              />
              <span>Auto-move PLANNING → READING on Chapter 1</span>
            </label>

            <label className="flex items-center gap-2.5 cursor-pointer">
              <input
                type="checkbox"
                checked={settings.autoMarkCompleted}
                onChange={(e) =>
                  onUpdateSettings({ autoMarkCompleted: e.target.checked })
                }
              />
              <span>Auto-mark COMPLETED when finishing final known chapter</span>
            </label>

            <label className="flex items-center gap-2.5 cursor-pointer">
              <input
                type="checkbox"
                checked={settings.autoPrivateNsfw}
                onChange={(e) =>
                  onUpdateSettings({ autoPrivateNsfw: e.target.checked })
                }
              />
              <span>
                Auto-enable Private / Do Not Sync for Adult (+18) entries
              </span>
            </label>
          </div>

          <div className="flex justify-between pt-2">
            <button
              onClick={() => setStep(2)}
              className="inline-flex items-center gap-1.5 px-3 py-2 rounded-md border border-border bg-window text-xs font-medium cursor-pointer"
            >
              <ArrowLeft className="h-3.5 w-3.5" /> Back
            </button>
            <button
              onClick={onComplete}
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer"
            >
              Finish Setup &amp; Open Library
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
