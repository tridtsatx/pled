import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Markdown } from "./Markdown";

function render(md: string): string {
  return renderToStaticMarkup(<Markdown content={md} />);
}

describe("Markdown XSS defense", () => {
  it("escapes raw script tags and inline event handlers as inert text", () => {
    const html = render('<script>alert(1)</script>\n\n<img src=x onerror="alert(2)">');
    expect(html).not.toContain("<script");
    expect(html).not.toContain("<img");
    expect(html).toContain("&lt;script&gt;alert(1)&lt;/script&gt;");
    expect(html).toContain("&lt;img src=x onerror=&quot;alert(2)&quot;&gt;");
  });

  it("rejects javascript:, data:, and mixed-case unsafe link schemes", () => {
    const html = render(
      [
        "[click](javascript:alert(1))",
        "[mixed](JaVaScRiPt:alert(2))",
        "[data](data:text/html;base64,PHNjcmlwdD4=)",
        "[vbs](vbscript:msgbox(1))",
      ].join(" "),
    );
    expect(html).not.toContain("<a ");
    expect(html).not.toContain("href=");
    expect(html).toContain("click");
    expect(html).toContain("mixed");
    expect(html).toContain("data");
    expect(html).toContain("vbs");
  });

  it("allows https, http, and mailto links with rel=noopener noreferrer nofollow", () => {
    const html = render("[Pled](https://pled.sh) [Mail](mailto:hi@pled.sh)");
    expect(html).toContain('href="https://pled.sh/"');
    expect(html).toContain('href="mailto:hi@pled.sh"');
    expect(html).toContain('rel="noopener noreferrer nofollow"');
    expect(html).toContain('target="_blank"');
  });
});

describe("Markdown rich AST rendering", () => {
  it("renders headings, nested formatting, inline code, lists, blockquote, table, and fenced code", () => {
    const md = [
      "# Title",
      "",
      "Paragraph with **bold *and italic***, ~~strike~~, and `code`.",
      "",
      "> Quote with **emphasis**",
      "",
      "- item one",
      "  - nested item",
      "- item two",
      "",
      "| Col A | Col B |",
      "| --- | --- |",
      "| 1 | `two` |",
      "",
      "```rust",
      "fn main() { println!(\"<ok>\"); }",
      "```",
    ].join("\n");

    const html = render(md);
    expect(html).toContain("<h1");
    expect(html).toContain("<strong");
    expect(html).toContain("<em");
    expect(html).toContain("<del");
    expect(html).toContain("<code");
    expect(html).toContain("<blockquote");
    expect(html).toContain("<ul");
    expect(html).toContain("nested item");
    expect(html).toContain("<table");
    expect(html).toContain("rust");
    expect(html).toContain("&lt;ok&gt;");
    expect(html).toContain("tok-keyword");
    expect(html).toContain("tok-function");
  });

  it("highlights JSON keys, strings, numbers, and booleans safely as spans", () => {
    const html = render('```json\n{"ok": true, "n": 42, "msg": "<hi>"}\n```');
    expect(html).toContain("tok-property");
    expect(html).toContain("tok-keyword");
    expect(html).toContain("tok-number");
    expect(html).toContain("tok-string");
    expect(html).toContain("&lt;hi&gt;");
  });
});
