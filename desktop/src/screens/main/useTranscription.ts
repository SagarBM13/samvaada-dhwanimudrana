/**
 * useTranscription — polls the Rust Whisper STT processor for new segments
 * and maintains the segment list for display.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { v4 as uuidv4 } from "../../utils/uuid";
import type { TranscriptSegment } from "../../types";
import { getTranscriptSegments } from "../../storage/ipc";

export type SttStatus = "idle" | "loading" | "ready" | "error";

interface TranscriptSegmentPayload {
  session_id: string;
  source: "microphone" | "system_audio";
  text: string;
  language: string;
  start_sec: number;
  end_sec: number;
  audio_fp: number[];
  speaker_name: string | null;
}

/**
 * Hamming distance between two 16-bucket audio fingerprints.
 * Counts buckets where the quantised energy level differs.
 */
function fpHamming(a: number[], b: number[]): number {
  let diff = 0;
  for (let i = 0; i < Math.min(a.length, b.length); i++) {
    if (Math.abs(a[i]! - b[i]!) > 1) diff++;
  }
  return diff;
}

/**
 * Returns true when a segment is a bleed echo of the opposite source,
 * detected by comparing audio fingerprints.
 *
 * Two windows with Hamming distance ≤ 3 over 16 buckets contain the same
 * speech — one is the original capture, the other is bleed through speakers
 * or room acoustics. The segment that arrived earlier (lower start_time_sec)
 * is kept; the later one is dropped.
 */
function isBleedDuplicate(
  seg: TranscriptSegment,
  existing: TranscriptSegment[],
): boolean {
  const fp = seg.audio_fp;
  if (!fp) return false;
  const oppositeSource =
    seg.source === "microphone" ? "system_audio" : "microphone";
  return existing.some(
    (s) =>
      s.source === oppositeSource &&
      s.audio_fp !== undefined &&
      s.start_time_sec <= seg.start_time_sec + 3 &&
      Math.abs(s.start_time_sec - seg.start_time_sec) < 10 &&
      fpHamming(s.audio_fp, fp) <= 3,
  );
}

export function useTranscription(sessionId: string | null) {
  const [segments, setSegments] = useState<TranscriptSegment[]>([]);
  // Model is loaded by the time MainScreen renders (SetupGate ensures this).
  const sttStatus: SttStatus = "ready";
  const downloadProgress: number | null = null;
  const [sttError] = useState<string | null>(null);
  // Keeps polling for up to 10 s after the session stops so final inference results land.
  const pollUntilRef = useRef<number>(0);

  // Load historical segments from DB when session starts (covers resume/continue).
  useEffect(() => {
    if (!sessionId) return;
    void getTranscriptSegments(sessionId).then((existing) => {
      if (existing.length > 0) {
        setSegments(
          existing.sort((a, b) => a.start_time_sec - b.start_time_sec),
        );
      }
    });
  }, [sessionId]);

  // Poll Rust for new transcript segments every 500 ms.
  // Continues for 10 s after sessionId clears so the final inference results arrive.
  useEffect(() => {
    if (!sessionId) return;
    // Extend the polling window whenever a new session starts.
    pollUntilRef.current = Date.now() + 10_000;

    const interval = setInterval(async () => {
      if (!sessionId && Date.now() > pollUntilRef.current) return;

      try {
        const newSegs = await invoke<TranscriptSegmentPayload[]>(
          "cmd_poll_stt_segments",
          { sessionId },
        );
        if (newSegs.length === 0) return;

        // Extend the tail-drain window each time we actually get new segments.
        pollUntilRef.current = Date.now() + 10_000;

        setSegments((prev) => {
          const mapped: TranscriptSegment[] = newSegs
            .map((s) => ({
              segment_id: uuidv4(),
              session_id: sessionId,
              source: s.source,
              start_time_sec: s.start_sec,
              end_time_sec: s.end_sec,
              text: s.text,
              is_final: true,
              audio_fp: s.audio_fp,
              speaker_name: s.speaker_name,
            }))
            // Drop segments that are bleed echoes of the opposite source.
            .filter((s) => !isBleedDuplicate(s, prev));

          if (mapped.length === 0) return prev;

          // Segments are now persisted in Rust immediately on production.
          // No frontend save needed — avoids the 500 ms latency and crash-loss window.

          const merged = [...prev, ...mapped];
          // Deduplicate by content — guards against DB-load + poll racing on resume.
          const seen = new Set<string>();
          const deduped = merged.filter((s) => {
            const key = `${s.source}|${s.start_time_sec}|${s.text}`;
            if (seen.has(key)) return false;
            seen.add(key);
            return true;
          });
          return deduped.sort((a, b) => a.start_time_sec - b.start_time_sec);
        });
      } catch {
        // Rust may not have segments ready yet — ignore
      }
    }, 500);

    return () => clearInterval(interval);
  }, [sessionId]);

  const resetSegments = useCallback(() => {
    setSegments([]);
  }, []);

  return {
    segments,
    sttStatus,
    downloadProgress,
    sttError,
    resetSegments,
  };
}
