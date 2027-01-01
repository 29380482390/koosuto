import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface AppPaths {
  portable: boolean;
  root: string;
  dbFile: string;
  engineDir: string;
  jreDir: string;
  suwayomiDir: string;
  suwayomiDataDir: string;
  suwayomiConf: string;
  flaresolverrDir: string;
  upscalerDir?: string;
  cacheDir: string;
  downloadsDir: string;
  localLibraryDir: string;
}

export interface DbHealth {
  schemaVersion: number;
  libraryCount: number;
  pendingSyncs: number;
}

export interface AppInfo {
  appName: string;
  version: string;
  platform: string;
  arch: string;
  paths: AppPaths;
  db: DbHealth;
  anilistRedirectUri: string;
}

export interface ReaderKeybinds {
  nextPage: string;
  prevPage: string;
  nextChapter: string;
  prevChapter: string;
  toggleHud: string;
  toggleFullscreen: string;
  toggleAutoScroll: string;
  autoScrollFaster: string;
  autoScrollSlower: string;
  bookmarkPage: string;
  toggleCoverOffset: string;
}

export interface PageBookmark {
  id: number;
  entryId: number | null;
  mangaTitle: string;
  coverUrl: string | null;
  providerType: string;
  sourceId: string;
  sourceName: string;
  mangaId: string;
  chapterId: string;
  chapterTitle: string;
  chapterNumber: number | null;
  pageIndex: number;
  totalPages: number;
  note: string;
  createdAt: string;
}

export interface AniListGenreStat {
  genre: string;
  count: number;
  meanScore: number;
  chaptersRead: number;
}

export interface AniListStatusStat {
  status: string;
  count: number;
  chaptersRead: number;
}

export interface AniListCountryStat {
  country: string;
  count: number;
  chaptersRead: number;
}

export interface AniListMangaStats {
  username: string;
  count: number;
  chaptersRead: number;
  volumesRead: number;
  meanScore: number;
  genres: AniListGenreStat[];
  statuses: AniListStatusStat[];
  countries: AniListCountryStat[];
  fetchedAt: string;
}

export interface DailyActivityPoint {
  date: string;
  label: string;
  chapters: number;
}

export interface HeatmapDay {
  date: string;
  chapters: number;
  activeMinutes: number;
}

export interface LocalReadingStats {
  chaptersLogged: number;
  chaptersCompleted: number;
  chaptersLast7Days: number;
  bookmarksCount: number;
  currentStreakDays: number;
  longestStreakDays: number;
  totalReadingSeconds: number;
  readingSecondsLast7Days: number;
  avgPagesPerMinute: number;
  dailyActivity: DailyActivityPoint[];
  heatmap365: HeatmapDay[];
}

export interface DbSnapshotInfo {
  fileName: string;
  path: string;
  sizeBytes: number;
  createdAt: string;
}

export interface AppUpdateCheckResult {
  currentVersion: string;
  latestVersion: string;
  updateAvailable: boolean;
  notes: string;
  pubDate: string | null;
  releaseUrl: string | null;
  downloadUrl: string | null;
  sha256: string | null;
  platformKey: string;
}

export interface AppLauncherStatus {
  installed: boolean;
  platform: string;
  shortcutPath: string;
  executablePath: string;
}

export interface SavedClipInfo {
  path: string;
  dir: string;
  sizeBytes: number;
}

export interface SecondaryTrackerAccount {
  provider: "mal" | "mangaupdates" | string;
  username: string;
  enabled: boolean;
  updatedAt: string;
}

export interface SecondaryTrackerLink {
  libraryEntryId: number;
  provider: "mal" | "mangaupdates" | string;
  remoteId: string;
  remoteTitle: string;
  remoteUrl: string | null;
  lastSyncedChapter: number | null;
  updatedAt: string;
}

export interface SecondarySearchHit {
  provider: "mal" | "mangaupdates" | string;
  remoteId: string;
  title: string;
  coverUrl: string | null;
  remoteUrl: string | null;
  year: string | null;
}

export interface SecondaryMirrorReport {
  provider: string;
  synced: boolean;
  message: string;
}

export interface SyncConflictFile {
  fileName: string;
  path: string;
  sizeBytes: number;
  modifiedAt: string;
}

export interface SyncHelperStatus {
  stignoreExists: boolean;
  stignorePath: string;
  conflictFiles: SyncConflictFile[];
}

export interface ConflictMergeReport {
  entriesUpdated: number;
  historyMerged: number;
  bookmarksMerged: number;
  bindingsMerged: number;
  archivedTo: string;
}

export interface AniListRelationItem {
  anilistId: number;
  relationType: string;
  titleRomaji: string;
  titleEnglish: string | null;
  coverUrl: string | null;
  format: string | null;
  status: string | null;
  chapters: number | null;
  isAdult: boolean;
}

