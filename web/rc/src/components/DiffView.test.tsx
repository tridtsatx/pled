import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import {
  computeWordMarks,
  DiffView,
  extractDiffFilePath,
  looksLikeUnifiedDiff,
  parseUnifiedDiff,
} from "./DiffView";

describe("looksLikeUnifiedDiff", () => {
  it("detects single-hunk pure-addition diffs without any minus lines", () => {
    const patch = `@@ -0,0 +9,4 @@
+from __future__ import annotations
+
+import base64
+import os`;
    expect(looksLikeUnifiedDiff(patch)).toBe(true);
  });

  it("detects single-hunk pure-deletion diffs", () => {
    const patch = `@@ -3,2 +0,0 @@
-const oldVal = 1;
-const unused = 2;`;
    expect(looksLikeUnifiedDiff(patch)).toBe(true);
  });

  it("does not misclassify plain prose or single hunk markers without body lines", () => {
    expect(looksLikeUnifiedDiff("Hello world\n+ list item\n- another")).toBe(false);
    expect(looksLikeUnifiedDiff("See header @@ -1,2 +1,2 @@ in the spec")).toBe(false);
  });
});

describe("extractDiffFilePath", () => {
  it("prefers +++ path over --- and falls back to diff --git or explicit hint", () => {
    const patch = `diff --git a/old.py b/cabinet/crypto.py
--- a/old.py
+++ b/cabinet/crypto.py
@@ -1,1 +1,1 @@
-x = 1
+x = 2`;
    expect(extractDiffFilePath(patch)).toBe("cabinet/crypto.py");
    expect(extractDiffFilePath("@@ -0,0 +1,1 @@\n+fn main() {}", "src/main.rs")).toBe(
      "src/main.rs",
    );
  });

  it("skips /dev/null on deletions", () => {
    const patch = `--- a/removed.ts
+++ /dev/null
@@ -1,1 +0,0 @@
-export {};`;
    expect(extractDiffFilePath(patch)).toBe("removed.ts");
  });
});

describe("computeWordMarks", () => {
  it("marks only changed words between paired lines", () => {
    const [oldMarks, newMarks] = computeWordMarks(
      'const mode = "legacy";',
      'const mode = "strict";',
    );
    expect(oldMarks).toEqual([{ start: 14, end: 20 }]);
    expect(newMarks).toEqual([{ start: 14, end: 20 }]);
  });

  it("skips word marks when lines share no non-whitespace anchor", () => {
    const [oldMarks, newMarks] = computeWordMarks("alpha beta", "gamma delta");
    expect(oldMarks).toEqual([]);
    expect(newMarks).toEqual([]);
  });
});

describe("parseUnifiedDiff & DiffView rendering", () => {
  it("tracks hunk line numbers, strips prefixes, and highlights Python syntax on add rows", () => {
    const patch = `+++ b/crypto.py
@@ -0,0 +9,5 @@
+
+from __future__ import annotations
+from pathlib import Path
+
+__all__ = ["CabinetCrypto", "load_cabinet_crypto"]`;

    const parsed = parseUnifiedDiff(patch);
    expect(parsed.filePath).toBe("crypto.py");
    expect(parsed.hasOldNumbers).toBe(false);
    expect(parsed.hasNewNumbers).toBe(true);
    expect(parsed.hunks[0].rows.map((r) => r.newLine)).toEqual([9, 10, 11, 12, 13]);

    const html = renderToStaticMarkup(<DiffView text={patch} />);
    expect(html).toContain("crypto.py");
    expect(html).toContain("diff-add");
    expect(html).toContain("tok-keyword");
    expect(html).toContain("tok-string");
    expect(html).toContain(">10<");
    expect(html).not.toContain(">+from ");
  });

  it("renders intra-line word-diff spans on paired remove/add lines while keeping syntax colors", () => {
    const patch = `--- a/app.ts
+++ b/app.ts
@@ -4,2 +4,2 @@
-const timeout = 1000;
+const timeout = 5000;
 export { timeout };`;

    const html = renderToStaticMarkup(<DiffView text={patch} />);
    expect(html).toContain("diff-word-del");
    expect(html).toContain("diff-word-add");
    expect(html).toContain("tok-keyword");
    expect(html).toContain("tok-number");
  });

  it("ignores trailing newline on pure-add diffs and preserves inter-token whitespace", () => {
    const patch = `+++ b/cabinet_crypto.py\n@@ -0,0 +9,2 @@\n+from pathlib import Path\n+__all__ = ["A", "B"]\n`;
    const parsed = parseUnifiedDiff(patch);
    expect(parsed.hasOldNumbers).toBe(false);
    expect(parsed.hasNewNumbers).toBe(true);
    expect(parsed.hunks[0].rows.map((r) => r.newLine)).toEqual([9, 10]);

    const html = renderToStaticMarkup(<DiffView text={patch} />);
    expect(html).not.toContain('class="flex h-[21px] items-center px-3');
    expect(html).toContain('import</span> <span class="tok-type">Path</span>');
  });

  it("splits multi-file unified diffs with separate headers and language highlighting", () => {
    const patch = [
      "diff --git a/one.py b/one.py",
      "--- a/one.py",
      "+++ b/one.py",
      "@@ -1,1 +1,1 @@",
      "-def old(): pass",
      "+def new(): pass",
      "diff --git a/two.rs b/two.rs",
      "--- a/two.rs",
      "+++ b/two.rs",
      "@@ -2,1 +2,1 @@",
      "-let x = 1;",
      "+let x = 2;",
    ].join("\n");

    const parsed = parseUnifiedDiff(patch);
    expect(parsed.hunks).toHaveLength(2);
    expect(parsed.hunks[0].filePath).toBe("one.py");
    expect(parsed.hunks[0].rows).toHaveLength(2);
    expect(parsed.hunks[1].filePath).toBe("two.rs");
    expect(parsed.hunks[1].rows).toHaveLength(2);

    const html = renderToStaticMarkup(<DiffView text={patch} />);
    expect(html).toContain("one.py");
    expect(html).toContain("two.rs");
    expect(html).not.toContain("+++ b/two.rs");
    expect(html).toContain("tok-keyword");
  });

  it("extracts file path from verb-prefixed titles and keeps top border on subsequent hunks", () => {
    const patch = `@@ -1,1 +1,1 @@\n-def a():\n+def b():\n@@ -10,1 +10,1 @@\n-return 1\n+return 2`;
    expect(extractDiffFilePath(patch, "Edit src/foo.py")).toBe("src/foo.py");
    const html = renderToStaticMarkup(<DiffView text={patch} filePath="Edit src/foo.py" />);
    expect(html).toContain("src/foo.py");
    expect(html).toContain("tok-keyword");
    expect(html).toContain("border-y border-line bg-surface");
  });

  it("rejects prose containing a minus line before a lone hunk marker", () => {
    expect(looksLikeUnifiedDiff("- note\n@@ -1,2 +1,2 @@\nplain prose")).toBe(false);
  });
});
