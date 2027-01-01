import { useEffect, useMemo, useState } from "react";
import {
  Plus,
  Trash2,
  RefreshCw,
  Download,
  Check,
  ArrowUpCircle,
  Search,
  Loader2,
  Zap,
} from "lucide-react";
import {
  api,
  type BootstrapProgress,
  type EngineStatus,
  type ExtensionInfo,
} from "@/api/commands";
import { ThemedSelect } from "@/components/ThemedSelect";

export const KEIYOUSHI_PB_REPO =
  "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.pb";

interface ExtensionsManagerProps {
  engine: EngineStatus | null;
  progress?: BootstrapProgress | null;
  onStartEngine?: () => Promise<void>;
  onBootstrapEngine?: () => Promise<void>;
  onUpdateCountChange?: (count: number) => void;
  compact?: boolean;
}

export function ExtensionsManager({
  engine,
  progress,
  onUpdateCountChange,
  compact = false,
}: ExtensionsManagerProps) {
  const [repos, setRepos] = useState<string[]>([]);
  const [repoInput, setRepoInput] = useState("");
  const [extensions, setExtensions] = useState<ExtensionInfo[]>([]);
  const [search, setSearch] = useState("");
  const [langFilter, setLangFilter] = useState("all");
  const [filterTab, setFilterTab] = useState<"all" | "installed" | "updates">(
    "all"
  );
  const [loading, setLoading] = useState(false);
  const [quickSettingUp, setQuickSettingUp] = useState(false);
  const [updatingAll, setUpdatingAll] = useState(false);
  const [mutatingPkg, setMutatingPkg] = useState<string | null>(null);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const engineReady =
    engine?.state === "running" || engine?.state === "remote";

  const outdatedExtensions = useMemo(
    () => extensions.filter((e) => e.isInstalled && e.hasUpdate),
    [extensions]
  );

  const installedCount = useMemo(
    () => extensions.filter((e) => e.isInstalled).length,
    [extensions]
  );

  useEffect(() => {
    onUpdateCountChange?.(outdatedExtensions.length);
  }, [outdatedExtensions.length, onUpdateCountChange]);

  const loadData = async (refreshRemote = false) => {
    setErrorMsg(null);
    setLoading(true);
    try {
      const currentRepos = await api.getExtensionRepos();
      setRepos(currentRepos);
      if (engineReady) {
        const list = refreshRemote
          ? await api.fetchExtensions()
          : await api.listExtensions();
        setExtensions(list);
        if (refreshRemote) {
          const updates = list.filter((e) => e.isInstalled && e.hasUpdate).length;
          setStatusMsg(
            updates > 0
              ? `Catalog refreshed · ${updates} extension update(s) available!`
              : `Catalog refreshed · All ${list.filter((e) => e.isInstalled).length} installed extensions are up to date.`
          );
        }
      }
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    loadData(false);
  }, [engineReady]);

  const handleQuickSetup = async () => {
    setQuickSettingUp(true);
    setErrorMsg(null);
    setStatusMsg(
      "Setting up portable runtime, starting engine & loading Keiyoushi repo..."
    );
    try {
      const fetched = await api.quickSetupExtensions();
      setExtensions(fetched);
      const currentRepos = await api.getExtensionRepos();
      setRepos(currentRepos);
      setStatusMsg(`Ready! Loaded ${fetched.length} extensions.`);
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setQuickSettingUp(false);
    }
  };

  const saveRepos = async (nextRepos: string[]) => {
    setErrorMsg(null);
    setStatusMsg(null);
    setLoading(true);
    try {
      const saved = await api.setExtensionRepos(nextRepos);
      setRepos(saved);
      setStatusMsg("Repositories saved. Fetching extension catalog...");
      const fetched = await api.fetchExtensions();
      setExtensions(fetched);
      setStatusMsg(
        `Loaded ${fetched.length} extensions from ${saved.length} repo(s).`
      );
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setLoading(false);
    }
  };

  const handleAddRepo = async (url: string) => {
    const clean = url.trim();
    if (!clean) return;
    if (repos.includes(clean)) {
      setStatusMsg("Repository already configured.");
      return;
    }
    setRepoInput("");
    await saveRepos([...repos, clean]);
  };

  const handleRemoveRepo = async (url: string) => {
    await saveRepos(repos.filter((r) => r !== url));
  };

  const handleExtensionAction = async (
    pkgName: string,
    action: "install" | "update" | "uninstall"
  ) => {
    setMutatingPkg(pkgName);
    setErrorMsg(null);
    try {
      if (action === "install") await api.installExtension(pkgName);
      if (action === "update") await api.updateExtension(pkgName);
      if (action === "uninstall") await api.uninstallExtension(pkgName);
      const updated = await api.listExtensions();
      setExtensions(updated);
      if (action === "update") {
        setStatusMsg(`Updated ${pkgName} successfully.`);
      }
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setMutatingPkg(null);
    }
  };

  const handleUpdateAll = async () => {
    if (outdatedExtensions.length === 0) return;
    setUpdatingAll(true);
    setErrorMsg(null);
    let okCount = 0;
    try {
      for (let i = 0; i < outdatedExtensions.length; i++) {
        const ext = outdatedExtensions[i];
        setMutatingPkg(ext.pkgName);
        setStatusMsg(
          `Updating ${ext.name} (${i + 1} / ${outdatedExtensions.length})...`
        );
        try {
          await api.updateExtension(ext.pkgName);
          okCount += 1;
        } catch (err) {
          setErrorMsg(`Failed updating ${ext.name}: ${err}`);
        }
      }
      const refreshed = await api.listExtensions();
      setExtensions(refreshed);
      setStatusMsg(`Updated ${okCount} extension(s).`);
    } finally {
      setMutatingPkg(null);
      setUpdatingAll(false);
    }
  };

  const languages = useMemo(() => {
    const set = new Set<string>();
    extensions.forEach((e) => set.add(e.lang));
    return Array.from(set).sort();
  }, [extensions]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return extensions
      .filter((ext) => {
        if (filterTab === "installed" && !ext.isInstalled) return false;
        if (filterTab === "updates" && !(ext.isInstalled && ext.hasUpdate))
          return false;
        if (langFilter !== "all" && ext.lang !== langFilter) return false;
        if (
          q &&
          !ext.name.toLowerCase().includes(q) &&
          !ext.pkgName.toLowerCase().includes(q)
        ) {
          return false;
        }
        return true;
      })
      .sort((a, b) => {
        if (a.hasUpdate !== b.hasUpdate) return a.hasUpdate ? -1 : 1;
        if (a.isInstalled !== b.isInstalled) return a.isInstalled ? -1 : 1;
        return a.name.localeCompare(b.name);
      });
  }, [extensions, search, langFilter, filterTab]);

  if (!engineReady) {
    const isBusy =
      quickSettingUp ||
      engine?.state === "bootstrapping" ||
      engine?.state === "starting";
    return (
      <div className="rounded-lg border border-border bg-window p-4 space-y-3">
        <div className="space-y-1">
          <p className="text-sm font-semibold">1-Click Extension Engine Setup</p>
          <p className="text-xs text-muted leading-relaxed">
            Click once below to download the portable runtime (Java engine +
            bundled FlareSolverr Cloudflare bypass), start the extension engine
            automatically in the background on every future launch, and load
            the Keiyoushi (<code>index.pb</code>) catalog.
          </p>
        </div>

        {errorMsg && (
          <div className="text-xs text-danger bg-danger/10 border border-danger/30 rounded-md p-2">
            {errorMsg}
          </div>
        )}

        {isBusy && (
          <div className="space-y-1.5 rounded-md border border-border bg-surface p-3 text-xs">
            <div className="flex items-center gap-2">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-accent shrink-0" />
              <span className="truncate">
                {progress?.message ??
                  statusMsg ??
                  "Starting extension engine in background..."}
              </span>
            </div>
            <div className="h-1.5 w-full rounded-full bg-border overflow-hidden">
              <div
                className="h-full bg-accent transition-all"
                style={{
                  width: `${Math.min(
                    100,
                    Math.max(12, progress?.percent ?? 35)
                  )}%`,
                }}
              />
            </div>
          </div>
        )}

        <button
          onClick={handleQuickSetup}
          disabled={isBusy}
          className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer disabled:opacity-50"
        >
          {isBusy ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <Zap className="h-3.5 w-3.5" />
          )}
          1-Click Setup &amp; Load Extensions
        </button>
      </div>
    );
  }

  return (
    <div className="space-y-4">
      {/* Updates Available Banner */}
      {outdatedExtensions.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-warning/40 bg-warning/10 px-3.5 py-2.5 text-xs">
          <div className="flex items-center gap-2">
            <ArrowUpCircle className="h-4 w-4 text-warning shrink-0" />
            <span>
              <strong>{outdatedExtensions.length} extension update(s)</strong>{" "}
              ready to install.
            </span>
          </div>
          <button
            onClick={handleUpdateAll}
            disabled={updatingAll || mutatingPkg !== null}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-semibold cursor-pointer disabled:opacity-50"
          >
            {updatingAll ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <ArrowUpCircle className="h-3.5 w-3.5" />
            )}
            Update All ({outdatedExtensions.length})
          </button>
        </div>
      )}

      {/* Repository URLs */}
      <div className="space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <label className="text-xs font-semibold uppercase tracking-wide text-muted">
            Extension Repositories (index.pb / index.min.json)
          </label>
          {!repos.includes(KEIYOUSHI_PB_REPO) && (
            <button
              onClick={() => handleAddRepo(KEIYOUSHI_PB_REPO)}
              disabled={loading}
              className="text-xs text-accent hover:underline cursor-pointer"
            >
              + Add Keiyoushi Protobuf Repo (index.pb)
            </button>
          )}
        </div>

        <div className="flex flex-wrap gap-2">
          <input
            type="url"
            value={repoInput}
            onChange={(e) => setRepoInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") handleAddRepo(repoInput);
            }}
            placeholder="https://raw.githubusercontent.com/.../index.pb"
            className="flex-1 min-w-[200px] rounded-md border border-border bg-window px-3 py-1.5 text-sm text-fg focus:outline-none focus:border-accent"
          />
          <button
            onClick={() => handleAddRepo(repoInput)}
            disabled={loading || !repoInput.trim()}
            className="inline-flex items-center gap-1 px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer disabled:opacity-50"
          >
            <Plus className="h-3.5 w-3.5" /> Add
          </button>
          <button
            onClick={() => loadData(true)}
            disabled={loading || updatingAll}
            className="inline-flex items-center gap-1 px-3 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer hover:border-accent disabled:opacity-50"
            title="Fetch latest extension catalog and check for extension updates"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
            Check Updates
          </button>
        </div>

        {repos.length > 0 && (
          <ul className="space-y-1">
            {repos.map((url) => (
              <li
                key={url}
                className="flex items-center justify-between gap-2 rounded-md border border-border bg-window px-2.5 py-1.5 text-xs font-mono"
              >
                <span className="truncate select-text">{url}</span>
                <button
                  onClick={() => handleRemoveRepo(url)}
                  disabled={loading}
                  className="text-muted hover:text-danger shrink-0 cursor-pointer"
                  title="Remove repository"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>

      {statusMsg && <div className="text-xs text-success">{statusMsg}</div>}
      {errorMsg && (
        <div className="text-xs text-danger bg-danger/10 border border-danger/30 rounded-md p-2">
          {errorMsg}
        </div>
      )}

      {/* Filter Pills + Search + Language */}
      <div className="flex flex-wrap items-center gap-2">
        <div className="inline-flex rounded-md border border-border bg-window p-0.5 text-xs">
          {(
            [
              ["all", `All (${extensions.length})`],
              ["installed", `Installed (${installedCount})`],
              ["updates", `Updates (${outdatedExtensions.length})`],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              onClick={() => setFilterTab(id)}
              className={`px-2.5 py-1 rounded text-xs font-medium cursor-pointer transition-colors ${
                filterTab === id
                  ? "bg-accent text-accent-fg"
                  : "text-muted hover:text-fg"
              }`}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="relative flex-1 min-w-[180px]">
          <Search className="h-3.5 w-3.5 text-muted absolute left-2.5 top-1/2 -translate-y-1/2" />
          <input
            type="text"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Filter extensions..."
            className="w-full rounded-md border border-border bg-window pl-8 pr-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
          />
        </div>

        <ThemedSelect
          size="sm"
          align="right"
          buttonClassName="!bg-window"
          value={langFilter}
          onChange={setLangFilter}
          title="Filter extensions by language"
          options={[
            { value: "all", label: "All Languages" },
            ...languages.map((lang) => ({
              value: lang,
              label: lang.toUpperCase(),
            })),
          ]}
        />
      </div>

      {/* Extension List */}
      <div
        className={`rounded-md border border-border bg-window divide-y divide-border overflow-y-auto ${
          compact ? "max-h-64" : "max-h-[480px]"
        }`}
      >
        {filtered.length === 0 ? (
          <div className="p-6 text-center text-xs text-muted">
            {loading
              ? "Loading extensions..."
              : filterTab === "updates"
                ? "All installed extensions are up to date!"
                : repos.length === 0
                  ? "Add a repository above (such as Keiyoushi index.pb) and click Check Updates."
                  : "No extensions match your current filter."}
          </div>
        ) : (
          filtered.slice(0, 200).map((ext) => {
            const busy = mutatingPkg === ext.pkgName;
            return (
              <div
                key={ext.pkgName}
                className={`flex items-center justify-between gap-3 px-3 py-2 text-xs ${
                  ext.hasUpdate ? "bg-warning/5" : ""
                }`}
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  {ext.iconUrl ? (
                    <img
                      src={ext.iconUrl}
                      alt=""
                      className="h-8 w-8 rounded-md object-cover bg-surface shrink-0"
                    />
                  ) : (
                    <div className="h-8 w-8 rounded-md bg-surface border border-border shrink-0" />
                  )}
                  <div className="min-w-0">
                    <div className="font-medium truncate flex items-center gap-1.5">
                      <span>{ext.name}</span>
                      <span className="text-[10px] px-1.5 py-0.5 rounded bg-surface border border-border text-muted uppercase">
                        {ext.lang}
                      </span>
                      {ext.isNsfw && (
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-danger/15 text-danger font-semibold">
                          18+
                        </span>
                      )}
                      {ext.isObsolete && (
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-warning/20 text-warning font-semibold">
                          Obsolete
                        </span>
                      )}
                    </div>
                    <div className="text-[11px] text-muted truncate">
                      v{ext.versionName} · {ext.pkgName}
                    </div>
                  </div>
                </div>

                <div className="flex items-center gap-1.5 shrink-0">
                  {ext.hasUpdate && (
                    <button
                      onClick={() => handleExtensionAction(ext.pkgName, "update")}
                      disabled={busy || updatingAll}
                      className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-warning/20 text-warning hover:bg-warning/30 text-[11px] font-semibold cursor-pointer"
                    >
                      {busy ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <ArrowUpCircle className="h-3.5 w-3.5" />
                      )}
                      Update
                    </button>
                  )}
                  {ext.isInstalled ? (
                    <button
                      onClick={() =>
                        handleExtensionAction(ext.pkgName, "uninstall")
                      }
                      disabled={busy || updatingAll}
                      className="inline-flex items-center gap-1 px-2.5 py-1 rounded border border-border bg-surface text-[11px] font-medium hover:border-danger hover:text-danger cursor-pointer"
                      title="Click to uninstall extension"
                    >
                      {busy && !ext.hasUpdate ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <Check className="h-3 w-3 text-success" />
                      )}
                      Installed
                    </button>
                  ) : (
                    <button
                      onClick={() =>
                        handleExtensionAction(ext.pkgName, "install")
                      }
                      disabled={busy || updatingAll}
                      className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-accent text-accent-fg text-[11px] font-medium cursor-pointer disabled:opacity-50"
                    >
                      {busy ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <Download className="h-3 w-3" />
                      )}
                      Install
                    </button>
                  )}
                </div>
              </div>
            );
          })
        )}
        {filtered.length > 200 && (
          <div className="px-3 py-2 text-center text-[11px] text-muted bg-surface/60">
            Showing first 200 of {filtered.length} extensions — use search or
            language filter to narrow results.
          </div>
        )}
      </div>
    </div>
  );
}
