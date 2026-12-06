import { useEffect } from "react";
import { useRecordingSession } from "./useRecordingSession";
import { useTranscription } from "./useTranscription";
import { SourceBadge } from "../../components/SourceBadge";
import { RecordingControls } from "../../components/RecordingControls";
import { TranscriptView } from "../../components/TranscriptView";
import { RecoveryBanner } from "../../components/RecoveryBanner";
import { STTStatusBar } from "../../components/STTStatusBar";
import { PermissionBanner } from "../../components/PermissionBanner";
import { StartMeetingDialog } from "../../components/StartMeetingDialog";
import {
  checkSystemAudioPermission,
  type PermissionState,
  type SystemAudioPermissionStatus,
} from "../../storage/ipc";
import { useState } from "react";
import "./MainScreen.css";

function usePlatform(): "macos" | "linux" | "windows" | "unknown" {
  const ua = navigator.userAgent.toLowerCase();
  if (ua.includes("mac")) return "macos";
  if (ua.includes("linux")) return "linux";
  if (ua.includes("win")) return "windows";
  return "unknown";
}

function useSystemAudioPermission() {
  const [permission, setPermission] = useState<SystemAudioPermissionStatus>({
    state: "unknown" as PermissionState,
    message: "",
  });

  useEffect(() => {
    checkSystemAudioPermission()
      .then(setPermission)
      .catch(() => {});
  }, []);

  return permission;
}

interface Props {
  onStatusChange?: (isRecording: boolean) => void;
}

export function MainScreen({ onStatusChange }: Props) {
  const platform = usePlatform();
  const permission = useSystemAudioPermission();

  const {
    status,
    sessionId,
    hasSystemAudio,
    errors,
    elapsed,
    chunkCount,
    resumableSession,
    resumableDurationSec,
    startNew,
    continueExisting,
    discardExisting,
    pause,
    resume,
    stop,
  } = useRecordingSession();

  const { segments, sttStatus, downloadProgress, sttError, resetSegments } =
    useTranscription(sessionId);

  useEffect(() => {
    onStatusChange?.(status === "RECORDING");
  }, [status, onStatusChange]);

  // The name prompt is shown before every new recording.
  const [askingName, setAskingName] = useState(false);
  const startNamed = (title: string) => {
    setAskingName(false);
    resetSegments();
    void startNew(title);
  };

  const isCompleted = status === "COMPLETED";
  const showTranscript = segments.length > 0;

  const formatElapsed = (secs: number) =>
    [Math.floor(secs / 3600), Math.floor((secs % 3600) / 60), secs % 60]
      .map((v) => String(v).padStart(2, "0"))
      .join(":");

  return (
    <div className="main-screen">
      <section className="panel-left">
        <div className="status-row">
          <SourceBadge label="Microphone" active={status === "RECORDING"} />
          <SourceBadge
            label="System Audio"
            active={status === "RECORDING" && hasSystemAudio}
            optional
          />
          {status === "RECORDING" && (
            <span className="elapsed">{formatElapsed(elapsed)}</span>
          )}
        </div>

        <PermissionBanner
          state={permission.state}
          message={permission.message}
          platform={platform}
        />

        {errors.length > 0 && (
          <div className="error-list">
            {errors.map((e, i) => (
              <div key={i} className="error-banner">
                <strong>{e.source}:</strong> {e.message}
              </div>
            ))}
          </div>
        )}

        {resumableSession && status === "INITIALIZING" && (
          <RecoveryBanner
            startedAt={resumableSession.started_at}
            durationSec={resumableDurationSec}
            onContinue={() => void continueExisting()}
            onDiscard={() => void discardExisting()}
          />
        )}

        {isCompleted && showTranscript && (
          <div className="completed-box">
            <div className="completed-label">Recording complete</div>
            <div className="completed-stats">
              Duration · {formatElapsed(elapsed)} · {segments.length} segment
              {segments.length !== 1 ? "s" : ""}
            </div>
            <button
              className="btn-primary"
              onClick={() => setAskingName(true)}
            >
              Start New Recording
            </button>
          </div>
        )}

        <STTStatusBar
          status={sttStatus}
          progress={downloadProgress}
          error={sttError}
        />

        {(!isCompleted || !showTranscript) && (
          <RecordingControls
            status={status}
            onStart={() => setAskingName(true)}
            onPause={() => void pause()}
            onResume={() => void resume()}
            onStop={() =>
              void stop({
                durationSec: elapsed,
                chunkCount,
                liveSegmentCount: segments.length,
              })
            }
          />
        )}
      </section>

      {askingName && (
        <StartMeetingDialog
          onStart={startNamed}
          onCancel={() => setAskingName(false)}
        />
      )}

      <section className="panel-right">
        {isCompleted && showTranscript && (
          <div className="final-label">Transcript</div>
        )}
        <TranscriptView
          segments={segments}
          isTranscribing={status === "RECORDING"}
        />
      </section>
    </div>
  );
}
