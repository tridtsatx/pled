# Tools

A tool most tasks never call is not sent with its full schema: `tool` lists it, one line with its argument names, and you call it through `tool` with `name` and `input`. It works like any other tool (permissions, output caps). Which tools are listed so depends on your model's profile.

`read` `pled://docs/tools/<name>` gives any of your tools' full description and argument schema.

`read` also opens PDFs (paged markdown; `pages`, `mode: markdown|images|render`; scanned pages are rendered for vision models) and .docx/.pptx/.xlsx/.xls/.ods (markdown; a formula without a cached value shows as `=FORMULA`). To make Office files, `bash` runs `"$PLED_EXE" doc check in.xml` and `doc build in.xml -o out.docx|pptx|xlsx` (skill `office-documents`; no PDF output). To file a privacy-checked anonymous bug report, run `"$PLED_EXE" bugreport --dry-run` first, then submit (skill `bug-report`). `multi_edit` and `util` are gone: use `edit` and `bash`; old names in rules and old sessions still work.
