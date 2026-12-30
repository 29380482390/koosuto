import { useState } from "react";
import {
  ArrowRight,
  ArrowLeft,
  Shield,
  Sparkles,
} from "lucide-react";
import {
  type AppInfo,
  type AppSettings,
  type BootstrapProgress,
  type EngineStatus,
  type SuwayomiLibrary,
  type TrackerAccount,
} from "@/api/commands";
import { AniListAccountCard } from "@/components/AniListAccountCard";
import { ExtensionsManager } from "@/features/extensions/ExtensionsManager";

interface SetupWizardProps {
  appInfo: AppInfo | null;
  settings: AppSettings;
  account: TrackerAccount | null;
  serverLibrary?: SuwayomiLibrary | null;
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
  serverLibrary,
  engine,
  progress,
  onAccountChange,
  onUpdateSettings,
  onStartEngine,
  onBootstrapEngine,
  onComplete,
}: SetupWizardProps) {
  const [step, setStep] = useState<1 | 2 | 3>(1);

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

      {/* Step 1: AniList Authentication */}
      {step === 1 && (
        <div className="rounded-lg border border-border bg-surface p-5 space-y-4">
          <div className="space-y-1">
            <h2 className="text-base font-semibold">Connect AniList (optional)</h2>
            <p className="text-xs text-muted">
              Using a remote Suwayomi server that already has AniList linked? Choose
              “Skip for now” and connect your server under Settings → Engine &amp; Storage
              — your library, tracking, and AniList profile will appear automatically
              without logging in twice.
            </p>
          </div>

          <AniListAccountCard
            appInfo={appInfo}
            settings={settings}
            account={account}
            serverLibrary={serverLibrary}
            onAccountChange={onAccountChange}
          />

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
