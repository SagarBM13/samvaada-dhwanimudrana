import { useEffect, useRef } from "react";
import { emit, listen } from "@tauri-apps/api/event";
import {
  NUB_COMMAND_EVENT,
  NUB_READY_EVENT,
  RECORDER_STATE_EVENT,
  setNubVisible,
  type NubCommand,
  type RecorderState,
} from "./bridge";

interface Handlers {
  pause: () => void;
  resume: () => void;
  stop: () => void;
}

/**
 * Main-window side of the floating pill: shows or hides it, pushes recording
 * state to it, and runs the controls it sends back.
 */
export function useNubBridge(state: RecorderState, visible: boolean, handlers: Handlers): void {
  const stateRef = useRef(state);
  stateRef.current = state;
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;

  useEffect(() => {
    void setNubVisible(visible).catch((e) => console.error("floating pill:", e));
  }, [visible]);

  useEffect(() => () => void setNubVisible(false).catch(() => {}), []);

  useEffect(() => {
    void emit(RECORDER_STATE_EVENT, state);
  }, [state.status, state.elapsedSec, state.recent]);

  useEffect(() => {
    const unlisteners: Promise<() => void>[] = [
      listen<NubCommand>(NUB_COMMAND_EVENT, ({ payload }) => {
        handlersRef.current[payload]?.();
      }),
      listen(NUB_READY_EVENT, () => {
        void emit(RECORDER_STATE_EVENT, stateRef.current);
      }),
    ];
    return () => {
      unlisteners.forEach((p) => void p.then((fn) => fn()));
    };
  }, []);
}
