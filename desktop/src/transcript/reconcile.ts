/**
 * Transcript reconciliation — merge live and batch STT results without
 * duplicating speech that appears in overlapping inference windows.
 *
 * Strategy:
 * 1. Reconcile each source (microphone / system_audio) independently so a
 *    YOU segment can never clobber a MTG segment or vice versa.
 * 2. Within each source, walk forward sorted by start_time_sec; when two
 *    adjacent segments overlap significantly, keep the longer/final one.
 * 3. Re-merge both source lists sorted by time for display.
 */
import type { TranscriptSegment } from "../types";
import type { AudioSource } from "../types";

const OVERLAP_THRESHOLD_SEC = 1.5;

function reconcileSource(segments: TranscriptSegment[]): TranscriptSegment[] {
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

export function reconcileSegments(
  segments: TranscriptSegment[],
): TranscriptSegment[] {
  if (segments.length === 0) return [];

  const sources: AudioSource[] = ["microphone", "system_audio"];
  const reconciled = sources.flatMap((src) =>
    reconcileSource(segments.filter((s) => s.source === src)),
  );

  return reconciled.sort((a, b) => a.start_time_sec - b.start_time_sec);
}
