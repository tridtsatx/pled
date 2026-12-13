//! Tables for the built-in `typescript` pack (also applied to JavaScript where
//! the rule makes sense there).

use crate::builtin_tests::{check_excluded, check_table, fires};

#[test]
fn ts_no_explicit_any() {
    check_table(
        "ts-no-explicit-any",
        "src/a.ts",
        &[
            "const x: any = 1;",
            "const x = y as any;",
            "const x = <any>y;",
            "function f(a: any[]) {}",
            "const m: Record<string, any> = {};",
            "let p: Promise<any>;",
            "type U = string | any;",
            "try {} catch (e: any) {}",
            "const x: Array<any> = [];",
            "const m: Map<string, any[]> = new Map();",
            "type Foo = any;",
            "type Box<T> = any;",
            "function f<T = any>(x: T) {}",
            "class C<A, B extends object = any> {}",
            "type K = keyof any;",
            "type F<T> = T extends any ? T[] : never;",
            "const g = (x: any) => x;",
            "let r: Record<string, any> = {};",
        ],
        &[
            "const many = 1;",
            "// returns any value",
            "const s = \"type: any\";",
            "const company: string = 'x';",
            "/* x: any */ const a = 1;",
            "const anyone = 1;",
            "foo(any, b);",
            "const t = `value: any`;",
            "if (x.any(y)) {}",
            "const x: unknown = 1;",
            "const x: anyThing = 1;",
            "const any = 1;",
            "x = any;",
            "if (a < b) y = any;",
            "if (a <= any) {}",
            "type Anything = string;",
            "type K = keyof anyObj;",
            "type F<T> = T extends anything ? 1 : 0;",
        ],
    );
    check_excluded(
        "ts-no-explicit-any",
        "declare const x: any;",
        &["types/a.d.ts", "src/a.rs"],
    );
    assert!(fires(
        "ts-no-explicit-any",
        "src/a.tsx",
        "const x: any = 1;"
    ));
}

#[test]
fn ts_no_ts_ignore() {
    check_table(
        "ts-no-ts-ignore",
        "a.ts",
        &[
            "// @ts-ignore",
            "// @ts-nocheck",
            "/* @ts-ignore */",
            "  // @ts-ignore: legacy",
        ],
        &[
            "// @ts-expect-error because upstream types",
            "const a = 1; // ts ignore",
            "// @ts-ignored",
        ],
    );
}

#[test]
fn ts_expect_error_needs_reason() {
    check_table(
        "ts-expect-error-needs-reason",
        "a.ts",
        &[
            "// @ts-expect-error",
            "  // @ts-expect-error:  ",
            "/* @ts-expect-error */",
        ],
        &[
            "// @ts-expect-error upstream types lack the overload",
            "// @ts-expect-error: wrong d.ts in lib v2",
            "const s = 'x';",
        ],
    );
}

#[test]
fn ts_eslint_disable_needs_rule() {
    check_table(
        "ts-eslint-disable-needs-rule",
        "a.js",
        &[
            "/* eslint-disable */",
            "// eslint-disable-next-line",
            "foo(); // eslint-disable-line",
        ],
        &[
            "// eslint-disable-next-line no-console -- CLI output",
            "/* eslint-disable @typescript-eslint/no-unused-vars */",
            "foo(); // eslint-disable-line no-alert",
            "/* eslint-enable */",
        ],
    );
}

#[test]
fn ts_no_empty_catch() {
    check_table(
        "ts-no-empty-catch",
        "src/a.ts",
        &[
            "try { f(); } catch (e) {}",
            "} catch {}",
            "} catch (err) {\n}",
            "p.catch(() => {});",
            "p.catch((e: unknown) => {})",
            "p.catch(e => {});",
        ],
        &[
            "} catch (e) {\n  log(e);\n}",
            "} catch (e) {\n  // storage may be disabled in private mode\n}",
            "} catch { /* best effort */ }",
            "} catch {} // optional feature probe",
            "p.catch((e) => log(e));",
            "// catch (e) {}",
            "const s = \"catch (e) {}\";",
            "function catchAll() {}",
        ],
    );
    assert!(fires("ts-no-empty-catch", "a.jsx", "} catch (e) {}"));
}

