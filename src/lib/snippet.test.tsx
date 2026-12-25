import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { renderSnippet } from "./snippet";

describe("renderSnippet", () => {
  it("wraps sentinel-delimited spans in <mark> elements", () => {
    const html = renderToStaticMarkup(
      <>{renderSnippet("before \uE000match\uE001 middle \uE000second\uE001 after")}</>
    );
    expect(html).toBe("before <mark>match</mark> middle <mark>second</mark> after");
  });

  it("escapes raw HTML / XSS payloads inside and outside highlights", () => {
    const html = renderToStaticMarkup(
      <>
        {renderSnippet(
          "<img src=x onerror=alert(1)> \uE000<script>evil()</script>\uE001"
        )}
      </>
    );
    expect(html).not.toContain("<img");
    expect(html).not.toContain("<script>");
    expect(html).toContain("&lt;img src=x onerror=alert(1)&gt;");
    expect(html).toContain("<mark>&lt;script&gt;evil()&lt;/script&gt;</mark>");
  });

  it("strips dangling or unmatched sentinels", () => {
    const unclosed = renderToStaticMarkup(
      <>{renderSnippet("text with \uE000unclosed")}</>
    );
    expect(unclosed).toBe("text with unclosed");

    const strayClose = renderToStaticMarkup(
      <>{renderSnippet("stray \uE001close")}</>
    );
    expect(strayClose).toBe("stray close");
  });
});
