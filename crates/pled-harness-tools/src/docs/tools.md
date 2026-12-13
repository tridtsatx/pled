# Tools

A tool most tasks never call is not sent with its full schema: `tool` lists it, one line with its argument names, and you call it through `tool` with `name` and `input`. It works like any other tool (permissions, output caps). Which tools are listed so depends on your model's profile.

`read` `pled://docs/tools/<name>` gives any of your tools' full description and argument schema.
