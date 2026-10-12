/**
 * Transcript reconciliation — merge live and batch STT results without
 * duplicating speech that appears in overlapping inference windows.
 *
 * Strategy:
 * 1. Sort all segments by start_time_sec.
 * 2. Walk forward; when two adjacent segments overlap significantly,
 *    keep the longer/final one and discard the earlier partial.
 * 3. Remove hallucination-only duplicates that were carried across windows.
 */
import type { TranscriptSegment } from "../types";

const OVERLAP_THRESHOLD_SEC = 1.5;

export function reconcileSegments(
  segments: TranscriptSegment[],
): TranscriptSegment[] {
  if (segments.length === 0) return [];

  const sorted = [...segments].sort(
    (a, b) => a.start_time_sec - b.start_time_sec,
  );
  const result: TranscriptSegment[] = [];

  for (const seg of sorted) {
    if (result.length === 0) {
      result.push(seg);
      continue;
    }
    const prev = result[result.length - 1]!;
    const prevEnd = prev.end_time_sec ?? prev.start_time_sec + 5;
    const overlap = prevEnd - seg.start_time_sec;

    if (overlap > OVERLAP_THRESHOLD_SEC) {
      // Only merge when at least one segment is final (a batch result replacing
      // a live estimate). Two non-final live windows are kept as separate entries
      // so the transcript accumulates rather than updating in place.
      if (seg.is_final || prev.is_final) {
        if (seg.is_final && !prev.is_final) {
          result[result.length - 1] = seg;
        } else if (!seg.is_final && prev.is_final) {
          // keep prev — final beats live
        } else if (seg.text.length > prev.text.length) {
          result[result.length - 1] = seg;
        }
      } else {
        result.push(seg);
      }
    } else {
      result.push(seg);
    }
  }

  return result;
}