export interface AniListRecommendationItem {
  anilistId: number;
  titleRomaji: string;
  titleEnglish: string | null;
  coverUrl: string | null;
  averageScore: number | null;
  chapters: number | null;
  status: string | null;
  isAdult: boolean;
}

export interface AniListMediaDetails {
  anilistId: number;
  description: string | null;
  genres: string[];
  format: string | null;
  publicationStatus: string | null;
  averageScore: number | null;
  startYear: number | null;
  chapters: number | null;
  relations: AniListRelationItem[];
  recommendations: AniListRecommendationItem[];
  fetchedAt: string;
}

export interface CoverCandidate {
  sourceName: string;
  mangaTitle: string;
  coverUrl: string;
  isDefaultAnilist: boolean;
}

export interface GlobalSearchHit {
  sourceId: string;
  sourceName: string;
  sourceLang: string;
  providerType: string;
  manga: RemoteManga;
  similarityScore: number;
}

export interface DownloadQueueItem {
  chapterId: string;
  chapterName: string;
  chapterNumber: number | null;
  mangaTitle: string;
  state: string;
  progress: number;
}

export interface DownloadQueueStatus {
  state: string;
  queue: DownloadQueueItem[];
}

export interface StatsDashboardPayload {
  anilist: AniListMangaStats | null;
  local: LocalReadingStats;
}

export interface AppSettings {
  themeOverride: "system" | "matugen" | "dark" | "light" | "amoled" | "custom";
  matugenPath: string;
  customAccentColor: string;
  customWindowBg: string;
  customSurfaceBg: string;
  customWindowFg: string;
  windowOpacity: number;
  fontMode: "app" | "system" | "custom";
  customFontFamily: string;
  uiRoundness: "sharp" | "subtle" | "default" | "rounded" | "pill";
  uiScale: "auto" | "85" | "95" | "100" | "110" | "120" | "130";
  engineMode: "sidecar" | "remote";
  enginePort: number;
  remoteSuwayomiUrl: string;
  remoteSuwayomiAuthMode?: "none" | "basic" | "bearer" | "ui_login";
  remoteSuwayomiUsername?: string;
  remoteSuwayomiPassword?: string;
  flaresolverrEnabled: boolean;
  flaresolverrUrl: string;
  flaresolverrTimeoutSecs: number;
  anilistClientId: string;
  extensionRepos: string[];
  incognitoMode: boolean;
  autoPrivateNsfw: boolean;
  discordRpcEnabled?: boolean;
  discordClientId?: string;
  syncTriggerPercent: number;
  autoMovePlanningToReading: boolean;
  autoMarkCompleted: boolean;
  cacheTtlDays: number;
  cacheReadTtlDays: number;
  cacheMaxGb: number;
  onboardingCompleted: boolean;
  // Background Updates
  autoCheckUpdatesOnLaunch: boolean;
  autoCheckIntervalMinutes: number;
  // Layout & Library Customization
  libraryLayout:
    | "comfortable"
    | "compact"
    | "large"
    | "poster"
    | "detailed"
    | "list";
  titleLanguage: "english" | "romaji" | "native";
  showContinueShelf: boolean;
  showCountryBadges: boolean;
  showAdultBadges: boolean;
  showUnreadBadges: boolean;
  showIncrementButton: boolean;
  showProgressBars: boolean;
  animateLibraryThumbnails?: boolean;
  // Reader Defaults & Presets
  readerDefaultMode:
    | "long-strip"
    | "single-ltr"
    | "spread-ltr"
    | "single-rtl"
    | "spread-rtl";
  readerDefaultZoom: "fit-height" | "fit-width" | "original";
  readerStripWidthPct: number;
  readerPageGapPx: number;
  readerPreloadPages: number;
  readerBackdrop: string;
  readerBrightness: number;
  readerContrast: number;
  readerWarmth: number;
  readerCropMarginPct: number;
  readerCoverOffset: boolean;
  readerShowPageNumbers: boolean;
  autoPreloadNextChapters?: number;
  autoDeleteReadDownloads?: boolean;
  smoothScrollEnabled?: boolean;
  customTitlebar?: boolean;
  coverPaletteTinting?: boolean;
  readerWhiteDimEnabled?: boolean;
  readerWhiteDimStrength?: number;
  readerWhiteDimTint?: "warm" | "neutral" | "sepia";
  experimentalAutoTrimMargins?: boolean;
  upscalerShaderStrength?: "subtle" | "balanced" | "strong";
  upscalerAiDenoise?:
    | "conservative"
    | "no-denoise"
    | "denoise1x"
    | "denoise2x"
    | "denoise3x";
  upscalerMaxInputWidth?: number;
  deadSourceAutoHealer?: boolean;
  desktopNotificationsEnabled?: boolean;
  enabledSmartCollections?: string[];
  autoCheckAppUpdates?: boolean;
  updateManifestUrl?: string;
  readerKeybinds?: ReaderKeybinds;
}

