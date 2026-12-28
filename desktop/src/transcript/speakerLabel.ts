import type { TranscriptSegment } from "../types";

/**
 * Short "who said it" label for the live transcript: YOU for the microphone,
 * the participant's name when the meeting app showed one, otherwise MTG.
 */
export function speakerLabel(
  seg: Pick<TranscriptSegment, "source" | "speaker_name">,
): string {
  if (seg.source === "microphone") return "YOU";
  return seg.speaker_name ?? "MTG";
}
