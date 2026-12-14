---
name: office-documents
description: Build .docx, .pptx, and .xlsx files from Pled's compact XML DSL via `pled doc build` and `pled doc check` without Python/Node scripts.
---

# Office Documents (XML DSL)

Write `<document>`, `<presentation>`, or `<workbook>` XML, check it, then build via `bash` (`$PLED_EXE` is this Pled; `pled` may not be on `PATH`):

```bash
"$PLED_EXE" doc check in.xml
"$PLED_EXE" doc build in.xml -o out.docx   # .docx | .pptx | .xlsx (chosen by extension)
```

- `check`: exit `0` if valid (warnings to stderr), `1` on error. The root must match the extension (see the headings below).
- Unknown tags/bad values error; unknown attrs warn (error in `<workbook>`). Content the output would drop (e.g. a document-only tag on a slide) fails `check` and `build` too.
- No PDF; `<diagram>`, `<formula>`, `<chart type="...">` error on build (use `<chart kind="bar|line|pie|doughnut|area">`). Formulas emit `<f>` without cached values (Excel recalculates on open).

## `<document>` (.docx)

Root: `style="gost|free"`; with `gost`: `font="Times New Roman|PT Astra Serif|Arial|PT Sans"`, `size="10..16"`.
Furniture: `<header align="left|center|right">`, `<footer>` (`{{page}}`, `{{pages}}`), `<toc title="..." levels="1|2|3"/>`, `<figures title="..."/>`, `<pagebreak/>`.
Blocks: `<heading level="1|2|3">`, `<paragraph align="...">`, `<list type="bullet|number">` + `<item>` (6 levels), `<table><row><cell>`, `<quote author="...">`, `<stat value="..." label="..."/>`, `<image src="data:image/png;base64,..." fit="cover|contain" alt="..." credit="..."/>`, `<chart kind="..." title="..."><labels>...</labels><series name="...">...</series></chart>`.
Inline: `<b>`, `<i>`, `<u>`, `<code>`, `<span font="..." size="4..144" color="#rrggbb|name">`, `<footnote>...</footnote>`.

```xml
<document>
  <header align="right">Q4 — {{page}} / {{pages}}</header>
  <heading level="1">Summary</heading>
  <paragraph>Revenue rose <b>24%</b><footnote>Unaudited.</footnote>.</paragraph>
  <list type="number"><item>Expand tier</item><item>Ship sync</item></list>
  <table><row><cell>Region</cell><cell>ARR</cell></row><row><cell>EMEA</cell><cell>$1.4M</cell></row></table>
  <chart kind="bar" title="ARR"><labels>Q1, Q2</labels><series name="2026">1.1, 1.8</series></chart>
</document>
```

## `<presentation>` (.pptx)

Root: `theme="clean|midnight|ocean|warm|forest|contrast|coral|terracotta|teal|berry|sage|cherry|custom"`, `brand="..."`, hex overrides `bg|surface|text|muted|accent|accent2`.
Slide: `layout="title|section|content|two-column|image-left|image-right|image-full|quote|stats|split|hero"`, `background="solid:#rrggbb|accent|accent-gradient|image:..."`.
Parts: `<eyebrow>`, `<title>`, `<subtitle>`, `<notes>`, `<column>` (2 in `two-column`), `<bullets>`, `<big-number value="..." label="..."/>`, `<stat value="..." label="..."/>`, `<cards><card title="...">...</card></cards>`, `<price value="..." label="..."/>`, `<cta>...</cta>`, plus standard blocks.

```xml
<presentation theme="midnight" brand="Acme">
  <slide layout="title">
    <eyebrow>2026</eyebrow><title>Roadmap</title><subtitle>Faster builds</subtitle>
    <notes>Keep opening brief.</notes>
  </slide>
  <slide layout="stats">
    <title>Targets</title>
    <stat value="40%" label="Lower latency"/><stat value="99.95%" label="Availability"/>
  </slide>
</presentation>
```

## `<workbook>` (.xlsx)

Root: `title="..."`, `date-system="1900|1904"`.
`<worksheet name="..." widths="24,18" freeze-rows="1" freeze-columns="0">` -> `<row height="24">` -> `<cell type="string|number|boolean|date|formula" bold="true" italic="true" color="#rrggbb" background="#rrggbb" format="#,##0.00" colspan="2" rowspan="1">value</cell>`.
Plain text only; `=` strings stay literal; only `type="formula"` emits `<f>` (English Excel functions, A1 refs; external/DDE/network rejected).

```xml
<workbook title="Budget" date-system="1900">
  <worksheet name="Budget" widths="24,16" freeze-rows="1">
    <row height="24"><cell bold="true">Item</cell><cell bold="true">Amount</cell></row>
    <row><cell>Hosting</cell><cell type="number" format="#,##0.00">1250.50</cell></row>
    <row><cell bold="true">Total</cell><cell type="formula" bold="true">SUM(B2:B2)</cell></row>
  </worksheet>
</workbook>
```