export interface ThemeTokens {
  scheme: "dark" | "light";
  source: string;
  themeName: string;
  overrideMode: string;
  windowOpacity: number;
  supportsTransparency: boolean;
  windowBg: string;
  windowFg: string;
  surfaceBg: string;
  surfaceFg: string;
  headerBg: string;
  headerFg: string;
  borderColor: string;
  accentBg: string;
  accentFg: string;
  mutedFg: string;
  dangerBg: string;
  successBg: string;
  warningBg: string;
}

export interface EngineAssetsStatus {
  jreInstalled: boolean;
  jrePath: string;
  suwayomiInstalled: boolean;
  suwayomiPath: string;
  suwayomiVersion: string | null;
  flaresolverrInstalled: boolean;
  flaresolverrPath: string;
  flaresolverrVersion: string | null;
  flaresolverrSupported: boolean;
}

export interface EngineStatus {
  state: "stopped" | "bootstrapping" | "starting" | "running" | "remote" | "error";
  mode: "sidecar" | "remote";
  graphqlUrl: string;
  serverVersion: string | null;
  lastError: string | null;
  assets: EngineAssetsStatus;
}

export interface FlareSolverrTestResult {
  ok: boolean;
  version: string | null;
  userAgent: string | null;
  message: string;
  managed: boolean;
  effectiveUrl: string;
}

export interface FlareSolverrRuntimeStatus {
  state:
    | "disabled"
    | "stopped"
    | "starting"
    | "running"
    | "remote"
    | "missing"
    | "error";
  url: string;
  configuredUrl: string;
  managed: boolean;
  remoteActive?: boolean;
  remoteUrl?: string | null;
  bundledAvailable: boolean;
  binaryPath: string;
  version: string | null;
  lastError: string | null;
}

export interface UpscalerStatus {
  installed: boolean;
  binaryPath: string;
  modelsDir: string;
  version: string;
  platformSupported: boolean;
  downloadSizeMb: number;
  lastError: string | null;
}

export interface UpscalerProgressEvent {
  stage: string;
  message: string;
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number | null;
}

export interface BootstrapProgress {
  stage: string;
  message: string;
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number | null;
}

export interface TrackerAccount {
  viewerId: number;
  username: string;
  avatarUrl: string | null;
  updatedAt: string;
  source?: "direct" | "suwayomi";
}

export interface SourceBindingInfo {
  providerType: string;
  sourceId: string;
  sourceName: string;
  mangaId: string;
  mangaUrl: string;
  mangaTitle: string;
  boundAt: string;
}

export interface SuwayomiLibrary {
  categories: { id: number; name: string; order: number; isDefaultCategory: boolean }[];
  connected: boolean;
  total: number;
  tracked: number;
  pending: number;
  syncedAt: string;
}

export interface SuwayomiTrackSearchHit {
  remoteId: string;
  title: string;
  coverUrl: string | null;
  summary: string | null;
  publishingStatus: string | null;
  publishingType: string | null;
  startDate: string | null;
  totalChapters: number | null;
  trackingUrl: string | null;
  confidence: number;
  exactMatch: boolean;
}

export interface LibraryEntry {
  unreadCount: number | null;
  latestAvailable: number | null;
  resume: ContinueReadingItem | null;
  suwayomi?: {
    categoryIds: number[];
    unread: number;
    tracked: boolean;
    trackIgnored?: boolean;
  } | null;
  id: number;
  anilistId: number | null;
  localOnly: boolean;
  titleRomaji: string;
  titleEnglish: string | null;
  titleNative: string | null;
  synonyms: string[];
  coverUrl: string | null;
  hasCustomCover?: boolean;
  status: string;
  progress: number;
  totalChapters: number | null;
  score: number | null;
  countryOfOrigin: string | null;
  isAdult: boolean;
  privateMode: boolean;
  pinned?: boolean;
  customLists: string[];
  readerModeOverride: string | null;
  upscaleMode?: "off" | "crisp" | "ai";
  scanlatorPreference: string | null;
  anilistUpdatedAt: number | null;
  localUpdatedAt: string;
  binding: SourceBindingInfo | null;
}

export interface SyncOutcome {
  syncedRemote: boolean;
  queuedOffline: boolean;
  skippedReason: string | null;
  appliedStatus: string;
  appliedProgress: number;
}

export interface QueueFlushReport {
  flushed: number;
  remaining: number;
  errors: string[];
}

