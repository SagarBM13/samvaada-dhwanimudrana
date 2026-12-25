import { describe, expect, it } from "vitest";
import {
  attendeeSummary,
  dayLabel,
  groupByDay,
  groupTranscript,
  speakerLabel,
  speakerSlots,
  SPEAKER_SLOTS,
} from "../../src/meeting/format";
import type { SessionRecord, TranscriptSegment } from "../../src/types";

const NOW = new Date(2026, 11, 25, 15, 0).getTime();
const at = (d: number, h = 10) => new Date(2026, 11, d, h).getTime();

function session(id: string, startedAt: number): SessionRecord {
  return {
    session_id: id,
    status: "complete",
    started_at: startedAt,
    ended_at: null,
    has_meeting_audio: true,
    duration_sec: null,
    chunk_count: null,
    live_segment_count: null,
    title: null,
    participants: [],
  } as SessionRecord;
}

function seg(id: string, sec: number, source: TranscriptSegment["source"], text: string, speaker?: string): TranscriptSegment {
  return {
    segment_id: id,
    session_id: "s",
    source,
    start_time_sec: sec,
    end_time_sec: sec + 1,
    text,
    is_final: true,
    speaker_name: speaker ?? null,
  } as TranscriptSegment;
}

describe("day grouping", () => {
  it("labels today, yesterday, upcoming and older days", () => {
    expect(dayLabel(at(25), NOW)).toBe("Today");
    expect(dayLabel(at(24), NOW)).toBe("Yesterday");
    expect(dayLabel(at(26), NOW)).toBe("Upcoming");
    expect(dayLabel(new Date(2025, 0, 3).getTime(), NOW)).toMatch(/2025/);
  });

  it("orders days and meetings newest first", () => {
    const groups = groupByDay([session("a", at(24, 9)), session("b", at(25, 9)), session("c", at(25, 14))], NOW);
    expect(groups.map((g) => g.label)).toEqual(["Today", "Yesterday"]);
    expect(groups[0]!.sessions.map((s) => s.session_id)).toEqual(["c", "b"]);
  });
});

describe("attendeeSummary", () => {
  it("follows the Me / & others pattern", () => {
    expect(attendeeSummary([])).toBe("Me");
    expect(attendeeSummary(["Ana"])).toBe("Ana & Me");
    expect(attendeeSummary(["Ana", "Raj"])).toBe("Ana, Raj & Me");
    expect(attendeeSummary(["Ana", "Raj", "Li", "Bo"])).toBe("Ana, Raj & 3 others");
  });
});

describe("groupTranscript", () => {
  it("gives every segment its own bubble and labels only on speaker change", () => {
    const start = new Date(2026, 11, 25, 10, 0, 0).getTime();
    const groups = groupTranscript(
      [
        seg("1", 0, "microphone", "Hi"),
        seg("2", 5, "microphone", "there"),
        seg("3", 10, "system_audio", "Hello", "Ana"),
        seg("4", 15, "system_audio", "  "),
        seg("5", 70, "system_audio", "Next minute", "Ana"),
      ],
      start,
    );
    expect(groups).toHaveLength(2);
    expect(groups[0]!.turns.map((t) => [t.text, t.showLabel])).toEqual([
      ["Hi", true],
      ["there", false],
      ["Hello", true],
    ]);
    expect(groups[1]!.turns).toEqual([
      expect.objectContaining({ text: "Next minute", showLabel: false }),
    ]);
  });
});

describe("speakerLabel", () => {
  it("uses the saved name for your own lines", () => {
    expect(speakerLabel({ kind: "self" }, "Alex")).toBe("Alex");
    expect(speakerLabel({ kind: "self" }, "  ")).toBe("You");
    expect(speakerLabel({ kind: "unknown" }, "Alex")).toBe("Them");
  });
});

describe("speakerSlots", () => {
  it("gives distinct slots to up to five speakers", () => {
    const slots = speakerSlots(["Ana", "Raj", "Li", "Bo", "Kim", "Ana"]);
    expect(new Set(slots.values()).size).toBe(SPEAKER_SLOTS);
    expect(slots.size).toBe(5);
  });
});
