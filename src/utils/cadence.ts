import type { NormalizedChapter } from "@/api/commands";

export interface ReleaseCadencePrediction {
  cadenceLabel: string; // e.g. "~Weekly (Tue)"
  nextEstimateLabel: string; // e.g. "Next est. in ~3d"
  medianDays: number;
  sampleCount: number;
  disclaimer: string;
}

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/**
 * Estimates typical chapter release cadence and a speculative next-chapter window
 * strictly from recent chapter upload timestamps.
 */
export function predictReleaseCadence(
  chapters: NormalizedChapter[],
  publicationStatus?: string | null
): ReleaseCadencePrediction | null {
  if (
    publicationStatus &&
    ["FINISHED", "CANCELLED"].includes(publicationStatus.toUpperCase())
  ) {
    return null;
  }

  // Collect valid upload dates (ms), sorted newest -> oldest, ignoring outliers
  const datesMs = chapters
    .filter((c) => !c.isOutlier && typeof c.uploadDate === "number" && c.uploadDate > 0)
    .map((c) => (c.uploadDate! < 1e12 ? c.uploadDate! * 1000 : c.uploadDate!))
    .sort((a, b) => b - a);

  // Deduplicate timestamps within 6 hours (batch uploads / double drops)
  const uniqueDrops: number[] = [];
  for (const ts of datesMs) {
    if (
      uniqueDrops.length === 0 ||
      Math.abs(uniqueDrops[uniqueDrops.length - 1] - ts) > 6 * 3600 * 1000
    ) {
      uniqueDrops.push(ts);
    }
    if (uniqueDrops.length >= 10) break;
  }

  if (uniqueDrops.length < 3) return null;

  const intervalsDays: number[] = [];
  for (let i = 0; i < uniqueDrops.length - 1; i++) {
    const diffDays = (uniqueDrops[i] - uniqueDrops[i + 1]) / 86_400_000;
    // Ignore obvious multi-month hiatuses (>100d) when computing active cadence
    if (diffDays >= 0.5 && diffDays <= 100) {
      intervalsDays.push(diffDays);
    }
  }

  if (intervalsDays.length < 2) return null;

  intervalsDays.sort((a, b) => a - b);
  const mid = Math.floor(intervalsDays.length / 2);
  const medianDays =
    intervalsDays.length % 2 === 1
      ? intervalsDays[mid]
      : (intervalsDays[mid - 1] + intervalsDays[mid]) / 2;

  // Find most common release weekday
  const dayCounts = new Array<number>(7).fill(0);
  for (const ts of uniqueDrops.slice(0, 8)) {
    dayCounts[new Date(ts).getDay()] += 1;
  }
  let topDay = 0;
  for (let d = 1; d < 7; d++) {
    if (dayCounts[d] > dayCounts[topDay]) topDay = d;
  }
  const hasConsistentWeekday = dayCounts[topDay] >= Math.ceil(Math.min(uniqueDrops.length, 8) * 0.45);
  const daySuffix = hasConsistentWeekday ? ` (${WEEKDAYS[topDay]})` : "";

  let cadenceLabel: string;
  if (medianDays <= 2.2) cadenceLabel = "~Daily";
  else if (medianDays <= 5.5) cadenceLabel = `~Every ${Math.round(medianDays)}d`;
  else if (medianDays <= 9.5) cadenceLabel = `~Weekly${daySuffix}`;
  else if (medianDays <= 17.5) cadenceLabel = `~Bi-weekly${daySuffix}`;
  else if (medianDays <= 36) cadenceLabel = "~Monthly";
  else cadenceLabel = `~Every ${Math.round(medianDays)}d`;

  const latestTs = uniqueDrops[0];
  const expectedNextTs = latestTs + medianDays * 86_400_000;
  const daysUntil = Math.round((expectedNextTs - Date.now()) / 86_400_000);

  let nextEstimateLabel: string;
  if (daysUntil > 1) nextEstimateLabel = `Est. next in ~${daysUntil}d`;
  else if (daysUntil === 1) nextEstimateLabel = "Est. next ~tomorrow";
  else if (daysUntil >= -2) nextEstimateLabel = "Est. due soon";
  else if (daysUntil >= -Math.max(14, medianDays * 1.5))
    nextEstimateLabel = `~${Math.abs(daysUntil)}d past usual window`;
  else nextEstimateLabel = "Possible break / irregular";

  return {
    cadenceLabel,
    nextEstimateLabel,
    medianDays: Math.round(medianDays * 10) / 10,
    sampleCount: uniqueDrops.length,
    disclaimer: `Speculated from the last ${uniqueDrops.length} chapter upload dates (not an official schedule).`,
  };
}