export interface ExtensionInfo {
  pkgName: string;
  name: string;
  lang: string;
  versionName: string;
  iconUrl: string | null;
  isNsfw: boolean;
  isInstalled: boolean;
  hasUpdate: boolean;
  isObsolete: boolean;
  repo: string | null;
}

export interface SourceInfo {
  id: string;
  providerType: string;
  name: string;
  lang: string;
  iconUrl: string | null;
  supportsLatest: boolean;
  isNsfw: boolean;
}

export interface RemoteManga {
  id: string;
  sourceId: string;
  title: string;
  url: string;
  thumbnailUrl: string | null;
  author: string | null;
  description: string | null;
}

export interface PagedMangaList {
  items: RemoteManga[];
  hasNextPage: boolean;
}

export interface AniListSearchHit {
  anilistId: number;
  titleRomaji: string;
  titleEnglish: string | null;
  titleNative: string | null;
  synonyms: string[];
  coverUrl: string | null;
  chapters: number | null;
  status: string | null;
  countryOfOrigin: string | null;
  isAdult: boolean;
  averageScore: number | null;
}

export interface NormalizedChapter {
  id: string;
  mangaId: string;
  rawName: string;
  chapterNumber: number | null;
  isOutlier: boolean;
  scanlator: string | null;
  uploadDate: number | null;
  url: string;
  pageCount: number | null;
  isDownloaded: boolean;
  isRead?: boolean;
  lastPageRead?: number;
  alternatives: NormalizedChapter[];
}

export interface SourceMatchCandidate {
  providerType: string;
  sourceId: string;
  sourceName: string;
  sourceLang: string;
  mangaId: string;
  mangaTitle: string;
  mangaUrl: string;
  thumbnailUrl: string | null;
  matchedQuery: string;
  similarityScore: number;
  latestChapter: number | null;
  chapterCount: number;
  hasNextUnread: boolean;
}

export interface ChapterFallbackHit {
  sourceId: string;
  sourceName: string;
  sourceLang: string;
  mangaId: string;
  mangaTitle: string;
  chapter: NormalizedChapter;
}

export interface LocalSeriesSummary {
  id: string;
  title: string;
  path: string;
  chapterCount: number;
  isSingleArchive: boolean;
}

export interface CacheStats {
  totalBytes: number;
  pinnedBytes: number;
  unpinnedBytes: number;
  entryCount: number;
  pinnedCount: number;
  downloadedCbzCount: number;
  downloadedCbzBytes: number;
}

export interface DownloadedCbzItem {
  path: string;
  seriesName: string;
  fileName: string;
  sizeBytes: number;
  pinned: boolean;
}

export interface PruneReport {
  removedFiles: number;
  freedBytes: number;
}

export interface BetterSourceHint {
  sourceId: string;
  sourceName: string;
  sourceLang: string;
  mangaId: string;
  latestChapter: number;
}

export interface UpdateFeedItem {
  entryId: number;
  title: string;
  coverUrl: string | null;
  currentProgress: number;
  boundSourceName: string;
  latestValidatedChapter: number | null;
  unreadCount: number;
  latestChapter: NormalizedChapter | null;
  allChapters: NormalizedChapter[];
  betterSourceHint: BetterSourceHint | null;
}

export interface ExtensionHealthItem {
  sourceId: string;
  sourceName: string;
  errorCount: number;
  lastError: string | null;
  lastOkAt: string | null;
  lastErrorAt: string | null;
}

export interface BackupImportReport {
  totalFound: number;
  imported: number;
  updated: number;
  anilistLinked: number;
}

export interface ContinueReadingItem {
  nextUp: boolean;
  entryId: number;
  titleRomaji: string;
  titleEnglish: string | null;
  titleNative: string | null;
  coverUrl: string | null;
  lastPageUrl?: string | null;
  providerType: string;
  sourceId: string;
  sourceName: string;
  mangaId: string;
  chapterId: string;
  chapterNumber: number | null;
  chapterTitle: string;
  pageIndex: number;
  totalPages: number;
  completed: boolean;
  readAt: string;
}

export interface ChapterHistoryState {
  chapterId: string;
  pageIndex: number;
  totalPages: number;
  completed: boolean;
  readAt: string;
}

