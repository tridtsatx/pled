/** Detects whether a text block looks like a unified diff. */
export function looksLikeUnifiedDiff(text: string): boolean {
  const lines = text.split("\n");
  let markers = 0;
  for (const line of lines.slice(0, 60)) {
    if (
      line.startsWith("@@ ") ||
      line.startsWith("+++ ") ||
      line.startsWith("--- ") ||
      line.startsWith("diff --git ")
    ) {
      markers += 1;
    }
  }
  return markers >= 2 || (lines.some((l) => l.startsWith("+")) && lines.some((l) => l.startsWith("-")) && lines.some((l) => l.startsWith("@@ ")));
}

export function DiffView({ text }: { text: string }) {
  const lines = text.split("\n");
  return (
    <pre className="m-0 max-w-full overflow-x-auto rounded-md bg-side py-1 font-mono text-[12px] leading-[20px] sm:text-[12.5px] sm:leading-[21px]">
      <div className="min-w-full w-max">
        {lines.map((line, idx) => {
          let cls = "px-3 text-fg";
          if (line.startsWith("+++ ") || line.startsWith("--- ") || line.startsWith("diff --git ")) {
            cls = "px-3 font-semibold text-dim";
          } else if (line.startsWith("@@")) {
            cls = "px-3 text-cyan";
          } else if (line.startsWith("+")) {
            cls = "px-3 diff-add";
          } else if (line.startsWith("-")) {
            cls = "px-3 diff-del";
          }
          return (
            <div key={idx} className={`${cls} whitespace-pre`}>
              {line || " "}
            </div>
          );
        })}
      </div>
    </pre>
  );
}
