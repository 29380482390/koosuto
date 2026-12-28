import { useEffect, useRef, useState, useCallback } from "react";
import {
  BookOpen,
  Compass,
  Download,
  Settings,
  EyeOff,
  Play,
  Square,
  RefreshCw,
  HardDrive,
  Palette,
  Server,
  Terminal,
  CheckCircle2,
  AlertCircle,
  Loader2,
  Puzzle,
  Sparkles,
  Upload,
  FileDown,
  Activity,
  LayoutGrid,
  SlidersHorizontal,
  Bell,
  FolderOpen,
  ShieldCheck,
  ExternalLink,
  Type,
  SquareRoundCorner,
  Monitor,
  BarChart3,
  Keyboard,
  RotateCcw,
  Search,
  Database,
  ArrowUpCircle,
  AppWindow,
  Trash2,
} from "lucide-react";
import {
  api,
  type AppInfo,
  type AppLauncherStatus,
  type AppSettings,
  type AppUpdateCheckResult,
  type BootstrapProgress,
  type ContinueReadingItem,
  type DbSnapshotInfo,
  type EngineStatus,
  type ExtensionHealthItem,
  type FlareSolverrRuntimeStatus,
  type FlareSolverrTestResult,
  type LibraryEntry,
  type ReaderKeybinds,
  type SuwayomiLibrary,
  type ThemeTokens,
  type TrackerAccount,
  type UpdateFeedItem,
} from "@/api/commands";
import { applyThemeTokens, applyUiPreferences } from "@/theme/applyTheme";
import { useSmoothScroll } from "@/hooks/useSmoothScroll";
import { LAYOUT_PRESETS, READER_PRESETS, pickEntryTitle } from "@/presets";
import {
  DEFAULT_READER_KEYBINDS,
  KEYBIND_LABELS,
  formatKeyLabel,
  resolveKeybinds,
} from "@/keybinds";
import { KoosutoLogo } from "@/components/KoosutoLogo";
import { ColorWheelPicker } from "@/components/ColorWheelPicker";
import { LayoutPreviewThumb } from "@/components/LayoutPreviewThumb";
import { SetupWizard } from "@/features/onboarding/SetupWizard";
import { LibraryView } from "@/features/library/LibraryView";
import { ExtensionsManager } from "@/features/extensions/ExtensionsManager";
import { BrowseView } from "@/features/browse/BrowseView";
import { MangaDetailModal } from "@/features/matcher/MangaDetailModal";
import { ActivityStatsDrawer } from "@/features/activity/ActivityStatsDrawer";
import { CommandPalette } from "@/components/CommandPalette";
import { ThemedSelect } from "@/components/ThemedSelect";
import { GlobalTooltip } from "@/components/GlobalTooltip";
import {
  MangaReaderView,
  type ReaderSession,
} from "@/features/reader/MangaReaderView";
import { DownloadsAndLocalView } from "@/features/downloads/DownloadsAndLocalView";

