import { describe, expect, it } from "vitest";
import {
  basename,
  formatRelativeTimeLocalized,
  formatTokens,
  SCRATCHPAD_WORKSPACE_ID,
} from "./ToolBadge";
import { createTranslator } from "../i18n";

describe("ToolBadge helpers", () => {
  it("extracts folder basenames across POSIX, Windows, and scratchpad paths", () => {
    expect(basename("/Users/demo/code/CtxBaton")).toBe("CtxBaton");
    expect(basename("/Users/demo/code/CtxBaton/")).toBe("CtxBaton");
    expect(basename("C:\\Users\\demo\\code\\CtxBaton\\")).toBe("CtxBaton");
    expect(basename(SCRATCHPAD_WORKSPACE_ID, "临时对话")).toBe("临时对话");
    expect(basename(null, "临时对话", "未关联项目")).toBe("未关联项目");
  });

  it("formats token counts concisely", () => {
    expect(formatTokens(0)).toBe("");
    expect(formatTokens(420)).toBe("420 tok");
    expect(formatTokens(12_500)).toBe("12.5k tok");
    expect(formatTokens(1_500_000)).toBe("1.5M tok");
  });

  it("formats relative timestamps using active locale translator", () => {
    const t = createTranslator("en");
    const now = Date.now();
    expect(formatRelativeTimeLocalized(0, t)).toBe("");
    expect(formatRelativeTimeLocalized(now - 10_000, t)).toBe("Just now");
    expect(formatRelativeTimeLocalized(now - 5 * 60_000, t)).toBe("5m ago");
    expect(formatRelativeTimeLocalized(now - 2 * 3600_000, t)).toBe("2h ago");
  });
});
