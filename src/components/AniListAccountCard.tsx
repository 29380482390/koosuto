import { useState } from "react";
import {
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  ExternalLink,
  KeyRound,
  Loader2,
  RefreshCw,
  Server,
  User,
  X,
} from "lucide-react";
import {
  api,
  type AppInfo,
  type AppSettings,
  type SuwayomiLibrary,
  type TrackerAccount,
} from "@/api/commands";

interface AniListAccountCardProps {
  appInfo: AppInfo | null;
  settings: AppSettings;
  account: TrackerAccount | null;
  serverLibrary?: SuwayomiLibrary | null;
  onAccountChange: (acct: TrackerAccount | null) => void;
  compact?: boolean;
}

export function AniListAccountCard({
  appInfo,
  settings,
  account,
  serverLibrary,
  onAccountChange,
  compact = false,
}: AniListAccountCardProps) {
  const [clientId, setClientId] = useState(settings.anilistClientId);
  const [pastedToken, setPastedToken] = useState("");
  const [publicUsername, setPublicUsername] = useState("");
  const [busy, setBusy] = useState(false);
  const [oauthWaiting, setOauthWaiting] = useState(false);
  const [refreshingProfile, setRefreshingProfile] = useState(false);
  const [importedCount, setImportedCount] = useState<number | null>(null);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [showDirectUpgrade, setShowDirectUpgrade] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const isDirect = account?.source === "direct" || (!!account && !account.source);
  const isSuwayomi = account?.source === "suwayomi";
  const hasResolvedProfile = !!account && account.viewerId > 0;
  const redirectUri =
    appInfo?.anilistRedirectUri ?? "http://127.0.0.1:45781/callback";

  const copyText = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1800);
    } catch {
      // ignore clipboard errors
    }
  };

  const importAfterLogin = async (acct: TrackerAccount) => {
    onAccountChange(acct);
    setShowDirectUpgrade(false);
    try {
      const count = await api.anilistPullLibrary();
      setImportedCount(count);
      setStatusMsg(`Imported ${count} manga entries from AniList.`);
    } catch (err) {
      setError(`Signed in as ${acct.username}, but library pull failed: ${err}`);
    }
  };

  const handleOAuthLogin = async (useCustomClientId: boolean) => {
    setBusy(true);
    setOauthWaiting(true);
    setError(null);
    setStatusMsg(null);
    try {
      const acct = await api.anilistStartOauth(
        useCustomClientId ? clientId : undefined
      );
      await importAfterLogin(acct);
    } catch (err) {
      const msg = String(err);
      if (!msg.includes("superseded")) {
        setError(msg);
      }
    } finally {
      setBusy(false);
      setOauthWaiting(false);
    }
  };

  const handleCancelOAuth = async () => {
    await api.anilistCancelOauth().catch(() => {});
    setBusy(false);
    setOauthWaiting(false);
  };

  const handleTokenLogin = async () => {
    setBusy(true);
    setError(null);
    setStatusMsg(null);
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

  const handleRefreshSuwayomiProfile = async () => {
    setRefreshingProfile(true);
    setError(null);
    setStatusMsg(null);
    try {
      const updated = await api.suwayomiRefreshAnilistProfile();
      if (updated) {
        onAccountChange(updated);
        setStatusMsg(
          updated.viewerId > 0
            ? `Refreshed AniList profile (@${updated.username}).`
            : "Connected on Suwayomi — no public tracked manga found yet to auto-detect avatar."
        );
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setRefreshingProfile(false);
    }
  };

  const handleSetPublicUsername = async () => {
    setRefreshingProfile(true);
    setError(null);
    setStatusMsg(null);
    try {
      const updated = await api.suwayomiSetAnilistUsername(publicUsername);
      setPublicUsername("");
      onAccountChange(updated);
      setStatusMsg(`Loaded public AniList profile for @${updated.username}.`);
    } catch (err) {
      setError(String(err));
    } finally {
      setRefreshingProfile(false);
    }
  };

  const renderLoginForm = () => (
    <div className="space-y-3">
      {/* Primary: 1-Click OAuth (Suwayomi-Server AniList OAuth flow) */}
      <div className="rounded-lg border border-border bg-window p-3.5 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="text-xs font-semibold">
              1-Click Browser Sign-In (Recommended)
            </div>
            <div className="text-[11px] text-muted mt-0.5">
              Opens AniList in your browser and finishes sign-in automatically — no
              developer Client ID or PIN needed.
            </div>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => handleOAuthLogin(false)}
              disabled={busy}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg bg-accent text-accent-fg text-xs font-semibold cursor-pointer hover:opacity-92 disabled:opacity-50"
            >
              {oauthWaiting ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <ExternalLink className="h-3.5 w-3.5" />
              )}
              {oauthWaiting ? "Waiting for browser…" : "Sign in with AniList"}
            </button>
            {oauthWaiting && (
              <button
                type="button"
                onClick={handleCancelOAuth}
                className="inline-flex items-center gap-1 px-2.5 py-2 rounded-lg border border-border bg-surface text-xs text-muted hover:text-fg cursor-pointer"
              >
                <X className="h-3.5 w-3.5" />
                Cancel
              </button>
            )}
          </div>
        </div>
      </div>

      {/* Collapsible Advanced / Manual options */}
      <div className="rounded-lg border border-border/80 bg-window/60">
        <button
          type="button"
          onClick={() => setShowAdvanced((v) => !v)}
          className="w-full flex items-center justify-between px-3.5 py-2.5 text-xs font-medium text-muted hover:text-fg cursor-pointer"
        >
          <span className="inline-flex items-center gap-1.5">
            {showAdvanced ? (
              <ChevronDown className="h-3.5 w-3.5" />
            ) : (
              <ChevronRight className="h-3.5 w-3.5" />
            )}
            Advanced: Custom AniList Client ID or Manual Token
          </span>
        </button>

        {showAdvanced && (
          <div className="px-3.5 pb-3.5 pt-1 space-y-3 border-t border-border/60">
            {/* Custom Developer Client ID */}
            <div className="space-y-2">
              <div className="text-[11px] text-muted leading-relaxed space-y-1">
                <div>
                  Optional: register your own app at{" "}
                  <button
                    type="button"
                    onClick={() =>
                      api.openExternalUrl("https://anilist.co/settings/developer")
                    }
                    className="inline-flex items-center gap-1 text-accent font-medium underline hover:opacity-85 cursor-pointer"
                  >
                    anilist.co/settings/developer
                    <ExternalLink className="h-3 w-3" />
                  </button>{" "}
                  with Redirect URL:
                </div>
                <div>
                  <button
                    type="button"
                    onClick={() => copyText("localhost", redirectUri)}
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-surface border border-border text-fg font-mono text-[11px] hover:border-accent cursor-pointer"
                    title="Click to copy localhost callback URL"
                  >
                    {redirectUri}
                    {copiedKey === "localhost" ? (
                      <Check className="h-3 w-3 text-success" />
                    ) : (
                      <Copy className="h-3 w-3 text-muted" />
                    )}
                  </button>
                </div>
              </div>
              <div className="flex flex-wrap gap-2">
                <input
                  type="text"
                  value={clientId}
                  onChange={(e) => setClientId(e.target.value)}
                  placeholder="Custom AniList Client ID (e.g. 12345)"
                  className="flex-1 min-w-[160px] rounded-lg border border-border bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                />
                <button
                  type="button"
                  onClick={() => handleOAuthLogin(true)}
                  disabled={busy || !clientId.trim()}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-border bg-surface text-xs font-medium hover:border-accent cursor-pointer disabled:opacity-50"
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  Sign in with Custom ID
                </button>
              </div>
            </div>

            {/* Manual Token / Callback URL paste */}
            <div className="space-y-1.5 pt-2 border-t border-border/60">
              <div className="text-[11px] font-medium text-muted flex items-center gap-1.5">
                <KeyRound className="h-3 w-3 text-accent" />
                Paste Access Token or Callback URL
              </div>
              <div className="flex gap-2">
                <input
                  type="password"
                  value={pastedToken}
                  onChange={(e) => setPastedToken(e.target.value)}
                  placeholder="Paste access token or full callback URL…"
                  className="flex-1 min-w-0 rounded-lg border border-border bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                />
                <button
                  type="button"
                  onClick={handleTokenLogin}
                  disabled={busy || !pastedToken.trim()}
                  className="px-3 py-1.5 rounded-lg bg-accent text-accent-fg text-xs font-medium cursor-pointer disabled:opacity-50"
                >
                  Verify &amp; Import
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );

  return (
    <div className="space-y-3">
      {error && (
        <div className="rounded-md border border-danger/40 bg-danger/10 p-2.5 text-xs text-danger">
          {error}
        </div>
      )}
      {statusMsg && (
        <div className="rounded-md border border-success/40 bg-success/10 p-2.5 text-xs text-success">
          {statusMsg}
        </div>
      )}

      {isDirect && account ? (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-success/40 bg-success/10 p-3.5">
          <div className="flex items-center gap-3 min-w-0">
            {account.avatarUrl ? (
              <img
                src={account.avatarUrl}
                alt={account.username}
                className="h-10 w-10 rounded-full object-cover shrink-0 border border-border/50"
              />
            ) : (
              <div className="h-10 w-10 rounded-full bg-surface border border-border flex items-center justify-center shrink-0">
                <User className="h-5 w-5 text-muted" />
              </div>
            )}
            <div className="min-w-0">
              <div className="text-sm font-semibold flex items-center gap-1.5 flex-wrap">
                <CheckCircle2 className="h-4 w-4 text-success shrink-0" />
                <span className="truncate">Connected as {account.username}</span>
              </div>
              <div className="text-xs text-muted">
                {importedCount !== null
                  ? `Imported ${importedCount} manga entries into local SQLite library.`
                  : "Direct AniList OAuth · lists, progress & custom lists synced."}
              </div>
            </div>
          </div>
          <div className="flex items-center gap-2">
            {!compact && account.viewerId > 0 && (
              <button
                type="button"
                onClick={() =>
                  api
                    .openExternalUrl(
                      `https://anilist.co/user/${encodeURIComponent(account.username)}`
                    )
                    .catch(() => {})
                }
                className="inline-flex items-center gap-1 text-xs text-muted hover:text-fg cursor-pointer"
              >
                <ExternalLink className="h-3.5 w-3.5" />
                Profile
              </button>
            )}
            <button
              type="button"
              onClick={async () => {
                await api.anilistLogout();
                const fallback = await api.getAnilistAccount().catch(() => null);
                onAccountChange(fallback);
                setImportedCount(null);
                setStatusMsg(null);
              }}
              className="text-xs text-muted hover:text-danger underline cursor-pointer"
            >
              Disconnect
            </button>
          </div>
        </div>
      ) : isSuwayomi && account ? (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-success/40 bg-success/10 p-3.5">
            <div className="flex items-center gap-3 min-w-0">
              {account.avatarUrl ? (
                <img
                  src={account.avatarUrl}
                  alt={account.username}
                  className="h-10 w-10 rounded-full object-cover shrink-0 border border-border/50"
                />
              ) : (
                <div className="h-10 w-10 rounded-full bg-surface border border-border flex items-center justify-center shrink-0">
                  <User className="h-5 w-5 text-accent" />
                </div>
              )}
              <div className="min-w-0">
                <div className="text-sm font-semibold flex items-center gap-1.5 flex-wrap">
                  <CheckCircle2 className="h-4 w-4 text-success shrink-0" />
                  <span className="truncate">
                    {hasResolvedProfile
                      ? `Connected as ${account.username}`
                      : "AniList linked via Suwayomi"}
                  </span>
                  <span className="inline-flex items-center gap-1 text-[10px] font-medium px-2 py-0.5 rounded-full bg-surface/90 border border-border text-muted">
                    <Server className="h-2.5 w-2.5 text-accent" />
                    Via Suwayomi
                  </span>
                </div>
                <div className="text-xs text-muted mt-0.5">
                  Already linked on your remote Suwayomi server
                  {serverLibrary ? ` · ${serverLibrary.tracked} manga tracked` : ""}
                  {" — no second login needed."}
                </div>
              </div>
            </div>

            <div className="flex items-center gap-2">
              {hasResolvedProfile && (
                <button
                  type="button"
                  onClick={() =>
                    api
                      .openExternalUrl(
                        `https://anilist.co/user/${encodeURIComponent(account.username)}`
                      )
                      .catch(() => {})
                  }
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-border bg-surface text-xs text-muted hover:text-fg cursor-pointer"
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  Profile
                </button>
              )}
              <button
                type="button"
                disabled={refreshingProfile}
                onClick={handleRefreshSuwayomiProfile}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-border bg-surface text-xs text-muted hover:text-fg cursor-pointer disabled:opacity-50"
                title="Refresh AniList avatar & profile from Suwayomi tracking records"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${refreshingProfile ? "animate-spin" : ""}`}
                />
                Refresh
              </button>
            </div>
          </div>

          {!hasResolvedProfile && (
            <div className="rounded-lg border border-border bg-window p-3 space-y-2">
              <div className="text-[11px] text-muted">
                Could not auto-detect your public AniList profile yet (track at least one
                public manga on Suwayomi, or enter your public AniList username below to
                display your avatar and stats — no login required):
              </div>
              <div className="flex gap-2">
                <input
                  type="text"
                  value={publicUsername}
                  onChange={(e) => setPublicUsername(e.target.value)}
                  placeholder="Public AniList username…"
                  className="flex-1 min-w-0 rounded-lg border border-border bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                />
                <button
                  type="button"
                  disabled={refreshingProfile || !publicUsername.trim()}
                  onClick={handleSetPublicUsername}
                  className="px-3 py-1.5 rounded-lg bg-accent text-accent-fg text-xs font-medium cursor-pointer disabled:opacity-50"
                >
                  Load Profile
                </button>
              </div>
            </div>
          )}

          {/* Optional direct sign-in disclosure (never required) */}
          <div className="rounded-lg border border-border/70 bg-window/50">
            <button
              type="button"
              onClick={() => setShowDirectUpgrade((v) => !v)}
              className="w-full flex items-center justify-between px-3 py-2 text-[11px] text-muted hover:text-fg cursor-pointer"
            >
              <span className="inline-flex items-center gap-1.5">
                {showDirectUpgrade ? (
                  <ChevronDown className="h-3.5 w-3.5" />
                ) : (
                  <ChevronRight className="h-3.5 w-3.5" />
                )}
                Optional: Also sign in directly to AniList (only needed for AniList Custom Lists)
              </span>
            </button>
            {showDirectUpgrade && (
              <div className="px-3 pb-3 pt-1 border-t border-border/60">
                {renderLoginForm()}
              </div>
            )}
          </div>
        </div>
      ) : (
        renderLoginForm()
      )}
    </div>
  );
}