type NavTab = "library" | "browse" | "extensions" | "downloads" | "settings";
type SettingsSection =
  | "appearance"
  | "reader"
  | "sync"
  | "engine"
  | "backups";

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function App() {
  const [tab, setTab] = useState<NavTab>("library");
  const [settingsSection, setSettingsSection] =
    useState<SettingsSection>("appearance");
  const [wheelTarget, setWheelTarget] = useState<
    "accent" | "window" | "surface" | "text"
  >("accent");
  const [showWizard, setShowWizard] = useState(false);
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [theme, setTheme] = useState<ThemeTokens | null>(null);
  const [engine, setEngine] = useState<EngineStatus | null>(null);
  const [account, setAccount] = useState<TrackerAccount | null>(null);
  const [library, setLibrary] = useState<LibraryEntry[]>([]);
  const [serverLibrary, setServerLibrary] = useState<SuwayomiLibrary | null>(null);
  const [syncingServer, setSyncingServer] = useState(false);
  const [continueItems, setContinueItems] = useState<ContinueReadingItem[]>([]);
  const [selectedEntryId, setSelectedEntryId] = useState<number | null>(null);
  const [selectedEntryInitialMode, setSelectedEntryInitialMode] = useState<
    "chapters" | "matcher" | undefined
  >(undefined);
  const [showActivityDrawer, setShowActivityDrawer] = useState(false);
  const [showCommandPalette, setShowCommandPalette] = useState(false);
  const [paletteInitialQuery, setPaletteInitialQuery] = useState("");
  const [paletteAutoExtSearch, setPaletteAutoExtSearch] = useState(false);
  const [rebindingKey, setRebindingKey] = useState<
    keyof ReaderKeybinds | null
  >(null);
  const [readerSession, setReaderSession] = useState<ReaderSession | null>(
    null
  );
  const [progress, setProgress] = useState<BootstrapProgress | null>(null);
  const [logs, setLogs] = useState<string[]>([]);
  const [showLogs, setShowLogs] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [remoteUrlDraft, setRemoteUrlDraft] = useState("");
  const [remoteAuthModeDraft, setRemoteAuthModeDraft] = useState<
    NonNullable<AppSettings["remoteSuwayomiAuthMode"]>
  >("ui_login");
  const [rememberSuwayomi, setRememberSuwayomi] = useState(false);
  const [remoteUserDraft, setRemoteUserDraft] = useState("");
  const [remotePassDraft, setRemotePassDraft] = useState("");
  const [discordClientDraft, setDiscordClientDraft] = useState("");
  const [discordStatusMsg, setDiscordStatusMsg] = useState<string | null>(null);

  // Lightweight tab navigation history stack for mouse side-button Back/Forward
  const navHistoryRef = useRef<{ stack: NavTab[]; index: number }>({
    stack: ["library"],
    index: 0,
  });

  const navigateTab = useCallback((next: NavTab) => {
    setShowWizard(false);
    setTab(next);
    const h = navHistoryRef.current;
    if (h.stack[h.index] !== next) {
      h.stack = h.stack.slice(0, h.index + 1);
      h.stack.push(next);
      h.index = h.stack.length - 1;
    }
  }, []);
  const [flareUrlDraft, setFlareUrlDraft] = useState("");
  const [flareTimeoutDraft, setFlareTimeoutDraft] = useState(60);
  const [flareTestResult, setFlareTestResult] =
    useState<FlareSolverrTestResult | null>(null);
  const [flareTesting, setFlareTesting] = useState(false);
  const [flareStatus, setFlareStatus] =
    useState<FlareSolverrRuntimeStatus | null>(null);
  const [backupNotice, setBackupNotice] = useState<string | null>(null);
  const [snapshots, setSnapshots] = useState<DbSnapshotInfo[]>([]);
  const [snapshotting, setSnapshotting] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<AppUpdateCheckResult | null>(
    null
  );
  const [checkingAppUpdate, setCheckingAppUpdate] = useState(false);
  const [installingAppUpdate, setInstallingAppUpdate] = useState(false);
  const [updateStatusMsg, setUpdateStatusMsg] = useState<string | null>(null);
  const [updateManifestDraft, setUpdateManifestDraft] = useState("");
  const [launcherStatus, setLauncherStatus] =
    useState<AppLauncherStatus | null>(null);
  const [launcherBusy, setLauncherBusy] = useState(false);
  const [extHealth, setExtHealth] = useState<ExtensionHealthItem[]>([]);
  const [extUpdateCount, setExtUpdateCount] = useState(0);
  const [updatesByEntry, setUpdatesByEntry] = useState<
    Record<number, UpdateFeedItem>
  >({});
  const [checkingUpdates, setCheckingUpdates] = useState(false);

  const refreshLibraryAndInfo = useCallback(async () => {
    const [info, entries, acct, health, cont, server] = await Promise.all([
      api.getAppInfo(),
      api.getLibraryEntries(),
      api.getAnilistAccount(),
      api.listExtensionHealth(),
      api.getContinueReading(6),
      api.getSuwayomiLibrary(),
    ]);
    setServerLibrary(server);
    setAppInfo(info);
    setLibrary(entries);
    setAccount(acct);
    setExtHealth(health);
    setContinueItems(cont);
  }, []);

  const loadInitial = useCallback(async () => {
    try {
      const [info, cfg, tok, eng, acct, entries, health, cont, flare, server] =
        await Promise.all([
          api.getAppInfo(),
          api.getSettings(),
          api.getThemeTokens(),
          api.getEngineStatus(),
          api.getAnilistAccount(),
          api.getLibraryEntries(),
          api.listExtensionHealth(),
          api.getContinueReading(6),
          api.getFlareSolverrStatus().catch(() => null),
          api.getSuwayomiLibrary(),
        ]);
      setServerLibrary(server);
      setAppInfo(info);
      setSettings(cfg);
      setRemoteUrlDraft(cfg.remoteSuwayomiUrl);
      setRemoteAuthModeDraft(
        cfg.remoteSuwayomiUrl ? cfg.remoteSuwayomiAuthMode ?? "none" : "ui_login"
      );
      setRemoteUserDraft(cfg.remoteSuwayomiUsername ?? "");
      setRemotePassDraft(
        cfg.remoteSuwayomiAuthMode === "ui_login" ? "" : cfg.remoteSuwayomiPassword ?? ""
      );
      setDiscordClientDraft(cfg.discordClientId ?? "");
      setUpdateManifestDraft(cfg.updateManifestUrl ?? "");
      setFlareUrlDraft(cfg.flaresolverrUrl);
      setFlareTimeoutDraft(cfg.flaresolverrTimeoutSecs);
      setTheme(tok);
      applyThemeTokens(tok);
      applyUiPreferences(cfg);
      setEngine(eng);
      setAccount(acct);
      setLibrary(entries);
      setExtHealth(health);
      setContinueItems(cont);
      setFlareStatus(flare);
      api
        .getAppLauncherStatus()
        .then(setLauncherStatus)
        .catch(() => {});
      if (cfg.autoCheckAppUpdates ?? true) {
        api
          .checkAppUpdate(cfg.updateManifestUrl || null)
          .then((res) => {
            if (res.updateAvailable) setUpdateInfo(res);
          })
          .catch(() => {});
      }
      if (!cfg.onboardingCompleted) {
        setShowWizard(true);
      }
    } catch (err) {
      setErrorBanner(String(err));
    }
  }, []);

  const debounceTimerRef = useRef<number | null>(null);
  const latestSettingsRef = useRef<AppSettings | null>(null);
  latestSettingsRef.current = settings;

  useEffect(() => {
    loadInitial();

    let cancelled = false;
    const activeUnlisteners: Array<() => void> = [];
    const register = (p: Promise<() => void>) => {
      p.then((fn) => {
        if (cancelled) fn();
        else activeUnlisteners.push(fn);
      }).catch(() => {});
    };

    register(
      api.onThemeChanged((tokens) => {
        setTheme(tokens);
        applyThemeTokens(tokens);
      })
    );
    register(api.onEngineStatus((status) => setEngine(status)));
    register(api.onBootstrapProgress((p) => setProgress(p)));
    register(api.onFlareSolverrStatus((status) => setFlareStatus(status)));
    register(
      api.onAnilistAuthenticated((acct) => {
        setAccount(acct);
        refreshLibraryAndInfo().catch(() => {});
      })
    );

    return () => {
      cancelled = true;
      activeUnlisteners.forEach((fn) => fn());
      if (debounceTimerRef.current !== null) {
        window.clearTimeout(debounceTimerRef.current);
      }
    };
  }, [loadInitial, refreshLibraryAndInfo]);

  // Smooth inertia wheel scrolling across app containers (skips reader & trackpads)
  useSmoothScroll(settings?.smoothScrollEnabled ?? true);

  // Load rolling SQLite snapshots whenever Backups settings section is opened
  useEffect(() => {
    if (tab !== "settings" || settingsSection !== "backups") return;
    api
      .listDbSnapshots()
      .then(setSnapshots)
      .catch(() => {});
  }, [tab, settingsSection]);

  // Global Ctrl+K Quick-Jump Spotlight shortcut
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteInitialQuery("");
        setPaletteAutoExtSearch(false);
        setShowCommandPalette((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Mouse Side-Button Navigation (Button 3 = Back, Button 4 = Forward)
  useEffect(() => {
    const suppress = (e: MouseEvent) => {
      if (e.button === 3 || e.button === 4) {
        e.preventDefault();
      }
    };
    const onMouseUp = (e: MouseEvent) => {
      if (e.button === 3) {
        e.preventDefault();
        if (showCommandPalette) {
          setShowCommandPalette(false);
        } else if (showActivityDrawer) {
          setShowActivityDrawer(false);
        } else if (readerSession) {
          setReaderSession(null);
        } else if (selectedEntryId !== null) {
          setSelectedEntryId(null);
          setSelectedEntryInitialMode(undefined);
        } else if (showWizard) {
          setShowWizard(false);
        } else {
          const h = navHistoryRef.current;
          if (h.index > 0) {
            h.index -= 1;
            setTab(h.stack[h.index]);
          }
        }
      } else if (e.button === 4) {
        e.preventDefault();
        const h = navHistoryRef.current;
        if (h.index < h.stack.length - 1) {
          h.index += 1;
          setShowWizard(false);
          setTab(h.stack[h.index]);
        }
      }
    };

    window.addEventListener("mousedown", suppress);
    window.addEventListener("auxclick", suppress);
    window.addEventListener("mouseup", onMouseUp);
    return () => {
      window.removeEventListener("mousedown", suppress);
      window.removeEventListener("auxclick", suppress);
      window.removeEventListener("mouseup", onMouseUp);
    };
  }, [
    showCommandPalette,
    showActivityDrawer,
    readerSession,
    selectedEntryId,
    showWizard,
  ]);

  // Interactive keybind recorder in Settings -> Reader & Presets
  useEffect(() => {
    if (!rebindingKey) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        setRebindingKey(null);
        return;
      }
      if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) {
        return;
      }
      const cur = latestSettingsRef.current;
      if (!cur) return;
      const merged = resolveKeybinds(cur.readerKeybinds);
      patchSettings({
        readerKeybinds: { ...merged, [rebindingKey]: e.key },
      });
      setRebindingKey(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [rebindingKey]);

  // Ctrl + = / - / 0 display UI scale shortcuts (720p -> 4K comfort)
  useEffect(() => {
    const order: AppSettings["uiScale"][] = [
      "85",
      "95",
      "100",
      "110",
      "120",
      "130",
    ];
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      const cur = latestSettingsRef.current;
      if (!cur) return;
      if (e.key === "0") {
        e.preventDefault();
        patchSettings({ uiScale: "auto" });
      } else if (e.key === "=" || e.key === "+") {
        e.preventDefault();
        const idx =
          cur.uiScale === "auto" ? 2 : Math.max(0, order.indexOf(cur.uiScale));
        const next = order[Math.min(order.length - 1, idx + 1)];
        patchSettings({ uiScale: next });
      } else if (e.key === "-") {
        e.preventDefault();
        const idx =
          cur.uiScale === "auto" ? 2 : Math.max(0, order.indexOf(cur.uiScale));
        const next = order[Math.max(0, idx - 1)];
        patchSettings({ uiScale: next });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    if (!showLogs) return;
    let active = true;
    const refresh = async () => {
      try {
        const lines = await api.getEngineLogs();
        if (active) setLogs(lines);
      } catch {
        // ignore
      }
    };
    refresh();
    const timer = window.setInterval(refresh, 1500);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [showLogs]);

  const patchSettings = async (patch: Partial<AppSettings>) => {
    const base = latestSettingsRef.current;
    if (!base) return;
    setErrorBanner(null);
    const optimistic = { ...base, ...patch };
    setSettings(optimistic);
    applyUiPreferences(optimistic);
    try {
      const updated = await api.updateSettings(optimistic);
      setSettings(updated);
      applyUiPreferences(updated);
    } catch (err) {
      setErrorBanner(String(err));
    }
  };

  // Smooth 60fps preview for continuous controls (color wheel, opacity slider) with debounced SQLite write
  const patchSettingsDebounced = (patch: Partial<AppSettings>) => {
    const base = latestSettingsRef.current;
    if (!base) return;
    const optimistic = { ...base, ...patch };
    latestSettingsRef.current = optimistic;
    setSettings(optimistic);
    applyUiPreferences(optimistic);

    if (theme) {
      const previewTokens: ThemeTokens = {
        ...theme,
        windowOpacity:
          patch.windowOpacity !== undefined
            ? patch.windowOpacity
            : theme.windowOpacity,
        accentBg: patch.customAccentColor || theme.accentBg,
        windowBg:
          optimistic.themeOverride === "custom"
            ? optimistic.customWindowBg || theme.windowBg
            : theme.windowBg,
        surfaceBg:
          optimistic.themeOverride === "custom"
            ? optimistic.customSurfaceBg || theme.surfaceBg
            : theme.surfaceBg,
        windowFg:
          optimistic.themeOverride === "custom"
            ? optimistic.customWindowFg || theme.windowFg
            : theme.windowFg,
      };
      applyThemeTokens(previewTokens);
    }

    if (debounceTimerRef.current !== null) {
      window.clearTimeout(debounceTimerRef.current);
    }
    debounceTimerRef.current = window.setTimeout(() => {
      debounceTimerRef.current = null;
      if (!latestSettingsRef.current) return;
      api.updateSettings(latestSettingsRef.current).catch((err) => {
        setErrorBanner(String(err));
      });
    }, 140);
  };

  const runEngineAction = async (
    label: string,
    fn: () => Promise<EngineStatus>
  ) => {
    setBusyAction(label);
    setErrorBanner(null);
    try {
      const st = await fn();
      setEngine(st);
    } catch (err) {
      setErrorBanner(String(err));
      const st = await api.getEngineStatus().catch(() => null);
      if (st) setEngine(st);
    } finally {
      setBusyAction(null);
    }
  };

  const uiLogin = remoteAuthModeDraft === "ui_login";
  const currentLogin =
    uiLogin &&
    settings?.remoteSuwayomiAuthMode === "ui_login" &&
    settings.remoteSuwayomiUrl === remoteUrlDraft.trim() &&
    settings.remoteSuwayomiUsername === remoteUserDraft.trim();
  const testSession =
    currentLogin && !remotePassDraft && engine?.state === "remote" && !!engine.serverVersion;

  const connectRemote = () => runEngineAction("health", async () => {
    if (testSession) return api.checkEngineHealth();
    const base = latestSettingsRef.current;
    if (!base) throw new Error("Settings are still loading.");
    const url = remoteUrlDraft.trim();
    const username = remoteUserDraft.trim();
    if (uiLogin) {
      const updated = await api.suwayomiLogin(
        url, username, remotePassDraft, rememberSuwayomi
      ).finally(() => setRemotePassDraft(""));
      setSettings(updated);
      return api.getEngineStatus();
    }
    const updated = await api.updateSettings({
      ...base,
      engineMode: "remote",
      remoteSuwayomiUrl: url,
      remoteSuwayomiAuthMode: remoteAuthModeDraft,
      remoteSuwayomiUsername: remoteAuthModeDraft === "basic" ? username : "",
      remoteSuwayomiPassword: remoteAuthModeDraft === "none" ? "" : remotePassDraft,
    });
    setSettings(updated);
    return api.checkEngineHealth();
  });

  const handleCheckUpdates = useCallback(async (checkBetterSources: boolean) => {
    setCheckingUpdates(true);
    setErrorBanner(null);
    try {
      const feed = await api.checkReadingUpdates(checkBetterSources);
      const map: Record<number, UpdateFeedItem> = {};
      for (const item of feed) {
        map[item.entryId] = item;
      }
      setUpdatesByEntry(map);
    } catch (err) {
      setErrorBanner(String(err));
    } finally {
      setCheckingUpdates(false);
    }
  }, []);

  const remoteConfigured = settings?.engineMode === "remote" && !!settings.remoteSuwayomiUrl;
  const syncServer = useCallback(async (retry = false) => {
    setSyncingServer(true);
    try {
      const report = await api.syncSuwayomiLibrary(retry);
      await refreshLibraryAndInfo();
      return report;
    } finally {
      setSyncingServer(false);
    }
  }, [refreshLibraryAndInfo]);

  // Restore cached entries offline. Pull after the authenticated health check
  // succeeds, including when the account changes without restarting Koosuto.
  useEffect(() => {
    if (!settings) return;
    setUpdatesByEntry({});
    refreshLibraryAndInfo().catch((e) => setErrorBanner(String(e)));
    if (!remoteConfigured || engine?.state !== "remote" || !engine.serverVersion) return;
    const refresh = () => syncServer().catch((e) => setErrorBanner(`Suwayomi sync: ${e}`));
    void refresh();
    if (settings.autoCheckIntervalMinutes > 0) {
      const timer = window.setInterval(refresh, settings.autoCheckIntervalMinutes * 60_000);
      return () => window.clearInterval(timer);
    }
  }, [remoteConfigured, settings?.engineMode, settings?.remoteSuwayomiUrl,
    settings?.remoteSuwayomiUsername, settings?.remoteSuwayomiAuthMode,
    settings?.remoteSuwayomiPassword,
    settings?.autoCheckIntervalMinutes, engine?.state, engine?.serverVersion,
    refreshLibraryAndInfo, syncServer]);

  // Background auto-check for new chapters + extension updates once engine is online
  const autoCheckedRef = useState(() => ({ done: false }))[0];
  useEffect(() => {
    const engineOnline =
      engine?.state === "running" || engine?.state === "remote";
    if (!engineOnline || !settings) return;

    if (!autoCheckedRef.done) {
      autoCheckedRef.done = true;
      api
        .listExtensions()
        .then((exts) =>
          setExtUpdateCount(
            exts.filter((e) => e.isInstalled && e.hasUpdate).length
          )
        )
        .catch(() => {});

      if (settings.autoCheckUpdatesOnLaunch && settings.engineMode !== "remote") {
        handleCheckUpdates(false).catch(() => {});
      }
    }

    if (settings.engineMode !== "remote" && settings.autoCheckIntervalMinutes > 0) {
      const ms = settings.autoCheckIntervalMinutes * 60 * 1000;
      const timer = window.setInterval(() => {
        handleCheckUpdates(false).catch(() => {});
      }, ms);
      return () => window.clearInterval(timer);
    }
  }, [
    engine?.state,
    settings?.engineMode,
    settings?.autoCheckUpdatesOnLaunch,
    settings?.autoCheckIntervalMinutes,
    handleCheckUpdates,
    autoCheckedRef,
  ]);

  const primaryNav: Array<{
    id: NavTab;
    label: string;
    icon: typeof BookOpen;
    badge?: number;
  }> = [
    { id: "library", label: "Library", icon: BookOpen },
    { id: "browse", label: "Browse", icon: Compass },
    {
      id: "extensions",
      label: "Extensions",
      icon: Puzzle,
      badge: extUpdateCount > 0 ? extUpdateCount : undefined,
    },
    { id: "downloads", label: "Downloads", icon: Download },
  ];

  const engineDotColor =
    engine?.state === "running" || engine?.state === "remote"
      ? "bg-success"
      : engine?.state === "starting" || engine?.state === "bootstrapping"
        ? "bg-warning animate-pulse"
        : engine?.state === "error"
          ? "bg-danger"
          : "bg-muted";

  const engineLabel =
    engine?.state === "running"
      ? "Engine On"
      : engine?.state === "remote"
        ? "Remote"
        : engine?.state === "starting"
          ? "Starting…"
          : engine?.state === "bootstrapping"
            ? "Installing…"
            : "Engine Off";

  return (
    <div className="theme-smooth flex h-full w-full flex-col bg-window text-fg select-none overflow-hidden">
      {/* Responsive 3-Zone Top Navigation Bar (Zero overlap at any window width) */}
      <header className="theme-smooth h-16 shrink-0 border-b border-border/85 bg-header text-header-fg px-4 md:px-6 flex items-center justify-between gap-3 pt-safe overflow-hidden">
        {/* Left: Brand + Linked Pill Primary Nav */}
        <div className="flex items-center gap-3 shrink-0">
          <button
            onClick={() => navigateTab("library")}
            className="flex items-center gap-2.5 cursor-pointer shrink-0 group"
            title="Koosuto"
          >
            <KoosutoLogo className="h-8 w-8 transition-transform duration-200 group-hover:scale-105" />
            <span className="font-bold text-[15px] tracking-tight hidden xl:inline">
              Koosuto
            </span>
          </button>

          <nav className="pill-group hidden md:inline-flex">
            {primaryNav.map((item) => {
              const Icon = item.icon;
              const active = !showWizard && tab === item.id;
              return (
                <button
                  key={item.id}
                  onClick={() => navigateTab(item.id)}
                  title={item.label}
                  className={`pill-btn inline-flex items-center gap-2 h-9 px-3 text-[13px] font-medium cursor-pointer ${
                    active
                      ? "bg-accent text-accent-fg !border-accent"
                      : "bg-window/75 text-muted hover:text-fg"
                  }`}
                >
                  <Icon className="h-4 w-4 shrink-0" />
                  <span
                    className={
                      active ? "inline" : "hidden min-[1060px]:inline"
                    }
                  >
                    {item.label}
                  </span>
                  {item.badge !== undefined && (
                    <span
                      className={`ml-0.5 px-1.5 py-0.2 rounded-full text-[11px] font-bold ${
                        active
                          ? "bg-window/25 text-accent-fg"
                          : "bg-warning/20 text-warning"
                      }`}
                    >
                      {item.badge}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Center: Container-Queried Search Pill (Ctrl+K & text adapt to exact available slot width — never overflows!) */}
        <div className="header-search-slot hidden min-[1140px]:flex flex-1 min-w-[44px] max-w-sm mx-auto justify-center px-1">
          <button
            onClick={() => {
              setPaletteInitialQuery("");
              setPaletteAutoExtSearch(false);
              setShowCommandPalette(true);
            }}
            className="btn-surface w-full h-9 px-3.5 rounded-full bg-window/65 hover:bg-window text-xs text-muted hover:text-fg inline-flex items-center justify-between gap-2 cursor-pointer overflow-hidden"
            title="Search library, extensions, or commands (Ctrl+K)"
          >
            <span className="inline-flex items-center gap-2 min-w-0">
              <Search className="h-3.5 w-3.5 text-muted shrink-0" />
              <span className="header-search-label truncate">
                Search library or extensions…
              </span>
            </span>
            <kbd className="header-search-kbd px-1.5 py-0.5 rounded bg-surface/90 border border-border/75 text-[10px] font-mono text-muted shrink-0">
              Ctrl K
            </kbd>
          </button>
        </div>

        {/* Right: Single Connected Utility Pill Group */}
        <div className="pill-group shrink-0">
          {/* Compact Search Trigger when window is narrower than 1140px */}
          <button
            onClick={() => {
              setPaletteInitialQuery("");
              setPaletteAutoExtSearch(false);
              setShowCommandPalette(true);
            }}
            className="pill-btn min-[1140px]:hidden inline-flex items-center justify-center h-9 w-9 px-0 bg-window/75 text-xs font-medium text-muted hover:text-fg cursor-pointer"
            title="Search library, extensions, or commands (Ctrl+K)"
          >
            <Search className="h-4 w-4 text-accent" />
          </button>

          <button
            onClick={() => setShowActivityDrawer(true)}
            className="pill-btn inline-flex items-center gap-2 h-9 px-3 bg-window/75 text-xs font-medium text-muted hover:text-fg cursor-pointer"
            title="Stats, reading history & page bookmarks"
          >
            <BarChart3 className="h-4 w-4 text-accent" />
            <span className="hidden 2xl:inline">Stats</span>
          </button>

          {updateInfo?.updateAvailable && (
            <button
              onClick={() => {
                setSettingsSection("backups");
                navigateTab("settings");
              }}
              className="pill-btn inline-flex items-center gap-1.5 h-9 px-3 bg-accent text-accent-fg !border-accent text-xs font-semibold cursor-pointer"
              title={`Koosuto v${updateInfo.latestVersion} available — click to update`}
            >
              <ArrowUpCircle className="h-4 w-4 shrink-0" />
              <span className="hidden xl:inline">
                v{updateInfo.latestVersion}
              </span>
            </button>
          )}

          <button
            onClick={() => {
              setSettingsSection("engine");
              navigateTab("settings");
            }}
            className="pill-btn hidden sm:inline-flex items-center gap-2 h-9 px-3 bg-window/75 text-xs font-medium text-muted hover:text-fg cursor-pointer"
            title={`Suwayomi Engine: ${engine?.state ?? "unknown"} (${engine?.mode ?? "sidecar"})`}
          >
            <span className={`h-2 w-2 rounded-full shrink-0 ${engineDotColor}`} />
            <span className="hidden min-[1400px]:inline">{engineLabel}</span>
          </button>

          <button
            onClick={() =>
              patchSettings({ incognitoMode: !settings?.incognitoMode })
            }
            className={`pill-btn inline-flex items-center gap-1.5 h-9 px-3 text-xs font-medium cursor-pointer ${
              settings?.incognitoMode
                ? "!border-accent/65 bg-accent/20 text-fg"
                : "bg-window/75 text-muted hover:text-fg"
            }`}
            title="Global Incognito (pauses history & AniList sync)"
          >
            <EyeOff className="h-4 w-4 shrink-0" />
            <span className="hidden min-[1440px]:inline">Incognito</span>
          </button>

          {account && (
            <button
              onClick={() => setShowWizard(true)}
              className="pill-btn hidden sm:inline-flex items-center gap-2 h-9 px-2.5 bg-window/75 text-xs cursor-pointer"
              title={`AniList: ${account.username}`}
            >
              {account.avatarUrl && (
                <img
                  src={account.avatarUrl}
                  alt=""
                  className="h-5 w-5 rounded-full object-cover shrink-0"
                />
              )}
              <span className="hidden min-[1340px]:inline max-w-[96px] truncate text-xs font-medium">
                {account.username}
              </span>
            </button>
          )}

          <button
            onClick={() => navigateTab("settings")}
            className={`pill-btn h-9 w-9 px-0 inline-flex items-center justify-center cursor-pointer ${
              !showWizard && tab === "settings"
                ? "bg-accent text-accent-fg !border-accent"
                : "bg-window/75 text-muted hover:text-fg"
            }`}
            title="Settings"
          >
            <Settings className="h-4 w-4 shrink-0" />
          </button>
        </div>
      </header>

      {/* Main Content Area */}
      <main className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden">
        {errorBanner && (
          <div className="flex items-center justify-between gap-3 px-4 py-2 bg-danger/15 border-b border-danger/40 text-xs shrink-0">
            <span className="flex items-center gap-2 truncate">
              <AlertCircle className="h-4 w-4 shrink-0 text-danger" />
              <span className="truncate">{errorBanner}</span>
            </span>
            <button
              onClick={() => setErrorBanner(null)}
              className="underline shrink-0 cursor-pointer"
            >
              Dismiss
            </button>
          </div>
        )}

        <div
          key={showWizard ? "wizard" : tab}
          className="animate-view-enter flex-1 overflow-y-auto px-5 py-6 md:px-8 md:py-7"
        >
          {showWizard && settings ? (
            <SetupWizard
              appInfo={appInfo}
              settings={settings}
              account={account}
              engine={engine}
              progress={progress}
              onAccountChange={(acct) => {
                setAccount(acct);
                refreshLibraryAndInfo().catch(() => {});
              }}
              onUpdateSettings={patchSettings}
              onStartEngine={async () => {
                await runEngineAction("start", api.startEngine);
              }}
              onBootstrapEngine={async () => {
                await runEngineAction("bootstrap", api.bootstrapEngine);
              }}
              onComplete={async () => {
                await patchSettings({ onboardingCompleted: true });
                await refreshLibraryAndInfo();
                setShowWizard(false);
                setTab("library");
              }}
            />
          ) : tab === "library" ? (
            <div className="max-w-[1920px] mx-auto">
              <LibraryView
                entries={library}
                remoteConfigured={remoteConfigured}
                serverLibrary={serverLibrary}
                syncingServer={syncingServer}
                onSyncServer={syncServer}
                continueItems={continueItems}
                account={account}
                settings={settings}
                pendingSyncs={appInfo?.db.pendingSyncs ?? 0}
                updatesByEntry={updatesByEntry}
                checkingUpdates={checkingUpdates}
                onCheckUpdates={handleCheckUpdates}
                onUpdateSettings={patchSettings}
                onRefresh={refreshLibraryAndInfo}
                onOpenSetup={() => setShowWizard(true)}
                onSearchExtensions={(q) => {
                  setPaletteInitialQuery(q);
                  setPaletteAutoExtSearch(true);
                  setShowCommandPalette(true);
                }}
                onSelectEntry={(entry, initialMode) => {
                  setSelectedEntryInitialMode(initialMode);
                  setSelectedEntryId(entry.id);
                }}
                onOpenReader={(session) => setReaderSession(session)}
              />
            </div>
          ) : tab === "browse" ? (
            <div className="max-w-[1920px] mx-auto">
              <BrowseView
                engine={engine}
                onLibraryChanged={refreshLibraryAndInfo}
              />
            </div>
          ) : tab === "extensions" ? (
            <div className="max-w-5xl mx-auto space-y-5">
              <h1
                className="text-2xl font-bold tracking-tight"
                title="Manage Mihon/Keiyoushi index.pb repositories, install sources, and update extensions"
              >
                Extensions
              </h1>
              <div className="rounded-xl border border-border/80 bg-surface p-5 md:p-6">
                <ExtensionsManager
                  engine={engine}
                  progress={progress}
                  onUpdateCountChange={setExtUpdateCount}
                  onStartEngine={async () => {
                    await runEngineAction("start", api.startEngine);
                  }}
                  onBootstrapEngine={async () => {
                    await runEngineAction("bootstrap", api.bootstrapEngine);
                  }}
                />
              </div>
            </div>
          ) : tab === "downloads" ? (
            <DownloadsAndLocalView
              appInfo={appInfo}
              settings={settings}
              onOpenReader={(session) => setReaderSession(session)}
            />
          ) : (
            /* Clean Tabbed Settings View */
            <div className="max-w-5xl mx-auto space-y-6">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <h1 className="text-2xl font-bold tracking-tight">Settings</h1>
                <button
                  onClick={() => setShowWizard(true)}
                  className="btn-surface inline-flex items-center gap-2 h-9 px-3.5 rounded-full bg-surface text-[13px] font-medium cursor-pointer"
                  title="Re-run first-run AniList & extension setup"
                >
                  <Sparkles className="h-4 w-4 text-accent" />
                  Setup Wizard
                </button>
              </div>

              <div className="grid grid-cols-1 md:grid-cols-[224px_1fr] gap-6 items-start">
                {/* Settings Left Category Nav + Quiet Build Footer */}
                <div className="flex flex-col gap-4">
                  <nav className="flex md:flex-col gap-1.5 overflow-x-auto md:overflow-visible pb-1 md:pb-0">
                    {(
                      [
                        ["appearance", "Appearance & Layout", Palette],
                        ["reader", "Reader & Presets", SlidersHorizontal],
                        ["sync", "Sync & Auto-Check", Bell],
                        ["engine", "Engine & Storage", Server],
                        ["backups", "Updates & Backups", HardDrive],
                      ] as const
                    ).map(([id, label, Icon]) => (
                      <button
                        key={id}
                        onClick={() => setSettingsSection(id)}
                        className={`inline-flex items-center gap-2.5 px-3.5 py-2.5 rounded-lg text-[13px] font-medium whitespace-nowrap cursor-pointer transition-colors ${
                          settingsSection === id
                            ? "bg-accent text-accent-fg"
                            : "text-muted hover:text-fg hover:bg-surface"
                        }`}
                      >
                        <Icon className="h-4 w-4 shrink-0" />
                        {label}
                      </button>
                    ))}
                  </nav>

                  {appInfo && (
                    <div className="hidden md:flex flex-col gap-1.5 px-3.5 pt-3.5 border-t border-border/60 text-[11px] text-muted">
                      <div className="flex items-center justify-between">
                        <span className="font-semibold text-fg/90">
                          Koosuto
                        </span>
                        <span className="font-mono text-accent font-semibold">
                          {appInfo.version}
                        </span>
                      </div>
                      <div className="flex items-center justify-between text-[10px]">
                        <span>
                          {appInfo.platform} · {appInfo.arch}
                        </span>
                        <span>
                          {appInfo.paths.portable ? "Portable" : "Standard"}
                        </span>
                      </div>
                    </div>
                  )}
                </div>

                {/* Active Settings Panel — soft opacity crossfade only (no header/nav remount flash!) */}
                <div
                  key={settingsSection}
                  className="animate-fade-soft space-y-4 min-w-0"
                >
                  {settingsSection === "appearance" && settings && (
                    <>
                      {/* Native OS Theme + Matugen + Custom Override + Transparency + Color Wheel */}
                      <section className="rounded-xl border border-border bg-surface p-4 space-y-4">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex items-center gap-2.5">
                            <Palette className="h-4 w-4 text-accent" />
                            <div>
                              <h2 className="text-sm font-semibold">
                                Theme, Matugen &amp; Accent Color Wheel
                              </h2>
                              <p className="text-xs text-muted">
                                Active:{" "}
                                <strong>{theme?.themeName ?? "..."}</strong> (
                                {theme?.source ?? "..."} ·{" "}
                                {theme?.scheme ?? "..."})
                              </p>
                            </div>
                          </div>
                          <div className="flex flex-wrap items-center gap-1.5">
                            {(
                              [
                                ["system", "System"],
                                ...(theme?.supportsTransparency
                                  ? ([["matugen", "Matugen"]] as const)
                                  : []),
                                ["dark", "Warm Dark"],
                                ["light", "Warm Light"],
                                ["amoled", "AMOLED"],
                                ["custom", "Custom"],
                              ] as const
                            ).map(([mode, label]) => (
                              <button
                                key={mode}
                                onClick={() =>
                                  patchSettings({ themeOverride: mode })
                                }
                                className={`px-2.5 py-1 rounded-md text-xs font-medium border cursor-pointer transition-colors ${
                                  settings.themeOverride === mode
                                    ? "bg-accent text-accent-fg border-accent"
                                    : "border-border bg-window text-muted hover:text-fg"
                                }`}
                              >
                                {label}
                              </button>
                            ))}
                          </div>
                        </div>

                        {/* Matugen Path Override (Linux) */}
                        {theme?.supportsTransparency &&
                          settings.themeOverride === "matugen" && (
                            <div className="rounded-lg border border-border bg-window/75 p-3 space-y-1.5 text-xs">
                              <div className="font-medium">
                                Matugen Palette File (Optional)
                              </div>
                              <div className="text-[11px] text-muted">
                                Leave blank to auto-detect{" "}
                                <code>~/.config/matugen/colors.json</code> or{" "}
                                <code>~/.config/gtk-4.0/colors.css</code>, or
                                specify a custom Matugen JSON/CSS file path.
                              </div>
                              <div className="flex gap-2">
                                <input
                                  type="text"
                                  value={settings.matugenPath}
                                  onChange={(e) =>
                                    patchSettingsDebounced({
                                      matugenPath: e.target.value,
                                    })
                                  }
                                  placeholder="Auto-detect (~/.config/matugen/colors.json)"
                                  className="flex-1 rounded-md border border-border bg-surface px-2.5 py-1.5 text-xs font-mono text-fg focus:outline-none focus:border-accent"
                                />
                              </div>
                            </div>
                          )}

                        {/* Interactive Color Wheel Studio */}
                        <div className="rounded-lg border border-border bg-window/75 p-3.5 space-y-3">
                          <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                            <div className="inline-flex rounded-md border border-border bg-surface p-0.5">
                              {(
                                [
                                  ["accent", "Accent"],
                                  ...(settings.themeOverride === "custom"
                                    ? ([
                                        ["window", "Background"],
                                        ["surface", "Cards"],
                                        ["text", "Text"],
                                      ] as const)
                                    : []),
                                ] as const
                              ).map(([id, label]) => (
                                <button
                                  key={id}
                                  onClick={() => setWheelTarget(id)}
                                  className={`px-2.5 py-1 rounded-sm text-xs font-medium cursor-pointer transition-colors ${
                                    wheelTarget === id
                                      ? "bg-accent text-accent-fg"
                                      : "text-muted hover:text-fg"
                                  }`}
                                >
                                  {label}
                                </button>
                              ))}
                            </div>

                            {settings.customAccentColor && (
                              <button
                                onClick={() =>
                                  patchSettings({ customAccentColor: "" })
                                }
                                className="text-[11px] text-muted hover:text-fg underline cursor-pointer"
                              >
                                Reset Accent to Theme Default
                              </button>
                            )}
                          </div>

                          <ColorWheelPicker
                            value={
                              wheelTarget === "accent"
                                ? settings.customAccentColor ||
                                  theme?.accentBg ||
                                  "#d4845a"
                                : wheelTarget === "window"
                                  ? settings.customWindowBg
                                  : wheelTarget === "surface"
                                    ? settings.customSurfaceBg
                                    : settings.customWindowFg
                            }
                            onChange={(hex) => {
                              if (wheelTarget === "accent") {
                                patchSettingsDebounced({
                                  customAccentColor: hex,
                                });
                              } else if (wheelTarget === "window") {
                                patchSettingsDebounced({ customWindowBg: hex });
                              } else if (wheelTarget === "surface") {
                                patchSettingsDebounced({
                                  customSurfaceBg: hex,
                                });
                              } else {
                                patchSettingsDebounced({ customWindowFg: hex });
                              }
                            }}
                          />
                        </div>

                        {/* Linux Transparent Window Background Slider */}
                        {theme?.supportsTransparency && (
                          <div className="rounded-lg border border-border bg-window/75 p-3.5 space-y-1.5 text-xs">
                            <div className="flex items-center justify-between">
                              <div>
                                <div className="font-medium">
                                  Window Background Opacity (Linux Compositor)
                                </div>
                                <div className="text-[11px] text-muted">
                                  Lower opacity lets your Hyprland / Wayland /
                                  KWin backdrop and blur shine through.
                                </div>
                              </div>
                              <span className="font-mono font-semibold tabular-nums">
                                {Math.round(
                                  (settings.windowOpacity ?? 1) * 100
                                )}
                                %
                              </span>
                            </div>
                            <input
                              type="range"
                              min={55}
                              max={100}
                              value={Math.round(
                                (settings.windowOpacity ?? 1) * 100
                              )}
                              onChange={(e) =>
                                patchSettingsDebounced({
                                  windowOpacity: Number(e.target.value) / 100,
                                })
                              }
                              className="w-full"
                            />
                          </div>
                        )}

                        {theme && (
                          <div className="grid grid-cols-3 sm:grid-cols-6 gap-2 text-[11px]">
                            {[
                              ["Window", theme.windowBg],
                              ["Surface", theme.surfaceBg],
                              ["Header", theme.headerBg],
                              ["Border", theme.borderColor],
                              ["Accent", theme.accentBg],
                              ["Text", theme.windowFg],
                            ].map(([label, color]) => (
                              <div
                                key={label}
                                className="rounded-md border border-border bg-window p-2 flex items-center gap-2"
                              >
                                <span
                                  className="h-4 w-4 rounded-xs border border-border shrink-0"
                                  style={{ backgroundColor: color }}
                                />
                                <div className="min-w-0">
                                  <div className="font-medium truncate">
                                    {label}
                                  </div>
                                  <div className="text-muted font-mono truncate">
                                    {color}
                                  </div>
                                </div>
                              </div>
                            ))}
                          </div>
                        )}
                      </section>

                      {/* Typography & Unified Corner Roundness */}
                      <section className="rounded-xl border border-border bg-surface p-4 space-y-4">
                        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                          {/* Font Override */}
                          <div
                            className="rounded-lg border border-border bg-window/75 p-3.5 space-y-2.5 text-xs"
                            title="Switch between bundled Plus Jakarta Sans, OS system font, or any installed font"
                          >
                            <div className="flex items-center gap-2">
                              <Type className="h-4 w-4 text-accent" />
                              <div className="font-semibold">Font</div>
                            </div>
                            <div className="pill-group flex-wrap">
                              {(
                                [
                                  ["app", "Default"],
                                  ["system", "System"],
                                  ["custom", "Custom"],
                                ] as const
                              ).map(([mode, label]) => (
                                <button
                                  key={mode}
                                  onClick={() =>
                                    patchSettings({ fontMode: mode })
                                  }
                                  className={`pill-btn px-3 py-1.5 text-xs font-medium cursor-pointer ${
                                    settings.fontMode === mode
                                      ? "bg-accent text-accent-fg !border-accent"
                                      : "bg-surface text-muted hover:text-fg"
                                  }`}
                                >
                                  {label}
                                </button>
                              ))}
                            </div>
                            {settings.fontMode === "custom" && (
                              <input
                                type="text"
                                value={settings.customFontFamily}
                                onChange={(e) =>
                                  patchSettingsDebounced({
                                    customFontFamily: e.target.value,
                                  })
                                }
                                placeholder="e.g. Inter, Rubik, Adwaita Sans, JetBrains Mono"
                                className="w-full rounded-md border border-border bg-surface px-2.5 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                              />
                            )}
                          </div>

                          {/* Corner Roundness Override */}
                          <div
                            className="rounded-lg border border-border bg-window/75 p-3.5 space-y-2.5 text-xs"
                            title="Unified corner radius across all cards, buttons, inputs, and modals"
                          >
                            <div className="flex items-center gap-2">
                              <SquareRoundCorner className="h-4 w-4 text-accent" />
                              <div className="font-semibold">Roundness</div>
                            </div>
                            <div className="pill-group flex-wrap">
                              {(
                                [
                                  ["sharp", "Sharp"],
                                  ["subtle", "Subtle"],
                                  ["default", "Balanced"],
                                  ["rounded", "Soft"],
                                  ["pill", "Round"],
                                ] as const
                              ).map(([val, label]) => (
                                <button
                                  key={val}
                                  onClick={() =>
                                    patchSettings({ uiRoundness: val })
                                  }
                                  className={`pill-btn px-2.5 py-1.5 text-xs font-medium cursor-pointer ${
                                    settings.uiRoundness === val
                                      ? "bg-accent text-accent-fg !border-accent"
                                      : "bg-surface text-muted hover:text-fg"
                                  }`}
                                >
                                  {label}
                                </button>
                              ))}
                            </div>
                          </div>
                        </div>

                        {/* Display Scaling */}
                        <div
                          className="rounded-lg border border-border bg-window/75 p-3.5 text-xs"
                          title="Auto adapts cleanly from 720p to 4K (shortcuts: Ctrl + / - / 0)"
                        >
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="flex items-center gap-2">
                              <Monitor className="h-4 w-4 text-accent" />
                              <span className="font-semibold">UI Scale</span>
                            </div>
                            <div className="pill-group flex-wrap">
                              {(
                                [
                                  ["auto", "Auto"],
                                  ["85", "85%"],
                                  ["95", "95%"],
                                  ["100", "100%"],
                                  ["110", "110%"],
                                  ["120", "120%"],
                                  ["130", "130%"],
                                ] as const
                              ).map(([val, label]) => (
                                <button
                                  key={val}
                                  onClick={() =>
                                    patchSettings({ uiScale: val })
                                  }
                                  className={`pill-btn px-2.5 py-1 text-xs font-medium cursor-pointer ${
                                    settings.uiScale === val
                                      ? "bg-accent text-accent-fg !border-accent"
                                      : "bg-surface text-muted hover:text-fg"
                                  }`}
                                >
                                  {label}
                                </button>
                              ))}
                            </div>
                          </div>
                        </div>
                      </section>

                      {/* Library Layout Presets with Live Visual Previews */}
                      <section className="rounded-xl border border-border bg-surface p-4 space-y-4">
                        <div
                          className="flex items-center gap-2.5"
                          title="Preview and pick a library layout, or fine-tune title language and badges"
                        >
                          <LayoutGrid className="h-4 w-4 text-accent" />
                          <h2 className="text-sm font-semibold">
                            Library Layout
                          </h2>
                        </div>

                        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
                          {LAYOUT_PRESETS.map((preset) => {
                            const active =
                              settings.libraryLayout ===
                              preset.patch.libraryLayout;
                            return (
                              <button
                                key={preset.id}
                                onClick={() => patchSettings(preset.patch)}
                                className={`rounded-lg border p-3 text-left cursor-pointer transition-colors space-y-2.5 ${
                                  active
                                    ? "border-accent bg-accent/12"
                                    : "border-border bg-window hover:border-accent"
                                }`}
                              >
                                <LayoutPreviewThumb
                                  layout={
                                    preset.patch.libraryLayout ?? "comfortable"
                                  }
                                />
                                <div>
                                  <div className="font-semibold flex items-center justify-between">
                                    <span>{preset.name}</span>
                                    {active && (
                                      <span className="text-[10px] px-1.5 py-0.5 rounded-xs bg-accent text-accent-fg font-semibold">
                                        Active
                                      </span>
                                    )}
                                  </div>
                                  <div className="text-[11px] text-muted mt-0.5">
                                    {preset.description}
                                  </div>
                                </div>
                              </button>
                            );
                          })}
                        </div>

                        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
                          <div className="rounded-lg border border-border bg-window p-3 flex items-center justify-between gap-2">
                            <span>Preferred Title Language</span>
                            <ThemedSelect
                              size="sm"
                              align="right"
                              value={settings.titleLanguage}
                              onChange={(val) =>
                                patchSettings({
                                  titleLanguage: val as
                                    | "english"
                                    | "romaji"
                                    | "native",
                                })
                              }
                              options={[
                                { value: "english", label: "English" },
                                { value: "romaji", label: "Romaji" },
                                { value: "native", label: "Native" },
                              ]}
                            />
                          </div>

                          <div className="rounded-lg border border-border bg-window p-3 flex flex-wrap items-center gap-4">
                            <label className="inline-flex items-center gap-1.5 cursor-pointer">
                              <input
                                type="checkbox"
                                checked={settings.showContinueShelf}
                                onChange={(e) =>
                                  patchSettings({
                                    showContinueShelf: e.target.checked,
                                  })
                                }
                              />
                              Continue Shelf
                            </label>
                            <label className="inline-flex items-center gap-1.5 cursor-pointer">
                              <input
                                type="checkbox"
                                checked={settings.showCountryBadges}
                                onChange={(e) =>
                                  patchSettings({
                                    showCountryBadges: e.target.checked,
                                  })
                                }
                              />
                              Country Tags
                            </label>
                            <label className="inline-flex items-center gap-1.5 cursor-pointer">
                              <input
                                type="checkbox"
                                checked={settings.showProgressBars}
                                onChange={(e) =>
                                  patchSettings({
                                    showProgressBars: e.target.checked,
                                  })
                                }
                              />
                              Progress Bars
                            </label>
                            <label
                              className="inline-flex items-center gap-1.5 cursor-pointer"
                              title="Smooth inertia wheel scrolling across library, settings, and drawers"
                            >
                              <input
                                type="checkbox"
                                checked={settings.smoothScrollEnabled ?? true}
                                onChange={(e) =>
                                  patchSettings({
                                    smoothScrollEnabled: e.target.checked,
                                  })
                                }
                              />
                              Smooth Scroll
                            </label>
                          </div>
                        </div>
                      </section>
                    </>
                  )}

                  {settingsSection === "reader" && settings && (
                    <section className="rounded-xl border border-border bg-surface p-4 space-y-4">
                      <div
                        className="flex items-center gap-2.5"
                        title="HUD stays hidden while scrolling; move to the top/bottom edge, click, or press M/Tab to reveal it"
                      >
                        <SlidersHorizontal className="h-4 w-4 text-accent" />
                        <h2 className="text-sm font-semibold">
                          Reader Defaults &amp; Presets
                        </h2>
                      </div>

                      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 text-xs">
                        {READER_PRESETS.map((preset) => (
                          <button
                            key={preset.id}
                            onClick={() => patchSettings(preset.patch)}
                            className="rounded-lg border border-border bg-window hover:border-accent p-3 text-left cursor-pointer transition-colors"
                          >
                            <div className="font-semibold">{preset.name}</div>
                            <div className="text-[11px] text-muted mt-0.5">
                              {preset.description}
                            </div>
                          </button>
                        ))}
                      </div>

                      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
                        <div className="rounded-lg border border-border bg-window p-3 space-y-1.5">
                          <div className="text-muted">Default Reading Mode</div>
                          <ThemedSelect
                            size="sm"
                            className="w-full"
                            value={settings.readerDefaultMode}
                            onChange={(val) =>
                              patchSettings({
                                readerDefaultMode:
                                  val as AppSettings["readerDefaultMode"],
                              })
                            }
                            options={[
                              {
                                value: "long-strip",
                                label: "Scroll Down (Default)",
                              },
                              {
                                value: "single-ltr",
                                label: "Single (Right = Next)",
                              },
                              {
                                value: "spread-ltr",
                                label: "Spread (Right = Next)",
                              },
                              {
                                value: "single-rtl",
                                label: "Single (RTL Flip)",
                              },
                              {
                                value: "spread-rtl",
                                label: "Spread (RTL Flip)",
                              },
                            ]}
                          />
                        </div>

                        <label className="rounded-lg border border-border bg-window p-3 space-y-1.5">
                          <div className="flex justify-between text-muted">
                            <span>Scroll Strip Width</span>
                            <span>{settings.readerStripWidthPct}%</span>
                          </div>
                          <input
                            type="range"
                            min={35}
                            max={100}
                            value={settings.readerStripWidthPct}
                            onChange={(e) =>
                              patchSettings({
                                readerStripWidthPct: Number(e.target.value),
                              })
                            }
                            className="w-full"
                          />
                        </label>

                        <label className="rounded-lg border border-border bg-window p-3 space-y-1.5">
                          <div className="flex justify-between text-muted">
                            <span>Scroll Page Gap</span>
                            <span>{settings.readerPageGapPx}px</span>
                          </div>
                          <input
                            type="range"
                            min={0}
                            max={32}
                            step={2}
                            value={settings.readerPageGapPx}
                            onChange={(e) =>
                              patchSettings({
                                readerPageGapPx: Number(e.target.value),
                              })
                            }
                            className="w-full"
                          />
                        </label>

                        <label className="rounded-lg border border-border bg-window p-3 space-y-1.5">
                          <div className="flex justify-between text-muted">
                            <span>Preload Pages Ahead</span>
                            <span>{settings.readerPreloadPages}</span>
                          </div>
                          <input
                            type="range"
                            min={2}
                            max={12}
                            value={settings.readerPreloadPages}
                            onChange={(e) =>
                              patchSettings({
                                readerPreloadPages: Number(e.target.value),
                              })
                            }
                            className="w-full"
                          />
                        </label>

                        <label className="rounded-lg border border-border bg-window p-3 space-y-1.5">
                          <div className="flex justify-between text-muted">
                            <span>Auto-Preload Next Chapters</span>
                            <span>
                              {(settings.autoPreloadNextChapters ?? 0) === 0
                                ? "Off (Next 1 opening)"
                                : `Next ${settings.autoPreloadNextChapters} ch`}
                            </span>
                          </div>
                          <input
                            type="range"
                            min={0}
                            max={3}
                            value={settings.autoPreloadNextChapters ?? 0}
                            onChange={(e) =>
                              patchSettings({
                                autoPreloadNextChapters: Number(e.target.value),
                              })
                            }
                            className="w-full"
                          />
                        </label>

                        <label className="rounded-lg border border-border bg-window p-3 space-y-1.5">
                          <div className="flex justify-between text-muted">
                            <span>Warmth</span>
                            <span>{settings.readerWarmth}%</span>
                          </div>
                          <input
                            type="range"
                            min={0}
                            max={60}
                            value={settings.readerWarmth}
                            onChange={(e) =>
                              patchSettings({
                                readerWarmth: Number(e.target.value),
                              })
                            }
                            className="w-full"
                          />
                        </label>

                        <div className="rounded-lg border border-border bg-window p-3 flex items-center">
                          <label className="inline-flex items-center gap-2 cursor-pointer">
                            <input
                              type="checkbox"
                              checked={settings.readerShowPageNumbers}
                              onChange={(e) =>
                                patchSettings({
                                  readerShowPageNumbers: e.target.checked,
                                })
                              }
                            />
                            Show corner page number while HUD is hidden
                          </label>
                        </div>
                      </div>

                      {/* Custom Keyboard Shortcuts Editor */}
                      <div className="border-t border-border pt-4 space-y-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex items-center gap-2">
                            <Keyboard className="h-4 w-4 text-accent" />
                            <div>
                              <div className="text-sm font-semibold">
                                Custom Reader Keyboard Shortcuts
                              </div>
                              <div className="text-[11px] text-muted">
                                Click any key pill and press a new key to rebind
                                (Esc cancels).
                              </div>
                            </div>
                          </div>
                          <button
                            onClick={() => {
                              setRebindingKey(null);
                              patchSettings({
                                readerKeybinds: { ...DEFAULT_READER_KEYBINDS },
                              });
                            }}
                            className="btn-surface inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-window text-xs font-medium text-muted hover:text-fg cursor-pointer"
                          >
                            <RotateCcw className="h-3.5 w-3.5" />
                            Reset Defaults
                          </button>
                        </div>

                        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 text-xs">
                          {(() => {
                            const kb = resolveKeybinds(settings.readerKeybinds);
                            return KEYBIND_LABELS.map((item) => {
                              const recording = rebindingKey === item.field;
                              return (
                                <div
                                  key={item.field}
                                  className="rounded-lg border border-border bg-window px-3 py-2.5 flex items-center justify-between gap-2"
                                >
                                  <div className="min-w-0">
                                    <div className="font-medium truncate">
                                      {item.label}
                                    </div>
                                    <div className="text-[11px] text-muted truncate">
                                      {item.description}
                                    </div>
                                  </div>
                                  <button
                                    onClick={() =>
                                      setRebindingKey(
                                        recording ? null : item.field
                                      )
                                    }
                                    className={`min-w-[68px] px-2.5 py-1 rounded-md border text-xs font-mono font-semibold text-center cursor-pointer transition-colors shrink-0 ${
                                      recording
                                        ? "border-accent bg-accent text-accent-fg animate-pulse"
                                        : "border-border bg-surface text-fg hover:border-accent"
                                    }`}
                                  >
                                    {recording
                                      ? "Press key..."
                                      : formatKeyLabel(kb[item.field])}
                                  </button>
                                </div>
                              );
                            });
                          })()}
                        </div>
                      </div>
                    </section>
                  )}

                  {settingsSection === "sync" && settings && (
                    <section className="rounded-xl border border-border bg-surface p-4 space-y-4 text-xs">
                      <div
                        className="flex items-center gap-2.5"
                        title="Configure AniList progress thresholds, auto-transitions, and background update checks"
                      >
                        <Bell className="h-4 w-4 text-accent" />
                        <h2 className="text-sm font-semibold">
                          Sync, Privacy &amp; Auto-Check
                        </h2>
                      </div>

                      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                        <label className="rounded-lg border border-border bg-window p-3 space-y-1.5">
                          <div className="font-medium">
                            Auto-Sync Trigger (%)
                          </div>
                          <input
                            type="number"
                            min={50}
                            max={100}
                            value={settings.syncTriggerPercent}
                            onChange={(e) =>
                              patchSettings({
                                syncTriggerPercent: Math.min(
                                  100,
                                  Math.max(50, Number(e.target.value) || 80)
                                ),
                              })
                            }
                            className="w-full rounded border border-border bg-surface px-2.5 py-1 text-sm text-fg"
                          />
                        </label>

                        <div className="rounded-lg border border-border bg-window p-3 space-y-1.5">
                          <div className="font-medium">
                            Background Update Interval
                          </div>
                          <ThemedSelect
                            size="sm"
                            className="w-full"
                            value={String(settings.autoCheckIntervalMinutes)}
                            onChange={(val) =>
                              patchSettings({
                                autoCheckIntervalMinutes: Number(val),
                              })
                            }
                            options={[
                              { value: "0", label: "Manual only" },
                              { value: "30", label: "Every 30 minutes" },
                              { value: "60", label: "Every 1 hour" },
                              { value: "120", label: "Every 2 hours" },
                              { value: "360", label: "Every 6 hours" },
                            ]}
                          />
                        </div>
                      </div>

                      <div className="space-y-2.5">
                        <label className="flex items-center gap-2.5 cursor-pointer">
                          <input
                            type="checkbox"
                            checked={settings.autoCheckUpdatesOnLaunch}
                            onChange={(e) =>
                              patchSettings({
                                autoCheckUpdatesOnLaunch: e.target.checked,
                              })
                            }
                          />
                          <span>
                            Auto-check Reading manga for new chapters on launch
                          </span>
                        </label>
                        <label className="flex items-center gap-2.5 cursor-pointer">
                          <input
                            type="checkbox"
                            checked={settings.autoMovePlanningToReading}
                            onChange={(e) =>
                              patchSettings({
                                autoMovePlanningToReading: e.target.checked,
                              })
                            }
                          />
                          <span>
                            Auto-move PLANNING → READING when starting Chapter 1
                          </span>
                        </label>
                        <label className="flex items-center gap-2.5 cursor-pointer">
                          <input
                            type="checkbox"
                            checked={settings.autoMarkCompleted}
                            onChange={(e) =>
                              patchSettings({
                                autoMarkCompleted: e.target.checked,
                              })
                            }
                          />
                          <span>
                            Auto-mark COMPLETED when finishing final known
                            chapter
                          </span>
                        </label>
                        <label className="flex items-center gap-2.5 cursor-pointer">
                          <input
                            type="checkbox"
                            checked={settings.autoPrivateNsfw}
                            onChange={(e) =>
                              patchSettings({
                                autoPrivateNsfw: e.target.checked,
                              })
                            }
                          />
                          <span>
                            Auto-enable Private / Do Not Sync for Adult (+18)
                            entries
                          </span>
                        </label>
                        <label
                          className="flex items-center gap-2.5 cursor-pointer"
                          title="Frees disk space automatically after you finish reading a downloaded chapter. Pinned downloads are never deleted."
                        >
                          <input
                            type="checkbox"
                            checked={settings.autoDeleteReadDownloads ?? false}
                            onChange={(e) =>
                              patchSettings({
                                autoDeleteReadDownloads: e.target.checked,
                              })
                            }
                          />
                          <span>
                            Auto-delete unpinned downloaded .cbz chapters after
                            finishing them
                          </span>
                        </label>
                      </div>

                      {/* Discord Rich Presence (Privacy-First: respects Incognito, Private & 18+) */}
                      <div className="border-t border-border pt-4 space-y-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <label
                            className="flex items-center gap-2.5 cursor-pointer font-semibold text-sm"
                            title="Shows your current manga & chapter in Discord. Automatically hidden during Incognito, Private manga, or 18+ titles."
                          >
                            <input
                              type="checkbox"
                              checked={settings.discordRpcEnabled ?? false}
                              onChange={(e) =>
                                patchSettings({
                                  discordRpcEnabled: e.target.checked,
                                })
                              }
                            />
                            Discord Rich Presence
                          </label>
                          {discordStatusMsg && (
                            <span className="text-[11px] text-accent">
                              {discordStatusMsg}
                            </span>
                          )}
                        </div>

                        {settings.discordRpcEnabled && (
                          <div className="rounded-xl border border-border/80 bg-window/75 p-3 space-y-2.5 text-xs">
                            <div className="flex flex-wrap items-center gap-2">
                              <input
                                type="text"
                                value={discordClientDraft}
                                onChange={(e) =>
                                  setDiscordClientDraft(e.target.value)
                                }
                                placeholder="Discord Application ID (from discord.com/developers/applications)"
                                className="flex-1 min-w-[200px] rounded-full border border-border bg-surface px-3.5 py-1.5 text-xs font-mono text-fg focus:outline-none focus:border-accent"
                              />
                              <div className="pill-group pill-compact">
                                <button
                                  onClick={async () => {
                                    await patchSettings({
                                      discordClientId:
                                        discordClientDraft.trim(),
                                    });
                                    const res = await api.setDiscordPresence({
                                      details: "Koosuto Manga Reader",
                                      activityState: "Browsing Library",
                                      largeImage: null,
                                      isPrivateOrAdult: false,
                                    });
                                    setDiscordStatusMsg(res);
                                  }}
                                  className="pill-btn px-3 py-1.5 bg-accent text-accent-fg !border-accent text-xs font-semibold cursor-pointer"
                                >
                                  Save &amp; Test
                                </button>
                                <button
                                  onClick={() =>
                                    api
                                      .openExternalUrl(
                                        "https://discord.com/developers/applications"
                                      )
                                      .catch(() => {})
                                  }
                                  className="pill-btn inline-flex items-center gap-1 px-3 py-1.5 bg-surface text-xs text-muted hover:text-fg cursor-pointer"
                                  title="Create a free Discord App named 'Koosuto' and copy its Application ID"
                                >
                                  <ExternalLink className="h-3 w-3" /> Portal
                                </button>
                              </div>
                            </div>
                          </div>
                        )}
                      </div>
                    </section>
                  )}

                  {settingsSection === "engine" && settings && (
                    <>
                      {/* Suwayomi Engine Card */}
                      <section className="rounded-xl border border-border bg-surface p-4 space-y-4">
                        <div className="flex flex-wrap items-center justify-between gap-3">
                          <div className="flex items-center gap-2.5">
                            <Server className="h-4 w-4 text-accent" />
                            <div>
                              <h2 className="text-sm font-semibold">
                                Extension Engine (Suwayomi-Server)
                              </h2>
                              <p className="text-xs text-muted">
                                GraphQL:{" "}
                                <code>{engine?.graphqlUrl ?? "..."}</code>
                                {engine?.serverVersion
                                  ? ` · ${engine.serverVersion}`
                                  : ""}
                              </p>
                            </div>
                          </div>
                          <div className="flex items-center gap-2 text-xs">
                            <span
                              className={`inline-block h-2 w-2 rounded-full ${engineDotColor}`}
                            />
                            <span className="capitalize font-medium">
                              {engine?.state ?? "unknown"}
                            </span>
                          </div>
                        </div>

                        <div className="flex flex-wrap items-center gap-2">
                          <div className="pill-group">
                            <button
                              disabled={busyAction !== null}
                              onClick={() =>
                                patchSettings({ engineMode: "sidecar" })
                              }
                              className={`pill-btn px-3.5 py-1.5 text-xs font-medium cursor-pointer ${
                                settings.engineMode === "sidecar"
                                  ? "bg-accent text-accent-fg !border-accent"
                                  : "bg-window text-muted hover:text-fg"
                              }`}
                              title="Run bundled portable Suwayomi-Server locally"
                            >
                              Local Sidecar
                            </button>
                            <button
                              disabled={busyAction !== null}
                              onClick={() =>
                                patchSettings({ engineMode: "remote" })
                              }
                              className={`pill-btn px-3.5 py-1.5 text-xs font-medium cursor-pointer ${
                                settings.engineMode === "remote"
                                  ? "bg-accent text-accent-fg !border-accent"
                                  : "bg-window text-muted hover:text-fg"
                              }`}
                              title="Connect to a self-hosted Suwayomi-Server on your LAN, NAS, or VPS"
                            >
                              Remote Server
                            </button>
                          </div>
                          {appInfo && (
                            <button
                              onClick={() =>
                                api
                                  .openPathInExplorer(
                                    appInfo.paths.suwayomiDataDir
                                  )
                                  .catch((e) => setErrorBanner(String(e)))
                              }
                              className="btn-surface inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-window text-xs font-medium cursor-pointer ml-auto"
                              title="Open Suwayomi data folder containing server.conf"
                            >
                              <FolderOpen className="h-3.5 w-3.5" />
                              server.conf
                            </button>
                          )}
                        </div>

                        {settings.engineMode === "remote" ? (
                          <form
                            onSubmit={(event) => {
                              event.preventDefault();
                              if (!busyAction) void connectRemote();
                            }}
                            className="rounded-xl border border-border/80 bg-window/75 p-3.5 space-y-3 text-xs"
                          >
                            <div className="flex flex-wrap items-center gap-2">
                              <input
                                type="url"
                                disabled={busyAction !== null}
                                required
                                aria-label="Suwayomi server URL"
                                value={remoteUrlDraft}
                                onChange={(e) => {
                                  setRemoteUrlDraft(e.target.value);
                                  setRemotePassDraft("");
                                }}
                                placeholder="http://192.168.1.50:4567 or https://suwayomi.example.com"
                                className="flex-1 min-w-[220px] rounded-lg border border-border bg-surface px-3 py-2 text-xs text-fg focus:outline-none focus:border-accent"
                              />
                              <button
                                type="submit"
                                disabled={busyAction !== null}
                                className="px-4 py-2 rounded-lg bg-accent text-accent-fg text-xs font-semibold cursor-pointer disabled:opacity-50"
                              >
                                {busyAction === "health"
                                  ? "Connecting…"
                                  : testSession
                                    ? "Test connection"
                                    : uiLogin ? "Sign in" : "Save & Test"}
                              </button>
                            </div>

                            <div className="flex flex-wrap items-center gap-2">
                              <span className="text-muted">Auth:</span>
                              <div className="pill-group flex-wrap">
                                {(
                                  [
                                    ["ui_login", "UI Login"],
                                    ["none", "None"],
                                    ["basic", "Basic Auth"],
                                    ["bearer", "Bearer Token"],
                                  ] as const
                                ).map(([m, label]) => (
                                  <button
                                    key={m}
                                    type="button"
                                    disabled={busyAction !== null}
                                    aria-pressed={remoteAuthModeDraft === m}
                                    onClick={() => {
                                      if (remoteAuthModeDraft !== m) setRemotePassDraft("");
                                      setRemoteAuthModeDraft(m);
                                    }}
                                    className={`pill-btn px-2.5 py-1 text-xs font-medium cursor-pointer ${
                                      remoteAuthModeDraft === m
                                        ? "bg-accent text-accent-fg !border-accent"
                                        : "bg-surface text-muted hover:text-fg"
                                    }`}
                                  >
                                    {label}
                                  </button>
                                ))}
                              </div>
                            </div>

                            {uiLogin && (
                              <p className="text-muted">
                                Use your Suwayomi account with the server’s <code>ui_login</code> mode.
                                Koosuto refreshes your session automatically and never saves your password.
                              </p>
                            )}
                            {uiLogin && /^http:\/\//i.test(remoteUrlDraft.trim()) && (
                              <p role="alert" className="text-warning">
                                HTTP sends your password and tokens unencrypted. Use HTTPS outside a trusted local network.
                              </p>
                            )}
                            {(uiLogin || remoteAuthModeDraft === "basic") && (
                              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                                <input
                                  type="text"
                                  aria-label="Suwayomi username"
                                  disabled={busyAction !== null}
                                  autoComplete="username"
                                  required={uiLogin}
                                  value={remoteUserDraft}
                                  onChange={(e) =>
                                    setRemoteUserDraft(e.target.value)
                                  }
                                  placeholder="Username"
                                  className="rounded-lg border border-border bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                                />
                                <input
                                  type="password"
                                  aria-label="Suwayomi password"
                                  disabled={busyAction !== null}
                                  autoComplete="current-password"
                                  required={uiLogin && !testSession}
                                  value={remotePassDraft}
                                  onChange={(e) =>
                                    setRemotePassDraft(e.target.value)
                                  }
                                  placeholder={testSession ? "Signed in" : "Password"}
                                  className="rounded-lg border border-border bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                                />
                              </div>
                            )}

                            {uiLogin && (
                              <div className="flex flex-wrap items-center justify-between gap-2">
                                {testSession ? (
                                  <span className="text-success" role="status">
                                    Signed in as {settings?.remoteSuwayomiUsername}
                                  </span>
                                ) : (
                                  <label className="flex items-center gap-2 text-muted cursor-pointer">
                                    <input
                                      type="checkbox"
                                      disabled={busyAction !== null}
                                      checked={rememberSuwayomi}
                                      onChange={(e) => setRememberSuwayomi(e.target.checked)}
                                    />
                                    Stay signed in (saves an unencrypted refresh token in the portable data folder)
                                  </label>
                                )}
                                {currentLogin && engine?.state !== "stopped" && (
                                  <button
                                    type="button"
                                    disabled={busyAction !== null}
                                    onClick={() => {
                                      setRemotePassDraft("");
                                      setRememberSuwayomi(false);
                                      void runEngineAction("logout", api.suwayomiLogout);
                                    }}
                                    className="btn-surface rounded-lg border border-border bg-surface px-3 py-1.5 cursor-pointer"
                                  >
                                    Sign out
                                  </button>
                                )}
                              </div>
                            )}

                            {remoteAuthModeDraft === "bearer" && (
                              <input
                                type="password"
                                disabled={busyAction !== null}
                                value={remotePassDraft}
                                onChange={(e) =>
                                  setRemotePassDraft(e.target.value)
                                }
                                placeholder="Bearer / API Token"
                                className="w-full rounded-lg border border-border bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                              />
                            )}
                            {engine?.mode === "remote" && engine.lastError && (
                              <p role="alert" className="text-danger">{engine.lastError}</p>
                            )}
                          </form>
                        ) : (
                          <div className="space-y-3">
                            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 text-xs">
                              <div className="rounded-md border border-border bg-window p-2.5 flex items-center justify-between gap-2">
                                <span>Portable Temurin JRE 21</span>
                                {engine?.assets.jreInstalled ? (
                                  <span className="flex items-center gap-1 text-success font-medium">
                                    <CheckCircle2 className="h-3.5 w-3.5" />{" "}
                                    Ready
                                  </span>
                                ) : (
                                  <span className="text-muted">
                                    Not installed
                                  </span>
                                )}
                              </div>
                              <div className="rounded-md border border-border bg-window p-2.5 flex items-center justify-between gap-2">
                                <span>Suwayomi-Server JAR</span>
                                {engine?.assets.suwayomiInstalled ? (
                                  <span className="flex items-center gap-1 text-success font-medium">
                                    <CheckCircle2 className="h-3.5 w-3.5" />
                                    {engine.assets.suwayomiVersion ?? "Ready"}
                                  </span>
                                ) : (
                                  <span className="text-muted">
                                    Not installed
                                  </span>
                                )}
                              </div>
                              <div className="rounded-md border border-border bg-window p-2.5 flex items-center justify-between gap-2">
                                <span>Bundled FlareSolverr</span>
                                {engine && !engine.assets.flaresolverrSupported ? (
                                  <span className="text-muted">
                                    Unavailable
                                  </span>
                                ) : engine?.assets.flaresolverrInstalled ? (
                                  <span className="flex items-center gap-1 text-success font-medium">
                                    <CheckCircle2 className="h-3.5 w-3.5" />
                                    {engine.assets.flaresolverrVersion ??
                                      "Ready"}
                                  </span>
                                ) : (
                                  <span className="text-muted">
                                    Not installed
                                  </span>
                                )}
                              </div>
                            </div>

                            {progress && engine?.state === "bootstrapping" && (
                              <div className="space-y-1.5 rounded-md border border-border bg-window p-3 text-xs">
                                <div className="flex justify-between gap-2">
                                  <span>{progress.message}</span>
                                  <span className="text-muted tabular-nums">
                                    {progress.downloadedBytes > 0
                                      ? `${formatBytes(progress.downloadedBytes)}${
                                          progress.totalBytes
                                            ? ` / ${formatBytes(progress.totalBytes)}`
                                            : ""
                                        }`
                                      : ""}
                                  </span>
                                </div>
                                <div className="h-1.5 w-full rounded-full bg-border overflow-hidden">
                                  <div
                                    className="h-full bg-accent transition-all"
                                    style={{
                                      width: `${Math.min(
                                        100,
                                        Math.max(4, progress.percent ?? 15)
                                      )}%`,
                                    }}
                                  />
                                </div>
                              </div>
                            )}

                            <div className="flex flex-wrap items-center gap-2">
                              {(!engine?.assets.jreInstalled ||
                                !engine?.assets.suwayomiInstalled ||
                                (engine?.assets.flaresolverrSupported &&
                                  !engine?.assets.flaresolverrInstalled)) && (
                                <button
                                  onClick={() =>
                                    runEngineAction(
                                      "bootstrap",
                                      api.bootstrapEngine
                                    )
                                  }
                                  disabled={busyAction !== null}
                                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer disabled:opacity-50"
                                >
                                  {busyAction === "bootstrap" ? (
                                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                  ) : (
                                    <Download className="h-3.5 w-3.5" />
                                  )}
                                  Bootstrap JRE + Suwayomi + FlareSolverr
                                </button>
                              )}

                              <button
                                onClick={() =>
                                  runEngineAction("start", api.startEngine)
                                }
                                disabled={
                                  busyAction !== null ||
                                  engine?.state === "running" ||
                                  !engine?.assets.jreInstalled ||
                                  !engine?.assets.suwayomiInstalled
                                }
                                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer disabled:opacity-45"
                              >
                                {busyAction === "start" ? (
                                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                ) : (
                                  <Play className="h-3.5 w-3.5" />
                                )}
                                Start Sidecar
                              </button>

                              <button
                                onClick={() =>
                                  runEngineAction("stop", api.stopEngine)
                                }
                                disabled={
                                  busyAction !== null ||
                                  engine?.state === "stopped"
                                }
                                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer disabled:opacity-45"
                              >
                                <Square className="h-3.5 w-3.5" />
                                Stop
                              </button>

                              <button
                                onClick={() =>
                                  runEngineAction(
                                    "health",
                                    api.checkEngineHealth
                                  )
                                }
                                disabled={busyAction !== null}
                                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer disabled:opacity-45"
                              >
                                <RefreshCw className="h-3.5 w-3.5" />
                                Health Check
                              </button>

                              <button
                                onClick={() => setShowLogs((v) => !v)}
                                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer ml-auto"
                              >
                                <Terminal className="h-3.5 w-3.5" />
                                {showLogs ? "Hide Logs" : "Logs"}
                              </button>
                            </div>

                            {engine?.lastError && (
                              <div className="text-xs text-danger bg-danger/10 border border-danger/30 rounded-md p-2.5">
                                {engine.lastError}
                              </div>
                            )}

                            {showLogs && (
                              <pre className="max-h-56 overflow-y-auto rounded-md border border-border bg-window p-3 text-[11px] font-mono text-muted whitespace-pre-wrap select-text">
                                {logs.length > 0
                                  ? logs.join("\n")
                                  : "No sidecar output yet."}
                              </pre>
                            )}
                          </div>
                        )}
                      </section>

                      {/* FlareSolverr Cloudflare Bypass Card */}
                      <section className="rounded-xl border border-border bg-surface p-4 space-y-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex items-center gap-2.5">
                            <ShieldCheck className="h-4 w-4 text-accent" />
                            <div>
                              <h2 className="text-sm font-semibold">
                                Cloudflare Bypass (FlareSolverr)
                              </h2>
                              <p className="text-xs text-muted">
                                Solves Cloudflare challenges for Suwayomi
                                source requests and Koosuto page-image downloads.
                              </p>
                            </div>
                          </div>
                          <label className="flex items-center gap-2 text-xs cursor-pointer">
                            <input
                              type="checkbox"
                              checked={settings.flaresolverrEnabled}
                              onChange={(e) =>
                                patchSettings({
                                  flaresolverrEnabled: e.target.checked,
                                })
                              }
                            />
                            <span className="font-medium">
                              {settings.flaresolverrEnabled
                                ? "Enabled"
                                : "Disabled"}
                            </span>
                          </label>
                        </div>

                        {flareStatus && (
                          <div
                            className={`rounded-md border px-3 py-2 text-xs flex flex-wrap items-center justify-between gap-2 ${
                              flareStatus.state === "running"
                                ? "border-success/40 bg-success/10 text-success"
                                : flareStatus.state === "error" ||
                                    flareStatus.state === "missing"
                                  ? "border-danger/40 bg-danger/10 text-danger"
                                  : "border-border bg-window text-muted"
                            }`}
                          >
                            <span className="flex items-center gap-1.5 font-medium">
                              {flareStatus.state === "running" ? (
                                <CheckCircle2 className="h-3.5 w-3.5" />
                              ) : flareStatus.state === "starting" ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                              ) : (
                                <ShieldCheck className="h-3.5 w-3.5" />
                              )}
                              {flareStatus.state === "running"
                                ? flareStatus.managed
                                  ? "Bundled FlareSolverr running"
                                  : "Connected to running FlareSolverr"
                                : flareStatus.state === "starting"
                                  ? "Starting bundled FlareSolverr..."
                                  : flareStatus.state === "disabled"
                                    ? "Cloudflare bypass disabled"
                                    : flareStatus.state === "missing"
                                      ? "Bundled FlareSolverr not installed"
                                      : flareStatus.state === "error"
                                        ? "FlareSolverr unavailable"
                                        : "FlareSolverr not started"}
                            </span>
                            {flareStatus.state === "running" && (
                              <span className="font-mono text-[11px]">
                                {flareStatus.url}
                                {flareStatus.version
                                  ? ` · v${flareStatus.version}`
                                  : ""}
                              </span>
                            )}
                          </div>
                        )}
                        {flareStatus?.lastError &&
                          (flareStatus.state === "error" ||
                            flareStatus.state === "missing") && (
                            <div className="text-xs text-danger bg-danger/10 border border-danger/30 rounded-md p-2.5 break-words">
                              {flareStatus.lastError}
                            </div>
                          )}

                        <div className="grid grid-cols-1 sm:grid-cols-[1fr_150px] gap-2 text-xs">
                          <label className="space-y-1">
                            <span className="text-muted">
                              FlareSolverr URL
                            </span>
                            <input
                              type="url"
                              value={flareUrlDraft}
                              onChange={(e) =>
                                setFlareUrlDraft(e.target.value)
                              }
                              placeholder="http://127.0.0.1:8191"
                              className="w-full rounded-md border border-border bg-window px-3 py-1.5 text-sm text-fg focus:outline-none focus:border-accent"
                            />
                          </label>
                          <label className="space-y-1">
                            <span className="text-muted">
                              Timeout (seconds)
                            </span>
                            <input
                              type="number"
                              min={5}
                              max={300}
                              value={flareTimeoutDraft}
                              onChange={(e) =>
                                setFlareTimeoutDraft(
                                  Math.max(
                                    5,
                                    Math.min(
                                      300,
                                      Number(e.target.value) || 60
                                    )
                                  )
                                )
                              }
                              className="w-full rounded-md border border-border bg-window px-3 py-1.5 text-sm text-fg focus:outline-none focus:border-accent"
                            />
                          </label>
                        </div>

                        <div className="flex flex-wrap items-center gap-2">
                          <button
                            onClick={async () => {
                              const url =
                                flareUrlDraft.trim() ||
                                "http://127.0.0.1:8191";
                              const timeout = Math.max(
                                5,
                                Math.min(300, flareTimeoutDraft || 60)
                              );
                              await patchSettings({
                                flaresolverrUrl: url,
                                flaresolverrTimeoutSecs: timeout,
                              });
                              setFlareUrlDraft(url);
                              setFlareTimeoutDraft(timeout);
                              setFlareTesting(true);
                              setFlareTestResult(null);
                              try {
                                const res = await api.testFlareSolverr(url);
                                setFlareTestResult(res);
                              } catch (err) {
                                setFlareTestResult({
                                  ok: false,
                                  version: null,
                                  userAgent: null,
                                  message: String(err),
                                  managed: false,
                                  effectiveUrl: "",
                                });
                              } finally {
                                setFlareTesting(false);
                              }
                            }}
                            disabled={flareTesting}
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer disabled:opacity-50"
                          >
                            {flareTesting ? (
                              <Loader2 className="h-3.5 w-3.5 animate-spin" />
                            ) : (
                              <RefreshCw className="h-3.5 w-3.5" />
                            )}
                            Save &amp; Test Connection
                          </button>
                          <button
                            onClick={() =>
                              api
                                .openExternalUrl(
                                  "https://github.com/FlareSolverr/FlareSolverr"
                                )
                                .catch((e) => setErrorBanner(String(e)))
                            }
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer hover:border-accent"
                          >
                            <ExternalLink className="h-3.5 w-3.5" />
                            Setup Guide
                          </button>
                        </div>

                        {flareTestResult && (
                          <div
                            className={`rounded-md border px-3 py-2 text-xs ${
                              flareTestResult.ok
                                ? "border-success/40 bg-success/10 text-success"
                                : "border-danger/40 bg-danger/10 text-danger"
                            }`}
                          >
                            <div className="font-medium flex items-center gap-1.5">
                              {flareTestResult.ok ? (
                                <CheckCircle2 className="h-3.5 w-3.5" />
                              ) : (
                                <AlertCircle className="h-3.5 w-3.5" />
                              )}
                              {flareTestResult.ok
                                ? flareTestResult.managed
                                  ? "Bundled FlareSolverr started & connected"
                                  : "FlareSolverr connected"
                                : "Connection failed"}
                            </div>
                            <div className="mt-0.5 break-words">
                              {flareTestResult.message}
                              {flareTestResult.version
                                ? ` · v${flareTestResult.version}`
                                : ""}
                              {flareTestResult.ok &&
                              flareTestResult.effectiveUrl
                                ? ` · ${flareTestResult.effectiveUrl}`
                                : ""}
                            </div>
                          </div>
                        )}

                        <p className="text-[11px] text-muted leading-relaxed">
                          Koosuto bundles FlareSolverr and starts it automatically
                          on <code>127.0.0.1:8191</code> (falling back to a free
                          local port if occupied). Leave the default URL to use
                          the bundled copy, or point it at an existing Docker or
                          remote server. If the bundled copy is missing, run
                          Bootstrap above. Settings are applied live to Suwayomi
                          and persisted to <code>server.conf</code>; direct
                          page-image fetches automatically fall back to
                          FlareSolverr when Cloudflare blocks them.
                        </p>
                      </section>

                      {/* Portable Storage Card */}
                      <section className="rounded-xl border border-border bg-surface p-4 space-y-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex items-center gap-2.5">
                            <HardDrive className="h-4 w-4 text-accent" />
                            <div>
                              <h2 className="text-sm font-semibold">
                                Portable Storage &amp; SQLite
                              </h2>
                              <p className="text-xs text-muted">
                                WAL + exit checkpoint · Schema v
                                {appInfo?.db.schemaVersion ?? "?"} ·{" "}
                                {appInfo?.db.libraryCount ?? 0} entries ·{" "}
                                {appInfo?.db.pendingSyncs ?? 0} queued syncs
                              </p>
                            </div>
                          </div>
                          {appInfo && (
                            <button
                              onClick={() =>
                                api
                                  .openPathInExplorer(appInfo.paths.root)
                                  .catch((e) => setErrorBanner(String(e)))
                              }
                              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-border bg-window hover:border-accent text-xs font-medium cursor-pointer"
                            >
                              <FolderOpen className="h-3.5 w-3.5" /> Open Data
                              Folder
                            </button>
                          )}
                        </div>
                        {appInfo && (
                          <div className="grid grid-cols-1 gap-1.5 text-xs font-mono bg-window border border-border rounded-md p-3 select-text overflow-x-auto">
                            <div>
                              <span className="text-muted">root: </span>
                              {appInfo.paths.root}
                            </div>
                            <div>
                              <span className="text-muted">db: </span>
                              {appInfo.paths.dbFile}
                            </div>
                            <div>
                              <span className="text-muted">server.conf: </span>
                              {appInfo.paths.suwayomiConf}
                            </div>
                            <div>
                              <span className="text-muted">cache: </span>
                              {appInfo.paths.cacheDir}
                            </div>
                            <div>
                              <span className="text-muted">downloads: </span>
                              {appInfo.paths.downloadsDir}
                            </div>
                            <div>
                              <span className="text-muted">local: </span>
                              {appInfo.paths.localLibraryDir}
                            </div>
                          </div>
                        )}
                      </section>
                    </>
                  )}

                  {settingsSection === "backups" && (
                    <>
                      {/* In-App Portable Self-Updater */}
                      {settings && (
                        <section className="rounded-xl border border-border bg-surface p-4 space-y-3">
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="flex items-center gap-2">
                              <ArrowUpCircle className="h-4 w-4 text-accent" />
                              <div>
                                <h2 className="text-sm font-semibold">
                                  In-App Portable Updates
                                </h2>
                                <p className="text-xs text-muted">
                                  Current: <code>v{appInfo?.version ?? "1.0.0"}</code>{" "}
                                  · Swaps the executable in place without
                                  touching <code>./data/</code>.
                                </p>
                              </div>
                            </div>
                            <div className="pill-group pill-compact">
                              <button
                                disabled={checkingAppUpdate}
                                onClick={async () => {
                                  setCheckingAppUpdate(true);
                                  setUpdateStatusMsg(null);
                                  try {
                                    const url = updateManifestDraft.trim();
                                    if (
                                      url !==
                                      (settings.updateManifestUrl ?? "")
                                    ) {
                                      await patchSettings({
                                        updateManifestUrl: url,
                                      });
                                    }
                                    const res = await api.checkAppUpdate(
                                      url || null
                                    );
                                    setUpdateInfo(res);
                                    setUpdateStatusMsg(
                                      res.updateAvailable
                                        ? `Update v${res.latestVersion} is ready to install.`
                                        : `You're up to date (v${res.currentVersion}).`
                                    );
                                  } catch (err) {
                                    setUpdateStatusMsg(String(err));
                                  } finally {
                                    setCheckingAppUpdate(false);
                                  }
                                }}
                                className="pill-btn inline-flex items-center gap-1.5 px-3 bg-window text-xs font-medium text-fg cursor-pointer disabled:opacity-50"
                              >
                                {checkingAppUpdate ? (
                                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                ) : (
                                  <RefreshCw className="h-3.5 w-3.5" />
                                )}
                                Check Now
                              </button>

                              {updateInfo?.updateAvailable && (
                                <button
                                  disabled={installingAppUpdate}
                                  onClick={async () => {
                                    setInstallingAppUpdate(true);
                                    setUpdateStatusMsg(
                                      `Downloading v${updateInfo.latestVersion} & verifying SHA-256...`
                                    );
                                    try {
                                      const ver = await api.installAppUpdate(
                                        updateManifestDraft.trim() || null
                                      );
                                      setUpdateStatusMsg(
                                        `Installed v${ver}. Restarting Koosuto...`
                                      );
                                    } catch (err) {
                                      setUpdateStatusMsg(String(err));
                                      setInstallingAppUpdate(false);
                                    }
                                  }}
                                  className="pill-btn inline-flex items-center gap-1.5 px-3 bg-accent text-accent-fg !border-accent text-xs font-semibold cursor-pointer disabled:opacity-50"
                                >
                                  {installingAppUpdate ? (
                                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                  ) : (
                                    <Download className="h-3.5 w-3.5" />
                                  )}
                                  Update &amp; Restart
                                </button>
                              )}
                            </div>
                          </div>

                          {updateStatusMsg && (
                            <div
                              className={`rounded-lg border px-3 py-2 text-xs ${
                                updateInfo?.updateAvailable
                                  ? "border-accent/45 bg-accent/10 text-fg"
                                  : "border-border bg-window text-muted"
                              }`}
                            >
                              <div>{updateStatusMsg}</div>
                              {updateInfo?.updateAvailable &&
                                updateInfo.notes && (
                                  <div className="mt-1 text-[11px] text-muted whitespace-pre-line">
                                    {updateInfo.notes}
                                  </div>
                                )}
                            </div>
                          )}

                          <div className="space-y-2 text-xs">
                            <div className="flex flex-wrap items-center gap-2">
                              <input
                                type="url"
                                value={updateManifestDraft}
                                onChange={(e) =>
                                  setUpdateManifestDraft(e.target.value)
                                }
                                onBlur={() => {
                                  if (
                                    updateManifestDraft.trim() !==
                                    (settings.updateManifestUrl ?? "")
                                  ) {
                                    patchSettings({
                                      updateManifestUrl:
                                        updateManifestDraft.trim(),
                                    });
                                  }
                                }}
                                placeholder="https://github.com/29380482390/koosuto/releases/latest/download/latest.json"
                                className="flex-1 min-w-[220px] rounded-lg border border-border bg-window px-3 py-1.5 text-xs font-mono text-fg focus:outline-none focus:border-accent"
                                title="Points to a GitHub Releases latest.json or github.io manifest"
                              />
                            </div>
                            <label className="inline-flex items-center gap-2 cursor-pointer text-muted hover:text-fg">
                              <input
                                type="checkbox"
                                checked={settings.autoCheckAppUpdates ?? true}
                                onChange={(e) =>
                                  patchSettings({
                                    autoCheckAppUpdates: e.target.checked,
                                  })
                                }
                              />
                              Check for Koosuto updates on launch
                            </label>
                          </div>
                        </section>
                      )}

                      {/* Desktop App Launcher Integration (Linux .desktop / Windows Start Menu) */}
                      <section className="rounded-xl border border-border bg-surface p-4 space-y-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex items-center gap-2">
                            <AppWindow className="h-4 w-4 text-accent" />
                            <div>
                              <h2 className="text-sm font-semibold">
                                {launcherStatus?.platform === "windows"
                                  ? "Windows Start Menu Shortcut"
                                  : "Linux App Launcher Entry"}
                              </h2>
                              <p className="text-xs text-muted">
                                {launcherStatus?.installed
                                  ? "Registered in your OS apps list while keeping all data portable."
                                  : "Add Koosuto to your OS application menu pointing to this portable folder."}
                              </p>
                            </div>
                          </div>

                          <div className="pill-group pill-compact">
                            {launcherStatus?.installed ? (
                              <>
                                <button
                                  disabled={launcherBusy}
                                  onClick={async () => {
                                    setLauncherBusy(true);
                                    try {
                                      const st =
                                        await api.installAppLauncher();
                                      setLauncherStatus(st);
                                      setBackupNotice(
                                        `Updated app launcher shortcut at ${st.shortcutPath}`
                                      );
                                    } catch (err) {
                                      setErrorBanner(String(err));
                                    } finally {
                                      setLauncherBusy(false);
                                    }
                                  }}
                                  className="pill-btn inline-flex items-center gap-1.5 px-3 bg-window text-xs font-medium text-fg cursor-pointer disabled:opacity-50"
                                  title="Refresh path if you moved the portable folder"
                                >
                                  <RefreshCw className="h-3.5 w-3.5" />
                                  Refresh Path
                                </button>
                                <button
                                  disabled={launcherBusy}
                                  onClick={async () => {
                                    setLauncherBusy(true);
                                    try {
                                      const st =
                                        await api.uninstallAppLauncher();
                                      setLauncherStatus(st);
                                      setBackupNotice(
                                        "Removed Koosuto from OS apps menu."
                                      );
                                    } catch (err) {
                                      setErrorBanner(String(err));
                                    } finally {
                                      setLauncherBusy(false);
                                    }
                                  }}
                                  className="pill-btn inline-flex items-center gap-1.5 px-3 bg-window text-xs font-medium text-danger cursor-pointer disabled:opacity-50"
                                >
                                  <Trash2 className="h-3.5 w-3.5" />
                                  Remove
                                </button>
                              </>
                            ) : (
                              <button
                                disabled={launcherBusy}
                                onClick={async () => {
                                  setLauncherBusy(true);
                                  try {
                                    const st = await api.installAppLauncher();
                                    setLauncherStatus(st);
                                    setBackupNotice(
                                      `Added Koosuto to Apps (${st.shortcutPath})`
                                    );
                                  } catch (err) {
                                    setErrorBanner(String(err));
                                  } finally {
                                    setLauncherBusy(false);
                                  }
                                }}
                                className="pill-btn inline-flex items-center gap-1.5 px-3 bg-accent text-accent-fg !border-accent text-xs font-semibold cursor-pointer disabled:opacity-50"
                              >
                                {launcherBusy ? (
                                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                ) : (
                                  <AppWindow className="h-3.5 w-3.5" />
                                )}
                                {launcherStatus?.platform === "windows"
                                  ? "Add to Start Menu"
                                  : "Add to Apps"}
                              </button>
                            )}
                          </div>
                        </div>

                        {launcherStatus?.shortcutPath && (
                          <div className="text-[11px] font-mono text-muted truncate bg-window border border-border rounded-lg px-3 py-1.5">
                            {launcherStatus.shortcutPath}
                          </div>
                        )}
                      </section>

                      <section className="rounded-xl border border-border bg-surface p-4 space-y-3">
                        <div>
                          <h2 className="text-sm font-semibold">
                            Backups &amp; Migration (.tachibk / JSON)
                          </h2>
                          <p className="text-xs text-muted">
                            Import Mihon/Tachiyomi <code>.tachibk</code> /{" "}
                            <code>.proto.gz</code> backups (preserves AniList IDs
                            &amp; read progress) or export/import Koosuto
                            portable JSON.
                          </p>
                        </div>

                        {backupNotice && (
                          <div className="rounded-md border border-border bg-window px-3 py-2 text-xs text-success">
                            {backupNotice}
                          </div>
                        )}

                        <div className="flex flex-wrap items-center gap-2">
                          <label className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer">
                            <Upload className="h-3.5 w-3.5" />
                            Import Mihon .tachibk / .proto.gz
                            <input
                              type="file"
                              accept=".tachibk,.gz,.proto"
                              className="hidden"
                              onChange={async (e) => {
                                const file = e.target.files?.[0];
                                if (!file) return;
                                try {
                                  const buf = new Uint8Array(
                                    await file.arrayBuffer()
                                  );
                                  const r = await api.importTachibkBackup(
                                    Array.from(buf)
                                  );
                                  await refreshLibraryAndInfo();
                                  setBackupNotice(
                                    `Imported ${r.imported} new + updated ${r.updated} entries (${r.anilistLinked} linked to AniList).`
                                  );
                                } catch (err) {
                                  setErrorBanner(String(err));
                                }
                                e.target.value = "";
                              }}
                            />
                          </label>

                          <button
                            onClick={async () => {
                              try {
                                const json = await api.exportPortableBackup();
                                const blob = new Blob([json], {
                                  type: "application/json",
                                });
                                const url = URL.createObjectURL(blob);
                                const a = document.createElement("a");
                                a.href = url;
                                a.download = `koosuto-backup-${new Date()
                                  .toISOString()
                                  .slice(0, 10)}.json`;
                                a.click();
                                URL.revokeObjectURL(url);
                                setBackupNotice(
                                  "Exported Koosuto portable JSON backup."
                                );
                              } catch (err) {
                                setErrorBanner(String(err));
                              }
                            }}
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer hover:border-accent"
                          >
                            <FileDown className="h-3.5 w-3.5" />
                            Export Portable JSON
                          </button>

                          <label className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer hover:border-accent">
                            <Upload className="h-3.5 w-3.5" />
                            Import Portable JSON
                            <input
                              type="file"
                              accept=".json"
                              className="hidden"
                              onChange={async (e) => {
                                const file = e.target.files?.[0];
                                if (!file) return;
                                try {
                                  const text = await file.text();
                                  const r =
                                    await api.importPortableBackup(text);
                                  await refreshLibraryAndInfo();
                                  setBackupNotice(
                                    `Restored ${r.imported} new + updated ${r.updated} entries from Koosuto JSON.`
                                  );
                                } catch (err) {
                                  setErrorBanner(String(err));
                                }
                                e.target.value = "";
                              }}
                            />
                          </label>
                        </div>
                      </section>

                      {/* Automatic Rolling SQLite Snapshots (./data/backups/) */}
                      <section className="rounded-xl border border-border bg-surface p-4 space-y-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex items-center gap-2">
                            <Database className="h-4 w-4 text-accent" />
                            <div>
                              <h2 className="text-sm font-semibold">
                                Automatic Daily Snapshots
                              </h2>
                              <p className="text-xs text-muted">
                                Keeps the last 5 daily SQLite snapshots in{" "}
                                <code>./data/backups/</code> automatically.
                              </p>
                            </div>
                          </div>
                          <div className="pill-group pill-compact">
                            <button
                              disabled={snapshotting}
                              onClick={async () => {
                                setSnapshotting(true);
                                try {
                                  const created =
                                    await api.createDbSnapshotNow();
                                  const list = await api.listDbSnapshots();
                                  setSnapshots(list);
                                  setBackupNotice(
                                    `Created snapshot ${created.fileName} (${formatBytes(created.sizeBytes)}).`
                                  );
                                } catch (err) {
                                  setErrorBanner(String(err));
                                } finally {
                                  setSnapshotting(false);
                                }
                              }}
                              className="pill-btn inline-flex items-center gap-1.5 px-3 bg-accent text-accent-fg !border-accent text-xs font-semibold cursor-pointer disabled:opacity-50"
                            >
                              {snapshotting ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                              ) : (
                                <Database className="h-3.5 w-3.5" />
                              )}
                              Snapshot Now
                            </button>
                            {appInfo && (
                              <button
                                onClick={() =>
                                  api
                                    .openPathInExplorer(
                                      `${appInfo.paths.root}/backups`
                                    )
                                    .catch(() =>
                                      api
                                        .openPathInExplorer(appInfo.paths.root)
                                        .catch(() => {})
                                    )
                                }
                                className="pill-btn inline-flex items-center gap-1.5 px-3 bg-window text-xs font-medium text-muted hover:text-fg cursor-pointer"
                                title="Open ./data/backups/ in file explorer"
                              >
                                <FolderOpen className="h-3.5 w-3.5" />
                                Folder
                              </button>
                            )}
                          </div>
                        </div>

                        {snapshots.length === 0 ? (
                          <div className="text-xs text-muted">
                            No snapshots yet. A daily snapshot is created
                            automatically on launch.
                          </div>
                        ) : (
                          <div className="rounded-lg border border-border bg-window divide-y divide-border text-xs">
                            {snapshots.map((snap) => (
                              <div
                                key={snap.path}
                                className="px-3 py-2 flex items-center justify-between gap-2"
                              >
                                <span className="font-mono font-medium truncate">
                                  {snap.fileName}
                                </span>
                                <span className="text-[11px] text-muted tabular-nums shrink-0">
                                  {formatBytes(snap.sizeBytes)} ·{" "}
                                  {new Date(snap.createdAt).toLocaleDateString()}
                                </span>
                              </div>
                            ))}
                          </div>
                        )}
                      </section>

                      <section className="rounded-xl border border-border bg-surface p-4 space-y-2.5">
                        <div className="flex items-center gap-2">
                          <Activity className="h-4 w-4 text-accent" />
                          <h2 className="text-sm font-semibold">
                            Extension Health Monitor
                          </h2>
                        </div>
                        {extHealth.length === 0 ? (
                          <div className="text-xs text-muted">
                            No extension requests recorded yet.
                          </div>
                        ) : (
                          <div className="rounded-md border border-border bg-window divide-y divide-border text-xs">
                            {extHealth.map((h) => (
                              <div
                                key={h.sourceId}
                                className="px-3 py-2 flex items-center justify-between gap-2"
                              >
                                <div className="min-w-0">
                                  <span className="font-medium">
                                    {h.sourceName}
                                  </span>
                                  {h.lastError && (
                                    <span className="ml-2 text-danger truncate">
                                      ({h.lastError})
                                    </span>
                                  )}
                                </div>
                                <span
                                  className={`text-[11px] font-medium shrink-0 ${
                                    h.errorCount > 0
                                      ? "text-warning"
                                      : "text-success"
                                  }`}
                                >
                                  {h.errorCount > 0
                                    ? `${h.errorCount} error(s)`
                                    : "Healthy"}
                                </span>
                              </div>
                            ))}
                          </div>
                        )}
                      </section>
                    </>
                  )}
                </div>
              </div>
            </div>
          )}
        </div>

        {/* Mobile / Narrow Bottom Navigation Bar (Android-ready) */}
        <nav className="flex md:hidden border-t border-border bg-header pb-safe shrink-0">
          {primaryNav.map((item) => {
            const Icon = item.icon;
            const active = !showWizard && tab === item.id;
            return (
              <button
                key={item.id}
                onClick={() => {
                  setShowWizard(false);
                  setTab(item.id);
                }}
                className={`flex-1 flex flex-col items-center justify-center py-2.5 gap-1 text-[11px] font-medium cursor-pointer ${
                  active ? "text-accent" : "text-muted"
                }`}
              >
                <Icon className="h-4 w-4" />
                <span>{item.label}</span>
              </button>
            );
          })}
        </nav>
      </main>

      {selectedEntryId !== null &&
        (() => {
          const selected = library.find((e) => e.id === selectedEntryId);
          return selected ? (
            <MangaDetailModal
              entry={selected}
              directAniList={!!account}
              allEntries={library}
              initialMode={selectedEntryInitialMode}
              titleLanguage={settings?.titleLanguage}
              onClose={() => {
                setSelectedEntryId(null);
                setSelectedEntryInitialMode(undefined);
              }}
              onLibraryChanged={refreshLibraryAndInfo}
              onOpenReader={(
                entry,
                chapters,
                chapterIndex,
                overrideSourceName
              ) => {
                setSelectedEntryId(null);
                setSelectedEntryInitialMode(undefined);
                setReaderSession({
                  entry,
                  title: pickEntryTitle(entry, settings?.titleLanguage),
                  providerType:
                    entry.binding?.providerType === "local"
                      ? "local"
                      : "suwayomi",
                  sourceId: entry.binding?.sourceId ?? "fallback",
                  sourceName:
                    overrideSourceName ??
                    entry.binding?.sourceName ??
                    "Source",
                  chapters,
                  chapterIndex,
                });
              }}
            />
          ) : null;
        })()}

      <ActivityStatsDrawer
        open={showActivityDrawer}
        account={account}
        library={library}
        titleLanguage={settings?.titleLanguage}
        onClose={() => setShowActivityDrawer(false)}
        onOpenReader={(session) => setReaderSession(session)}
        onHistoryChanged={() => {
          refreshLibraryAndInfo().catch(() => {});
        }}
      />

      <CommandPalette
        open={showCommandPalette}
        initialQuery={paletteInitialQuery}
        autoSearchExtensions={paletteAutoExtSearch}
        entries={library}
        settings={settings}
        onClose={() => {
          setShowCommandPalette(false);
          setPaletteAutoExtSearch(false);
        }}
        onLibraryChanged={refreshLibraryAndInfo}
        onSelectEntry={(entry) => {
          navigateTab("library");
          setSelectedEntryInitialMode(undefined);
          setSelectedEntryId(entry.id);
        }}
        onNavigate={(nextTab) => navigateTab(nextTab)}
        onOpenStats={() => setShowActivityDrawer(true)}
        onCheckUpdates={() => {
          setShowWizard(false);
          setTab("library");
          handleCheckUpdates(false).catch(() => {});
        }}
        onSyncAnilist={() => {
          const sync = async () => {
            if (remoteConfigured) await syncServer(true);
            if (account || !remoteConfigured) {
              await api.anilistPullLibrary();
              await refreshLibraryAndInfo();
            }
          };
          sync().catch((e) => setErrorBanner(String(e)));
        }}
        onToggleIncognito={() =>
          patchSettings({ incognitoMode: !settings?.incognitoMode })
        }
        onChangeLayout={(layout) => patchSettings({ libraryLayout: layout })}
      />

      {readerSession && settings && (
        <MangaReaderView
          session={readerSession}
          settings={settings}
          onClose={() => setReaderSession(null)}
          onOpenChapterList={
            readerSession.entry
              ? () => {
                  const id = readerSession.entry!.id;
                  setReaderSession(null);
                  setSelectedEntryId(id);
                }
              : undefined
          }
          onUpdateSettings={patchSettings}
          onLibraryUpdated={refreshLibraryAndInfo}
        />
      )}

      <GlobalTooltip />
    </div>
  );
}
export default App;
