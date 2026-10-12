import { describe, it, expect } from "vitest";
import { v4 } from "../../src/utils/uuid";

describe("v4", () => {
  it("generates a valid UUID v4 format", () => {
    const id = v4();
    expect(id).toMatch(
      /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i,
    );
  });

  it("generates unique IDs", () => {
    const ids = new Set(Array.from({ length: 100 }, () => v4()));
    expect(ids.size).toBe(100);
  });
});
