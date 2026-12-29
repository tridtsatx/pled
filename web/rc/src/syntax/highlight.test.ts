import { describe, expect, it } from "vitest";
import { detectLang, highlightCode, inferToolLang } from "./highlight";

function findTok(tokens: Array<{ kind: string | null; text: string }>, text: string) {
  return tokens.find((t) => t.text === text)?.kind;
}

describe("detectLang", () => {
  it("resolves aliases, file paths, and auto-detects JSON when hint is empty", () => {
    expect(detectLang("json")).toBe("json");
    expect(detectLang("src/main.rs")).toBe("rust");
    expect(detectLang("http")).toBe("http");
    expect(detectLang("", '{"a": 1}')).toBe("json");
    expect(detectLang("text", '[{"id": 2}]')).toBe("json");
    expect(detectLang("", "just plain text")).toBeNull();
  });

  it("infers tool output language from file path or JSON body", () => {
    expect(inferToolLang("read", "src/app.ts", "const x = 1;")).toBe("src/app.ts");
    expect(inferToolLang("bash", "curl api", '{"ok": true}')).toBe("json");
    expect(inferToolLang("bash", "ls -la", "Cargo.toml")).toBe("bash");
  });
});

describe("highlightCode", () => {
  it("distinguishes JSON object keys, string values, numbers, and keywords", () => {
    const [line] = highlightCode('{"name": "pled", "count": 42, "ok": true, "err": null}', "json");
    expect(findTok(line, '"name"')).toBe("property");
    expect(findTok(line, '"pled"')).toBe("string");
    expect(findTok(line, "42")).toBe("number");
    expect(findTok(line, "true")).toBe("keyword");
    expect(findTok(line, "null")).toBe("keyword");
  });

  it("highlights Rust, TS, Python, Bash, YAML, TOML, SQL, HTML, CSS", () => {
    const [rs] = highlightCode('fn main() { let s = "hi"; }', "rust");
    expect(findTok(rs, "fn")).toBe("keyword");
    expect(findTok(rs, "main")).toBe("function");
    expect(findTok(rs, '"hi"')).toBe("string");

    const [py] = highlightCode("def run(x): return True # note", "python");
    expect(findTok(py, "def")).toBe("keyword");
    expect(findTok(py, "run")).toBe("function");
    expect(findTok(py, "True")).toBe("keyword");
    expect(findTok(py, "# note")).toBe("comment");

    const [sh] = highlightCode("echo $HOME --flag # ok", "bash");
    expect(findTok(sh, "echo")).toBe("function");
    expect(findTok(sh, "$HOME")).toBe("type");
    expect(findTok(sh, "--flag")).toBe("keyword");
    expect(findTok(sh, "# ok")).toBe("comment");

    const [yml] = highlightCode("enabled: true", "yaml");
    expect(findTok(yml, "enabled")).toBe("property");
    expect(findTok(yml, "true")).toBe("keyword");

    const [toml] = highlightCode("[package]", "toml");
    expect(findTok(toml, "[package]")).toBe("type");

    const [sql] = highlightCode("SELECT id FROM users", "sql");
    expect(findTok(sql, "SELECT")).toBe("keyword");
    expect(findTok(sql, "FROM")).toBe("keyword");

    const [html] = highlightCode('<div class="a">hi</div>', "html");
    expect(findTok(html, "div")).toBe("keyword");
    expect(findTok(html, "class")).toBe("type");
    expect(findTok(html, '"a"')).toBe("string");

    const [css] = highlightCode("color: #fff;", "css");
    expect(findTok(css, "color")).toBe("property");
    expect(findTok(css, "#fff")).toBe("number");
  });

  it("handles Markdown fenced HTTP blocks and ignores midword underscores", () => {
    const lines = highlightCode(
      "```http\nPOST /api/v1/album/official/{album_id}/fetch?quality=320\n```",
      "markdown",
    );
    expect(findTok(lines[0], "```")).toBe("operator");
    expect(findTok(lines[0], "http")).toBe("type");
    expect(findTok(lines[1], "POST")).toBe("keyword");
    expect(findTok(lines[1], "{album_id}")).toBe("type");
    expect(findTok(lines[2], "```")).toBe("operator");

    const [prose] = highlightCode("album_id snake_case_var", "markdown");
    expect(prose.every((t) => t.kind === null)).toBe(true);
  });

  it("skips highlighting for oversized lines without hanging", () => {
    const long = `{"a": "${"x".repeat(2500)}"}`;
    const [line] = highlightCode(long, "json");
    expect(line).toEqual([{ kind: null, text: long }]);
  });
});
