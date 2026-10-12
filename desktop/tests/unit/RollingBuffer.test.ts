import { describe, it, expect } from "vitest";
import { RollingBuffer } from "../../src/audio/RollingBuffer";

describe("RollingBuffer", () => {
  it("returns null when not enough data", () => {
    const buf = new RollingBuffer(1, 0, 16_000); // 1 s window
    const result = buf.push(new Float32Array(8_000)); // only 0.5 s
    expect(result).toBeNull();
  });

  it("returns window when full", () => {
    const buf = new RollingBuffer(1, 0, 16_000);
    const result = buf.push(new Float32Array(16_000));
    expect(result).not.toBeNull();
    expect(result!.length).toBe(16_000);
  });

  it("retains overlap after window yield", () => {
    const buf = new RollingBuffer(1, 0.5, 16_000); // 1s window, 0.5s overlap
    const data = new Float32Array(16_000);
    for (let i = 0; i < data.length; i++) data[i] = i / 16_000;

    buf.push(data);
    // After yielding a 1s window, the buffer should retain 0.5s = 8000 samples
    // Pushing 0.5s more should yield the next window
    const more = new Float32Array(8_000);
    const second = buf.push(more);
    expect(second).not.toBeNull();
  });

  it("flush returns remaining data", () => {
    const buf = new RollingBuffer(2, 0, 16_000);
    buf.push(new Float32Array(8_000)); // push 0.5s — not a full window
    const flushed = buf.flush();
    expect(flushed).not.toBeNull();
    expect(flushed!.length).toBe(8_000);
  });

  it("reset clears buffer state", () => {
    const buf = new RollingBuffer(1, 0, 16_000);
    buf.push(new Float32Array(8_000));
    buf.reset();
    const flushed = buf.flush();
    expect(flushed).toBeNull();
  });
});
