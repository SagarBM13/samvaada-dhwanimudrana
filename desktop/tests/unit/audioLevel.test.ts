import { describe, expect, it } from "vitest";
import { barOffset, createNormaliser } from "../../src/audio/audioLevel";
import { formatElapsed } from "../../src/nub/bridge";

describe("createNormaliser", () => {
  it("scales a new peak to full level and decays quickly afterwards", () => {
    const norm = createNormaliser();
    expect(norm(0.5)).toBe(1);
    expect(norm(0.05)).toBeCloseTo(0.05 / Math.max(0.5 * 0.27, 0.05));
  });

  it("treats silence as zero without dividing by zero", () => {
    expect(createNormaliser()(0)).toBe(0);
  });
});

describe("barOffset", () => {
  const mid = () => 0.5;

  it("rests near the bottom when silent", () => {
    expect(barOffset(0, 1, 10, mid)).toBe(8.5);
  });

  it("reaches full height on loud audio", () => {
    expect(barOffset(1, 1, 10, mid)).toBe(0);
  });

  it("compact variant travels less", () => {
    expect(barOffset(1, 1, 7, mid)).toBe(3);
  });
});

describe("formatElapsed", () => {
  it("shows mm:ss under an hour and h:mm:ss after", () => {
    expect(formatElapsed(65)).toBe("01:05");
    expect(formatElapsed(3725)).toBe("1:02:05");
  });
});
