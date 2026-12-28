import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { useRef } from "react";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { PlaybackBar, formatClock, usePlaybackSrc } from "../../src/meeting/PlaybackBar";
import { fakeBackend } from "./fakeBackend";

type FakeMedia = HTMLMediaElement & { _paused?: boolean; _time?: number; _duration?: number; _rate?: number };

/** happy-dom has no media playback; this stands in for it. */
function fakeMediaPlayback(): () => void {
  const proto = HTMLMediaElement.prototype as FakeMedia;
  const saved = {
    play: proto.play,
    pause: proto.pause,
    props: ["paused", "currentTime", "duration", "playbackRate"].map(
      (k) => [k, Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, k)] as const,
    ),
  };
  const define = (key: string, get: (el: FakeMedia) => unknown, set?: (el: FakeMedia, v: number) => void) =>
    Object.defineProperty(HTMLMediaElement.prototype, key, {
      configurable: true,
      get(this: FakeMedia) {
        return get(this);
      },
      set: set
        ? function (this: FakeMedia, v: number) {
            set(this, v);
          }
        : undefined,
    });
  define("paused", (el) => el._paused ?? true);
  define("duration", (el) => el._duration ?? NaN);
  define("currentTime", (el) => el._time ?? 0, (el, v) => {
    el._time = v;
    el.dispatchEvent(new Event("timeupdate"));
  });
  define("playbackRate", (el) => el._rate ?? 1, (el, v) => (el._rate = v));
  proto.play = function (this: FakeMedia) {
    this._paused = false;
    this.dispatchEvent(new Event("play"));
    return Promise.resolve();
  };
  proto.pause = function (this: FakeMedia) {
    this._paused = true;
    this.dispatchEvent(new Event("pause"));
  };
  return () => {
    proto.play = saved.play;
    proto.pause = saved.pause;
    for (const [k, d] of saved.props) {
      if (d) Object.defineProperty(HTMLMediaElement.prototype, k, d);
      else delete (HTMLMediaElement.prototype as unknown as Record<string, unknown>)[k];
    }
  };
}

function Player() {
  const audio = useRef<HTMLAudioElement>(null);
  return <PlaybackBar src="asset://localhost/playback.wav" audio={audio} />;
}

const audioEl = () => document.querySelector("audio") as FakeMedia;

let restore: () => void;
beforeEach(() => {
  restore = fakeMediaPlayback();
});

afterEach(() => {
  cleanup();
  clearMocks();
  restore();
});

describe("formatClock", () => {
  it("shows minutes and seconds, adding hours for long meetings", () => {
    expect(formatClock(0)).toBe("0:00");
    expect(formatClock(65.9)).toBe("1:05");
    expect(formatClock(3725)).toBe("1:02:05");
    expect(formatClock(NaN)).toBe("0:00");
  });
});

describe("PlaybackBar", () => {
  it("plays and pauses, showing the position and length", async () => {
    render(<Player />);
    const el = audioEl();
    expect(el).toHaveAttribute("src", "asset://localhost/playback.wav");
    act(() => {
      el._duration = 125;
      el.dispatchEvent(new Event("loadedmetadata"));
    });
    expect(screen.getByText("2:05")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Play recording" }));
    expect(el.paused).toBe(false);
    act(() => {
      el.currentTime = 42;
    });
    expect(screen.getByText("0:42")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Pause" }));
    expect(el.paused).toBe(true);
  });

  it("scrubs to a position and cycles the speed", async () => {
    render(<Player />);
    const el = audioEl();
    act(() => {
      el._duration = 600;
      el.dispatchEvent(new Event("durationchange"));
    });
    fireEvent.change(screen.getByRole("slider", { name: "Position in recording" }), { target: { value: "300" } });
    expect(el.currentTime).toBe(300);

    const speed = screen.getByRole("button", { name: "1×" });
    await userEvent.click(speed);
    expect(el.playbackRate).toBe(1.25);
    await userEvent.click(speed);
    await userEvent.click(speed);
    await userEvent.click(speed);
    expect(speed).toHaveTextContent("1×");
    expect(el.playbackRate).toBe(1);
  });

  it("says so when the recording can't be played", () => {
    render(<Player />);
    act(() => {
      audioEl().dispatchEvent(new Event("error"));
    });
    expect(screen.getByText("This recording can't be played.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Play recording" })).toBeDisabled();
  });
});

describe("usePlaybackSrc", () => {
  it("asks for the meeting's file once recording has stopped and serves it through the asset protocol", async () => {
    const backend = fakeBackend({ cmd_get_playback_audio: "/data/sessions/abc/playback.wav" });
    const { result, rerender } = renderHook(({ live }) => usePlaybackSrc("abc", live), { initialProps: { live: true } });
    expect(result.current).toBeNull();
    expect(backend.called("cmd_get_playback_audio")).toHaveLength(0);

    rerender({ live: false });
    await waitFor(() => expect(result.current).toContain("playback.wav"));
    expect(result.current).toMatch(/^asset:/);
    expect(backend.called("cmd_get_playback_audio")[0]!.args).toEqual({ sessionId: "abc" });
  });

  it("stays empty when the meeting has no saved audio", async () => {
    const backend = fakeBackend({ cmd_get_playback_audio: null });
    const { result } = renderHook(() => usePlaybackSrc("abc", false));
    await waitFor(() => expect(backend.called("cmd_get_playback_audio")).toHaveLength(1));
    expect(result.current).toBeNull();
  });
});
