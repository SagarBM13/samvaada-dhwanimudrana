import type { SessionRecord, TranscriptSegment } from "../types";

const DAY_MS = 86_400_000;

function startOfDay(ms: number): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

/** "Today", "Yesterday", "Upcoming", or "Wed, Dec 18" (+ year when not this year). */
export function dayLabel(ms: number, now = Date.now()): string {
  const day = startOfDay(ms);
  const today = startOfDay(now);
  if (day === today) return "Today";
  if (day > today) return "Upcoming";
  if (day === today - DAY_MS) return "Yesterday";
  const d = new Date(ms);
  const opts: Intl.DateTimeFormatOptions = { weekday: "short", month: "short", day: "numeric" };
  if (d.getFullYear() !== new Date(now).getFullYear()) opts.year = "numeric";
  return d.toLocaleString(undefined, opts);
}

/** Sessions grouped by local day, newest day first. */
export function groupByDay(
  sessions: SessionRecord[],
  now = Date.now(),
): { label: string; sessions: SessionRecord[] }[] {
  const groups = new Map<number, SessionRecord[]>();
  for (const s of [...sessions].sort((a, b) => b.started_at - a.started_at)) {
    const key = startOfDay(s.started_at);
    groups.set(key, [...(groups.get(key) ?? []), s]);
  }
  return [...groups.entries()]
    .sort(([a], [b]) => b - a)
    .map(([key, list]) => ({ label: dayLabel(key, now), sessions: list }));
}

/** "10:30 am" */
export function timeOfDay(ms: number): string {
  return new Date(ms)
    .toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })
    .toLowerCase();
}

/** "Me", "Alice & Me", "Alice, Bob & Me", "Alice, Bob & 3 others". */
export function attendeeSummary(participants: string[]): string {
  const names = participants.filter((n) => n.trim());
  if (names.length === 0) return "Me";
  if (names.length === 1) return `${names[0]} & Me`;
  if (names.length === 2) return `${names[0]}, ${names[1]} & Me`;
  return `${names[0]}, ${names[1]} & ${names.length - 1} others`;
}

export function meetingTitle(session: Pick<SessionRecord, "title">): string {
  return session.title?.trim() || "New note";
}

export type SpeakerKey = { kind: "self" } | { kind: "named"; name: string } | { kind: "unknown" };

export function speakerOf(seg: Pick<TranscriptSegment, "source" | "speaker_name">): SpeakerKey {
  if (seg.source === "microphone") return { kind: "self" };
  const name = seg.speaker_name?.trim();
  return name ? { kind: "named", name } : { kind: "unknown" };
}

/** The speaker's display name; your own lines use your saved name, else "You". */
export function speakerLabel(key: SpeakerKey, selfName?: string | null): string {
  if (key.kind === "self") return selfName?.trim() || "You";
  return key.kind === "named" ? key.name : "Them";
}

export function sameSpeaker(a: SpeakerKey, b: SpeakerKey): boolean {
  if (a.kind !== b.kind) return false;
  return a.kind !== "named" || a.name === (b as { name: string }).name;
}

export const SPEAKER_SLOTS = 5;

function nameHash(name: string): number {
  let h = 0;
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) | 0;
  return Math.abs(h);
}

/**
 * Colour slot per named speaker: starts from a hash of the name and moves to
 * the next free slot so two people in one meeting don't share a colour.
 */
export function speakerSlots(names: string[]): Map<string, number> {
  const slots = new Map<string, number>();
  const used = new Set<number>();
  for (const name of names) {
    if (slots.has(name)) continue;
    let slot = nameHash(name) % SPEAKER_SLOTS;
    for (let i = 0; i < SPEAKER_SLOTS && used.has(slot); i++) slot = (slot + 1) % SPEAKER_SLOTS;
    used.add(slot);
    slots.set(name, slot);
  }
  return slots;
}

/** "10:01": hour and minute without the am/pm marker, to fit the 48px rail. */
export function clockMinute(ms: number): string {
  return new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" })
    .formatToParts(new Date(ms))
    .filter((p) => p.type !== "dayPeriod")
    .map((p) => p.value)
    .join("")
    .trim();
}

export interface TranscriptTurn {
  key: string;
  speaker: SpeakerKey;
  showLabel: boolean;
  text: string;
  /** Seconds from the start of the recording. */
  startSec: number;
}

export interface MinuteGroup {
  minute: string;
  turns: TranscriptTurn[];
}

/**
 * Groups segments into minute sections. Every segment is its own bubble; the
 * speaker label shows only when the speaker changes.
 */
export function groupTranscript(segments: TranscriptSegment[], startedAt: number): MinuteGroup[] {
  const groups: MinuteGroup[] = [];
  let prev: SpeakerKey | null = null;
  for (const seg of segments) {
    const text = seg.text.trim();
    if (!text) continue;
    const minute = clockMinute(startedAt + seg.start_time_sec * 1000);
    const speaker = speakerOf(seg);
    let group = groups[groups.length - 1];
    if (!group || group.minute !== minute) {
      group = { minute, turns: [] };
      groups.push(group);
    }
    group.turns.push({
      key: seg.segment_id,
      speaker,
      showLabel: !prev || !sameSpeaker(prev, speaker),
      text,
      startSec: seg.start_time_sec,
    });
    prev = speaker;
  }
  return groups;
}
