import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  checkMicPermission,
  requestMicPermission as nativeRequestMic,
  openMicSettings,
  checkSystemAudioPermission,
  requestSystemAudioPermission as nativeRequestSysAudio,
  openPermissionSettings,
  listAudioDevices,
  sttSetup,
  sttModelStatus,
} from "../../storage/ipc";

export type MicStatus =
  "checking" | "granted" | "denied" | "prompt" | "requesting" | "no_device";
export type SysAudioStatus = "checking" | "granted" | "denied" | "unsupported";
/** "needs_download": not on this computer yet; waiting for the user to agree. */
export type ModelStatus = "checking" | "needs_download" | "loading" | "ready" | "error";

export interface SetupResult {
  mic: MicStatus;
  micMessage: string;
  sysAudio: SysAudioStatus;
  sysAudioMessage: string;
  model: ModelStatus;
  modelProgress: number | null;
  modelError: string | null;
  /** Download size in bytes, shown before asking to download. */
  modelSizeBytes: number | null;
  isReady: boolean;
  downloadModel: () => void;
  requestMicPermission: () => Promise<void>;
  recheckPermissions: () => Promise<void>;
  openSysAudioSettings: () => Promise<void>;
  openMicPermissionSettings: () => Promise<void>;
  retryModelLoad: () => void;
}

export function useSetup(): SetupResult {
  const [mic, setMic] = useState<MicStatus>("checking");
  const [micMessage, setMicMessage] = useState("");
  const [sysAudio, setSysAudio] = useState<SysAudioStatus>("checking");
  const [sysAudioMessage, setSysAudioMessage] = useState("");
  const [model, setModel] = useState<ModelStatus>("checking");
  const [modelSizeBytes, setModelSizeBytes] = useState<number | null>(null);
  const [modelProgress, setModelProgress] = useState<number | null>(null);
  const [modelError, setModelError] = useState<string | null>(null);

  // ── Microphone permission ─────────────────────────────────────────────────

  const verifyMicDevice = useCallback(async () => {
    try {
      const devices = await listAudioDevices();
      const mic = devices.find((d) => d.source === "microphone");
      if (mic) {
        setMicMessage(
          mic.is_default ? `${mic.name} is ready` : `${mic.name} (non-default)`,
        );
        setMic("granted");
      } else {
        setMic("no_device");
        setMicMessage(
          "No microphone found. Connect a mic and restart the app.",
        );
      }
    } catch {
      // not critical
    }
  }, []);

  const applyMicResult = useCallback(
    (state: string, message: string) => {
      setMicMessage(message);
      if (state === "granted") {
        setMic("granted");
        void verifyMicDevice();
      } else if (state === "denied") {
        setMic("denied");
      } else {
        setMic("prompt");
      }
    },
    [verifyMicDevice],
  );

  useEffect(() => {
    const initPermissions = async () => {
      setMic("checking");
      try {
        const micCheck = await checkMicPermission();
        if (micCheck.state === "unknown") {
          setMic("requesting");
          const micReq = await nativeRequestMic();
          applyMicResult(micReq.state, micReq.message);
        } else {
          applyMicResult(micCheck.state, micCheck.message);
        }
      } catch {
        setMic("prompt");
      }

      setSysAudio("checking");
      try {
        const sysCheck = await checkSystemAudioPermission();
        if (sysCheck.state === "granted" || sysCheck.state === "unsupported") {
          setSysAudioMessage(sysCheck.message);
          setSysAudio(sysCheck.state === "granted" ? "granted" : "unsupported");
        } else {
          const sysReq = await nativeRequestSysAudio();
          setSysAudioMessage(
            sysReq.state === "granted"
              ? sysReq.message
              : "Grant access in the dialog that appeared, then click Re-check.",
          );
          setSysAudio(
            sysReq.state === "granted"
              ? "granted"
              : sysReq.state === "unsupported"
                ? "unsupported"
                : "denied",
          );
        }
      } catch {
        setSysAudio("unsupported");
      }
    };

    void initPermissions();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // ── Model load (Rust Whisper via cmd_stt_setup) ───────────────────────────

  const startModelLoad = useCallback(() => {
    setModel("loading");
    setModelProgress(null);
    setModelError(null);

    const unlisteners: Array<() => void> = [];

    // Progress events — best-effort for the download bar.
    void listen<{ percent: number }>("stt-model-progress", (ev) => {
      setModelProgress(ev.payload.percent);
    }).then((fn) => unlisteners.push(fn));

    // Use the invoke promise as the source of truth — no dependency on events for state.
    sttSetup()
      .then(() => {
        setModel("ready");
        setModelProgress(null);
        unlisteners.forEach((fn) => fn());
      })
      .catch((err: unknown) => {
        setModelError(String(err));
        setModel("error");
        unlisteners.forEach((fn) => fn());
      });
  }, []);

  // Load straight away when the model is already here; otherwise ask first.
  useEffect(() => {
    sttModelStatus()
      .then((s) => {
        setModelSizeBytes(s.size_bytes);
        if (s.installed) startModelLoad();
        else setModel("needs_download");
      })
      .catch(() => startModelLoad());
  }, [startModelLoad]);

  // ── Actions ───────────────────────────────────────────────────────────────

  const requestMicPermission = useCallback(async () => {
    setMic("requesting");
    try {
      const result = await nativeRequestMic();
      applyMicResult(result.state, result.message);
    } catch {
      setMic("prompt");
    }
  }, [applyMicResult]);

  const recheckPermissions = useCallback(async () => {
    setMic("checking");
    try {
      const micResult = await checkMicPermission();
      applyMicResult(micResult.state, micResult.message);
    } catch {
      setMic("prompt");
    }
    setSysAudio("checking");
    try {
      const sysResult = await checkSystemAudioPermission();
      setSysAudioMessage(sysResult.message);
      setSysAudio(
        sysResult.state === "granted"
          ? "granted"
          : sysResult.state === "unsupported"
            ? "unsupported"
            : "denied",
      );
    } catch {
      setSysAudio("unsupported");
    }
  }, [applyMicResult]);

  const openSysAudioSettings = useCallback(async () => {
    await openPermissionSettings();
  }, []);

  const openMicPermissionSettings = useCallback(async () => {
    await openMicSettings();
  }, []);

  return {
    mic,
    micMessage,
    sysAudio,
    sysAudioMessage,
    model,
    modelProgress,
    modelError,
    modelSizeBytes,
    isReady: mic === "granted" && model === "ready",
    downloadModel: startModelLoad,
    requestMicPermission,
    recheckPermissions,
    openSysAudioSettings,
    openMicPermissionSettings,
    retryModelLoad: startModelLoad,
  };
}
