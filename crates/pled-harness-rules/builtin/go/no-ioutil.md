---
name: go-no-ioutil
languages: [go]
match: '^\s*(?:import\s+)?(?:[0-9A-Za-z_.]+\s+)?"io/ioutil"'
scope: any
severity: warn
max_per_turn: 1
---
Use the `os` and `io` equivalents (`os.ReadFile`, `os.WriteFile`, `os.ReadDir`, `os.MkdirTemp`, `io.ReadAll`) instead of the deprecated `io/ioutil`.