#[test]
fn ts_no_debugger() {
    check_table(
        "ts-no-debugger",
        "a.ts",
        &["debugger;", "  debugger", "if (x) debugger;"],
        &[
            "// debugger;",
            "const s = \"debugger;\";",
            "const debuggerUrl = 1;",
            "attachDebugger(x);",
        ],
    );
}

#[test]
fn ts_no_console_log() {
    check_table(
        "ts-no-console-log",
        "src/a.ts",
        &[
            "console.log(x);",
            "  console.log (\"a\")",
            "console.debug(state);",
        ],
        &[
            "console.error(x);",
            "console.warn(x);",
            "// console.log(x)",
            "const s = \"console.log(x)\";",
            "myconsole.log(x);",
        ],
    );
    check_excluded(
        "ts-no-console-log",
        "console.log(x);",
        &[
            "src/a.test.ts",
            "src/__tests__/a.ts",
            "scripts/build.ts",
            "src/a.spec.js",
        ],
    );
}

#[test]
fn ts_no_var() {
    check_table(
        "ts-no-var",
        "a.ts",
        &[
            "var x = 1;",
            "  var {a} = b;",
            "for (var i = 0; i < 3; i++) {}",
            "export var y = 2;",
            "if (a) { var z = 1; }",
        ],
        &[
            "const variable = 1;",
            "// var x = 1",
            "const s = \"var x\";",
            "variance = 3;",
            "declare var __DEV__: boolean;",
            "const myvar = 1;",
        ],
    );
}

#[test]
fn ts_strict_equality() {
    check_table(
        "ts-strict-equality",
        "a.ts",
        &[
            "if (a == b) {}",
            "if (a != b) {}",
            "const t = x==y;",
            "if (typeof a == \"string\") {}",
            "if (a == null || b == c) {}",
        ],
        &[
            "if (a === b) {}",
            "if (a !== b) {}",
            "if (a == null) {}",
            "if (a != null) {}",
            "if (a!=null) {}",
            "if (x >= y) {}",
            "if (x <= y) {}",
            "const f = (a) => a;",
            "// a == b",
            "const s = \"a == b\";",
        ],
    );
}

#[test]
fn ts_prefer_union_over_enum() {
    check_table(
        "ts-prefer-union-over-enum",
        "a.ts",
        &[
            "enum Color { Red }",
            "export enum A {",
            "export const enum A {",
            "declare enum A {}",
        ],
        &[
            "const enumValue = 1;",
            "// enum A {",
            "type A = 'a' | 'b';",
            "x.enum = 1;",
        ],
    );
    check_excluded(
        "ts-prefer-union-over-enum",
        "declare enum A {}",
        &["a.d.ts"],
    );
}

#[test]
fn ts_no_non_null_assertion() {
    check_table(
        "ts-no-non-null-assertion",
        "src/a.ts",
        &[
            "const el = document.getElementById('x')!.value;",
            "map.get(k)!.push(v);",
            "const first = arr[0]![1];",
            "user!.name",
        ],
        &[
            "if (!user) return;",
            "if (a !== b) {}",
            "if (a != null) {}",
            "const ok = !x.y;",
            "const n = user?.name ?? '';",
            "let x!: number;",
            "const s = 'wow!.x';",
            "// user!.name",
        ],
    );
    check_excluded(
        "ts-no-non-null-assertion",
        "user!.name",
        &["src/a.test.ts", "a.js"],
    );
}

#[test]
fn ts_no_double_assertion() {
    check_table(
        "ts-no-double-assertion",
        "src/a.ts",
        &["const x = y as unknown as Foo;", "(v as unknown as T[])"],
        &[
            "const x = y as Foo;",
            "const x: unknown = y;",
            "// y as unknown as Foo",
            "const unknownAs = 1;",
        ],
    );
    check_excluded(
        "ts-no-double-assertion",
        "const x = y as unknown as Foo;",
        &["src/a.spec.ts"],
    );
}

#[test]
fn ts_no_async_promise_executor() {
    check_table(
        "ts-no-async-promise-executor",
        "a.ts",
        &[
            "return new Promise(async (resolve) => {",
            "new Promise<void>(async function (res, rej) {",
        ],
        &[
            "return new Promise((resolve) => setTimeout(resolve, 10));",
            "const p = Promise.resolve(async () => 1);",
            "// new Promise(async (r) => {",
        ],
    );
}