export const api = {
  getAppInfo: () => invoke<AppInfo>("get_app_info"),
  getSettings: () => invoke<AppSettings>("get_settings"),
  updateSettings: (settings: AppSettings) =>
    invoke<AppSettings>("update_settings", { settings }),
  getThemeTokens: () => invoke<ThemeTokens>("get_theme_tokens"),
  getEngineStatus: () => invoke<EngineStatus>("get_engine_status"),
  getEngineLogs: () => invoke<string[]>("get_engine_logs"),
  bootstrapEngine: () => invoke<EngineStatus>("bootstrap_engine"),
  startEngine: () => invoke<EngineStatus>("start_engine"),
  stopEngine: () => invoke<EngineStatus>("stop_engine"),
  checkEngineHealth: () => invoke<EngineStatus>("check_engine_health"),
  suwayomiLogin: (url: string, username: string, password: string, remember: boolean) =>
    invoke<AppSettings>("suwayomi_login", { url, username, password, remember }),
  suwayomiLogout: () => invoke<EngineStatus>("suwayomi_logout"),
  testFlareSolverr: (url: string | null = null) =>
    invoke<FlareSolverrTestResult>("test_flaresolverr", { url }),
  getFlareSolverrStatus: () =>
    invoke<FlareSolverrRuntimeStatus>("get_flaresolverr_status"),
  quickSetupExtensions: () => invoke<ExtensionInfo[]>("quick_setup_extensions"),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
  openPathInExplorer: (path: string) =>
    invoke<void>("open_path_in_explorer", { path }),

  // Phase 2: AniList & Library
  getAnilistAccount: () => invoke<TrackerAccount | null>("get_anilist_account"),
  anilistLoginWithToken: (token: string) =>
    invoke<TrackerAccount>("anilist_login_with_token", { token }),
  anilistStartOauth: (clientId?: string) =>
    invoke<TrackerAccount>("anilist_start_oauth", {
      clientId: clientId?.trim() ? clientId.trim() : null,
    }),
  anilistCancelOauth: () => invoke<void>("anilist_cancel_oauth"),
  anilistLogout: () => invoke<void>("anilist_logout"),
  anilistPullLibrary: () => invoke<number>("anilist_pull_library"),
  getLibraryEntries: () => invoke<LibraryEntry[]>("get_library_entries"),
  getSuwayomiLibrary: () => invoke<SuwayomiLibrary | null>("get_suwayomi_library"),
  syncSuwayomiLibrary: (retry = false) =>
    invoke<SuwayomiLibrary>("sync_suwayomi_library", { retry }),
  suwayomiRefreshAnilistProfile: () =>
    invoke<TrackerAccount | null>("suwayomi_refresh_anilist_profile"),
  suwayomiSetAnilistUsername: (username: string) =>
    invoke<TrackerAccount>("suwayomi_set_anilist_username", { username }),
  suwayomiSearchAnilistTracker: (query: string, referenceTitle?: string | null) =>
    invoke<SuwayomiTrackSearchHit[]>("suwayomi_search_anilist_tracker", {
      query,
      referenceTitle: referenceTitle ?? null,
    }),
  suwayomiBindAnilistTrack: (entryId: number, remoteId: string) =>
    invoke<void>("suwayomi_bind_anilist_track", { entryId, remoteId }),
  suwayomiUnbindAnilistTrack: (entryId: number) =>
    invoke<void>("suwayomi_unbind_anilist_track", { entryId }),
  suwayomiSetTrackIgnored: (entryId: number, ignored: boolean) =>
    invoke<void>("suwayomi_set_track_ignored", { entryId, ignored }),
  updateEntryProgress: (
    entryId: number,
    progress: number,
    status: string | null = null
  ) => invoke<SyncOutcome>("update_entry_progress", { entryId, progress, status }),
  flushAnilistSyncQueue: () =>
    invoke<QueueFlushReport>("flush_anilist_sync_queue"),
  setEntryPrivateMode: (entryId: number, privateMode: boolean) =>
    invoke<void>("set_entry_private_mode", { entryId, privateMode }),
  setEntryPinned: (entryId: number, pinned: boolean) =>
    invoke<void>("set_entry_pinned", { entryId, pinned }),

  setEntryUpscaleMode: (entryId: number, upscaleMode: "off" | "crisp" | "ai") =>
    invoke<string>("set_entry_upscale_mode", { entryId, upscaleMode }),

  getUpscalerStatus: () => invoke<UpscalerStatus>("get_upscaler_status"),

  installAiUpscaler: () => invoke<UpscalerStatus>("install_ai_upscaler"),

  removeAiUpscaler: () => invoke<UpscalerStatus>("remove_ai_upscaler"),

  onUpscalerProgress: (
    cb: (progress: UpscalerProgressEvent) => void
  ): Promise<UnlistenFn> =>
    listen<UpscalerProgressEvent>("upscaler://progress", (e) => cb(e.payload)),
  setEntryCustomCover: (entryId: number, coverUrl: string | null) =>
    invoke<void>("set_entry_custom_cover", { entryId, coverUrl }),
  fetchCoverCandidates: (entryId: number) =>
    invoke<CoverCandidate[]>("fetch_cover_candidates", { entryId }),
  searchAllExtensions: (query: string) =>
    invoke<GlobalSearchHit[]>("search_all_extensions", { query }),
  getAnilistCustomLists: () =>
    invoke<string[]>("get_anilist_custom_lists"),
  updateEntryCustomLists: (entryId: number, customLists: string[]) =>
    invoke<SyncOutcome>("update_entry_custom_lists", { entryId, customLists }),
  setDiscordPresence: (params: {
    details: string;
    activityState: string;
    largeImage: string | null;
    isPrivateOrAdult: boolean;
  }) => invoke<string>("set_discord_presence", params),
  clearDiscordPresence: () => invoke<void>("clear_discord_presence"),
  getAnilistMediaDetails: (anilistId: number, forceRefresh = false) =>
    invoke<AniListMediaDetails>("get_anilist_media_details", {
      anilistId,
      forceRefresh,
    }),
  addAnilistMangaToLibrary: (params: {
    anilistId: number;
    titleRomaji: string;
    titleEnglish: string | null;
    coverUrl: string | null;
    chapters: number | null;
    isAdult: boolean;
    initialStatus: string;
  }) => invoke<number>("add_anilist_manga_to_library", params),
  updateEntryMetadata: (
    entryId: number,
    status: string | null,
    score: number | null
  ) => invoke<SyncOutcome>("update_entry_metadata", { entryId, status, score }),
  getEntryChapterHistory: (entryId: number) =>
    invoke<ChapterHistoryState[]>("get_entry_chapter_history", { entryId }),
  addLocalLibraryEntry: (
    title: string,
    coverUrl: string | null = null,
    isAdult = false
  ) =>
    invoke<number>("add_local_library_entry", { title, coverUrl, isAdult }),

  // Phase 2: Extension Repos & Extensions
  getExtensionRepos: () => invoke<string[]>("get_extension_repos"),
  setExtensionRepos: (repos: string[]) =>
    invoke<string[]>("set_extension_repos", { repos }),
  fetchExtensions: () => invoke<ExtensionInfo[]>("fetch_extensions"),
  listExtensions: () => invoke<ExtensionInfo[]>("list_extensions"),
  installExtension: (pkgName: string) =>
    invoke<void>("install_extension", { pkgName }),
  updateExtension: (pkgName: string) =>
    invoke<void>("update_extension", { pkgName }),
  uninstallExtension: (pkgName: string) =>
    invoke<void>("uninstall_extension", { pkgName }),
  listInstalledSources: () => invoke<SourceInfo[]>("list_installed_sources"),
  searchAnilistManga: (query: string) =>
    invoke<AniListSearchHit[]>("search_anilist_manga", { query }),

  // Phase 3: Cross-Extension Matcher, Fallback & Browsing
  searchSourcesForEntry: (entryId: number, customQuery: string | null = null) =>
    invoke<SourceMatchCandidate[]>("search_sources_for_entry", {
      entryId,
      customQuery,
    }),
  resolveMangaUrl: (entryId: number, rawUrl: string) =>
    invoke<SourceMatchCandidate[]>("resolve_manga_url", {
      entryId,
      rawUrl,
    }),
  bindMangaSource: (entryId: number, binding: SourceBindingInfo) =>
    invoke<void>("bind_manga_source", { entryId, binding }),
  unbindMangaSource: (entryId: number) =>
    invoke<void>("unbind_manga_source", { entryId }),
  setScanlatorPreference: (entryId: number, preference: string | null) =>
    invoke<void>("set_scanlator_preference", { entryId, preference }),
  fetchMangaChapters: (
    mangaId: string,
    providerType: string | null = null,
    knownTotal: number | null = null,
    preferredScanlator: string | null = null,
    forceRefresh = false
  ) =>
    invoke<NormalizedChapter[]>("fetch_manga_chapters", {
      mangaId,
      providerType,
      knownTotal,
      preferredScanlator,
      forceRefresh,
    }),
  findChapterFallback: (entryId: number, targetChapter: number) =>
    invoke<ChapterFallbackHit[]>("find_chapter_fallback", {
      entryId,
      targetChapter,
    }),
  browseSourceManga: (
    sourceId: string,
    mode: "popular" | "latest" | "search",
    query: string | null,
    page: number
  ) =>
    invoke<PagedMangaList>("browse_source_manga", {
      sourceId,
      mode,
      query,
      page,
    }),
  addRemoteMangaToLibrary: (
    remoteManga: RemoteManga,
    sourceName: string,
    anilistHit: AniListSearchHit | null,
    initialStatus: string
  ) =>
    invoke<number>("add_remote_manga_to_library", {
      remoteManga,
      sourceName,
      anilistHit,
      initialStatus,
    }),

  // Phase 4: Reader, Local CBZ & Expiring Cache
  fetchChapterPages: (
    providerType: "suwayomi" | "local",
    chapterId: string,
    entryId: number | null = null
  ) =>
    invoke<string[]>("fetch_chapter_pages", {
      providerType,
      chapterId,
      entryId,
    }),
  recordChapterReadProgress: (params: {
    entryId: number;
    sourceId: string;
    chapterId: string;
    chapterNumber: number | null;
    chapterTitle: string;
    scanlator: string | null;
    pageIndex: number;
    totalPages: number;
    completed: boolean;
    lastPageUrl?: string | null;
  }) => invoke<void>("record_chapter_read_progress", params),
  getContinueReading: (limit = 6) =>
    invoke<ContinueReadingItem[]>("get_continue_reading", { limit }),
  getReadingHistory: (limit = 100) =>
    invoke<ContinueReadingItem[]>("get_reading_history", { limit }),
  clearReadingHistory: () => invoke<void>("clear_reading_history"),
  upsertPageBookmark: (params: {
    entryId: number | null;
    mangaTitle: string;
    coverUrl: string | null;
    providerType: string;
    sourceId: string;
    sourceName: string;
    mangaId: string;
    chapterId: string;
    chapterTitle: string;
    chapterNumber: number | null;
    pageIndex: number;
    totalPages: number;
    note: string;
  }) => invoke<PageBookmark>("upsert_page_bookmark", params),
  listPageBookmarks: (entryId: number | null = null) =>
    invoke<PageBookmark[]>("list_page_bookmarks", { entryId }),
  deletePageBookmark: (id: number) =>
    invoke<void>("delete_page_bookmark", { id }),
  getAnilistMangaStats: (forceRefresh = false) =>
    invoke<StatsDashboardPayload>("get_anilist_manga_stats", { forceRefresh }),
  getChapterResumePage: (entryId: number, chapterId: string) =>
    invoke<number | null>("get_chapter_resume_page", { entryId, chapterId }),
  setEntryReaderMode: (entryId: number, readerMode: string | null) =>
    invoke<void>("set_entry_reader_mode", { entryId, readerMode }),
  scanLocalLibrary: () => invoke<LocalSeriesSummary[]>("scan_local_library"),
  fetchLocalChapters: (path: string) =>
    invoke<NormalizedChapter[]>("fetch_local_chapters", { path }),
  enqueueChapterDownload: (chapterId: string) =>
    invoke<void>("enqueue_chapter_download", { chapterId }),
  getDownloadQueueStatus: () =>
    invoke<DownloadQueueStatus>("get_download_queue_status"),
  clearDownloadQueue: () => invoke<void>("clear_download_queue"),
  getCacheStats: () => invoke<CacheStats>("get_cache_stats"),
  pruneCacheNow: () => invoke<PruneReport>("prune_cache_now"),
  clearUnpinnedCache: () => invoke<PruneReport>("clear_unpinned_cache"),
  listDownloadedCbz: () => invoke<DownloadedCbzItem[]>("list_downloaded_cbz"),
  setDownloadPinned: (path: string, pinned: boolean) =>
    invoke<void>("set_download_pinned", { path, pinned }),
  deleteDownloadedCbz: (path: string) =>
    invoke<void>("delete_downloaded_cbz", { path }),

  // Phase 5: Updates Feed, Extension Health, Interactive WebView & Backups
  checkReadingUpdates: (checkBetterSources = false) =>
    invoke<UpdateFeedItem[]>("check_reading_updates", { checkBetterSources }),
  listExtensionHealth: () =>
    invoke<ExtensionHealthItem[]>("list_extension_health"),
  openSiteWebview: (url: string, title: string | null = null) =>
    invoke<void>("open_site_webview", { url, title }),
  importTachibkBackup: (bytes: number[]) =>
    invoke<BackupImportReport>("import_tachibk_backup", { bytes }),
  exportPortableBackup: () => invoke<string>("export_portable_backup"),
  importPortableBackup: (jsonText: string) =>
    invoke<BackupImportReport>("import_portable_backup", { jsonText }),
  listDbSnapshots: () => invoke<DbSnapshotInfo[]>("list_db_snapshots"),
  createDbSnapshotNow: () => invoke<DbSnapshotInfo>("create_db_snapshot_now"),
  checkAppUpdate: (manifestUrl: string | null = null) =>
    invoke<AppUpdateCheckResult>("check_app_update", { manifestUrl }),
  installAppUpdate: (manifestUrl: string | null = null) =>
    invoke<string>("install_app_update", { manifestUrl }),
  getAppLauncherStatus: () =>
    invoke<AppLauncherStatus>("get_app_launcher_status"),
  installAppLauncher: () =>
    invoke<AppLauncherStatus>("install_app_launcher"),
  uninstallAppLauncher: () =>
    invoke<AppLauncherStatus>("uninstall_app_launcher"),
  saveReaderClip: (params: {
    mangaTitle: string;
    chapterLabel: string;
    pageNumber: number;
    bytes: number[];
    ext?: "png" | "jpg" | "webp";
  }) => invoke<SavedClipInfo>("save_reader_clip", params),
  batchUpdateLibraryEntries: (params: {
    entryIds: number[];
    status?: string | null;
    pinned?: boolean | null;
    privateMode?: boolean | null;
  }) => invoke<number>("batch_update_library_entries", params),
  listDownloadedEntryIds: () => invoke<number[]>("list_downloaded_entry_ids"),
  listSecondaryAccounts: () =>
    invoke<SecondaryTrackerAccount[]>("list_secondary_accounts"),
  connectMalToken: (token: string) =>
    invoke<SecondaryTrackerAccount>("connect_mal_token", { token }),
  connectMangaupdatesLogin: (username: string, password: string) =>
    invoke<SecondaryTrackerAccount>("connect_mangaupdates_login", {
      username,
      password,
    }),
  setSecondaryTrackerEnabled: (provider: string, enabled: boolean) =>
    invoke<void>("set_secondary_tracker_enabled", { provider, enabled }),
  disconnectSecondaryTracker: (provider: string) =>
    invoke<void>("disconnect_secondary_tracker", { provider }),
  getEntrySecondaryLinks: (entryId: number) =>
    invoke<SecondaryTrackerLink[]>("get_entry_secondary_links", { entryId }),
  searchSecondaryTracker: (provider: string, query: string) =>
    invoke<SecondarySearchHit[]>("search_secondary_tracker", {
      provider,
      query,
    }),
  linkSecondaryTracker: (params: {
    entryId: number;
    provider: string;
    remoteId: string;
    remoteTitle: string;
    remoteUrl: string | null;
  }) => invoke<SecondaryTrackerLink>("link_secondary_tracker", params),
  unlinkSecondaryTracker: (entryId: number, provider: string) =>
    invoke<void>("unlink_secondary_tracker", { entryId, provider }),
  syncEntrySecondaryTrackers: (entryId: number) =>
    invoke<SecondaryMirrorReport[]>("sync_entry_secondary_trackers", {
      entryId,
    }),
  getSyncHelperStatus: () =>
    invoke<SyncHelperStatus>("get_sync_helper_status"),
  generateSyncthingStignore: () =>
    invoke<SyncHelperStatus>("generate_syncthing_stignore"),
  mergeSyncConflictDb: (conflictPath: string) =>
    invoke<ConflictMergeReport>("merge_sync_conflict_db", { conflictPath }),
  readCoverBytes: (url: string) => invoke<number[]>("read_cover_bytes", { url }),
  recordReadingHeartbeat: (activeSeconds: number, pagesTurned: number) =>
    invoke<void>("record_reading_heartbeat", { activeSeconds, pagesTurned }),
  sendDesktopNotification: (title: string, body: string) =>
    invoke<void>("send_desktop_notification", { title, body }),
  prefetchMediaUrls: (urls: string[]) =>
    invoke<void>("prefetch_media_urls", { urls }),
  trimProcessMemory: () => invoke<void>("trim_process_memory"),
  matchLocalSeriesToAnilist: (params: {
    localPath: string;
    seriesTitle: string;
    anilistId: number;
    titleRomaji: string;
    titleEnglish: string | null;
    coverUrl: string | null;
    chapters: number | null;
    countryOfOrigin: string | null;
    isAdult: boolean;
  }) => invoke<number>("match_local_series_to_anilist", params),

  // Events
  onLocalLibraryChanged: (cb: () => void): Promise<UnlistenFn> =>
    listen<void>("local://changed", () => cb()),
  onThemeChanged: (cb: (tokens: ThemeTokens) => void): Promise<UnlistenFn> =>
    listen<ThemeTokens>("theme://changed", (e) => cb(e.payload)),
  onEngineStatus: (cb: (status: EngineStatus) => void): Promise<UnlistenFn> =>
    listen<EngineStatus>("engine://status", (e) => cb(e.payload)),
  onBootstrapProgress: (
    cb: (progress: BootstrapProgress) => void
  ): Promise<UnlistenFn> =>
    listen<BootstrapProgress>("engine://bootstrap-progress", (e) => cb(e.payload)),
  onFlareSolverrStatus: (
    cb: (status: FlareSolverrRuntimeStatus) => void
  ): Promise<UnlistenFn> =>
    listen<FlareSolverrRuntimeStatus>("flaresolverr://status", (e) =>
      cb(e.payload)
    ),
  onAnilistAuthenticated: (
    cb: (acct: TrackerAccount) => void
  ): Promise<UnlistenFn> =>
    listen<TrackerAccount>("anilist://authenticated", (e) => cb(e.payload)),
};
