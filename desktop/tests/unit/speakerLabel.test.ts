import { describe, it, expect } from "vitest";
import { speakerLabel } from "../../src/transcript/speakerLabel";

describe("speakerLabel", () => {
  it("labels microphone lines as YOU even if a name is present", () => {
    expect(speakerLabel({ source: "microphone", speaker_name: "Ana" })).toBe("YOU");
  });

  it("uses the participant name for meeting lines", () => {
    expect(speakerLabel({ source: "system_audio", speaker_name: "Sophia Lee" })).toBe(
      "Sophia Lee",
    );
  });

  it("falls back to MTG when the meeting speaker is unknown", () => {
    expect(speakerLabel({ source: "system_audio", speaker_name: null })).toBe("MTG");
    expect(speakerLabel({ source: "system_audio" })).toBe("MTG");
  });
});
