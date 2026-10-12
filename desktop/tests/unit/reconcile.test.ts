import { describe, it, expect } from "vitest";
import { reconcileSegments } from "../../src/transcript/reconcile";
import type { TranscriptSegment } from "../../src/types";

function seg(
  id: string,
  start: number,
  end: number,
  text: string,
  is_final = false,
): TranscriptSegment {
  return {
    segment_id: id,
    session_id: "s1",
    source: "microphone",
    start_time_sec: start,
    end_time_sec: end,
    text,
    is_final,
  };
}

describe("reconcileSegments", () => {
  it("returns empty array for empty input", () => {
    expect(reconcileSegments([])).toEqual([]);
  });

  it("returns single segment unchanged", () => {
    const s = seg("a", 0, 5, "Hello world");
    expect(reconcileSegments([s])).toEqual([s]);
  });

  it("sorts segments by start time", () => {
    const a = seg("a", 5, 10, "World");
    const b = seg("b", 0, 5, "Hello");
    const result = reconcileSegments([a, b]);
    expect(result[0]!.segment_id).toBe("b");
    expect(result[1]!.segment_id).toBe("a");
  });

  it("keeps non-overlapping segments", () => {
    const a = seg("a", 0, 3, "Hello");
    const b = seg("b", 4, 7, "World");
    const result = reconcileSegments([a, b]);
    expect(result).toHaveLength(2);
  });

  it("prefers final segment over partial when heavily overlapping", () => {
    const partial = seg("a", 0, 5, "Hello", false);
    const final = seg("b", 1, 5, "Hello world", true);
    const result = reconcileSegments([partial, final]);
    expect(result).toHaveLength(1);
    expect(result[0]!.is_final).toBe(true);
    expect(result[0]!.text).toBe("Hello world");
  });

  it("prefers longer text when both non-final and heavily overlapping", () => {
    const short = seg("a", 0, 5, "Hi", false);
    const long = seg("b", 1, 5, "Hi there everyone", false);
    const result = reconcileSegments([short, long]);
    expect(result).toHaveLength(1);
    expect(result[0]!.text).toBe("Hi there everyone");
  });

  it("keeps segments that overlap by less than threshold", () => {
    // Overlap = 1.0 s < OVERLAP_THRESHOLD_SEC = 1.5
    const a = seg("a", 0, 5, "Hello", true);
    const b = seg("b", 4, 9, "World", true);
    const result = reconcileSegments([a, b]);
    expect(result).toHaveLength(2);
  });
});
