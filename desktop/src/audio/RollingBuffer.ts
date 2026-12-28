/**
 * RollingBuffer — fixed-size sliding window over Float32 audio samples.
 *
 * Push samples; get back a full window once enough data accumulates.
 * After yielding a window, retains `overlapSec` worth of samples so the
 * next window shares context with the previous one (stride-overlap STT).
 */
export class RollingBuffer {
  private readonly windowSamples: number;
  private readonly overlapSamples: number;
  private buf: Float32Array;
  private filled = 0;

  constructor(windowSec: number, overlapSec: number, sampleRate: number) {
    this.windowSamples = Math.round(windowSec * sampleRate);
    this.overlapSamples = Math.round(overlapSec * sampleRate);
    this.buf = new Float32Array(this.windowSamples);
  }

  push(samples: Float32Array): Float32Array | null {
    let offset = 0;
    let result: Float32Array | null = null;

    while (offset < samples.length) {
      const space = this.windowSamples - this.filled;
      const toCopy = Math.min(space, samples.length - offset);
      this.buf.set(samples.subarray(offset, offset + toCopy), this.filled);
      this.filled += toCopy;
      offset += toCopy;

      if (this.filled === this.windowSamples) {
        result = this.buf.slice(0, this.windowSamples);
        // Retain overlap at the front, discard the rest
        if (this.overlapSamples > 0) {
          this.buf.copyWithin(0, this.windowSamples - this.overlapSamples);
        }
        this.filled = this.overlapSamples;
      }
    }

    return result;
  }

  flush(): Float32Array | null {
    if (this.filled === 0) return null;
    const out = this.buf.slice(0, this.filled);
    this.filled = 0;
    return out;
  }

  reset(): void {
    this.filled = 0;
  }
}
