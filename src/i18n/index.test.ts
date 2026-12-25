import { describe, expect, it } from "vitest";
import { createTranslator, MESSAGES } from "./index";

describe("i18n messages", () => {
  it("keeps identical message key sets across zh-Hans and en", () => {
    const enKeys = Object.keys(MESSAGES.en).sort();
    const zhKeys = Object.keys(MESSAGES["zh-Hans"]).sort();
    expect(zhKeys).toEqual(enKeys);
  });

  it("interpolates template variables cleanly in both locales", () => {
    const tZh = createTranslator("zh-Hans");
    const tEn = createTranslator("en");
    expect(tZh("sessionsCount", { n: 42 })).toBe("42 条会话");
    expect(tEn("sessionsCount", { n: 42 })).toBe("42 sessions");
    expect(tEn("updateAvailable", { version: "0.2.0" })).toBe("v0.2.0 available");
  });
});
